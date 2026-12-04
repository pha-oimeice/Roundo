use std::f32::consts::FRAC_PI_2;

use avian3d::{
    math::ToRealPrecision as _,
    prelude::{Collider, Sensor, ShapeCastConfig, SpatialQuery, SpatialQueryFilter},
};
use bevy::{camera::CameraProjection, prelude::*};
use roundo_creature::{
    AabbDimensions, ContactTolerance, CreatureViewpoint, GazeAction, GazeOrientation,
    MovementAction,
};
use roundo_local_coordinate::VoxelRaycaster;
use roundo_rendering::{CreatureSightVisual, LocalCreatureDebugVisual};

use super::{LocalCharacter, LocalIntent, model::LocalCharacterModel};
use crate::launcher::config_store::ClientConfigStore;

const LOOK_PITCH_LIMIT: f32 = FRAC_PI_2 - 0.01;

#[derive(Component, Default)]
pub(in crate::launcher) struct LocalView {
    orbit: Option<OrbitView>,
}

#[derive(Default)]
struct OrbitView {
    angles: Vec2,
    previous_position: Option<Vec3>,
    follow_offset: Vec3,
}

impl OrbitView {
    fn follow_correction(
        &mut self,
        position: Vec3,
        dead_zone_radius: f32,
        aabb: &AabbDimensions,
        recenter_lateral: bool,
    ) -> Vec3 {
        // Keep lateral recentering horizontal regardless of orbit pitch.
        let yaw = Quat::from_rotation_y(self.angles.x);
        let displacement = self
            .previous_position
            .replace(position)
            .map_or(Vec3::ZERO, |previous| position - previous);
        let travel = yaw.inverse() * displacement;
        self.follow_offset = (self.follow_offset + travel).clamp_length_max(dead_zone_radius);
        if recenter_lateral {
            // Recenter only sideways over actual fore/aft travel.
            self.follow_offset.x *= (-travel.z.abs() / aabb.size().z).exp();
        }
        -(yaw * self.follow_offset)
    }
}

impl LocalView {
    pub(in crate::launcher) fn cycle(&mut self, gaze: Quat) {
        self.orbit = match self.orbit {
            Some(_) => None,
            None => Some(OrbitView {
                angles: yaw_pitch(gaze),
                ..Default::default()
            }),
        };
    }

    pub(super) fn project_gaze(&self, gaze: Quat, mouse_delta: Vec2, movement: Vec3) -> GazeAction {
        let current = yaw_pitch(gaze);
        let delta = match &self.orbit {
            Some(orbit) if movement.x != 0.0 || movement.z != 0.0 => orbit.angles - current,
            Some(_) => return GazeAction::default(),
            None => Vec2::new(
                mouse_delta.x,
                limit_pitch(current.y + mouse_delta.y) - current.y,
            ),
        };
        GazeAction::new(delta.x, delta.y).expect("finite local look delta")
    }
}

fn yaw_pitch(rotation: Quat) -> Vec2 {
    let (yaw, pitch, _) = rotation.to_euler(EulerRot::YXZ);
    Vec2::new(yaw, pitch)
}

fn limit_pitch(pitch: f32) -> f32 {
    pitch.clamp(-LOOK_PITCH_LIMIT, LOOK_PITCH_LIMIT)
}

pub(super) fn sample_orbit(
    view: Option<Single<(&ChildOf, &mut LocalView)>>,
    mut characters: Query<&mut LocalIntent, With<LocalCharacter>>,
    config: Res<ClientConfigStore>,
) {
    let Some(view) = view else { return };
    let (parent, mut view) = view.into_inner();
    let Some(orbit) = &mut view.orbit else { return };
    let angles = &mut orbit.angles;
    let mut intent = characters
        .get_mut(parent.parent())
        .expect("local camera has a live character parent");
    let delta =
        -std::mem::take(&mut intent.pending_look) * config.settings().controls.mouse_sensitivity;
    let (sin, cos) = (angles.x + delta.x).sin_cos();
    *angles = Vec2::new(sin.atan2(cos), limit_pitch(angles.y + delta.y));
}

