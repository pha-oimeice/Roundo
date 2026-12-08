//! ECS bundles for creature motion and physical representation.

use crate::{
    CreatureMotionError, EnvironmentSample, GazeAction, MovementAction,
    attributes::{
        AabbDimensions, BodyOrientation, Collider, ContactTolerance, GazeControl, GazeOrientation,
        GroundHorizontalMovement, GroundJump, GroundLocomotion, KinematicMass, KinematicVelocity,
        LocomotionState, RigidBody, Transform,
    },
};
use bevy::prelude::{Bundle, Quat};

#[derive(Bundle)]
pub struct CreatureMotionBundle {
    pub locomotion: LocomotionState,
    pub mass: KinematicMass,
    pub velocity: KinematicVelocity,
    pub ground_locomotion: GroundLocomotion,
    pub aabb: AabbDimensions,
    pub contact_tolerance: ContactTolerance,
    pub body_orientation: BodyOrientation,
    pub gaze_orientation: GazeOrientation,
    pub ground_movement: GroundHorizontalMovement,
    pub ground_jump: GroundJump,
    pub gaze_control: GazeControl,
}
impl CreatureMotionBundle {
    pub fn new(
        mass: f32,
        aabb: AabbDimensions,
        ground_locomotion: GroundLocomotion,
        contact_tolerance: f32,
    ) -> Result<Self, CreatureMotionError> {
        let mass = KinematicMass::new(mass)?;
        let contact_tolerance = ContactTolerance::new(contact_tolerance)?;
        Ok(Self {
            locomotion: LocomotionState::Floating,
            mass,
            velocity: KinematicVelocity::default(),
            ground_locomotion,
            aabb,
            contact_tolerance,
            body_orientation: BodyOrientation(Quat::IDENTITY),
            gaze_orientation: GazeOrientation(Quat::IDENTITY),
            ground_movement: GroundHorizontalMovement,
            ground_jump: GroundJump,
            gaze_control: GazeControl,
        })
    }
}

/// `transform.translation` is the logical bottom-center position, not the physical
/// AABB center. Rotation is identity and scale is one; BodyOrientation remains a
/// separate locomotion frame and never rotates the movement collision geometry.
#[derive(Bundle)]
pub struct CreatureRuntimeBundle {
    pub motion: CreatureMotionBundle,
    pub transform: Transform,
    pub movement: MovementAction,
    pub gaze: GazeAction,
    pub environment: EnvironmentSample,
    pub rigid_body: RigidBody,
    pub collider: Collider,
}
