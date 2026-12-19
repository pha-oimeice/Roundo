//! Bridge between compiled definitions, named profiles and independent local saves.

use super::bundled_assets_root;
use bevy::prelude::Resource;
use roundo_attribute::{AttributeGraph, AttributeProfiles, Catalogue, Profile, load_profiles};
use roundo_infrastructure::{
    toolbox::fs::get_exe_root_path,
    user_config::{LauncherEntryId, LocalSaveRecord, SaveDirectory},
};

struct SaveTarget {
    id: LauncherEntryId,
    name: String,
    original: Option<toml::Table>,
}

#[derive(Resource)]
pub(super) struct AttributeLibrary {
    pub catalogue: Catalogue,
    pub profiles: AttributeProfiles,
    pub graph: AttributeGraph,
    saved: Profile,
    target: Option<SaveTarget>,
}

impl AttributeLibrary {
    pub fn load() -> Result<Self, String> {
        let catalogue = Catalogue::discover()?;
        let profiles = Self::read_profiles()?;
        let graph = profiles.active().clone();
        let saved = graph.profile.clone();
        Ok(Self {
            catalogue,
            profiles,
            graph,
            saved,
            target: None,
        })
    }

    fn read_profiles() -> Result<AttributeProfiles, String> {
        load_profiles(
            &bundled_assets_root().join("attributes"),
            &get_exe_root_path().join("saves/attributes"),
        )
    }

    /// The save form takes committed data only, not a possibly unrelated editor draft.
    pub fn snapshot(&self, name: &str) -> Result<toml::Table, String> {
        toml::Table::try_from(self.profiles.candidate(name)?).map_err(|e| e.to_string())
    }

    pub fn open_snapshot(&self, record: &LocalSaveRecord) -> Result<AttributeGraph, String> {
        let table = record
            .attribute_graph
            .clone()
            .ok_or("Missing attribute graph. Assign a profile copy in Attribute Editor.")?;
        table.try_into().map_err(|e: toml::de::Error| e.to_string())
    }

    fn dirty(&self) -> bool {
        self.saved != self.graph.profile
            || self.target.as_ref().is_some_and(|t| t.original.is_none())
    }

    pub fn title(&self) -> String {
        let marker = if self.dirty() { " *" } else { "" };
        match &self.target {
            Some(target) => format!(
                "Save: {}{marker}\nEditing this copy may invalidate progress.",
                target.name
            ),
            None => format!("Profile: {}{marker}", self.profiles.names().0),
        }
    }

    fn require_clean(&self) -> Result<(), String> {
        if self.dirty() {
            return Err("Save or discard the current draft before switching.".into());
        }
        Ok(())
    }

    pub fn select_profile(&mut self, name: &str) -> Result<(), String> {
        self.require_clean()?;
        let graph = self.profiles.candidate(name)?.clone();
        if self.profiles.names().0 != name {
            self.profiles.select(name)?;
        }
        self.target = None;
        self.saved = graph.profile.clone();
        self.graph = graph;
        Ok(())
    }

    pub fn create_profile(&mut self, name: &str) -> Result<(), String> {
        self.require_clean()?;
        if self.target.is_some() {
            return Err("Select a profile to duplicate first.".into());
        }
        self.profiles.create(name)
    }

    pub fn edit_save(&mut self, id: LauncherEntryId, assign: bool) -> Result<(), String> {
        self.require_clean()?;
        let record = SaveDirectory::executable().load_launcher_entry::<LocalSaveRecord>(id)?;
        if assign != record.attribute_graph.is_none() {
            return Err("Save changed on disk; reopen the save list.".into());
        }
        let graph = if assign {
            self.profiles.active().clone()
        } else {
            self.open_snapshot(&record)?
        };
        self.target = Some(SaveTarget {
            id,
            name: record.name,
            original: record.attribute_graph,
        });
        self.saved = graph.profile.clone();
        self.graph = graph;
        Ok(())
    }

    pub fn discard(&mut self) -> Result<(), String> {
        // Return to the library even if the target save was deleted in the meantime.
        let profiles = Self::read_profiles()?;
        let graph = profiles.active().clone();
        self.profiles = profiles;
        self.saved = graph.profile.clone();
        self.graph = graph;
        self.target = None;
        Ok(())
    }

    pub fn save(&mut self) -> Result<(), String> {
        if !self.dirty() {
            return Ok(());
        }
        let document = &self.graph.profile;
        if let Some(target) = &mut self.target {
            let table = toml::Table::try_from(document).map_err(|e| e.to_string())?;
            let updated = SaveDirectory::executable().update_launcher_entry(
                target.id,
                |record: &mut LocalSaveRecord| {
                    if record.attribute_graph != target.original {
                        return Err("Attribute graph changed on disk. Reload before saving.".into());
                    }
                    record.attribute_graph = Some(table);
                    Ok(())
                },
            )?;
            target.original = updated.attribute_graph;
            target.name = updated.name;
        } else {
            self.profiles.save(self.graph.clone())?;
        }
        self.saved.clone_from(document);
        Ok(())
    }
}
