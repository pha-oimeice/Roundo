//! Authored structure assets and private profile copies. Only local palette
//! keys go into the document; resolved atomic IDs never leave the session.

use roundo_infrastructure::{
    toolbox::fs::{get_exe_root_path, replace_text_file},
    user_config::AssetProfiles,
};
use roundo_local_coordinate::{AtomicVoxelId, AtomicVoxelRegistry};
use roundo_space::SpaceBounds;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const VERSION: i64 = 2;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct StructureName(String);

impl StructureName {
    pub(super) fn parse(name: &str) -> Result<Self, String> {
        let portable = !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        let upper = name.to_ascii_uppercase();
        let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ["COM", "LPT"].into_iter().any(|prefix| {
                upper
                    .strip_prefix(prefix)
                    .is_some_and(|suffix| matches!(suffix.as_bytes(), [b'0'..=b'9']))
            });
        if !portable || reserved {
            return Err("Use a portable structure name: letters, digits, '-' or '_'".into());
        }
        Ok(Self(name.to_owned()))
    }
}

impl AsRef<str> for StructureName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct StructureText {
    version: i64,
    name: String,
    edge_length: i64,
    dependencies: Dependencies,
    data: StructureData,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Dependencies {
    voxels: BTreeMap<String, String>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct StructureData {
    occupied: Vec<(i64, i64, i64, u32)>,
}

pub(super) type StructureProfiles = AssetProfiles<StructureText>;

impl StructureText {
    pub(super) fn details(&self, registry: &AtomicVoxelRegistry) -> String {
        let palette = self
            .dependencies
            .voxels
            .iter()
            .map(|(id, name)| match registry.resolve_voxel_name(name) {
                Ok(voxel) => match registry.profiles(voxel) {
                    Some((profile, _)) => format!("#{id}: {name} · Profile: {profile}"),
                    None => format!("#{id}: {name}"),
                },
                Err(error) => format!("#{id}: {error}"),
            })
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "Edge: {} · {} cells\nVoxel dependencies: {}\n{palette}",
            self.edge_length,
            self.data.occupied.len(),
            self.dependencies.voxels.len()
        )
    }

    pub(super) fn decode(&self, registry: &AtomicVoxelRegistry) -> Result<StructureDraft, String> {
        if self.version != VERSION {
            return Err(format!("unsupported structure version {}", self.version));
        }
        let name = StructureName::parse(&self.name)?;
        let bounds = SpaceBounds::new(3, self.edge_length).map_err(|e| e.to_string())?;
        let mut palette = BTreeMap::new();
        let mut resolved = BTreeSet::new();
        for (key, reference) in &self.dependencies.voxels {
            let id = key
                .parse::<u32>()
                .ok()
                .filter(|id| *id != 0 && id.to_string() == *key)
                .ok_or_else(|| format!("invalid local voxel ID `{key}`"))?;
            let voxel = registry.resolve_voxel_name(reference)?;
            if !resolved.insert(voxel) {
                return Err(format!("duplicate voxel dependency `{reference}`"));
            }
            palette.insert(id, (reference.clone(), voxel));
        }
        let mut occupied = BTreeMap::new();
        for &(x, y, z, id) in &self.data.occupied {
            let position = [x, y, z];
            bounds
                .validate(&position)
                .map_err(|e| format!("{position:?}: {e}"))?;
            if !palette.contains_key(&id) {
                return Err(format!("{position:?}: undeclared voxel ID {id}"));
            }
            if occupied.insert(position, id).is_some() {
                return Err(format!("duplicate voxel {position:?}"));
            }
        }
        Ok(StructureDraft {
            name,
            bounds,
            palette,
            occupied,
            profiles: None,
            dirty: false,
        })
    }
}

pub(super) struct StructureDraft {
    pub(super) name: StructureName,
    pub(super) bounds: SpaceBounds,
    pub(super) palette: BTreeMap<u32, (String, AtomicVoxelId)>,
    pub(super) occupied: BTreeMap<[i64; 3], u32>,
    profiles: Option<StructureProfiles>,
    pub(super) dirty: bool,
}

impl StructureDraft {
    pub(super) fn open(
        profiles: &StructureProfiles,
        registry: &AtomicVoxelRegistry,
    ) -> Result<Self, String> {
        let mut draft = profiles.active().decode(registry)?;
        draft.profiles = Some(profiles.clone());
        Ok(draft)
    }

