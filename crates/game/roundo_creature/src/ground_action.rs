use bevy::prelude::Component;
use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroundActionPhase {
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
    pub phase: GroundActionPhase,
    pub jump: JumpInput,
    jump_windup_ticks: NonZeroU32,
    land_recovery_ticks: NonZeroU32,
    hover_toggle_ticks: Option<NonZeroU32>,
}

impl GroundActions {
    pub fn new(jump_windup_ticks: NonZeroU32, land_recovery_ticks: NonZeroU32) -> Self {
        Self {
            phase: GroundActionPhase::default(),
            jump: JumpInput::default(),
            jump_windup_ticks,
            land_recovery_ticks,
            hover_toggle_ticks: None,
        }
    }

    pub(crate) fn needs_support_probe(&self) -> bool {
        self.jump.presses != 0 || matches!(self.phase, GroundActionPhase::JumpWindup(_))
    }

    /// Tracks the first press in any locomotion state. A completed pair is
    /// consumed immediately, but toggles hover only if its second press is airborne.
    pub(crate) fn advance_hover(&mut self, presses: u32, can_toggle: bool) -> bool {
        if presses >= 2 || (presses == 1 && self.hover_toggle_ticks.is_some()) {
            self.hover_toggle_ticks = None;
            if can_toggle {
                self.phase = GroundActionPhase::Idle;
            }
            return can_toggle;
        }
        if presses == 1 {
            self.hover_toggle_ticks = Some(self.jump_windup_ticks);
        } else if !matches!(self.phase, GroundActionPhase::JumpWindup(_)) {
            // The ordinary jump's windup must not use up the second-press window
            // before the character can leave the ground.
            self.hover_toggle_ticks = self.hover_toggle_ticks.and_then(tick_down);
        }
        false
    }

    /// Returns true when a normal ground jump finishes its windup.
    pub(crate) fn advance_ground(&mut self, pressed: bool, can_jump: bool) -> bool {
        match self.phase {
            GroundActionPhase::Idle if can_jump && pressed => {
                self.phase = GroundActionPhase::JumpWindup(self.jump_windup_ticks);
            }
            GroundActionPhase::Idle => {}
            GroundActionPhase::JumpWindup(remaining) => {
                if can_jump && let Some(remaining) = tick_down(remaining) {
                    self.phase = GroundActionPhase::JumpWindup(remaining);
                } else {
                    self.phase = GroundActionPhase::Idle;
                    return can_jump;
                }
            }
            GroundActionPhase::LandRecovery(remaining) => {
                self.phase = tick_down(remaining)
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

fn tick_down(remaining: NonZeroU32) -> Option<NonZeroU32> {
    NonZeroU32::new(remaining.get() - 1)
}
