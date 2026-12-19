use crate::config_document::{ConfigDocument, ReadConfig};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt,
    path::PathBuf,
    time::{Duration, SystemTime},
};
use uuid::{Uuid, Variant};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LauncherEntryId(Uuid);

impl TryFrom<String> for LauncherEntryId {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let id =
            Uuid::parse_str(&text).map_err(|error| format!("invalid UUID `{text}`: {error}"))?;
        if id.get_variant() != Variant::RFC4122
            || id.get_version_num() != 4
            || id.to_string() != text
        {
            return Err(format!("expected a canonical UUID v4, got `{text}`"));
        }
        Ok(Self(id))
    }
}

impl From<LauncherEntryId> for Uuid {
    fn from(id: LauncherEntryId) -> Self {
        id.0
    }
}

impl From<LauncherEntryId> for String {
    fn from(id: LauncherEntryId) -> Self {
        id.to_string()
    }
}

impl fmt::Display for LauncherEntryId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub name: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalTerrainAlgorithm {
    Superflat,
    InfiniteSpheres,
    Maze,
}

impl LocalTerrainAlgorithm {
    pub const ALL: [Self; 3] = [Self::Superflat, Self::InfiniteSpheres, Self::Maze];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalSaveRecord {
    pub name: String,
    /// Independent authored data, never a reference to a mutable profile.
    /// The attribute domain checks the contents when opening this save.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attribute_graph: Option<toml::Table>,
    pub created_at: SystemTime,
    pub play_time: Duration,
    // Unusable values stay on disk but are excluded from the editable projection.
    #[serde(
        default,
        deserialize_with = "read_terrain_algorithm",
        skip_serializing_if = "Option::is_none"
    )]
    pub terrain_algorithm: Option<LocalTerrainAlgorithm>,
}

fn read_terrain_algorithm<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<LocalTerrainAlgorithm>, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    Ok(value.as_str().and_then(|name| {
        LocalTerrainAlgorithm::deserialize(serde::de::value::StrDeserializer::<D::Error>::new(name))
            .ok()
    }))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteServerRecord {
    pub name: String,
    pub address: String,
}

pub trait LauncherRecord: private::Schema + Clone + Serialize + DeserializeOwned {}
impl LauncherRecord for ProfileRecord {}
impl LauncherRecord for LocalSaveRecord {}
impl LauncherRecord for RemoteServerRecord {}

mod private {
    use super::{LocalSaveRecord, ProfileRecord, RemoteServerRecord};

    pub trait Schema {
        const PATH: &'static str;
        const SUPPORTS_SELECTION: bool = false;
        fn validate(&self) -> Result<(), &'static str>;
        fn validate_creation(&self) -> Result<(), &'static str> {
            Ok(())
        }
        fn validate_update(&self, _next: &Self) -> Result<(), &'static str> {
            Ok(())
        }
    }

    fn require_text(value: &str, error: &'static str) -> Result<(), &'static str> {
        if value.trim().is_empty() {
            Err(error)
        } else {
            Ok(())
        }
    }

    impl Schema for ProfileRecord {
        const PATH: &'static str = "profiles.toml";
        const SUPPORTS_SELECTION: bool = true;

        fn validate(&self) -> Result<(), &'static str> {
            require_text(&self.name, "profile name must not be empty")
        }
    }

    impl Schema for LocalSaveRecord {
        const PATH: &'static str = "local.toml";

        fn validate(&self) -> Result<(), &'static str> {
            require_text(&self.name, "save name must not be empty")
        }

        fn validate_creation(&self) -> Result<(), &'static str> {
            self.attribute_graph
                .as_ref()
                .ok_or("a new save requires an attribute graph")?;
            self.terrain_algorithm
                .map(|_| ())
                .ok_or("a new save requires a valid terrain algorithm")
        }

        fn validate_update(&self, next: &Self) -> Result<(), &'static str> {
            if self.terrain_algorithm != next.terrain_algorithm {
                return Err("terrain algorithm cannot change after save creation");
            }
            Ok(())
        }
    }

    impl Schema for RemoteServerRecord {
        const PATH: &'static str = "remote.toml";

        fn validate(&self) -> Result<(), &'static str> {
            require_text(&self.name, "server name must not be empty")?;
            require_text(&self.address, "server address must not be empty")
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(bound(deserialize = "T: DeserializeOwned"))]
struct RecordDocument<T: LauncherRecord> {
    #[serde(skip_serializing_if = "Option::is_none")]
    selected: Option<LauncherEntryId>,
    #[serde(default)]
    entries: BTreeMap<LauncherEntryId, T>,
}

impl<T: LauncherRecord> ReadConfig for RecordDocument<T> {}

/// User-created launcher records under `saves`, separate from bundled configuration.
#[derive(Clone, Debug)]
pub struct SaveDirectory {
    root: PathBuf,
}

impl SaveDirectory {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn executable() -> Self {
        Self::new(roundo_toolbox::fs::get_exe_root_path().join("saves"))
    }

    pub fn load_profiles(
        &self,
    ) -> Result<
        (
            BTreeMap<LauncherEntryId, ProfileRecord>,
            Option<LauncherEntryId>,
        ),
        String,
    > {
        let (document, profiles) = self.open_launcher_entries::<ProfileRecord>()?;
        document.initialize_if_missing(&profiles)?;
        Ok((profiles.entries, profiles.selected))
    }

