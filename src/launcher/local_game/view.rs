use std::f32::consts::{FRAC_PI_2, PI};

use avian3d::{
    math::ToRealPrecision as _,
    prelude::{Collider, Sensor, ShapeCastConfig, SpatialQuery, SpatialQueryFilter},
};
use bevy::{camera::CameraProjection, prelude::*};
use roundo_creature::{
    AabbDimensions, ContactTolerance, CreatureViewpoint, Crouch, CrouchTopShifted, Dash,
    GazeAction, GazeOrientation, GroundActions, JumpInput, LocalMovementView, MovementAction,
};
use roundo_infrastructure::user_config::ClientHeadLookConfig;
use roundo_local_coordinate::VoxelRaycaster;
use roundo_rendering::{CreatureSightVisual, LocalCreatureDebugVisual};

use super::{LocalCharacter, LocalControl, LocalIntent, LocalTerrain, model::LocalCharacterModel};
use crate::launcher::config_store::ClientConfigStore;

const LOOK_PITCH_LIMIT: f32 = FRAC_PI_2 - 0.01;

#[derive(Component, Default)]
pub(in crate::launcher) struct LocalView {
    orbit: Option<OrbitView>,
    pub(in crate::launcher) avatar_preview: bool,
}

/// Nominal body dimensions used for framing, independent of the active collision shape.
#[derive(Component)]
pub(super) struct LocalCameraFraming(pub(super) AabbDimensions);

#[derive(Default)]
struct OrbitView {
    angles: Vec2,
    torso_yaw: f32,
    rear_yaw_side: Option<f32>,
    previous_eye: Option<Vec3>,
    follow_offset: Vec3,
    posture_offset_y: f32,
    focus: Option<FocusLine>,
}

#[derive(Clone, Copy)]
struct FocusLine {
    ray: Ray3d,
    distance: f32,
}

impl OrbitView {
    fn camera_rotation(&self) -> Quat {
        Quat::from_euler(EulerRot::YXZ, self.angles.x, self.angles.y, 0.0)
    }

    fn track_focus(
        &mut self,
        gaze: Quat,
        eye: Vec3,
        moving: bool,
        dt: f32,
        settings: &ClientHeadLookConfig,
    ) -> GazeAction {
        if moving {
            let turn = wrap_angle(self.angles.x - self.torso_yaw);
            self.torso_yaw =
                wrap_angle(self.torso_yaw + turn * look_response(dt, settings.body_follow_seconds));
        }
        let forward = self.focus.map_or_else(
            // Before the first camera sample, only the orbit direction is known.
            || self.camera_rotation() * Vec3::NEG_Z,
            |focus| {
                (focus.ray.get_point(focus.distance) - eye)
                    .try_normalize()
                    .unwrap_or(*focus.ray.direction)
            },
        );
        let torso = Quat::from_rotation_y(self.torso_yaw);
        let (lower, upper) = head_look_bounds(settings);
        let mut aim = look_angles(torso.inverse() * forward);
        aim.x = self.keep_rear_yaw_side(aim.x, settings.rear_yaw_hysteresis_degrees.to_radians());
        let desired = (aim * settings.follow_fraction).clamp(lower, upper);
        let current = look_angles(torso.inverse() * (gaze * Vec3::NEG_Z));
        let next = current
            .clamp(lower, upper)
            .lerp(desired, look_response(dt, settings.head_follow_seconds));
        let current_world = yaw_pitch(gaze);
        GazeAction::new(
            wrap_angle(self.torso_yaw + next.x - current_world.x),
            next.y - current_world.y,
        )
        .expect("finite bounded orbit gaze")
    }

    fn keep_rear_yaw_side(&mut self, yaw: f32, half_width: f32) -> f32 {
        // atan2 changes sign at the back; keep the previous side until leaving the sector.
        if half_width > 0.0 && yaw.abs() >= PI - half_width {
            yaw.abs() * *self.rear_yaw_side.get_or_insert(yaw.signum())
        } else {
            self.rear_yaw_side = (yaw != 0.0).then(|| yaw.signum());
            yaw
        }
    }

    fn follow_correction(
        &mut self,
        eye: Vec3,
        dead_zone_radius: f32,
        aabb: &AabbDimensions,
        recenter_lateral: bool,
    ) -> Vec3 {
        // Keep lateral recentering horizontal regardless of orbit pitch.
        let yaw = Quat::from_rotation_y(self.angles.x);
        let displacement = self
            .previous_eye
            .replace(eye)
            .map_or(Vec3::ZERO, |previous| eye - previous);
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
        if self.orbit.take().is_none() {
            let angles = yaw_pitch(gaze);
            self.orbit = Some(OrbitView {
                angles,
                torso_yaw: angles.x,
                ..Default::default()
            });
        }
    }

    pub(super) fn orbit_torso(&self) -> Option<Quat> {
        self.orbit
            .as_ref()
            .map(|orbit| Quat::from_rotation_y(orbit.torso_yaw))
    }
}

