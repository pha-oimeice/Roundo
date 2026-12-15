//! Stable atomic voxel identities with session-local descriptor choices.
//!
//! The registry is the seam between traceable Mod Resource Names and compact
//! voxel IDs. Chunk storage, PCG algorithms, physics, and rendering only
//! consume validated IDs and do not parse Mod files.

use crate::local_coordinate::data::{
    AtomicVoxelId, EMPTY_VOXEL_ID, GlobalAtomicVoxelData, SOLID_VOXEL_ID,
};
use bevy::prelude::Resource;
use roundo_infrastructure::mod_manager::{
    LoadedMods, ModId, ModPrototype, ModTypeInput, ResourceCandidate, ResourceName,
    ResourceReferenceError, resolve_candidates, valid_resource_local_name,
};
use serde::{Deserialize, Serialize};

mod profiles;
use roundo_infrastructure::user_config::AssetProfiles;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    path::{Path, PathBuf},
};

const BASE_REGISTRY: &str = include_str!("../../../../../assets/voxels/registry.toml");

const DEBUG_VOXEL: &str = "debug_voxel";
const UNIT_CUBE_MODEL: &str = "unit_cube";

fn base_owner() -> ModId {
    ModId::new("vanilla", "base").expect("valid base Mod ID")
}

struct RegistrySource {
    owner: ModId,
    priority: i32,
    path: PathBuf,
    registry: RegistryFile,
}

impl RegistrySource {
    fn base(path: PathBuf, text: &str) -> Result<Self, AtomicVoxelRegistryError> {
        let registry: RegistryFile = toml::from_str(text).map_err(|error| {
            AtomicVoxelRegistryError::InvalidRegistry(path.clone(), error.to_string())
        })?;
        if !registry.resources.is_empty() {
            return Err(AtomicVoxelRegistryError::InvalidRegistry(
                path,
                "base voxel descriptors belong in individual <name>.toml files".into(),
            ));
        }
        Ok(Self {
            owner: base_owner(),
            priority: i32::default(),
            path,
            registry,
        })
    }

    fn embedded() -> Result<Self, AtomicVoxelRegistryError> {
        Self::base("assets/voxels/registry.toml".into(), BASE_REGISTRY)
    }
}

fn read_text(path: &Path) -> Result<String, AtomicVoxelRegistryError> {
    fs::read_to_string(path).map_err(|error| {
        AtomicVoxelRegistryError::InvalidRegistry(path.to_owned(), error.to_string())
    })
}

/// Slot selecting the voxel emitted by the default placement action.
pub const DEFAULT_PLACED_VOXEL_SLOT: &str = "roundo.default-placed-voxel";
/// Slot mapping nonzero procedural material values to a voxel definition.
pub const GENERATED_SOLID_VOXEL_SLOT: &str = "roundo.generated-solid-voxel";

/// Profile edits do not reassign IDs, slots or the declared model list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoxelChoice {
    Models,
    DebugGenerator,
    InheritCollider,
    UnitCubeCollider,
}

impl GlobalAtomicVoxelData {
    /// Resolve the active provider first. An override changes collision only,
    /// and removing it always resumes inheritance from the current provider.
    pub fn resolved_collider(&self) -> Result<&str, String> {
        let inherited = match self.procedure_generator.as_deref() {
            Some(DEBUG_VOXEL) => UNIT_CUBE_MODEL,
            Some(generator) => {
                return Err(format!("{}: unknown generator `{generator}`", self.name));
            }
            None if self.models.as_slice() == [UNIT_CUBE_MODEL] => UNIT_CUBE_MODEL,
            None => {
                return Err(format!(
                    "{}: unsupported models {:?}",
                    self.name, self.models
                ));
            }
        };
        let collider = self.collider_model.as_deref().unwrap_or(inherited);
        // Both built-in providers supply a unit hull. Only that hull can be
        // combined by the current occupancy-based chunk collider builder.
        if collider != UNIT_CUBE_MODEL {
            return Err(format!("{}: unsupported collider `{collider}`", self.name));
        }
        Ok(collider)
    }
}

