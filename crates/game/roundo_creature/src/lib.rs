//! Fixed-tick creature movement, collision, and local input components.

mod actions;
pub mod attributes;
mod bundles;
mod collision;
mod crouch;
mod dash;
mod discrete_action;
mod environment;
mod formula;
mod ground_action;
mod plugin;
mod prototypes;
mod viewpoint;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CreatureMotionError {
    InvalidValue,
    InvalidFriction,
}

pub use actions::{GazeAction, IntentBodyId, LocalMovementView, MovementAction};
pub use attributes::{
    AabbDimensions, BodyOrientation, ContactTolerance, GazeControl, GazeOrientation,
    GroundHorizontalMovement, GroundJump, GroundLocomotion, KinematicMass, KinematicVelocity,
    LocomotionState,
};
pub use bundles::{CreatureMotionBundle, CreatureRuntimeBundle};
pub use crouch::{Crouch, CrouchTopShifted};
pub use dash::{Dash, DashEnded, DashStarted};
pub use discrete_action::{ActionPhase, CommittedActions, GroundActionFrame};
pub use environment::EnvironmentSample;
pub use ground_action::{GroundActions, JumpInput};
pub use plugin::{CreatureMotionPlugin, CreatureMotionSet, GroundJumped, commit_creature_motion};
pub use prototypes::CreaturePrototype;
pub use viewpoint::CreatureViewpoint;