pub(super) fn look_angles(forward: Vec3) -> Vec2 {
    let horizontal = forward.xz().length();
    let yaw = if horizontal > f32::EPSILON {
        (-forward.x).atan2(-forward.z)
    } else {
        0.0
    };
    Vec2::new(yaw, forward.y.atan2(horizontal))
}

pub(super) fn head_look_bounds(settings: &ClientHeadLookConfig) -> (Vec2, Vec2) {
    let yaw = settings.yaw_limit_degrees.to_radians();
    (
        Vec2::new(-yaw, -settings.look_down_limit_degrees.to_radians()),
        Vec2::new(yaw, settings.look_up_limit_degrees.to_radians()),
    )
}

pub(super) fn look_response(dt: f32, seconds: f32) -> f32 {
    -(-dt / seconds).exp_m1()
}

fn wrap_angle(angle: f32) -> f32 {
    let (sin, cos) = angle.sin_cos();
    sin.atan2(cos)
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
    *angles = Vec2::new(
        wrap_angle(angles.x + delta.x),
        limit_pitch(angles.y + delta.y),
    );
}

pub(super) fn project_intent(
    terrain: Res<LocalTerrain>,
    control: Res<LocalControl>,
    time: Res<Time<Fixed>>,
    config: Res<ClientConfigStore>,
    view: Option<Single<&mut LocalView>>,
    character: Option<
        Single<
            (
                &Transform,
                &AabbDimensions,
                &ContactTolerance,
                &GazeOrientation,
                &mut LocalIntent,
                &mut MovementAction,
                &mut Crouch,
                &mut Dash,
                &mut GroundActions,
                &mut GazeAction,
                &mut LocalMovementView,
            ),
            With<LocalCharacter>,
        >,
    >,
) {
    let Some(character) = character else { return };
    let (
        pose,
        aabb,
        tolerance,
        gaze,
        mut intent,
        mut movement,
        mut crouch,
        mut dash,
        mut ground_actions,
        mut look,
        mut movement_view,
    ) = character.into_inner();
    let dash_requested = std::mem::take(&mut intent.dash_pending);
    let jump = JumpInput {
        pressed: std::mem::take(&mut intent.jump.pressed),
        double_pressed: std::mem::take(&mut intent.jump.double_pressed),
        held: intent.jump.held,
    };
    ground_actions.jump = JumpInput::default();
    if !terrain.ready_for_motion {
        return;
    }
    crouch.requested = *control == LocalControl::Playing && intent.crouch_held;
    if *control != LocalControl::Playing {
        *movement = MovementAction::default();
        *look = GazeAction::default();
        movement_view.0 = None;
        return;
    }
    let axis = intent.movement.clamp_length_max(1.0);
    *movement = MovementAction::new(axis.to_array()).expect("validated local movement axis");
    ground_actions.jump = jump;
    if dash_requested {
        dash.request();
    }
    let settings = config.settings();
    let delta = -std::mem::take(&mut intent.pending_look) * settings.controls.mouse_sensitivity;
    let mut view = view
        .expect("active local character has a camera")
        .into_inner();
    if let Some(orbit) = &mut view.orbit {
        movement_view.0 = Some(orbit.camera_rotation());
        let eye = viewpoint(aabb, tolerance, settings.camera.voxel_raycast_distance)
            .ray_from_pose(pose.translation, gaze.0)
            .expect("valid local creature gaze")
            .origin;
        *look = orbit.track_focus(
            gaze.0,
            eye,
            axis.x != 0.0 || axis.z != 0.0,
            time.delta_secs(),
            &settings.character.head_look,
        );
    } else {
        movement_view.0 = None;
        let pitch = yaw_pitch(gaze.0).y;
        *look = GazeAction::new(delta.x, limit_pitch(pitch + delta.y) - pitch)
            .expect("finite first-person look delta");
    }
}

fn viewpoint(aabb: &AabbDimensions, tolerance: &ContactTolerance, range: f32) -> CreatureViewpoint {
    CreatureViewpoint::new(
        Vec3::Y * (aabb.half_extents().y - tolerance.0),
        range,
        *aabb,
    )
    .expect("valid local creature eye geometry")
}

pub(super) fn on_crouch_top_shifted(
    shift: On<CrouchTopShifted>,
    view: Option<Single<(&ChildOf, &mut LocalView)>>,
) {
    let Some(view) = view else { return };
    let (parent, mut view) = view.into_inner();
    if parent.parent() != shift.entity {
        return;
    }
    let Some(orbit) = &mut view.orbit else { return };
    // Track actual eye travel; smooth posture changes separately from the follow dead zone.
    if let Some(previous) = &mut orbit.previous_eye {
        previous.y += shift.delta_y;
    }
    orbit.posture_offset_y -= shift.delta_y;
}

