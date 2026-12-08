use crate::{
    CreatureMotionError,
    discrete_action::{ActionPhase, tick_down},
};
use bevy::prelude::{Component, Dir3, Entity, EntityEvent, Vec3};
use std::{num::NonZeroU32, time::Duration};

/// Dash capability and its execution-local state. Presses during a dash are discarded.
#[derive(Component)]
pub struct Dash {
    distance_per_tick: f32,
    windup_ticks: u32,
    active_ticks: NonZeroU32,
    recovery_ticks: u32,
    requested: bool,
    running: Option<RunningDash>,
}

struct RunningDash {
    direction: Dir3,
    phase: ActionPhase,
    remaining: NonZeroU32,
}

pub(crate) struct DashStep {
    pub phase: ActionPhase,
    pub velocity: Vec3,
    pub starts_dash: Option<DashStarted>,
}

/// The motion solver accepted a dash and committed its first step.
#[derive(EntityEvent)]
pub struct DashStarted {
    pub entity: Entity,
    pub direction: Dir3,
    /// The planned duration of all three phases at the starting fixed timestep.
    pub duration: Duration,
}

/// The dash committed its final step, including recovery if configured.
#[derive(EntityEvent)]
pub struct DashEnded {
    pub entity: Entity,
}

impl Dash {
    pub fn new(
        distance_per_tick: f32,
        windup_ticks: u32,
        active_ticks: NonZeroU32,
        recovery_ticks: u32,
    ) -> Result<Self, CreatureMotionError> {
        if !distance_per_tick.is_finite() || distance_per_tick <= 0.0 {
            return Err(CreatureMotionError::InvalidValue);
        }
        Ok(Self {
            distance_per_tick,
            windup_ticks,
            active_ticks,
            recovery_ticks,
            requested: false,
            running: None,
        })
    }

    pub fn request(&mut self) {
        if self.running.is_none() {
            self.requested = true;
        }
    }

    /// Bounds the displacement controlled by a single dash step in any phase.
    pub fn sweep_distance_bound(&self) -> f32 {
        self.distance_per_tick
    }

    pub(crate) fn needs_support_probe(&self) -> bool {
        self.requested || self.running.is_some()
    }

    pub(crate) fn step(
        &mut self,
        entity: Entity,
        dt: Duration,
        allow_start: bool,
        choose_direction: impl FnOnce() -> Dir3,
    ) -> Option<DashStep> {
        let requested = std::mem::take(&mut self.requested);
        let (dash, starts_dash) = if let Some(dash) = &mut self.running {
            (dash, None)
        } else if requested && allow_start {
            let direction = choose_direction();
            let duration = dt
                .checked_mul(self.active_ticks.get())
                .and_then(|duration| duration.checked_add(dt.checked_mul(self.windup_ticks)?))
                .and_then(|duration| duration.checked_add(dt.checked_mul(self.recovery_ticks)?))
                .expect("valid dash duration");
            let (phase, remaining) = NonZeroU32::new(self.windup_ticks)
                .map_or((ActionPhase::Active, self.active_ticks), |ticks| {
                    (ActionPhase::Windup, ticks)
                });
            let dash = self.running.insert(RunningDash {
                direction,
                phase,
                remaining,
            });
            (
                dash,
                Some(DashStarted {
                    entity,
                    direction,
                    duration,
                }),
            )
        } else {
            return None;
        };
        let speed = self.distance_per_tick / dt.as_secs_f32();
        assert!(
            speed.is_finite() && speed > 0.0,
            "invalid dash speed for this fixed step"
        );
        Some(DashStep {
            phase: dash.phase,
            velocity: *dash.direction * speed,
            starts_dash,
        })
    }

    /// Advances one phase tick after collision resolution.
    pub(crate) fn commit_step(&mut self, entity: Entity) -> Option<DashEnded> {
        let dash = self
            .running
            .as_mut()
            .expect("committed dash step was started");
        if let Some(remaining) = tick_down(dash.remaining) {
            dash.remaining = remaining;
            return None;
        }
        let next_phase = match dash.phase {
            ActionPhase::Windup => Some((ActionPhase::Active, self.active_ticks)),
            ActionPhase::Active => {
                NonZeroU32::new(self.recovery_ticks).map(|ticks| (ActionPhase::Recovery, ticks))
            }
            ActionPhase::Recovery => None,
        };
        if let Some((phase, remaining)) = next_phase {
            dash.phase = phase;
            dash.remaining = remaining;
            None
        } else {
            self.running = None;
            Some(DashEnded { entity })
        }
    }
}
