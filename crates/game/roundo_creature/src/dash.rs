use crate::CreatureMotionError;
use bevy::prelude::{Component, Dir3, Entity, EntityEvent, Vec3};
use std::{num::NonZeroU32, time::Duration};

/// Dash capability and its execution-local state. Presses during a dash are discarded.
#[derive(Component)]
pub struct Dash {
    distance_per_tick: f32,
    active_ticks: NonZeroU32,
    requested: bool,
    active: Option<ActiveDash>,
}

struct ActiveDash {
    direction: Dir3,
    remaining_ticks: u32,
}

pub(crate) struct DashStep {
    pub velocity: Vec3,
    pub starts_dash: Option<DashStarted>,
}

/// The motion solver accepted a dash and committed its first step.
#[derive(EntityEvent)]
pub struct DashStarted {
    pub entity: Entity,
    pub direction: Dir3,
    pub duration: Duration,
}

/// The dash finished, hit an obstacle, or was interrupted by a locomotion change.
#[derive(EntityEvent)]
pub struct DashEnded {
    pub entity: Entity,
}

impl Dash {
    pub fn new(distance: f32, active_ticks: NonZeroU32) -> Result<Self, CreatureMotionError> {
        let distance_per_tick = distance / active_ticks.get() as f32;
        if !distance_per_tick.is_finite() || distance_per_tick <= 0.0 {
            return Err(CreatureMotionError::InvalidValue);
        }
        Ok(Self {
            distance_per_tick,
            active_ticks,
            requested: false,
            active: None,
        })
    }

    pub fn request(&mut self) {
        if self.active.is_none() {
            self.requested = true;
        }
    }

    pub(crate) fn cancel(&mut self, entity: Entity) -> Option<DashEnded> {
        self.requested = false;
        self.active.take().map(|_| DashEnded { entity })
    }

    /// Bounds the displacement of any one dash motion step.
    pub fn sweep_distance_bound(&self) -> f32 {
        self.distance_per_tick
    }

    pub(crate) fn needs_support_probe(&self) -> bool {
        self.requested || self.active.is_some()
    }

    pub(crate) fn step(
        &mut self,
        entity: Entity,
        dt: Duration,
        allow_start: bool,
        choose_direction: impl FnOnce() -> Dir3,
    ) -> Option<DashStep> {
        let requested = std::mem::take(&mut self.requested);
        let (dash, starts_dash) = if let Some(dash) = &mut self.active {
            (dash, None)
        } else if requested && allow_start {
            let direction = choose_direction();
            let dash = self.active.insert(ActiveDash {
                direction,
                remaining_ticks: self.active_ticks.get(),
            });
            (
                dash,
                Some(DashStarted {
                    entity,
                    direction,
                    duration: dt
                        .checked_mul(self.active_ticks.get())
                        .expect("valid dash duration"),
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
        dash.remaining_ticks -= 1;
        Some(DashStep {
            velocity: *dash.direction * speed,
            starts_dash,
        })
    }

    /// Completes the current step after collision resolution. A blocked step
    /// ends the dash even if more active ticks had been configured.
    pub(crate) fn commit_step(&mut self, entity: Entity, blocked: bool) -> Option<DashEnded> {
        let dash = self
            .active
            .as_ref()
            .expect("committed dash step was started");
        if blocked || dash.remaining_ticks == 0 {
            self.cancel(entity)
        } else {
            None
        }
    }
}
