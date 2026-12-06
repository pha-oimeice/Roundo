use bevy::prelude::Component;
use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroundActionPhase {
    #[default]
    Idle,
    JumpWindup(NonZeroU32),
    LandRecovery(NonZeroU32),
}

/// Ground action timing and progress on an execution body. Only a motion step
/// advances a phase; the view never drives gameplay timing.
#[derive(Component)]
pub struct GroundActions {
    pub phase: GroundActionPhase,
    pub jump_requested: bool,
    jump_windup_ticks: NonZeroU32,
    land_recovery_ticks: NonZeroU32,
}

impl GroundActions {
    pub fn new(jump_windup_ticks: NonZeroU32, land_recovery_ticks: NonZeroU32) -> Self {
        Self {
            phase: GroundActionPhase::default(),
            jump_requested: false,
            jump_windup_ticks,
            land_recovery_ticks,
        }
    }

    pub(crate) fn needs_support_probe(&self) -> bool {
        self.jump_requested || matches!(self.phase, GroundActionPhase::JumpWindup(_))
    }

    /// Consumes this step's request. Returns true only at the windup boundary
    /// and only if jumping is still legal at that boundary.
    pub(crate) fn advance(&mut self, can_jump: bool) -> bool {
        let requested = std::mem::take(&mut self.jump_requested);
        match self.phase {
            GroundActionPhase::Idle => {
                if requested && can_jump {
                    self.phase = GroundActionPhase::JumpWindup(self.jump_windup_ticks);
                }
            }
            GroundActionPhase::JumpWindup(remaining) => {
                if can_jump && let Some(remaining) = NonZeroU32::new(remaining.get() - 1) {
                    self.phase = GroundActionPhase::JumpWindup(remaining);
                } else {
                    self.phase = GroundActionPhase::Idle;
                    return can_jump;
                }
            }
            GroundActionPhase::LandRecovery(remaining) => {
                self.phase = NonZeroU32::new(remaining.get() - 1)
                    .map_or(GroundActionPhase::Idle, GroundActionPhase::LandRecovery);
            }
        }
        false
    }

    pub(crate) fn commit_support(&mut self, was_grounded: bool, grounded: bool) {
        if grounded && !was_grounded {
            self.phase = GroundActionPhase::LandRecovery(self.land_recovery_ticks);
        } else if !grounded && matches!(self.phase, GroundActionPhase::JumpWindup(_)) {
            self.phase = GroundActionPhase::Idle;
        }
    }
}
