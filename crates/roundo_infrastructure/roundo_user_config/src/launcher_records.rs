use crate::{
    ConfigDirectory,
    config_document::{ConfigDocument, ReadConfig},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt,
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

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LocalSaveRecord {
    pub name: String,
    pub created_at: SystemTime,
    pub play_time: Duration,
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
    }

    fn require_text(value: &str, error: &'static str) -> Result<(), &'static str> {
        if value.trim().is_empty() {
            Err(error)
        } else {
            Ok(())
        }
    }

    impl Schema for ProfileRecord {
        const PATH: &'static str = "client/profiles.toml";
        const SUPPORTS_SELECTION: bool = true;

        fn validate(&self) -> Result<(), &'static str> {
            require_text(&self.name, "profile name must not be empty")
        }
    }

    impl Schema for LocalSaveRecord {
        const PATH: &'static str = "client/local.toml";

        fn validate(&self) -> Result<(), &'static str> {
            require_text(&self.name, "save name must not be empty")
        }
    }

    impl Schema for RemoteServerRecord {
        const PATH: &'static str = "client/remote.toml";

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

impl ConfigDirectory {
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

    pub fn create_launcher_entry<T: LauncherRecord>(
        &self,
        record: T,
    ) -> Result<LauncherEntryId, String> {
        let id = LauncherEntryId(Uuid::new_v4());
        self.edit_launcher_entries::<T, _>(|records| {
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
            edit(record)?;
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
