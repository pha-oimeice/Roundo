//! Category-based configuration persistence. Reads only add status comments;
//! values are changed solely by explicit saves.

use crate::config_document::{ConfigDocument, ReadConfig};
use crate::{
    ClientCameraSettingsConfig, ClientCharacterSettingsConfig, ClientConfig,
    ClientControlSettingsConfig, ClientInputBindingConfig, ClientInputCategoryConfig,
    ClientInputSlotConfig, ClientOptionCategory, ClientSettingsConfig, ClientUiConfig,
    ClientWorldSettingsConfig, CommonConfig, GameplayConfig, ItemIdentityConfig, ServerConfig,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    path::{Component, PathBuf},
};

/// The `config` directory containing `client`, `server`, and `common` categories.
/// Paths supplied to `new` must be roots of this category directory layout.
#[derive(Clone, Debug)]
pub struct ConfigDirectory {
    root: PathBuf,
}

const CLIENT_UI_PATH: &str = "client/ui.toml";
const ITEM_IDENTITY_PATH: &str = "server/item-ids.toml";

#[derive(Serialize, Deserialize)]
struct ProcessConfig {
    dev_mode: bool,
}

#[derive(Serialize, Deserialize)]
struct InputConfig {
    input_slots: BTreeMap<String, ClientInputSlotConfig>,
    input_categories: Vec<ClientInputCategoryConfig>,
    input_bindings: Vec<ClientInputBindingConfig>,
}

impl InputConfig {
    fn validate(&self) -> Result<(), String> {
        let invalid = |message| format!("invalid client/input.toml: {message}");
        let mut categories = BTreeSet::new();
        let mut actions = BTreeSet::new();
        for category in &self.input_categories {
            let name = category.name.trim();
            if name.is_empty() || !categories.insert(name) {
                return Err(invalid(format!("invalid or duplicate category `{name}`")));
            }
            for action in &category.actions {
                if !self.input_slots.contains_key(action) {
                    return Err(invalid(format!(
                        "unknown action `{action}` in category `{name}`"
                    )));
                }
                if !actions.insert(action) {
                    return Err(invalid(format!(
                        "action `{action}` occurs more than once in input_categories"
                    )));
                }
            }
        }
        if let Some(action) = self
            .input_slots
            .keys()
            .find(|action| !actions.contains(action))
        {
            return Err(invalid(format!(
                "action `{action}` does not declare a category"
            )));
        }
        let mut bindings = BTreeSet::new();
        for edge in &self.input_bindings {
            if !self.input_slots.contains_key(&edge.slot) {
                return Err(invalid(format!(
                    "binding references unknown action `{}`",
                    edge.slot
                )));
            }
            if !bindings.insert((&edge.slot, edge.key)) {
                return Err(invalid(format!(
                    "duplicate binding {:?} for `{}`",
                    edge.key, edge.slot
                )));
            }
        }
        Ok(())
    }
}

fn validate_character(character: &ClientCharacterSettingsConfig) -> Result<(), String> {
    if !character.models.contains_key(&character.default_model) {
        return Err(format!(
            "client/character.toml: default_model `{}` is not registered",
            character.default_model
        ));
    }
    for (id, model) in &character.models {
        if id.trim().is_empty() || id.trim() != id || model.name.trim().is_empty() {
            return Err(format!(
                "client/character.toml: models.{id} requires a nonblank ID and display name"
            ));
        }
        if model
            .path
            .extension()
            .is_none_or(|extension| extension != "glb")
            || model
                .path
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(format!(
                "client/character.toml: models.{id}.path must be an asset-relative .glb path"
            ));
        }
    }
    character.animations.validate()?;
    character.crouch.validate()?;
    character.head_look.validate()
}

// Reader-owned declarations. No current field is deprecated; a future reader
// must opt in by overriding DEPRECATED_FIELDS while still consuming that field.
impl ReadConfig for ProcessConfig {}
impl ReadConfig for InputConfig {}
impl ReadConfig for CommonConfig {}
impl ReadConfig for GameplayConfig {}
impl ReadConfig for ItemIdentityConfig {}
impl ReadConfig for ClientControlSettingsConfig {}
impl ReadConfig for ClientCameraSettingsConfig {}
impl ReadConfig for ClientCharacterSettingsConfig {}
impl ReadConfig for crate::ClientRenderingConfig {}
impl ReadConfig for ClientWorldSettingsConfig {}
impl ReadConfig for ClientUiConfig {}

impl ConfigDirectory {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Configuration paths are independent of the process working directory.
    pub fn executable() -> Self {
        Self::new(roundo_toolbox::fs::get_exe_root_path().join("config"))
    }

    pub fn load_common(&self) -> Result<CommonConfig, String> {
        self.read("common/resources.toml")
    }

    pub fn load_client(&self) -> Result<ClientConfig, String> {
        let process: ProcessConfig = self.read("client/process.toml")?;
        let controls = self.read("client/controls.toml")?;
        let camera = self.read("client/camera.toml")?;
        let character: ClientCharacterSettingsConfig = self.read("client/character.toml")?;
        validate_character(&character)?;
        let rendering: crate::ClientRenderingConfig = self.read("client/rendering.toml")?;
        rendering.validate()?;
        let world = self.read("client/world.toml")?;
        let ui = ConfigDocument::open(self.root.join(CLIENT_UI_PATH))?;
        let ui_settings: ClientUiConfig = ui.read()?;
        ui_settings.attribute_graph.validate()?;
        ui.save::<ClientUiConfig>()?;
        let document = ConfigDocument::open(self.root.join("client/input.toml"))?;
        let input: InputConfig = document.read()?;
        input.validate()?;
        document.save::<InputConfig>()?;
        let mut settings = ClientSettingsConfig {
            controls,
            camera,
            character,
            rendering,
            world,
            ui: ui_settings,
            input_slots: input.input_slots,
            input_categories: input.input_categories,
            input_bindings: input.input_bindings,
        };
        settings.normalize();
        Ok(ClientConfig {
            dev_mode: process.dev_mode,
            settings,
        })
    }

