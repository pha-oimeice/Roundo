//! Serializable client controls, camera, character, world, and input-binding settings.

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    time::Duration,
};

pub const MIN_MOUSE_SENSITIVITY: f32 = 0.0005;
pub const MAX_MOUSE_SENSITIVITY: f32 = 0.01;
pub const DEFAULT_MOUSE_SENSITIVITY: f32 = 0.002;
pub const MIN_CAMERA_MOVE_SPEED: f32 = 1.0;
pub const MAX_CAMERA_MOVE_SPEED: f32 = 50.0;
pub const DEFAULT_CAMERA_MOVE_SPEED: f32 = 5.0;
pub const MIN_VOXEL_RAYCAST_DISTANCE: f32 = 1.0;
pub const MAX_VOXEL_RAYCAST_DISTANCE: f32 = 16.0;
pub const DEFAULT_VOXEL_RAYCAST_DISTANCE: f32 = 8.0;
pub const MIN_JOINABLE_WORLD_RADIUS: f32 = 0.5;
pub const MAX_JOINABLE_WORLD_RADIUS: f32 = 32.0;
pub const DEFAULT_JOINABLE_WORLD_RADIUS: f32 = 4.0;
pub const MIN_CHUNK_VIEW_DISTANCE: f32 = 1.0;
pub const MAX_CHUNK_VIEW_DISTANCE: f32 = 512.0;
pub const DEFAULT_CHUNK_VIEW_DISTANCE: f32 = 64.0;
pub const DEFAULT_GEOMETRY_LOD_PIXEL_ERROR: f32 = 1.0;

/// In-memory aggregate of client categories, not a persisted document format.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientSettingsConfig {
    pub controls: ClientControlSettingsConfig,
    pub camera: ClientCameraSettingsConfig,
    pub character: ClientCharacterSettingsConfig,
    pub rendering: crate::ClientRenderingConfig,
    pub world: ClientWorldSettingsConfig,
    pub ui: ClientUiConfig,
    /// Client-owned resource identities, independent of editable display names.
    pub input_slots: BTreeMap<String, ClientInputSlotConfig>,
    pub input_categories: Vec<ClientInputCategoryConfig>,
    /// Physical inputs reference existing slots; a slot may have many bindings.
    pub input_bindings: Vec<ClientInputBindingConfig>,
}

