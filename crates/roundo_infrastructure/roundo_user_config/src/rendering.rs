use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientRenderingConfig {
    pub particles: ParticleConfig,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticleConfig {
    pub count: u32,
    pub seed: u64,
    pub prewarm: bool,
    pub cache_meshes: usize,
    pub assembly_seconds: f32,
    pub scatter_radius: f32,
    pub mist_fraction: f32,
    pub body: ParticleLayerConfig,
    pub mist: ParticleLayerConfig,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticleLayerConfig {
    pub sigma: f32,
    pub opacity: f32,
    pub response_seconds: f32,
    pub inertia: f32,
    pub turbulence: f32,
    pub frequency_hz: f32,
}

impl ClientRenderingConfig {
    pub(crate) fn validate(&self) -> Result<(), String> {
        let invalid =
            |field: &str, rule: &str| format!("client/rendering.toml: particles.{field} {rule}");
        let p = &self.particles;
        if p.count == 0 || p.cache_meshes == 0 {
            return Err(invalid("count and cache_meshes", "must be positive"));
        }
        if !Duration::try_from_secs_f32(p.assembly_seconds).is_ok_and(|d| !d.is_zero()) {
            return Err(invalid(
                "assembly_seconds",
                "must represent a positive duration",
            ));
        }
        if !p.scatter_radius.is_finite() || p.scatter_radius <= 0.0 {
            return Err(invalid("scatter_radius", "must be finite and positive"));
        }
        if !(0.0..=1.0).contains(&p.mist_fraction) {
            return Err(invalid("mist_fraction", "must be in [0, 1]"));
        }
        for (layer, values) in [("body", p.body), ("mist", p.mist)] {
            for (name, value) in [
                ("sigma", values.sigma),
                ("response_seconds", values.response_seconds),
            ] {
                if !value.is_normal() || value <= 0.0 || !value.recip().is_finite() {
                    return Err(invalid(
                        &format!("{layer}.{name}"),
                        "must be finite and positive",
                    ));
                }
            }
            for (name, value) in [
                ("turbulence", values.turbulence),
                ("frequency_hz", values.frequency_hz),
            ] {
                if !value.is_finite() || value < 0.0 {
                    return Err(invalid(
                        &format!("{layer}.{name}"),
                        "must be finite and nonnegative",
                    ));
                }
            }
            for (name, value) in [("inertia", values.inertia), ("opacity", values.opacity)] {
                if !(0.0..=1.0).contains(&value) {
                    return Err(invalid(&format!("{layer}.{name}"), "must be in [0, 1]"));
                }
            }
        }
        Ok(())
    }
}