pub(super) fn sync_view(
    view: Option<
        Single<(
            &mut LocalView,
            &ChildOf,
            &Camera,
            &Projection,
            &mut Transform,
        )>,
    >,
    model: Option<
        Single<
            (&mut Transform, &mut Visibility),
            (
                With<LocalCharacterModel>,
                Without<LocalCharacter>,
                Without<LocalView>,
            ),
        >,
    >,
    mut characters: Query<
        (
            &Transform,
            &GazeOrientation,
            &AabbDimensions,
            &ContactTolerance,
            &MovementAction,
            &mut LocalCreatureDebugVisual,
        ),
        (With<LocalCharacter>, Without<LocalView>),
    >,
    config: Res<ClientConfigStore>,
    voxels: VoxelRaycaster,
    spatial: SpatialQuery,
    sensors: Query<(), With<Sensor>>,
) {
    let Some(view) = view else { return };
    let (mut view, parent, output, projection, mut camera) = view.into_inner();
    let Projection::Perspective(projection) = projection else {
        panic!("local camera must use perspective projection");
    };
    let character = parent.parent();
    let (pose, gaze, aabb, tolerance, movement, mut visual) = characters
        .get_mut(character)
        .expect("local camera has a live character parent");
    let settings = &config.settings().camera;
    let viewpoint = CreatureViewpoint::new(
        Vec3::Y * (aabb.half_extents().y - tolerance.0),
        settings.voxel_raycast_distance,
        *aabb,
    )
    .expect("valid local creature eye geometry");
    let local_ray = viewpoint
        .ray_from_pose(Vec3::ZERO, gaze.0)
        .expect("valid creature gaze");
    let eye = local_ray.origin;
    let ray = Ray3d::new(pose.translation + eye, local_ray.direction);
    let max_distance = viewpoint.maximum_distance();

    let orbit_camera = view.orbit.as_mut().map(|orbit| {
        let rotation = Quat::from_euler(EulerRot::YXZ, orbit.angles.x, orbit.angles.y, 0.0);
        let correction = orbit.follow_correction(
            pose.translation,
            settings.follow_dead_zone_radius,
            aabb,
            movement.local_axis[2] != 0.0,
        );
        (rotation, correction)
    });
    let orbit_offset = orbit_camera.and_then(|(rotation, correction)| {
        // Keep the character below the focus ray and fit its height in the default framing.
        let half = aabb.half_extents();
        let anchor_height = aabb.size().y + half.x;
        let vertical_slope = (projection.fov * 0.5).tan();
        let setback = anchor_height / vertical_slope + half.z;
        let desired = Vec3::Y * anchor_height + rotation * Vec3::Z * setback + correction;
        // Sweep from inside the character, not from an anchor that can be beyond a ceiling.
        let radius = projection.get_frustum_corners(-projection.near, -projection.far)[0].length();
        let (direction, distance) =
            Dir3::new_and_length(desired - eye).expect("valid orbit offset");
        let allowed = spatial
            .cast_shape_predicate(
                &Collider::sphere(radius),
                ray.origin.real(),
                Quat::IDENTITY,
                direction,
                &ShapeCastConfig::from_max_distance(distance),
                &SpatialQueryFilter::from_excluded_entities([character]),
                &|hit| !sensors.contains(hit),
            )
            .map_or(distance, |hit| hit.distance);
        let offset = eye + direction * allowed;
        // In a tight space, fall back to the eye without changing the selected mode.
        let clearance =
            ((offset - aabb.center_offset()).abs() - aabb.half_extents()).max(Vec3::ZERO);
        (clearance.length_squared() > radius * radius).then_some(offset)
    });
    camera.translation = orbit_offset.unwrap_or(eye);
    camera.rotation = orbit_camera.map_or(gaze.0, |(rotation, _)| rotation);

    let (mut model_pose, mut model_visibility) = model
        .expect("local camera has a character model")
        .into_inner();
    // Turn only the visual child; the execution body's AABB stays world-aligned.
    model_pose.rotation = Quat::from_rotation_y(yaw_pitch(gaze.0).x);
    model_visibility.set_if_neq(if orbit_offset.is_some() {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });

    let camera_origin = pose.translation + camera.translation;
    let forward = camera.forward();
    let trace = |ray: Ray3d| {
        let distance = voxels
            .cast(ray, max_distance)
            .map_or(max_distance, |hit| hit.distance);
        // A line viewed end-on projects to a point. Give its endpoint a visible footprint.
        let depth = (ray.origin - camera_origin + *ray.direction * distance).dot(*forward);
        let marker_size = output
            .physical_viewport_size()
            .filter(|viewport| viewport.y > 0 && depth > projection.near)
            .map(|viewport| {
                let pixel_radius = 2.0 * depth * (projection.fov * 0.5).tan() / viewport.y as f32;
                2.0 * pixel_radius
            });
        CreatureSightVisual {
            ray,
            distance,
            marker_size,
        }
    };
    visual.sight = Some(trace(ray));
    // In first person the camera and entity eye share one ray; don't draw it twice.
    visual.focus = orbit_camera.map(|_| trace(Ray3d::new(camera_origin, forward)));
}