impl ClientSettingsConfig {
    pub fn normalize(&mut self) {
        self.controls.mouse_sensitivity = finite_clamped(
            self.controls.mouse_sensitivity,
            DEFAULT_MOUSE_SENSITIVITY,
            MIN_MOUSE_SENSITIVITY,
            MAX_MOUSE_SENSITIVITY,
        );
        self.camera.move_speed = finite_clamped(
            self.camera.move_speed,
            DEFAULT_CAMERA_MOVE_SPEED,
            MIN_CAMERA_MOVE_SPEED,
            MAX_CAMERA_MOVE_SPEED,
        );
        self.camera.voxel_raycast_distance = finite_clamped(
            self.camera.voxel_raycast_distance,
            DEFAULT_VOXEL_RAYCAST_DISTANCE,
            MIN_VOXEL_RAYCAST_DISTANCE,
            MAX_VOXEL_RAYCAST_DISTANCE,
        );
        self.world.joinable_world_radius = finite_clamped(
            self.world.joinable_world_radius,
            DEFAULT_JOINABLE_WORLD_RADIUS,
            MIN_JOINABLE_WORLD_RADIUS,
            MAX_JOINABLE_WORLD_RADIUS,
        );
        self.world.chunk_view_distance = finite_clamped(
            self.world.chunk_view_distance,
            DEFAULT_CHUNK_VIEW_DISTANCE,
            MIN_CHUNK_VIEW_DISTANCE,
            MAX_CHUNK_VIEW_DISTANCE,
        )
        .round();
        if !self.world.geometry_lod_pixel_error.is_finite()
            || self.world.geometry_lod_pixel_error < 0.0
        {
            self.world.geometry_lod_pixel_error = DEFAULT_GEOMETRY_LOD_PIXEL_ERROR;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientCharacterSettingsConfig {
    /// Registration ID used when a local session starts.
    pub default_model: String,
    pub models: BTreeMap<String, ClientAvatarModelConfig>,
    pub joints: BTreeMap<String, String>,
    pub joint_sets: BTreeMap<String, Vec<String>>,
    pub animations: ClientCharacterAnimationConfig,
    pub crouch: ClientCrouchConfig,
    pub head_look: ClientHeadLookConfig,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientAvatarModelConfig {
    pub name: String,
    /// GLB path relative to the bundled assets directory.
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientCrouchConfig {
    pub height: f32,
}

impl ClientCrouchConfig {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !self.height.is_finite() || self.height <= 0.0 {
            return Err("client/character.toml: crouch.height must be finite and positive.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientHeadLookConfig {
    pub head_joint: String,
    /// Facing direction in the configured bone's local coordinates.
    pub head_forward: [f32; 3],
    pub follow_fraction: f32,
    pub yaw_limit_degrees: f32,
    /// Half-width of the third-person keep-side zone centered directly behind the torso.
    pub rear_yaw_hysteresis_degrees: f32,
    pub look_up_limit_degrees: f32,
    pub look_down_limit_degrees: f32,
    /// Exponential response times for the visual head offset and model yaw.
    pub head_follow_seconds: f32,
    pub body_follow_seconds: f32,
}

impl ClientHeadLookConfig {
    pub(crate) fn validate(&self) -> Result<(), String> {
        let invalid = |field, rule| Err(format!("client/character.toml: head_look.{field} {rule}"));
        if self.head_joint.trim().is_empty() {
            return invalid("head_joint", "must name a logical joint");
        }
        let length_squared: f32 = self.head_forward.iter().map(|v| v * v).sum();
        if !length_squared.is_finite() || length_squared < f32::MIN_POSITIVE {
            return invalid("head_forward", "must be a finite, nonzero direction");
        }
        if !(0.0..=1.0).contains(&self.follow_fraction) {
            return invalid("follow_fraction", "must be between 0 and 1");
        }
        for (field, value) in [
            ("yaw_limit_degrees", self.yaw_limit_degrees),
            (
                "rear_yaw_hysteresis_degrees",
                self.rear_yaw_hysteresis_degrees,
            ),
            ("look_up_limit_degrees", self.look_up_limit_degrees),
            ("look_down_limit_degrees", self.look_down_limit_degrees),
        ] {
            if !(0.0..90.0).contains(&value) {
                return invalid(field, "must be at least 0 and less than 90 degrees");
            }
        }
        for (field, value) in [
            ("head_follow_seconds", self.head_follow_seconds),
            ("body_follow_seconds", self.body_follow_seconds),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return invalid(field, "must be finite and positive");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientCharacterAnimationConfig {
    pub idle: String,
    pub forward: String,
    pub right: String,
    pub jump_start: String,
    pub airborne: String,
    pub land: String,
    pub dash: String,
    pub crouch_idle: String,
    pub crouch_move: String,
    pub transition_seconds: f32,
    pub actions: BTreeMap<String, ClientSkeletalActionConfig>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientSkeletalActionConfig {
    pub clip: String,
    /// Logical joints reserved by this action, independent of which joints the clip animates.
    pub joint_set: String,
    pub looping: bool,
}

impl ClientCharacterAnimationConfig {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !Duration::try_from_secs_f32(self.transition_seconds)
            .is_ok_and(|duration| !duration.is_zero())
        {
            return Err(
                "client/character.toml: animations.transition_seconds must represent a finite, positive duration."
                    .into(),
            );
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClientWorldSettingsConfig {
    pub joinable_world_radius: f32,
    pub chunk_view_distance: f32,
    /// Maximum conservative geometric displacement in physical viewport pixels.
    pub geometry_lod_pixel_error: f32,
}

/// Unlisted Option categories start expanded. Graph geometry is local UI data,
/// independent of the selected definition profile or save.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ClientUiConfig {
    #[serde(default)]
    pub graphics_collapsed: bool,
    #[serde(default)]
    pub collapsed_input_categories: BTreeSet<String>,
    pub attribute_graph: GraphViewConfig,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphViewConfig {
    pub min_zoom_percent: u16,
    pub max_zoom_percent: u16,
    pub zoom_step_percent: u16,
    pub label_threshold_percent: u16,
    pub node_diameter: u16,
    pub column_spacing: u16,
    pub row_spacing: u16,
}

impl GraphViewConfig {
    pub(crate) fn validate(self) -> Result<(), String> {
        if self.min_zoom_percent == 0
            || self.min_zoom_percent > self.max_zoom_percent
            || self.zoom_step_percent == 0
        {
            return Err("client/ui.toml: expected positive, ordered attribute graph zoom limits and a positive step".into());
        }
        if self.node_diameter == 0
            || self.column_spacing <= self.node_diameter
            || u32::from(self.row_spacing) <= u32::from(self.node_diameter) * 2
        {
            return Err("client/ui.toml: graph columns must exceed the node diameter and rows must exceed twice the diameter".into());
        }
        Ok(())
    }
}

/// The currently declared name identifies an input category; its list index can change.
pub enum ClientOptionCategory<'a> {
    Graphics,
    Input(&'a str),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClientControlSettingsConfig {
    pub mouse_sensitivity: f32,
    pub player_movement_prediction: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClientCameraSettingsConfig {
    /// Movement speed of the detached client camera only.
    pub move_speed: f32,
    pub voxel_raycast_distance: f32,
    /// Third-person follow dead-zone radius, in world units.
    #[serde(deserialize_with = "deserialize_follow_dead_zone_radius")]
    pub follow_dead_zone_radius: f32,
}

fn deserialize_follow_dead_zone_radius<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<f32, D::Error> {
    let radius = f32::deserialize(deserializer)?;
    if !radius.is_finite() || radius <= 0.0 {
        return Err(serde::de::Error::custom(
            "follow_dead_zone_radius must be finite and positive",
        ));
    }
    Ok(radius)
}

/// A local shortcut resource. Function references form an unordered many-to-many
/// relation, not an execution sequence or an item-use permission.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ClientInputSlotConfig {
    pub display_name: String,
    pub functions: BTreeSet<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ClientInputCategoryConfig {
    pub name: String,
    pub actions: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ClientInputBindingConfig {
    pub slot: String,
    pub key: ClientInputKey,
}
impl ClientInputBindingConfig {
    pub fn new(slot: impl Into<String>, key: ClientInputKey) -> Self {
        Self {
            slot: slot.into(),
            key,
        }
    }
}

/// Stable serialized physical inputs. Escape is deliberately absent and cannot
/// be configured because the client host owns it as the pause/back key.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientInputKey {
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    Backspace,
    Backquote,
    Tab,
    KeyQ,
    KeyW,
    KeyE,
    KeyR,
    KeyT,
    KeyY,
    KeyU,
    KeyI,
    KeyO,
    KeyP,
    CapsLock,
    KeyA,
    KeyS,
    KeyD,
    KeyF,
    KeyG,
    KeyH,
    KeyJ,
    KeyK,
    KeyL,
    Enter,
    ShiftLeft,
    KeyZ,
    KeyX,
    KeyC,
    KeyV,
    KeyB,
    KeyN,
    KeyM,
    ShiftRight,
    ControlLeft,
    AltLeft,
    Space,
    AltRight,
    ControlRight,
    ArrowLeft,
    ArrowUp,
    ArrowDown,
    ArrowRight,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    PrintScreen,
    ScrollLock,
    Pause,
    Minus,
    Equal,
    BracketLeft,
    BracketRight,
    Backslash,
    Semicolon,
    Quote,
    Comma,
    Period,
    Slash,
    SuperLeft,
    SuperRight,
    ContextMenu,
    Insert,
    Home,
    PageUp,
    Delete,
    End,
    PageDown,
    NumLock,
    NumpadDivide,
    NumpadMultiply,
    NumpadSubtract,
    NumpadAdd,
    NumpadEnter,
    NumpadDecimal,
    Numpad0,
    Numpad1,
    Numpad2,
    Numpad3,
    Numpad4,
    Numpad5,
    Numpad6,
    Numpad7,
    Numpad8,
    Numpad9,
    MouseLeft,
    MouseRight,
    MouseMiddle,
    MouseBack,
    MouseForward,
    MouseMotion,
}

fn finite_clamped(value: f32, default: f32, minimum: f32, maximum: f32) -> f32 {
    if value.is_finite() {
        value.clamp(minimum, maximum)
    } else {
        default
    }
}