/// Stable mapping from traceable voxel resources to compact runtime IDs.
///
/// ID zero is reserved for empty space and never has a definition. Cloning
/// copies the published maps; later lookups on either value remain independent.
#[derive(Clone, Debug, Resource)]
pub struct AtomicVoxelRegistry {
    definitions: BTreeMap<AtomicVoxelId, GlobalAtomicVoxelData>,
    ids_by_name: BTreeMap<ResourceName, AtomicVoxelId>,
    slots: BTreeMap<String, AtomicVoxelId>,
    profiles: BTreeMap<AtomicVoxelId, AssetProfiles<RegistryVoxel>>,
}

impl ModPrototype for AtomicVoxelRegistry {}

impl AtomicVoxelRegistry {
    /// Receives loader-parsed Mod declarations without performing file I/O.
    ///
    /// Candidate slots are resolved by override priority and then canonical Mod
    /// ID. The returned registry is published only after every declaration,
    /// reference, compact ID, required slot, and placement constraint validates.
    /// Source discovery and TOML syntax parsing belong to ModLoader.
    ///
    /// # Errors
    ///
    /// Returns [`AtomicVoxelRegistryError`] for an invalid typed declaration,
    /// invalid or duplicate identity, unresolved reference, invalid slot, or a
    /// missing/invalid required slot. No partial registry is returned.
    pub fn from_mod_configs(input: &ModTypeInput) -> Result<Self, AtomicVoxelRegistryError> {
        let mods = input.mods();
        let mut configs = Vec::new();
        if let Some(owner) = mods.mod_by_id(&base_owner()) {
            let mut base = RegistrySource::embedded()?;
            base.priority = owner.override_priority;
            configs.push(base);
        }
        for config in input.configs() {
            let owner = mods
                .mod_by_id(&config.owner)
                .expect("loader-owned configuration");
            configs.push(RegistrySource {
                owner: config.owner.clone(),
                priority: owner.override_priority,
                path: config.path.clone(),
                registry: config.decode().map_err(|error| {
                    AtomicVoxelRegistryError::InvalidRegistry(config.path.clone(), error)
                })?,
            });
        }
        Self::resolve(mods, configs)
    }

    /// Group installed profiles by voxel identity before resolving slots. Player
    /// edits live outside the replaceable asset deployment.
    pub fn load_base(directory: &Path, saves: &Path) -> Result<Self, AtomicVoxelRegistryError> {
        let index = directory.join("registry.toml");
        let mut base = RegistrySource::base(index.clone(), &read_text(&index)?)?;
        let directory_error = |error: std::io::Error| {
            AtomicVoxelRegistryError::InvalidRegistry(directory.to_owned(), error.to_string())
        };
        let mut files = fs::read_dir(directory)
            .map_err(directory_error)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(directory_error)?;
        files.sort_unstable();
        let mut groups = BTreeMap::<String, BTreeMap<String, RegistryVoxel>>::new();
        for path in files {
            if path == index || path.extension().is_none_or(|ext| ext != "toml") {
                continue;
            }
            let invalid =
                |error: String| AtomicVoxelRegistryError::InvalidRegistry(path.clone(), error);
            if !path
                .symlink_metadata()
                .map_err(|e| invalid(e.to_string()))?
                .is_file()
            {
                return Err(invalid("expected a regular voxel file".into()));
            }
            let voxel: RegistryVoxel =
                toml::from_str(&read_text(&path)?).map_err(|error| invalid(error.to_string()))?;
            let profile = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .filter(|stem| !stem.trim().is_empty() && stem.trim() == *stem)
                .ok_or_else(|| invalid("invalid profile file name".into()))?;
            voxel.validate(&base.owner, &path)?;
            let entries = groups.entry(voxel.name.clone()).or_default();
            if entries
                .values()
                .next()
                .is_some_and(|other| other.id != voxel.id)
            {
                return Err(invalid(format!(
                    "profiles for `{}` must share one voxel ID",
                    voxel.name
                )));
            }
            entries.insert(profile.to_owned(), voxel);
        }
        groups
            .entry(DEBUG_VOXEL.into())
            .or_insert_with(|| BTreeMap::from([(DEBUG_VOXEL.into(), RegistryVoxel::default())]));
        let mut profiles = BTreeMap::new();
        for (local, entries) in groups {
            let name = ResourceName::new(base.owner.clone(), local)
                .map_err(AtomicVoxelRegistryError::Reference)?;
            let root = saves.join(name.to_string());
            let id = entries.first_key_value().expect("voxel group").1.id;
            let set = AssetProfiles::load(root.clone(), name.local(), entries, |voxel, path| {
                voxel
                    .validate(name.owner(), path)
                    .map_err(|e| e.to_string())?;
                if voxel.id != id || voxel.name != name.local() {
                    return Err(format!("profile targets a different voxel than `{name}`"));
                }
                Ok(())
            })
            .map_err(|e| AtomicVoxelRegistryError::InvalidRegistry(root, e))?;
            let voxel = set.active();
            base.registry.resources.push(voxel.clone());
            profiles.insert(AtomicVoxelId(voxel.id), set);
        }
        let mut registry = Self::resolve(&LoadedMods::default(), [base])?;
        registry.profiles = profiles;
        Ok(registry)
    }

