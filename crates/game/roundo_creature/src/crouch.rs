use crate::{AabbDimensions, CreatureMotionError, LocomotionState, attributes::RigidBody};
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

/// Vertical movement of the collider top caused by a committed posture change,
/// excluding locomotion. Head-anchored changes do not emit this event.
#[derive(EntityEvent)]
pub struct CrouchTopShifted {
    pub entity: Entity,
    pub delta_y: f32,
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

    /// Bottom-center position of the standing shape under the current anchor rule.
    /// The current shape fits inside this volume even if standing would be blocked.
    pub fn standing_foot_position(&self, feet: Vec3, locomotion: LocomotionState) -> Vec3 {
        if self.active && locomotion != LocomotionState::Grounded {
            feet - Vec3::Y * self.height_difference()
        } else {
            feet
        }
    }

    fn height_difference(&self) -> f32 {
        self.standing.size().y - self.lowered.size().y
    }
}

pub(crate) fn commit_crouch(
    spatial: SpatialQuery,
    sensors: Query<(), With<Sensor>>,
    mut bodies: Query<
        (
            Entity,
            &LocomotionState,
            &mut Transform,
            &mut AabbDimensions,
            &mut Crouch,
        ),
        With<RigidBody>,
    >,
    mut commands: Commands,
) {
    for (entity, &locomotion, mut pose, mut aabb, mut crouch) in &mut bodies {
        if crouch.requested == crouch.active {
            continue;
        }
        let feet_anchored = locomotion == LocomotionState::Grounded;
        let height_difference = crouch.height_difference();
        if crouch.requested {
            // The smaller shape is contained in the original one at either anchor.
            if !feet_anchored {
                pose.translation.y += height_difference;
            }
            *aabb = crouch.lowered;
        } else {
            // Check only the added volume: above the head on the ground, below
            // the feet in the air. Leave both pose and shape alone if blocked.
            let standing = crouch.standing.size();
            let standing_feet = crouch.standing_foot_position(pose.translation, locomotion);
            let added = Collider::cuboid(standing.x, height_difference, standing.z);
            let added_bottom = if feet_anchored {
                crouch.lowered.size().y
            } else {
                0.0
            };
            let center = standing_feet + Vec3::Y * (added_bottom + height_difference * 0.5);
            let mut blocked = false;
            spatial.shape_intersections_callback(
                &added,
                center.real(),
                Quat::IDENTITY,
                &SpatialQueryFilter::from_excluded_entities([entity]),
                |hit| {
                    blocked |= !sensors.contains(hit);
                    !blocked
                },
            );
            if blocked {
                continue;
            }
            if !feet_anchored {
                pose.translation = standing_feet;
            }
            *aabb = crouch.standing;
        }
        crouch.active = crouch.requested;
        if feet_anchored {
            commands.trigger(CrouchTopShifted {
                entity,
                delta_y: if crouch.active {
                    -height_difference
                } else {
                    height_difference
                },
            });
        }
    }
}
