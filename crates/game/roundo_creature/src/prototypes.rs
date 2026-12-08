//! Initial-value recipe for a creature's native motion components.

use crate::{
    CreatureMotionBundle, CreatureRuntimeBundle, EnvironmentSample, GazeAction, MovementAction,
    attributes::{AabbDimensions, GroundLocomotion, RigidBody, Transform},
};
use bevy::prelude::Vec3;

#[derive(Clone, Copy, Debug)]
pub struct CreaturePrototype {
    pub mass: f32,
    pub aabb: AabbDimensions,
    pub locomotion: GroundLocomotion,
    pub contact_tolerance: f32,
}

impl Default for CreaturePrototype {
    fn default() -> Self {
        Self {
            mass: 1.0,
            aabb: AabbDimensions::new(Vec3::new(0.4, 0.9, 0.4)).unwrap(),
            locomotion: GroundLocomotion::new(2.0, 40.0, 40.0, 6.0).unwrap(),
            contact_tolerance: 0.01,
        }
    }
}

impl CreaturePrototype {
    pub fn materialize(
        self,
        translation: Vec3,
        environment: EnvironmentSample,
    ) -> CreatureRuntimeBundle {
        CreatureRuntimeBundle {
            motion: CreatureMotionBundle::new(
                self.mass,
                self.aabb,
                self.locomotion,
                self.contact_tolerance,
            )
            .expect("creature prototype is valid"),
            transform: Transform::from_translation(translation),
            movement: MovementAction::default(),
            gaze: GazeAction::default(),
            environment,
            rigid_body: RigidBody::Kinematic,
            collider: self.aabb.collider(),
        }
    }
}
