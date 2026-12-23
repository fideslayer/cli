//! Private JSON files: the sign-in and Claude Code's settings. Writes are
//! atomic and keep the file mode.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

/// Read a JSON file. A missing or invalid file reads as `None`.
pub fn load_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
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
pub fn save_json(path: &Path, value: &Value, mode: u32) -> Result<()> {
    // A symlink keeps pointing at its target: write the target, not the link.
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().context("path has no folder")?;
    let mut dir_builder = DirBuilder::new();
    dir_builder.recursive(true);
    #[cfg(unix)]
    dir_builder.mode(0o700);
    dir_builder.create(dir)?;
    let name = path.file_name().context("path has no file name")?;
    // Unique per process and call, so two writers never share a temp file.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let tmp = path.with_file_name(format!(
        "{}.{}.{nonce}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(mode);
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = options.open(&tmp)?;
    file.write_all(format!("{}\n", serde_json::to_string_pretty(value)?).as_bytes())?;
    drop(file);
    #[cfg(unix)]
    fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
    rename_into_place(&tmp, path)?;
    Ok(())
}

/// Rename `tmp` over `path`. On Windows, retry for up to 10 more tries, 50 ms apart:
/// another process may hold the file open. Returns the last error.
fn rename_into_place(tmp: &Path, path: &Path) -> std::io::Result<()> {
    let retries = if cfg!(windows) { 10 } else { 0 };
    let mut result = fs::rename(tmp, path);
    for _ in 0..retries {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        result = fs::rename(tmp, path);
    }
    result
}

/// Read Claude Code settings. A missing file is an empty object. Invalid JSON
/// is an error, so the file is never overwritten.
pub fn read_settings(path: &Path) -> Result<Map<String, Value>> {
    if !path.exists() {
        return Ok(Map::new());
    }
    match load_json(path) {
        Some(Value::Object(map)) => Ok(map),
        _ => bail!(
            "{} is not a valid JSON object; fix it, then install again",
            path.display()
        ),
    }
}
