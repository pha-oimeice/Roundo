//! Named asset variants with a private, UUID-backed player profile index.

use crate::{LauncherEntryId, ProfileRecord, SaveDirectory};
use roundo_toolbox::fs::replace_text_file;
use serde::{Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, fs, path::PathBuf, sync::Arc};

#[derive(Clone, Debug)]
struct Saved {
    id: LauncherEntryId,
    source: Arc<str>,
}

#[derive(Clone, Debug)]
struct Profile<T> {
    // Editor drafts and the launcher can share large, inactive structure data.
    value: Arc<T>,
    saved: Option<Saved>,
}

#[derive(Clone, Debug)]
pub struct AssetProfiles<T> {
    root: PathBuf,
    entries: BTreeMap<String, Profile<T>>,
    current: String,
    selection: Option<LauncherEntryId>,
}

impl<T: Serialize + DeserializeOwned + PartialEq> AssetProfiles<T> {
    /// Select the matching stem, then lexicographic first. Explicit player
    /// selection takes precedence. The caller validates payload identity.
    pub fn load(
        root: PathBuf,
        preferred: &str,
        bundled: BTreeMap<String, T>,
        validate: impl Fn(&T, &std::path::Path) -> Result<(), String>,
    ) -> Result<Self, String> {
        let mut current = bundled
            .get_key_value(preferred)
            .or_else(|| bundled.first_key_value())
            .ok_or_else(|| format!("no profiles for `{preferred}`"))?
            .0
            .clone();
        let mut entries = bundled
            .into_iter()
            .map(|(key, value)| {
                (
                    key,
                    Profile {
                        value: Arc::new(value),
                        saved: None,
                    },
                )
            })
            .collect::<BTreeMap<_, _>>();
        let mut selection = None;
        if root
            .try_exists()
            .map_err(|e| format!("{}: {e}", root.display()))?
        {
            let (records, selected) = SaveDirectory::new(&root).load_profiles()?;
            selection = selected;
            for (id, record) in records {
                let path = root.join(format!("{id}.toml"));
                let source =
                    fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let value =
                    toml::from_str(&source).map_err(|e| format!("{}: {e}", path.display()))?;
                validate(&value, &path).map_err(|e| format!("{}: {e}", path.display()))?;
                if entries.get(&record.name).is_some_and(|p| p.saved.is_some()) {
                    return Err(format!("duplicate profile `{}`", record.name));
                }
                if selected == Some(id) {
                    current.clone_from(&record.name);
                }
                entries.insert(
                    record.name,
                    Profile {
                        value: Arc::new(value),
                        saved: Some(Saved {
                            id,
                            source: source.into(),
                        }),
                    },
                );
            }
        }
        Ok(Self {
            root,
            entries,
            current,
            selection,
        })
    }

    pub fn names(&self) -> (&str, impl Iterator<Item = &str>) {
        (&self.current, self.entries.keys().map(String::as_str))
    }

    pub fn active(&self) -> &T {
        &self.entries[&self.current].value
    }

    pub fn candidate(&self, name: &str) -> Result<&T, String> {
        self.entries
            .get(name)
            .map(|p| p.value.as_ref())
            .ok_or_else(|| format!("unknown profile `{name}`"))
    }

    pub fn select(&mut self, name: &str) -> Result<(), String> {
        let profile = self
            .entries
            .get(name)
            .ok_or_else(|| format!("unknown profile `{name}`"))?;
        self.commit(name.to_owned(), Arc::clone(&profile.value))
    }

    pub fn create(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err("Enter a nonempty profile name without control characters.".into());
        }
        if self.entries.contains_key(name) {
            return Err(format!("profile `{name}` already exists"));
        }
        self.commit(
            name.to_owned(),
            Arc::clone(&self.entries[&self.current].value),
        )
    }

    pub fn save(&mut self, value: T) -> Result<(), String> {
        self.commit(self.current.clone(), Arc::new(value))
    }

    // Stage a private copy before publishing the UUID. An I/O failure must
    // not change the active profile, its payload or the comparison snapshot.
    fn commit(&mut self, name: String, value: Arc<T>) -> Result<(), String> {
        let directory = SaveDirectory::new(&self.root);
        if let Some(profile) = self.entries.get_mut(&name)
            && let Some(saved) = &mut profile.saved
        {
            let path = self.root.join(format!("{}.toml", saved.id));
            let (records, selection) = directory.load_profiles()?;
            if selection != self.selection
                || records
                    .get(&saved.id)
                    .is_none_or(|record| record.name != name)
            {
                return Err("Profile index changed on disk; reload before saving.".into());
            }
            if profile.value != value {
                if name != self.current {
                    return Err("Cannot adjust an inactive profile.".into());
                }
                let source = toml::to_string_pretty(value.as_ref()).map_err(|e| e.to_string())?;
                replace_text_file(&path, Some(&saved.source), &source)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                saved.source = source.into();
                profile.value = value;
            } else if self.selection != Some(saved.id) {
                if fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?
                    != saved.source.as_ref()
                {
                    return Err(format!(
                        "profile `{name}` changed on disk; reload before switching"
                    ));
                }
                self.selection = directory.toggle_profile_selection(saved.id, self.selection)?;
                self.current = name;
            }
            return Ok(());
        }
        let source = toml::to_string_pretty(value.as_ref()).map_err(|e| e.to_string())?;
        let mut staged = None;
        let result = directory.create_selected_profile(
            ProfileRecord { name: name.clone() },
            self.selection,
            |id| {
                let path = self.root.join(format!("{id}.toml"));
                replace_text_file(&path, None, &source)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                staged = Some(path);
                Ok(())
            },
        );
        if let (Err(error), Some(path)) = (&result, staged)
            && let Err(cleanup) = fs::remove_file(&path)
        {
            return Err(format!(
                "{error}; cannot remove {}: {cleanup}",
                path.display()
            ));
        }
        let id = result?;
        self.selection = Some(id);
        self.current.clone_from(&name);
        self.entries.insert(
            name,
            Profile {
                value,
                saved: Some(Saved {
                    id,
                    source: source.into(),
                }),
            },
        );
        Ok(())
    }
}
