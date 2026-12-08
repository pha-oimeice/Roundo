//! ECS components for creature input.

use crate::CreatureMotionError;
use bevy::prelude::{Component, Quat, Vec3};

/// Marks an eligible Controller target. Controllers route by ECS entity, not this value.
#[derive(Component, Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct IntentBodyId(pub u64);

/// Movement input consumed by the creature solver.
#[derive(Component, Clone, Copy, Debug, PartialEq, Default)]
pub struct MovementAction {
    pub local_axis: [f32; 3],
}
impl MovementAction {
    pub fn new(local_axis: [f32; 3]) -> Result<Self, CreatureMotionError> {
        validate_axis(local_axis)?;
        Ok(Self { local_axis })
    }
}
/// Optional camera frame for movement input, independent of the character's gaze.
#[derive(Component, Default)]
pub struct LocalMovementView(pub Option<Quat>);

#[derive(Component, Clone, Copy, Debug, PartialEq, Default)]
pub struct GazeAction {
    pub yaw_delta: f32,
    pub pitch_delta: f32,
}
impl GazeAction {
    pub fn new(yaw_delta: f32, pitch_delta: f32) -> Result<Self, CreatureMotionError> {
        validate_gaze(yaw_delta, pitch_delta)?;
        Ok(Self {
            yaw_delta,
            pitch_delta,
        })
    }
}
fn validate_axis(local_axis: [f32; 3]) -> Result<(), CreatureMotionError> {
    let axis = Vec3::from_array(local_axis);
    if !axis.is_finite() || axis.length_squared() > 1.0 + f32::EPSILON {
        Err(CreatureMotionError::InvalidValue)
    } else {
        Ok(())
    }
}

fn validate_gaze(yaw_delta: f32, pitch_delta: f32) -> Result<(), CreatureMotionError> {
    if !yaw_delta.is_finite() || !pitch_delta.is_finite() {
        Err(CreatureMotionError::InvalidValue)
    } else {
        Ok(())
    }
}
