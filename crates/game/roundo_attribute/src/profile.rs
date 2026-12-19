use crate::AttributeGraph;
use roundo_user_config::AssetProfiles;
use std::{collections::BTreeMap, fs, path::Path};

pub type AttributeProfiles = AssetProfiles<AttributeGraph>;

pub fn load_profiles(assets: &Path, saves: &Path) -> Result<AttributeProfiles, String> {
    let mut bundled = BTreeMap::new();
    for entry in fs::read_dir(assets).map_err(|e| format!("{}: {e}", assets.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", assets.display()))?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "toml") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty() && s.trim() == *s)
            .ok_or_else(|| format!("Invalid attribute profile name: {}", path.display()))?;
        let error = |message: String| format!("{}: {message}", path.display());
        if !entry
            .file_type()
            .map_err(|e| error(e.to_string()))?
            .is_file()
        {
            return Err(error("Expected a regular file".into()));
        }
        let source = fs::read_to_string(&path).map_err(|e| error(e.to_string()))?;
        let document: AttributeGraph = toml::from_str(&source).map_err(|e| error(e.to_string()))?;
        bundled.insert(name.to_owned(), document);
    }
    // Both bundled and private documents deserialize into validated graphs.
    // There is no separate target identity to check for a whole-graph profile.
    AssetProfiles::load(saves.to_owned(), "base", bundled, |_, _| Ok(()))
}
