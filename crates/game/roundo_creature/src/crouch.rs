use crate::{AabbDimensions, CreatureMotionError, attributes::RigidBody};
use avian3d::{
    math::ToRealPrecision as _,
    prelude::{Collider, Sensor, SpatialQuery, SpatialQueryFilter},
};
use bevy::prelude::*;

/// Execution-local posture. The requested input can differ from the actual
/// posture when a collider occupies the space needed to stand.
#[derive(Component)]
pub struct Crouch {
    pub standing: AabbDimensions,
    pub requested: bool,
    pub active: bool,
    lowered: AabbDimensions,
}

impl Crouch {
    pub fn new(standing: AabbDimensions, height: f32) -> Result<Self, CreatureMotionError> {
        if height >= standing.size().y {
            return Err(CreatureMotionError::InvalidValue);
        }
        let lowered = AabbDimensions::new(standing.half_extents().with_y(height * 0.5))?;
        Ok(Self {
            standing,
            requested: false,
            active: false,
            lowered,
        })
    }
}

pub(crate) fn commit_crouch(
    spatial: SpatialQuery,
    sensors: Query<(), With<Sensor>>,
    mut bodies: Query<(Entity, &Transform, &mut AabbDimensions, &mut Crouch), With<RigidBody>>,
) {
    for (entity, pose, mut aabb, mut crouch) in &mut bodies {
        if crouch.requested == crouch.active {
            continue;
        }
        if crouch.requested {
            *aabb = crouch.lowered;
            crouch.active = true;
            continue;
        }

        // Only the added volume needs clearance. The foot anchor and the
        // footprint do not move, so touching the floor cannot prevent standing.
        let standing = crouch.standing.size();
        let lowered_height = crouch.lowered.size().y;
        let added_height = standing.y - lowered_height;
        let added = Collider::cuboid(standing.x, added_height, standing.z);
        let center = pose.translation + Vec3::Y * (lowered_height + added_height * 0.5);
        let mut blocked = false;
        spatial.shape_intersections_callback(
            &added,
            center.real(),
            Quat::IDENTITY,
            &SpatialQueryFilter::from_excluded_entities([entity]),
            |hit| {
                blocked = !sensors.contains(hit);
                !blocked
            },
        );
        if !blocked {
            *aabb = crouch.standing;
            crouch.active = false;
        }
    }
}
