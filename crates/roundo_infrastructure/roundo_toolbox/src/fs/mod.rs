//! Small synchronous filesystem helpers exposed through the legacy async API.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Writes UTF-8 using a sibling staging file. Cooperating writers share the
/// staging slot, and a write is rejected if the destination no longer has the
/// expected contents (`None` means it must not exist).
pub fn replace_text_file(path: &Path, expected: Option<&str>, content: &str) -> io::Result<()> {
    let mut staging_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing file name"))?
        .to_os_string();
    staging_name.push(".pending");
    let staging = path.with_file_name(staging_name);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staging)?;
    let result = (|| {
        let current = match fs::read_to_string(path) {
            Ok(content) => Some(content),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        if current.as_deref() != expected {
            return Err(io::Error::other(
                "file changed on disk; reload before saving",
            ));
        }
        file.write_all(content.as_bytes())?;
        file.sync_all()
    })();
    drop(file);
    let result = result.and_then(|()| fs::rename(&staging, path));
    if result.is_err() {
        let _ = fs::remove_file(&staging);
    }
    result
}

#[inline(always)]
/// Reports whether a path resolves to a regular file.
pub async fn exists_file(path: &PathBuf) -> bool {
    let open_result = File::open(path);
    open_result.is_ok()
}

#[inline(always)]
/// Returns the executable directory, falling back to the current directory.
pub fn get_exe_root_path() -> PathBuf {
    std::env::current_exe()
        .expect("current executable path must be available")
        .parent()
        .expect("current executable path must have a parent directory")
        .to_path_buf()
}

#[inline(always)]
/// Creates or truncates a file and writes the complete UTF-8 payload.
pub async fn write_all_to_file(file_path: &PathBuf, content: &str) -> io::Result<()> {
    let create_result = File::create(file_path);
    let mut file = create_result.map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot create file {}: {error}", file_path.display()),
        )
    })?;
    let write_result = file.write_all(content.as_bytes());
    write_result.map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot write file {}: {error}", file_path.display()),
        )
    })
}

#[inline(always)]
/// Creates a directory tree when it does not already exist.
pub async fn create_all_dirs(path: &PathBuf) -> io::Result<()> {
    let create_result = std::fs::create_dir_all(path);
    create_result.map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot create directory {}: {error}", path.display()),
        )
    })
}