    fn resolve(
        mods: &LoadedMods,
        configs: impl IntoIterator<Item = RegistrySource>,
    ) -> Result<Self, AtomicVoxelRegistryError> {
        let mut definitions: BTreeMap<AtomicVoxelId, GlobalAtomicVoxelData> = BTreeMap::new();
        let mut ids_by_name: BTreeMap<ResourceName, AtomicVoxelId> = BTreeMap::new();
        let mut candidates: BTreeMap<String, Vec<ResourceCandidate<ResourceName>>> =
            BTreeMap::new();

        let mut owners = BTreeSet::new();
        for config in configs {
            if !owners.insert(config.owner.clone()) {
                return Err(AtomicVoxelRegistryError::InvalidRegistry(
                    config.path.clone(),
                    format!("duplicate voxel registry for `{}`", config.owner),
                ));
            }
            let mut registry = config.registry;
            let is_base = config.owner == base_owner();
            if is_base
                && !registry
                    .resources
                    .iter()
                    .any(|voxel| voxel.name == DEBUG_VOXEL)
            {
                registry.resources.push(RegistryVoxel::default());
            }
            let mut local_names = BTreeSet::new();
            for declaration in &registry.resources {
                let path = if is_base {
                    config
                        .path
                        .with_file_name(format!("{}.toml", declaration.name))
                } else {
                    config.path.clone()
                };
                declaration.validate(&config.owner, &path)?;
                if !valid_resource_local_name(&declaration.name)
                    || !local_names.insert(declaration.name.clone())
                {
                    return Err(AtomicVoxelRegistryError::InvalidLocalName {
                        owner: config.owner.clone(),
                        name: declaration.name.clone(),
                    });
                }
            }
            for declaration in registry.resources {
                if declaration.id == EMPTY_VOXEL_ID.0 {
                    return Err(AtomicVoxelRegistryError::ReservedEmptyId {
                        owner: config.owner.clone(),
                        name: declaration.name,
                    });
                }
                let name = ResourceName::new(config.owner.clone(), declaration.name.clone())
                    .map_err(AtomicVoxelRegistryError::Reference)?;
                let id = AtomicVoxelId(declaration.id);
                if let Some(existing) = definitions.get(&id) {
                    return Err(AtomicVoxelRegistryError::DuplicateId {
                        id,
                        first: existing.name.clone(),
                        second: name,
                    });
                }
                definitions.insert(id, declaration.definition(name.clone()));
                ids_by_name.insert(name, id);
            }
            for (slot, reference) in registry.slots {
                if !valid_slot(&slot) {
                    return Err(AtomicVoxelRegistryError::InvalidSlot(slot));
                }
                // A standalone base registry has no Mod dependency graph to traverse.
                if mods.mod_by_id(&config.owner).is_none() && !valid_resource_local_name(&reference)
                {
                    return Err(AtomicVoxelRegistryError::Reference(
                        ResourceReferenceError::InvalidReference(reference),
                    ));
                }
                let name = mods
                    .resolve_resource_reference(&config.owner, &local_names, &reference)
                    .map_err(AtomicVoxelRegistryError::Reference)?;
                candidates.entry(slot).or_default().push(ResourceCandidate {
                    owner: config.owner.clone(),
                    priority: config.priority,
                    value: name,
                });
            }
        }

        let mut slots = BTreeMap::new();
        for (slot, candidates) in candidates {
            let selected = resolve_candidates(candidates).expect("a slot group is non-empty");
            let selected_id = ids_by_name.get(&selected.value);
            let id = selected_id
                .copied()
                .ok_or_else(|| AtomicVoxelRegistryError::UnknownResource(selected.value.clone()))?;
            slots.insert(slot, id);
        }
        for required in [DEFAULT_PLACED_VOXEL_SLOT, GENERATED_SOLID_VOXEL_SLOT] {
            if !slots.contains_key(required) {
                return Err(AtomicVoxelRegistryError::MissingRequiredSlot(required));
            }
        }
        let placed = slots[DEFAULT_PLACED_VOXEL_SLOT];
        if !definitions[&placed].placeable {
            return Err(AtomicVoxelRegistryError::DefaultVoxelNotPlaceable(
                definitions[&placed].name.clone(),
            ));
        }

        Ok(Self {
            definitions,
            ids_by_name,
            slots,
            profiles: BTreeMap::new(),
        })
    }

