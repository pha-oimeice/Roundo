use crate::CreatureMotionError;
use bevy::prelude::{Component, Dir3, Entity, EntityEvent, Vec3};
use std::time::Duration;

/// Dash capability and its execution-local state. Presses during a dash are discarded.
#[derive(Component)]
pub struct Dash {
    speed: f32,
    duration: Duration,
    requested: bool,
    pub(crate) active: Option<ActiveDash>,
}

pub(crate) struct ActiveDash {
    direction: Dir3,
    remaining: Duration,
}

pub(crate) struct DashStep {
    pub velocity: Vec3,
    pub starts_dash: Option<DashStarted>,
    pub finished: bool,
}

/// The motion solver accepted a dash and committed its first step.
#[derive(EntityEvent)]
pub struct DashStarted {
    pub entity: Entity,
    pub direction: Dir3,
    pub duration: Duration,
}

impl Dash {
    pub fn new(distance: f32, duration: Duration) -> Result<Self, CreatureMotionError> {
        let speed = distance / duration.as_secs_f32();
        if !speed.is_finite() || speed <= 0.0 {
            return Err(CreatureMotionError::InvalidValue);
        }
        Ok(Self {
            speed,
            duration,
            requested: false,
            active: None,
        })
    }

    pub fn request(&mut self) {
        if self.active.is_none() {
            self.requested = true;
        }
    }

    pub fn sweep_distance_bound(&self, dt: Duration) -> f32 {
        self.speed * dt.min(self.duration).as_secs_f32()
    }

    pub(crate) fn needs_support_probe(&self) -> bool {
        self.requested || self.active.is_some()
    }

    pub(crate) fn step(
        &mut self,
        entity: Entity,
        dt: Duration,
        choose_direction: impl FnOnce() -> Dir3,
    ) -> Option<DashStep> {
        let requested = std::mem::take(&mut self.requested);
        let (dash, starts_dash) = if let Some(dash) = &mut self.active {
            (dash, None)
        } else if requested {
            let direction = choose_direction();
            let dash = self.active.insert(ActiveDash {
                direction,
                remaining: self.duration,
            });
            (
                dash,
                Some(DashStarted {
                    entity,
                    direction,
                    duration: self.duration,
                }),
            )
        } else {
            return None;
        };
        let step_duration = dt.min(dash.remaining);
        dash.remaining -= step_duration;
        let finished = dash.remaining.is_zero();
        Some(DashStep {
            velocity: *dash.direction
                * (self.speed * (step_duration.as_secs_f32() / dt.as_secs_f32())),
            starts_dash,
            finished,
        })
    }
}