    pub fn load_server(&self) -> Result<ServerConfig, String> {
        let process: ProcessConfig = self.read("server/process.toml")?;
        Ok(ServerConfig {
            dev_mode: process.dev_mode,
            gameplay: self.read("server/gameplay.toml")?,
            item_ids: self.load_item_identity()?,
        })
    }

    pub fn load_item_identity(&self) -> Result<ItemIdentityConfig, String> {
        self.read(ITEM_IDENTITY_PATH)
    }

    /// Permanently reserves an inclusive slice of this installation's assigned range.
    /// The same document snapshot is validated under the exclusive staging slot at
    /// save time; a competing update rejects the reservation before IDs are returned.
    pub fn reserve_item_ids(&self, count: NonZeroUsize) -> Result<(u128, u128), String> {
        let mut document = ConfigDocument::open(self.root.join(ITEM_IDENTITY_PATH))?;
        let mut checkpoint: ItemIdentityConfig = document.read()?;
        let first = checkpoint
            .next
            .as_deref()
            .ok_or_else(|| format!("{ITEM_IDENTITY_PATH}: no unused item IDs remain"))?
            .parse::<u128>()
            .map_err(|err| format!("{ITEM_IDENTITY_PATH}: invalid next item ID: {err}"))?;
        let limit = checkpoint
            .last
            .as_deref()
            .ok_or_else(|| format!("{ITEM_IDENTITY_PATH}: missing last item ID"))?
            .parse::<u128>()
            .map_err(|err| format!("{ITEM_IDENTITY_PATH}: invalid last item ID: {err}"))?;
        let last = first
            .checked_add(count.get() as u128 - 1)
            .filter(|last| *last <= limit)
            .ok_or_else(|| format!("{ITEM_IDENTITY_PATH}: not enough unused item IDs"))?;
        checkpoint.next = (last < limit).then(|| (last + 1).to_string());
        document.update(&checkpoint, None).map_err(|err| {
            format!("{ITEM_IDENTITY_PATH}: cannot advance item ID checkpoint: {err}")
        })?;
        document.save::<ItemIdentityConfig>()?;
        Ok((first, last))
    }

    /// Writes only the explicitly edited setting. Other values may have been
    /// normalized or defaulted in memory and must not be copied back implicitly.
    pub fn save_client_setting(
        &self,
        key: &str,
        settings: &ClientSettingsConfig,
    ) -> Result<(), String> {
        let (category, field) = key
            .split_once('.')
            .ok_or_else(|| format!("invalid setting key `{key}`"))?;
        match category {
            "controls" => self.write("client/controls.toml", &settings.controls, Some(field)),
            "camera" => self.write("client/camera.toml", &settings.camera, Some(field)),
            "world" => self.write("client/world.toml", &settings.world, Some(field)),
            _ => Err(format!("unknown setting category for `{key}`")),
        }
    }

    /// Saves one requested expansion state without replacing other preferences.
    /// Creates the optional UI document on the first edit and returns its committed values.
    pub fn save_option_category_expansion(
        &self,
        category: ClientOptionCategory<'_>,
        collapsed: bool,
    ) -> Result<ClientUiConfig, String> {
        let path = self.root.join(CLIENT_UI_PATH);
        let mut document = ConfigDocument::open_optional(path.clone())?;
        let mut ui: ClientUiConfig = document.read()?;
        ui.attribute_graph.validate()?;
        let field = match category {
            ClientOptionCategory::Graphics => {
                ui.graphics_collapsed = collapsed;
                "graphics_collapsed"
            }
            ClientOptionCategory::Input(name) => {
                let name = name.trim();
                if name.is_empty() {
                    return Err("cannot save an unnamed input category".into());
                }
                if collapsed {
                    ui.collapsed_input_categories.insert(name.to_owned());
                } else {
                    ui.collapsed_input_categories.remove(name);
                }
                "collapsed_input_categories"
            }
        };
        document
            .update(&ui, Some(field))
            .map_err(|error| format!("cannot edit configuration {}: {error}", path.display()))?;
        document.save::<ClientUiConfig>()?;
        Ok(ui)
    }

    /// Slot resources and binding edges are replaced together in one file.
    pub fn save_client_input(&self, settings: &ClientSettingsConfig) -> Result<(), String> {
        let input = InputConfig {
            input_slots: settings.input_slots.clone(),
            input_categories: settings.input_categories.clone(),
            input_bindings: settings.input_bindings.clone(),
        };
        input.validate()?;
        self.write("client/input.toml", &input, None)
    }

    fn read<T: ReadConfig>(&self, relative: &str) -> Result<T, String> {
        let document = ConfigDocument::open(self.root.join(relative))?;
        let config = document.read()?;
        document.save::<T>()?;
        Ok(config)
    }

    fn write<T: ReadConfig>(
        &self,
        relative: &str,
        config: &T,
        field: Option<&str>,
    ) -> Result<(), String> {
        let path = self.root.join(relative);
        let mut document = ConfigDocument::open(path.clone())?;
        document
            .update(config, field)
            .map_err(|error| format!("cannot edit configuration {}: {error}", path.display()))?;
        document.save::<T>()
    }
}