    /// Embedders without a deployed asset directory use the intrinsic debug voxel.
    pub fn builtin() -> Self {
        let base = RegistrySource::embedded().expect("invalid bundled slots");
        Self::resolve(&LoadedMods::default(), [base]).expect("invalid bundled voxel registry")
    }

    /// Borrows the definition for a registered nonempty ID.
    ///
    /// Returns `None` for empty space and unknown IDs.
    pub fn definition(&self, id: AtomicVoxelId) -> Option<&GlobalAtomicVoxelData> {
        self.definitions.get(&id)
    }

    /// Resolves a traceable resource name to its compact ID.
    pub fn id(&self, name: &ResourceName) -> Option<AtomicVoxelId> {
        self.ids_by_name.get(name).copied()
    }

    /// Unqualified structure references belong to the base namespace. Never
    /// resolve a short name by whichever Mod happened to load first.
    pub fn resolve_voxel_name(&self, reference: &str) -> Result<AtomicVoxelId, String> {
        let (owner, local) = match reference.rsplit_once('.') {
            Some((owner, local)) => (
                roundo_infrastructure::mod_manager::parse_mod_id(owner)
                    .map_err(|e| e.to_string())?,
                local,
            ),
            None => (base_owner(), reference),
        };
        let name = ResourceName::new(owner, local).map_err(|e| e.to_string())?;
        self.id(&name)
            .ok_or_else(|| format!("unknown voxel `{reference}`"))
    }

    /// Resolves the winning resource selected for a slot.
    pub fn slot(&self, slot: &str) -> Option<AtomicVoxelId> {
        self.slots.get(slot).copied()
    }

    /// Returns the validated nonempty voxel selected for default placement.
    pub fn default_placed_voxel(&self) -> AtomicVoxelId {
        self.slots[DEFAULT_PLACED_VOXEL_SLOT]
    }

    /// Current generators emit binary material IDs: zero is empty and every
    /// non-zero value means the selected generated-solid voxel resource.
    pub fn generated_voxel(&self, material_id: u16) -> AtomicVoxelId {
        if material_id == 0 {
            EMPTY_VOXEL_ID
        } else {
            self.slots[GENERATED_SOLID_VOXEL_SLOT]
        }
    }

    pub fn entries(&self) -> impl Iterator<Item = (AtomicVoxelId, &GlobalAtomicVoxelData)> {
        self.definitions.iter().map(|(&id, voxel)| (id, voxel))
    }

    /// Check every active provider before any voxel can enter a world chunk.
    pub fn validate_world(&self) -> Result<(), String> {
        for voxel in self.definitions.values() {
            voxel.resolved_collider()?;
        }
        Ok(())
    }

    /// Returns whether `id` names a registered placeable voxel.
    ///
    /// Empty space and unknown IDs are not placeable.
    pub fn permits_placement(&self, id: AtomicVoxelId) -> bool {
        self.definition(id)
            .is_some_and(|definition| definition.placeable)
    }
}