    /// Stage a new named profile's data before publishing its ID and selection
    /// together. The caller owns cleanup of staged data on a failed publication.
    pub fn create_selected_profile(
        &self,
        profile: ProfileRecord,
        expected: Option<LauncherEntryId>,
        stage: impl FnOnce(LauncherEntryId) -> Result<(), String>,
    ) -> Result<LauncherEntryId, String> {
        let id = LauncherEntryId(Uuid::new_v4());
        self.edit_launcher_entries::<ProfileRecord, _>(|profiles| {
            if profiles.selected != expected {
                return Err("profile selection changed on disk; reload before saving".into());
            }
            if profiles
                .entries
                .values()
                .any(|entry| entry.name == profile.name)
            {
                return Err(format!("profile `{}` already exists", profile.name));
            }
            let Entry::Vacant(entry) = profiles.entries.entry(id) else {
                return Err(format!("UUID `{id}` already exists"));
            };
            stage(id)?;
            entry.insert(profile);
            profiles.selected = Some(id);
            Ok(id)
        })
    }

    pub fn toggle_profile_selection(
        &self,
        id: LauncherEntryId,
        expected: Option<LauncherEntryId>,
    ) -> Result<Option<LauncherEntryId>, String> {
        self.edit_launcher_entries::<ProfileRecord, _>(|profiles| {
            if !profiles.entries.contains_key(&id) {
                return Err(format!("profile `{id}` no longer exists"));
            }
            if profiles.selected != expected {
                return Err("selected profile changed on disk; reopen the launcher before changing it".into());
            }
            profiles.selected = (expected != Some(id)).then_some(id);
            Ok(profiles.selected)
        })
    }

    /// Initializes an empty directory if the document is missing. Invalid records are not skipped.
    pub fn load_launcher_entries<T: LauncherRecord>(
        &self,
    ) -> Result<BTreeMap<LauncherEntryId, T>, String> {
        let (document, records) = self.open_launcher_entries::<T>()?;
        document.initialize_if_missing(&records)?;
        Ok(records.entries)
    }

    pub fn load_launcher_entry<T: LauncherRecord>(&self, id: LauncherEntryId) -> Result<T, String> {
        let (_, mut records) = self.open_launcher_entries::<T>()?;
        records.entries.remove(&id).ok_or_else(|| {
            format!(
                "record `{id}` is missing from {}",
                self.root.join(T::PATH).display()
            )
        })
    }

    pub fn create_launcher_entry<T: LauncherRecord>(
        &self,
        record: T,
    ) -> Result<LauncherEntryId, String> {
        let id = LauncherEntryId(Uuid::new_v4());
        self.edit_launcher_entries::<T, _>(|records| {
            record.validate_creation()?;
            match records.entries.entry(id) {
                Entry::Vacant(entry) => {
                    entry.insert(record);
                }
                Entry::Occupied(_) => return Err(format!("UUID `{id}` already exists")),
            }
            Ok(id)
        })
    }

    /// Updates the value under an existing ID and returns it only after saving.
    pub fn update_launcher_entry<T: LauncherRecord>(
        &self,
        id: LauncherEntryId,
        edit: impl FnOnce(&mut T) -> Result<(), String>,
    ) -> Result<T, String> {
        self.edit_launcher_entries::<T, _>(|records| {
            let record = records
                .entries
                .get_mut(&id)
                .ok_or_else(|| format!("record `{id}` no longer exists"))?;
            let previous = record.clone();
            edit(record)?;
            previous.validate_update(record)?;
            Ok(record.clone())
        })
    }

    pub fn remove_launcher_entry<T: LauncherRecord>(
        &self,
        id: LauncherEntryId,
    ) -> Result<(), String> {
        self.edit_launcher_entries::<T, _>(|records| {
            records
                .entries
                .remove(&id)
                .ok_or_else(|| format!("record `{id}` no longer exists"))?;
            if records.selected == Some(id) {
                records.selected = None;
            }
            Ok(())
        })
    }

    fn open_launcher_entries<T: LauncherRecord>(
        &self,
    ) -> Result<(ConfigDocument, RecordDocument<T>), String> {
        std::fs::create_dir_all(&self.root).map_err(|error| {
            format!("cannot create saves directory {}: {error}", self.root.display())
        })?;
        let path = self.root.join(T::PATH);
        let document = ConfigDocument::open_optional(path)?;
        let records: RecordDocument<T> = document.read()?;
        self.validate_launcher_entries(&records)?;
        Ok((document, records))
    }

    fn validate_launcher_entries<T: LauncherRecord>(
        &self,
        records: &RecordDocument<T>,
    ) -> Result<(), String> {
        if let Some(id) = records.selected
            && (!T::SUPPORTS_SELECTION || !records.entries.contains_key(&id))
        {
            return Err(format!(
                "invalid {} selection `{id}`",
                self.root.join(T::PATH).display()
            ));
        }
        for (id, record) in &records.entries {
            record.validate().map_err(|message| {
                format!(
                    "invalid {} record `{id}`: {message}",
                    self.root.join(T::PATH).display()
                )
            })?;
        }
        Ok(())
    }

    fn edit_launcher_entries<T: LauncherRecord, R>(
        &self,
        edit: impl FnOnce(&mut RecordDocument<T>) -> Result<R, String>,
    ) -> Result<R, String> {
        let (mut document, mut records) = self.open_launcher_entries::<T>()?;
        let result = edit(&mut records).map_err(|error| {
            format!("cannot edit {}: {error}", self.root.join(T::PATH).display())
        })?;
        self.validate_launcher_entries(&records)?;
        document.update(&records, None).map_err(|error| {
            format!("cannot edit {}: {error}", self.root.join(T::PATH).display())
        })?;
        document.save::<RecordDocument<T>>()?;
        Ok(result)
    }
}
