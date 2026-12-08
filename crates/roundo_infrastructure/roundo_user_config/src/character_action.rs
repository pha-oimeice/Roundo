use crate::config_document::{ConfigDocument, ReadConfig};
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU32, path::Path};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ActionTiming {
    windup_ticks: u32,
    active_ticks: u32,
    recovery_ticks: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct GroundActionFile {
    timing: ActionTiming,
}

impl ReadConfig for GroundActionFile {}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DashActionFile {
    distance: f32,
    timing: ActionTiming,
}

impl ReadConfig for DashActionFile {}

/// Validated configuration for the built-in character actions.
pub struct CharacterActionConfig {
    pub jump_windup_ticks: NonZeroU32,
    pub land_recovery_ticks: NonZeroU32,
    pub dash_distance_per_tick: f32,
    pub dash_windup_ticks: u32,
    pub dash_active_ticks: NonZeroU32,
    pub dash_recovery_ticks: u32,
}

impl CharacterActionConfig {
    pub fn load(assets_root: &Path) -> Result<Self, String> {
        let action_root = assets_root.join("action");
        let jump_path = action_root.join("jump.toml");
        let land_path = action_root.join("land.toml");
        let dash_path = action_root.join("dash.toml");
        let jump: GroundActionFile = ConfigDocument::open(jump_path.clone())?.read()?;
        let land: GroundActionFile = ConfigDocument::open(land_path.clone())?.read()?;
        let dash: DashActionFile = ConfigDocument::open(dash_path.clone())?.read()?;
        let jump_windup_ticks = NonZeroU32::new(jump.timing.windup_ticks)
            .filter(|_| jump.timing.active_ticks == 0 && jump.timing.recovery_ticks == 0)
            .ok_or_else(|| {
                format!("{}: jump requires positive windup_ticks and zero active_ticks and recovery_ticks", jump_path.display())
            })?;
        let land_recovery_ticks = NonZeroU32::new(land.timing.recovery_ticks)
            .filter(|_| land.timing.windup_ticks == 0 && land.timing.active_ticks == 0)
            .ok_or_else(|| {
                format!("{}: land requires positive recovery_ticks and zero windup_ticks and active_ticks", land_path.display())
            })?;
        let dash_active_ticks = NonZeroU32::new(dash.timing.active_ticks).ok_or_else(|| {
            format!(
                "{}: dash requires positive active_ticks",
                dash_path.display()
            )
        })?;
        let dash_total_ticks = u64::from(dash.timing.windup_ticks)
            + u64::from(dash_active_ticks.get())
            + u64::from(dash.timing.recovery_ticks);
        let dash_distance_per_tick = dash.distance / dash_total_ticks as f32;
        if !dash_distance_per_tick.is_finite() || dash_distance_per_tick <= 0.0 {
            return Err(format!(
                "{}: distance must give a finite, positive displacement per dash tick",
                dash_path.display()
            ));
        }
        Ok(Self {
            jump_windup_ticks,
            land_recovery_ticks,
            dash_distance_per_tick,
            dash_windup_ticks: dash.timing.windup_ticks,
            dash_active_ticks,
            dash_recovery_ticks: dash.timing.recovery_ticks,
        })
    }
}