impl Default for AtomicVoxelRegistry {
    fn default() -> Self {
        Self::builtin()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegistryFile {
    #[serde(default, rename = "resource")]
    resources: Vec<RegistryVoxel>,
    #[serde(default)]
    slots: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct RegistryVoxel {
    name: String,
    id: u32,
    #[serde(default)]
    placeable: bool,
    models: Vec<String>,
    procedure_generator: String,
    collider_model: String,
}

impl Default for RegistryVoxel {
    fn default() -> Self {
        Self {
            name: DEBUG_VOXEL.into(),
            id: SOLID_VOXEL_ID.0,
            placeable: true,
            models: vec![UNIT_CUBE_MODEL.into()],
            procedure_generator: DEBUG_VOXEL.into(),
            collider_model: String::new(),
        }
    }
}

impl RegistryVoxel {
    fn definition(&self, name: ResourceName) -> GlobalAtomicVoxelData {
        GlobalAtomicVoxelData {
            name,
            placeable: self.placeable,
            models: self.models.clone(),
            procedure_generator: (!self.procedure_generator.is_empty())
                .then(|| self.procedure_generator.clone()),
            collider_model: (!self.collider_model.is_empty()).then(|| self.collider_model.clone()),
        }
    }

    fn validate(&self, owner: &ModId, path: &Path) -> Result<(), AtomicVoxelRegistryError> {
        let invalid = |message: &str| {
            AtomicVoxelRegistryError::InvalidRegistry(
                path.to_owned(),
                format!("{owner}.{}: {message}", self.name),
            )
        };
        if (self.name == DEBUG_VOXEL || self.id == SOLID_VOXEL_ID.0)
            && (self.name != DEBUG_VOXEL || self.id != SOLID_VOXEL_ID.0 || *owner != base_owner())
        {
            return Err(invalid(
                "reserved debug_voxel identity cannot be reassigned",
            ));
        }
        if self.models.is_empty() || self.models.iter().any(|id| id.trim().is_empty()) {
            return Err(invalid("models requires one or more nonblank model IDs"));
        }
        if self.procedure_generator.trim() != self.procedure_generator
            || self.collider_model.trim() != self.collider_model
            || self.models.iter().any(|id| id.trim() != id)
        {
            return Err(invalid(
                "model and generator IDs cannot have surrounding whitespace",
            ));
        }
        Ok(())
    }
}

fn valid_slot(slot: &str) -> bool {
    let mut parts = slot.split('.');
    matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None)
        if valid_resource_local_name(a) && valid_resource_local_name(b))
}

/// Failure encountered before an atomic voxel registry can be published.
#[derive(Debug)]
pub enum AtomicVoxelRegistryError {
    InvalidRegistry(PathBuf, String),
    InvalidLocalName {
        owner: ModId,
        name: String,
    },
    ReservedEmptyId {
        owner: ModId,
        name: String,
    },
    DuplicateId {
        id: AtomicVoxelId,
        first: ResourceName,
        second: ResourceName,
    },
    InvalidSlot(String),
    MissingRequiredSlot(&'static str),
    UnknownResource(ResourceName),
    DefaultVoxelNotPlaceable(ResourceName),
    Reference(ResourceReferenceError),
}

impl fmt::Display for AtomicVoxelRegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRegistry(path, error) => {
                write!(f, "invalid voxel registry {}: {error}", path.display())
            }
            Self::InvalidLocalName { owner, name } => {
                write!(
                    f,
                    "invalid or duplicate voxel resource `{name}` in `{owner}`"
                )
            }
            Self::ReservedEmptyId { owner, name } => write!(
                f,
                "voxel resource `{owner}.{name}` uses reserved empty voxel ID 0"
            ),
            Self::DuplicateId { id, first, second } => write!(
                f,
                "voxel ID {} is declared by both `{first}` and `{second}`",
                id.0
            ),
            Self::InvalidSlot(slot) => write!(f, "invalid voxel slot `{slot}`"),
            Self::MissingRequiredSlot(slot) => {
                write!(f, "missing required voxel slot `{slot}`")
            }
            Self::UnknownResource(name) => write!(f, "unknown voxel resource `{name}`"),
            Self::DefaultVoxelNotPlaceable(name) => {
                write!(f, "default placed voxel `{name}` is not placeable")
            }
            Self::Reference(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for AtomicVoxelRegistryError {}
