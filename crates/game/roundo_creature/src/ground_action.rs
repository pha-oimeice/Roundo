use crate::discrete_action::{GroundActionFrame, tick_down};
use bevy::prelude::Component;
use std::num::NonZeroU32;

#[derive(Clone, Copy, Default)]
enum GroundActionProgress {
    #[default]
    Idle,
    JumpWindup(NonZeroU32),
    LandRecovery(NonZeroU32),
}

/// Press edges since the last motion step and the current held state of Jump.
#[derive(Clone, Copy, Default)]
pub struct JumpInput {
    pub presses: u32,
    pub held: bool,
}

/// Ground action timing and progress on an execution body. Only a motion step
/// advances a phase; the view never drives gameplay timing.
#[derive(Component)]
pub struct GroundActions {
    phase: GroundActionProgress,
    pub jump: JumpInput,
    jump_windup_ticks: NonZeroU32,
    land_recovery_ticks: NonZeroU32,
    hover_toggle_ticks: Option<NonZeroU32>,
}

impl GroundActions {
    pub fn new(jump_windup_ticks: NonZeroU32, land_recovery_ticks: NonZeroU32) -> Self {
        Self {
            phase: GroundActionProgress::default(),
            jump: JumpInput::default(),
            jump_windup_ticks,
            land_recovery_ticks,
            hover_toggle_ticks: None,
        }
    }

    /// Ground action pending at the tick boundary. Takeoff is reported only
    /// when the solver executes it, never as a pending phase.
    pub fn scheduled_frame(&self) -> Option<GroundActionFrame> {
        match self.phase {
            GroundActionProgress::Idle => None,
            GroundActionProgress::JumpWindup(_) => Some(GroundActionFrame::JumpWindup),
            GroundActionProgress::LandRecovery(_) => Some(GroundActionFrame::LandRecovery),
        }
    }

    pub(crate) fn needs_support_probe(&self) -> bool {
        self.jump.presses != 0 || matches!(self.phase, GroundActionProgress::JumpWindup(_))
    }

    /// Tracks the first press in any locomotion state. A completed pair is
    /// consumed immediately, but toggles hover only if its second press is airborne.
    pub(crate) fn advance_hover(&mut self, presses: u32, can_toggle: bool) -> bool {
        if presses >= 2 || (presses == 1 && self.hover_toggle_ticks.is_some()) {
            self.hover_toggle_ticks = None;
            if can_toggle {
                self.phase = GroundActionProgress::Idle;
            }
            return can_toggle;
        }
        if presses == 1 {
            self.hover_toggle_ticks = Some(self.jump_windup_ticks);
        } else if !matches!(self.phase, GroundActionProgress::JumpWindup(_)) {
            // The ordinary jump's windup must not use up the second-press window
            // before the character can leave the ground.
            self.hover_toggle_ticks = self.hover_toggle_ticks.and_then(tick_down);
        }
        false
    }

    /// Advances the ground action for this step. The solver must still commit
    /// takeoff or check support before publishing a jump frame.
    pub(crate) fn advance_ground(
        &mut self,
        pressed: bool,
        can_jump: bool,
    ) -> Option<GroundActionFrame> {
        match self.phase {
            GroundActionProgress::Idle if can_jump && pressed => {
                self.phase = GroundActionProgress::JumpWindup(self.jump_windup_ticks);
                Some(GroundActionFrame::JumpWindup)
            }
            GroundActionProgress::Idle => None,
            GroundActionProgress::JumpWindup(remaining) => {
                if can_jump && let Some(remaining) = tick_down(remaining) {
                    self.phase = GroundActionProgress::JumpWindup(remaining);
                    Some(GroundActionFrame::JumpWindup)
                } else {
                    self.phase = GroundActionProgress::Idle;
                    can_jump.then_some(GroundActionFrame::JumpTakeoff)
                }
            }
            GroundActionProgress::LandRecovery(remaining) => {
                self.phase = tick_down(remaining).map_or(
                    GroundActionProgress::Idle,
                    GroundActionProgress::LandRecovery,
                );
                Some(GroundActionFrame::LandRecovery)
            }
        }
    }

    pub(crate) fn commit_support(&mut self, was_grounded: bool, grounded: bool) {
        if grounded && !was_grounded {
            self.phase = GroundActionProgress::LandRecovery(self.land_recovery_ticks);
        } else if !grounded && matches!(self.phase, GroundActionProgress::JumpWindup(_)) {
            self.phase = GroundActionProgress::Idle;
        }
    }
}
