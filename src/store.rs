//! Private JSON files: the sign-in and Claude Code's settings. Writes are
//! atomic and keep the file mode.

use std::fs::{self, DirBuilder};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;

use serde_json::{Map, Value};
use tempfile::TempPath;

use crate::error::{Error, FileAction};

/// Read a JSON file. A missing file reads as `None`.
pub fn load_json(path: &Path) -> Result<Option<Value>, Error> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(Error::file(FileAction::Read, path)(err)),
    };
    serde_json::from_slice(&bytes).map_err(|source| {
        let path = path.to_owned();
        Error::FileNotJson { path, source }
    })
}

/// The mode of an existing file, or `0600` for a new one.
#[cfg(unix)]
pub fn file_mode(path: &Path) -> u32 {
    fs::metadata(path)
        .map(|meta| meta.permissions().mode() & 0o777)
        .unwrap_or(0o600)
}

/// Windows has no Unix modes, so every file reads as `0600`.
#[cfg(not(unix))]
pub fn file_mode(path: &Path) -> u32 {
    let _ = path;
    0o600
}

/// Write `value` to `path` atomically with `mode`. Creates the folder as `0700`.
pub fn save_json(path: &Path, value: &Value, mode: u32) -> Result<(), Error> {
    // A symlink keeps pointing at its target: write the target, not the link.
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().expect("the path names a file");
    let mut dir_builder = DirBuilder::new();
    dir_builder.recursive(true);
    #[cfg(unix)]
    dir_builder.mode(0o700);
    dir_builder
        .create(dir)
        .map_err(Error::file(FileAction::Create, dir))?;
    let name = path.file_name().expect("the path names a file");
    let prefix = format!("{}.", name.to_string_lossy());
    // Removed on drop, so a failed save leaves no copy of the content behind.
    let mut tmp = tempfile::Builder::new()
        .prefix(&prefix)
        .suffix(".tmp")
        .tempfile_in(dir)
        .map_err(Error::file(FileAction::WriteIn, dir))?;
    tmp.write_all(format!("{value:#}\n").as_bytes())
        .map_err(Error::file(FileAction::Write, path))?;
    #[cfg(unix)]
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode))
        .map_err(Error::file(FileAction::SetMode, path))?;
    #[cfg(not(unix))]
    let _ = mode;
    // The content must be on disk before the rename, or a crash can leave an empty file.
    tmp.as_file()
        .sync_all()
        .map_err(Error::file(FileAction::Write, path))?;
    rename_into_place(tmp.into_temp_path(), path).map_err(Error::file(FileAction::Replace, path))
}

/// Rename `tmp` over `path`. On Windows, retry for up to 10 more tries, 50 ms apart:
/// another process may hold the file open. Returns the last error.
fn rename_into_place(mut tmp: TempPath, path: &Path) -> std::io::Result<()> {
    let retries = if cfg!(windows) { 10 } else { 0 };
    for _ in 0..retries {
        match tmp.persist(path) {
            Ok(()) => return Ok(()),
            Err(err) => tmp = err.path,
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    tmp.persist(path).map_err(|err| err.error)
}

/// Read Claude Code settings. A missing file is an empty object. Invalid JSON
/// is an error, so the file is never overwritten.
pub fn read_settings(path: &Path) -> Result<Map<String, Value>, Error> {
    match load_json(path)? {
        None => Ok(Map::new()),
        Some(Value::Object(map)) => Ok(map),
        _ => Err(Error::BadSettings {
            part: "the top level",
            kind: "an object",
        }),
    }
}
