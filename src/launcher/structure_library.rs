//! Plain-text occupancy assets. The source workspace, not deployed assets, owns these files.

use roundo_infrastructure::toolbox::fs::replace_text_file;
use roundo_space::{SpaceBounds, SpaceError};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const VERSION: i64 = 1;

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

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StructureText {
    version: i64,
    edge_length: i64,
    occupied: Vec<[i64; 3]>,
}

pub(super) struct StructureDraft {
    pub(super) name: StructureName,
    pub(super) bounds: SpaceBounds,
    occupied: BTreeSet<[i64; 3]>,
    source: Option<String>,
    pub(super) dirty: bool,
}

impl StructureDraft {
    pub(super) fn occupied_positions(&self) -> impl Iterator<Item = [i64; 3]> + '_ {
        self.occupied.iter().copied()
    }

    pub(super) fn occupied(&self, position: [i64; 3]) -> bool {
        self.occupied.contains(&position)
    }

    pub(super) fn toggle(&mut self, position: [i64; 3]) -> Result<(), SpaceError> {
        self.bounds.validate(&position)?;
        if !self.occupied.remove(&position) {
            self.occupied.insert(position);
        }
        self.dirty = true;
        Ok(())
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

    pub(super) fn list(&self) -> Result<Vec<StructureName>, String> {
        if !is_directory(&self.0)? {
            return Ok(Vec::new());
        }
        let entries = fs::read_dir(&self.0).map_err(|error| at_path(&self.0, error))?;
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| at_path(&self.0, error))?;
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "toml") {
                continue;
            }
            let name = path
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
            names.push(StructureName::parse(name).map_err(|error| at_path(&path, error))?);
        }
        names.sort_unstable();
        Ok(names)
    }

    pub(super) fn new_draft(
        &self,
        name: StructureName,
        edge_length: i64,
    ) -> Result<StructureDraft, String> {
        let bounds = SpaceBounds::new(3, edge_length).map_err(|error| error.to_string())?;
        let path = self.path(&name);
        if is_directory(&self.0)? && file_exists(&path)? {
            return Err(at_path(&path, "structure already exists"));
        }
        Ok(StructureDraft {
            name,
            bounds,
            occupied: BTreeSet::new(),
            source: None,
            dirty: true,
        })
    }

    pub(super) fn load(&self, name: StructureName) -> Result<StructureDraft, String> {
        let path = self.path(&name);
        if !is_directory(&self.0)? || !file_exists(&path)? {
            return Err(at_path(&path, "structure does not exist"));
        }
        let source = fs::read_to_string(&path).map_err(|error| at_path(&path, error))?;
        let text: StructureText = toml::from_str(&source).map_err(|error| at_path(&path, error))?;
        if text.version != VERSION {
            return Err(at_path(
                &path,
                format!("unsupported version {}", text.version),
            ));
        }
        let bounds =
            SpaceBounds::new(3, text.edge_length).map_err(|error| at_path(&path, error))?;
        let mut occupied = BTreeSet::new();
        for position in text.occupied {
            bounds
                .validate(&position)
                .map_err(|error| at_path(&path, format!("{position:?}: {error}")))?;
            if !occupied.insert(position) {
                return Err(at_path(&path, format!("duplicate voxel {position:?}")));
            }
        }
        Ok(StructureDraft {
            name,
            bounds,
            occupied,
            source: Some(source),
            dirty: false,
        })
    }

    pub(super) fn save(&self, draft: &mut StructureDraft) -> Result<(), String> {
        if !draft.dirty {
            return Ok(());
        }
        let path = self.path(&draft.name);
        let text = toml::to_string_pretty(&StructureText {
            version: VERSION,
            edge_length: draft.bounds.as_ref()[0],
            occupied: draft.occupied.iter().copied().collect(),
        })
        .map_err(|error| at_path(&path, error))?;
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
        if file_exists(&path)? != draft.source.is_some() {
            return Err(at_path(&path, "file changed on disk; reopen before saving"));
        }
        replace_text_file(&path, draft.source.as_deref(), &text)
            .map_err(|error| at_path(&path, error))?;
        draft.source = Some(text);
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