    pub(super) fn profile_name(&self) -> &str {
        self.profiles
            .as_ref()
            .map_or(self.name.as_ref(), |set| set.names().0)
    }

    pub(super) fn local_id(&self, voxel: AtomicVoxelId) -> Option<u32> {
        self.palette
            .iter()
            .find_map(|(&id, (_, value))| (*value == voxel).then_some(id))
    }

    pub(super) fn declare(
        &mut self,
        voxel: AtomicVoxelId,
        registry: &AtomicVoxelRegistry,
    ) -> Result<(), String> {
        let definition = registry.definition(voxel).ok_or("unknown voxel")?;
        if self.local_id(voxel).is_some() {
            return Err("Voxel already declared.".into());
        }
        let id = (1..=u32::MAX)
            .find(|key| !self.palette.contains_key(key))
            .ok_or("Voxel palette full.")?;
        self.palette
            .insert(id, (definition.name.to_string(), voxel));
        self.dirty = true;
        Ok(())
    }

    pub(super) fn remove_dependency(&mut self, voxel: AtomicVoxelId) -> Result<(), String> {
        let id = self.local_id(voxel).ok_or("Voxel not declared.")?;
        if self.occupied.values().any(|&value| value == id) {
            return Err(format!("Voxel {id} is still in use."));
        }
        self.palette.remove(&id);
        self.dirty = true;
        Ok(())
    }

    fn document(&self) -> StructureText {
        StructureText {
            version: VERSION,
            name: self.name.0.clone(),
            edge_length: self.bounds.as_ref()[0],
            dependencies: Dependencies {
                voxels: self
                    .palette
                    .iter()
                    .map(|(id, (name, _))| (id.to_string(), name.clone()))
                    .collect(),
            },
            data: StructureData {
                occupied: self
                    .occupied
                    .iter()
                    .map(|(&[x, y, z], &id)| (x, y, z, id))
                    .collect(),
            },
        }
    }
}

#[derive(Clone)]
pub(super) struct StructureLibrary(PathBuf);

impl StructureLibrary {
    pub(super) fn workspace() -> Result<Self, String> {
        let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
        for directory in cwd.ancestors() {
            let manifest = directory.join("Cargo.toml");
            let text = match fs::read_to_string(&manifest) {
                Ok(text) => text,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(at_path(&manifest, error)),
            };
            let table = text
                .parse::<toml::Table>()
                .map_err(|error| at_path(&manifest, error))?;
            let package = table.get("package").and_then(toml::Value::as_table);
            if !table.contains_key("workspace")
                || package
                    .and_then(|package| package.get("name"))
                    .and_then(toml::Value::as_str)
                    != Some(env!("CARGO_PKG_NAME"))
            {
                continue;
            }
            let assets = directory.join("assets");
            if !is_directory(&assets)? {
                return Err(at_path(&assets, "source assets directory does not exist"));
            }
            return Ok(Self(assets.join("structures")));
        }
        Err(
            "Start Roundo with the source workspace as its working directory to edit structures."
                .into(),
        )
    }

    fn profile_root(name: &StructureName) -> PathBuf {
        get_exe_root_path()
            .join("saves/structures")
            .join(name.as_ref())
    }

