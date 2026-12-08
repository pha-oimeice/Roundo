use bevy::prelude::Component;
use std::num::NonZeroU32;

/// A phase of a discrete action; no action is represented by `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionPhase {
    Windup,
    /// The effective window; motion is resolved independently of this phase.
    Active,
    Recovery,
}

/// Ground action frames. A jump takes off once; landing only has recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroundActionFrame {
    JumpWindup,
    JumpTakeoff,
    LandRecovery,
}

impl From<GroundActionFrame> for ActionPhase {
    fn from(frame: GroundActionFrame) -> Self {
        match frame {
            GroundActionFrame::JumpWindup => Self::Windup,
            GroundActionFrame::JumpTakeoff => Self::Active,
            GroundActionFrame::LandRecovery => Self::Recovery,
        }
    }
}

/// Discrete action frames of the last committed motion step, independent of
/// locomotion and posture. Dash and ground recovery may advance in the same step.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommittedActions {
    pub dash: Option<ActionPhase>,
    pub ground: Option<GroundActionFrame>,
}

pub(crate) fn tick_down(remaining: NonZeroU32) -> Option<NonZeroU32> {
    NonZeroU32::new(remaining.get() - 1)
}