pub(super) fn sync_view(
    view: Option<
        Single<(
            &mut LocalView,
            &ChildOf,
            &LocalCameraFraming,
            &Camera,
            &Projection,
            &mut Transform,
        )>,
    >,
    model: Option<
        Single<
            &mut Visibility,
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
    time: Res<Time>,
    voxels: VoxelRaycaster,
    spatial: SpatialQuery,
    sensors: Query<(), With<Sensor>>,
) {
    let (Some(view), Some(model)) = (view, model) else {
        return;
    };
    let (mut view, parent, LocalCameraFraming(frame), output, projection, mut camera) =
        view.into_inner();
    let Projection::Perspective(projection) = projection else {
        panic!("local camera must use perspective projection");
    };
    let character = parent.parent();
    let (pose, gaze, aabb, tolerance, movement, mut visual) = characters
        .get_mut(character)
        .expect("local camera has a live character parent");
    let settings = config.settings();
    let sight = viewpoint(aabb, tolerance, settings.camera.voxel_raycast_distance);
    let ray = sight
        .ray_from_pose(pose.translation, gaze.0)
        .expect("valid creature gaze");
    let max_distance = sight.maximum_distance();
    let first_person_eye = aabb.center_offset() + sight.eye_offset();
    let camera_reference = viewpoint(frame, tolerance, max_distance);
    let nominal_eye = frame.center_offset() + camera_reference.eye_offset();

    let (orbit_camera, orbit_eye) = if let Some(orbit) = &mut view.orbit {
        let rotation = orbit.camera_rotation();
        let correction = orbit.follow_correction(
            ray.origin,
            settings.camera.follow_dead_zone_radius,
            frame,
            movement.local_axis[2] != 0.0,
        );
        let response = look_response(
            time.delta_secs(),
            settings.character.animations.transition_seconds,
        );
        orbit.posture_offset_y *= 1.0 - response;
        (
            Some((rotation, correction)),
            first_person_eye + Vec3::Y * orbit.posture_offset_y,
        )
    } else if view.avatar_preview {
        // Frame the avatar from the front without changing the selected camera mode.
        let rotation = Quat::from_rotation_y(yaw_pitch(gaze.0).x + PI);
        (Some((rotation, Vec3::ZERO)), nominal_eye)
    } else {
        (None, first_person_eye)
    };
    let orbit_offset = orbit_camera.and_then(|(rotation, correction)| {
        // Keep the character below the focus ray and fit its height in the default framing.
        let half = frame.half_extents();
        let anchor_height = frame.size().y + half.x;
        let vertical_slope = (projection.fov * 0.5).tan();
        let setback = anchor_height / vertical_slope + half.z;
        let desired = Vec3::Y * anchor_height + rotation * Vec3::Z * setback + correction;
        // Translate the whole sweep vertically; position along the orbit arm
        // is still determined by nominal framing and actual obstructions only.
        let radius = projection.get_frustum_corners(-projection.near, -projection.far)[0].length();
        let (direction, distance) =
            Dir3::new_and_length(desired - nominal_eye).expect("valid orbit offset");
        let allowed = spatial
            .cast_shape_predicate(
                &Collider::sphere(radius),
                (pose.translation + orbit_eye).real(),
                Quat::IDENTITY,
                direction,
                &ShapeCastConfig::from_max_distance(distance),
                &SpatialQueryFilter::from_excluded_entities([character]),
                &|hit| !sensors.contains(hit),
            )
            .map_or(distance, |hit| hit.distance);
        let nominal_offset = nominal_eye + direction * allowed;
        let clearance = ((nominal_offset - frame.center_offset()).abs() - half).max(Vec3::ZERO);
        (clearance.length_squared() > radius * radius)
            .then_some(nominal_offset + (orbit_eye - nominal_eye))
    });
    // Obstructed orbit uses the same smoothed height. First person uses the
    // Creature's actual eye and gaze ray without an orbit transition.
    camera.translation = orbit_offset.unwrap_or(if view.orbit.is_some() {
        orbit_eye
    } else {
        first_person_eye
    });
    let orbit_rotation = orbit_camera
        .filter(|_| view.orbit.is_some() || orbit_offset.is_some())
        .map(|(rotation, _)| rotation);
    camera.rotation = orbit_rotation.unwrap_or(gaze.0);

    let mut model_visibility = model.into_inner();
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
    // Derive the focus from the final camera pose, including obstacle correction.
    let focus = trace(Ray3d::new(camera_origin, forward));
    visual.focus = Some(focus);
    visual.sight = Some(if orbit_rotation.is_none() {
        focus
    } else {
        trace(ray)
    });
    if let Some(orbit) = &mut view.orbit {
        // The next fixed tick aims Creature gaze at the displayed focus endpoint.
        orbit.focus = Some(FocusLine {
            ray: focus.ray,
            distance: focus.distance,
        });
    }
}