    pub(super) fn list(&self) -> Result<BTreeMap<StructureName, StructureProfiles>, String> {
        if !is_directory(&self.0)? {
            return Ok(BTreeMap::new());
        }
        let entries = fs::read_dir(&self.0).map_err(|error| at_path(&self.0, error))?;
        let mut groups = BTreeMap::<StructureName, BTreeMap<String, StructureText>>::new();
        for entry in entries {
            let entry = entry.map_err(|error| at_path(&self.0, error))?;
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "toml") {
                continue;
            }
            let profile = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .ok_or_else(|| at_path(&path, "file name is not valid UTF-8"))?;
            if !entry
                .file_type()
                .map_err(|error| at_path(&path, error))?
                .is_file()
            {
                return Err(at_path(&path, "expected a regular structure file"));
            }
            if profile.is_empty() || profile.trim() != profile {
                return Err(at_path(&path, "invalid structure profile name"));
            }
            let source = fs::read_to_string(&path).map_err(|e| at_path(&path, e))?;
            let text: StructureText = toml::from_str(&source).map_err(|e| at_path(&path, e))?;
            let name = StructureName::parse(&text.name).map_err(|e| at_path(&path, e))?;
            groups
                .entry(name)
                .or_default()
                .insert(profile.to_owned(), text);
        }
        groups
            .into_iter()
            .map(|(name, entries)| {
                let profiles = AssetProfiles::load(
                    Self::profile_root(&name),
                    name.as_ref(),
                    entries,
                    |text, _| {
                        if text.name != name.as_ref() {
                            return Err(format!(
                                "profile targets a different structure than `{}`",
                                name.as_ref()
                            ));
                        }
                        Ok(())
                    },
                )?;
                Ok((name, profiles))
            })
            .collect()
    }

    pub(super) fn new_draft(
        &self,
        name: StructureName,
        edge_length: i64,
        registry: &AtomicVoxelRegistry,
    ) -> Result<StructureDraft, String> {
        let bounds = SpaceBounds::new(3, edge_length).map_err(|error| error.to_string())?;
        let path = self.path(&name);
        if file_exists(&path)?
            || self.list()?.contains_key(&name)
            || is_directory(&Self::profile_root(&name))?
        {
            return Err(at_path(&path, "structure already exists"));
        }
        let mut draft = StructureDraft {
            name,
            bounds,
            palette: BTreeMap::new(),
            occupied: BTreeMap::new(),
            profiles: None,
            dirty: true,
        };
        draft.declare(registry.default_placed_voxel(), registry)?;
        Ok(draft)
    }

    pub(super) fn save(&self, draft: &mut StructureDraft) -> Result<(), String> {
        if !draft.dirty {
            return Ok(());
        }
        let document = draft.document();
        if let Some(profiles) = &mut draft.profiles {
            profiles.save(document)?;
            draft.dirty = false;
            return Ok(());
        }
        let path = self.path(&draft.name);
        let text = toml::to_string_pretty(&document).map_err(|e| at_path(&path, e))?;
        if !is_directory(&self.0)? {
            match fs::create_dir(&self.0) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    if !is_directory(&self.0)? {
                        return Err(at_path(&self.0, error));
                    }
                }
                Err(error) => return Err(at_path(&self.0, error)),
            }
        }
        let root = Self::profile_root(&draft.name);
        if file_exists(&path)? || is_directory(&root)? || self.list()?.contains_key(&draft.name) {
            return Err(at_path(&path, "structure already exists"));
        }
        let profiles = AssetProfiles::load(
            root,
            draft.name.as_ref(),
            BTreeMap::from([(draft.name.0.clone(), document)]),
            |_, _| Err("structure profile already exists".into()),
        )?;
        replace_text_file(&path, None, &text).map_err(|error| at_path(&path, error))?;
        draft.profiles = Some(profiles);
        draft.dirty = false;
        Ok(())
    }

    fn path(&self, name: &StructureName) -> PathBuf {
        self.0.join(format!("{}.toml", name.as_ref()))
    }
}

fn file_exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(at_path(path, "expected a regular file")),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(at_path(path, error)),
    }
}

fn is_directory(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => Ok(true),
        Ok(_) => Err(at_path(path, "expected a directory")),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(at_path(path, error)),
    }
}

fn at_path(path: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}
