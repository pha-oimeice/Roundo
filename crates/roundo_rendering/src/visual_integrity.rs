use bevy::prelude::Component;

/// Continuous form completeness of a visual object. Neither visibility nor opacity.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct VisualIntegrity(f32);

impl VisualIntegrity {
    pub const DISPERSED: Self = Self(0.0);
    pub const COMPLETE: Self = Self(1.0);
}

impl Default for VisualIntegrity {
    fn default() -> Self {
        Self::COMPLETE
    }
}

impl TryFrom<f32> for VisualIntegrity {
    type Error = &'static str;

    fn try_from(value: f32) -> Result<Self, Self::Error> {
        if !(0.0..=1.0).contains(&value) {
            return Err("visual integrity must be finite and in [0, 1]");
        }
        Ok(Self(value))
    }
}

impl From<VisualIntegrity> for f32 {
    fn from(value: VisualIntegrity) -> f32 {
        value.0
    }
}
