//! Deploys bundled assets, Mods, and configuration beside the launcher.

use std::{
    fs,
    io::{self, Write},
    path::Path,
};

const ASSETS_DIR: &str = "assets";
const ITEM_ID_CHECKPOINT: &str = "server/item-ids.toml";

fn main() {
    let workspace_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let assets = workspace_dir.join(ASSETS_DIR);
    let mods = workspace_dir.join("mods");
    let config = workspace_dir.join("config");
    for source in [&assets, &mods, &config] {
        println!("cargo:rerun-if-changed={}", source.display());
    }

    let out_dir = std::env::var_os("OUT_DIR").expect("OUT_DIR is unavailable");
    // In the workspace's Cargo layout, intermediate build output is under
    // the executable's profile directory, in `build/<package output>/out`.
    let profile = Path::new(&out_dir)
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == "build"))
        .and_then(Path::parent)
        .expect("Cargo profile output directory is unavailable");

    deploy_assets(&assets, &profile.join(ASSETS_DIR))
        .expect("failed to deploy assets beside the launcher executable");
    copy_mods(&mods, &profile.join("mods"))
        .expect("failed to deploy Mods beside the launcher executable");
    deploy_config(&config, &profile.join("config"))
        .expect("failed to deploy categorized configuration beside the launcher executable");
}

fn deploy_config(source: &Path, destination: &Path) -> io::Result<()> {
    let seed = source.join(ITEM_ID_CHECKPOINT);
    copy_directory_contents(source, destination, Some(&seed))?;
    // A rebuild must never reissue IDs reserved by a previous run.
    let path = destination.join(ITEM_ID_CHECKPOINT);
    let contents = fs::read(seed)?;
    match fs::File::create_new(&path) {
        Ok(mut file) => {
            let result = file.write_all(&contents).and_then(|()| file.sync_all());
            drop(file);
            if result.is_err() {
                let _ = fs::remove_file(&path);
            }
            result
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

fn deploy_assets(source: &Path, destination: &Path) -> io::Result<()> {
    let staging = destination.with_file_name(".roundo-assets.deploy");
    fs::create_dir(&staging)?;
    // Copy first so a failed copy leaves the previous assets intact.
    let dev = source.join("dev");
    let result = copy_directory_contents(source, &staging, Some(&dev)).and_then(|()| {
        match fs::remove_dir_all(destination) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        fs::rename(&staging, destination)
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn copy_mods(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let destination_path = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_mods(&source_path, &destination_path)?;
        } else {
            fs::copy(source_path, destination_path)?;
        }
    }
    Ok(())
}

fn copy_directory_contents(
    source: &Path,
    destination: &Path,
    excluded_path: Option<&Path>,
) -> io::Result<()> {
    let entries = fs::read_dir(source)?;
    fs::create_dir_all(destination)?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if excluded_path == Some(path.as_path()) {
            continue;
        }
        let target = destination.join(entry.file_name());
        if file_type.is_dir() {
            copy_directory_contents(&path, &target, excluded_path)?;
        } else if file_type.is_file() {
            fs::copy(&path, target)?;
        } else {
            return Err(io::Error::other(format!(
                "unsupported bundled file entry: {}",
                path.display()
            )));
        }
    }
    Ok(())
}
