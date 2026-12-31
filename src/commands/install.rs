//! Copies the binary into `~/.fideslayer` and edits Claude Code's settings.
//! Only the hook entry this tool owns is added or removed.

use std::fs::{self, DirBuilder};
use std::io;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::config::Config;
use crate::error::{Error, Warning, line};
use crate::http;
use crate::store;

/// The subcommand the hook runs. Its arguments are fixed by this crate.
const HOOK_ARGS: &str = "merge check";
/// Bash commands, and MCP tools that merge a pull request.
const MATCHER: &str = "Bash|Monitor|mcp__.*(merge_pull_request|enable_pr_auto_merge)";

/// Copy `exe` into place and add one `PreToolUse` entry for it, replacing any older entry of ours.
/// Returns the settings file that changed.
pub fn install(config: &Config, exe: &Path) -> Result<PathBuf, Error> {
    let dst = config.binary_path();
    if fs::canonicalize(exe).ok() != fs::canonicalize(&dst).ok() {
        let mut dir_builder = DirBuilder::new();
        dir_builder.recursive(true);
        #[cfg(unix)]
        dir_builder.mode(0o700);
        dir_builder
            .create(&config.state_dir)
            .map_err(Error::file("create", &config.state_dir))?;
        let tmp = config
            .state_dir
            .join(format!("fideslayer.{}.tmp", std::process::id()));
        fs::copy(exe, &tmp).map_err(Error::file("write", &tmp))?;
        replace_binary(&tmp, &dst)?;
    }
    #[cfg(unix)]
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o755))
        .map_err(Error::file("set the mode of", &dst))?;

    let path = config.settings_path();
    let mut settings = store::read_settings(&path)?;
    let entry = json!({
        "matcher": MATCHER,
        "hooks": [{ "type": "command", "command": format!("\"{}\" {HOOK_ARGS}", hook_path(&dst)) }],
    });
    let mut pre = without_ours(pre_tool_use(&settings)?);
    pre.push(entry);
    set_pre_tool_use(&mut settings, pre)?;
    store::save_json(&path, &Value::Object(settings), store::file_mode(&path))?;
    Ok(path)
}

/// Put `tmp` at `dst`. Unix renames over the target. Windows cannot overwrite or
/// delete a running `.exe`, but it can rename one, so the old file moves aside first.
fn replace_binary(tmp: &Path, dst: &Path) -> Result<(), Error> {
    if !cfg!(windows) {
        // Rename over the target: an overwrite in place keeps the old signature on macOS.
        fs::rename(tmp, dst).map_err(Error::file("replace", dst))?;
        return Ok(());
    }
    let mut old = dst.as_os_str().to_owned();
    old.push(".old");
    let old = PathBuf::from(old);
    remove_old(&old);
    let moved = dst.exists();
    if moved {
        fs::rename(dst, &old).map_err(Error::file("replace", dst))?;
    }
    if let Err(source) = fs::rename(tmp, dst) {
        if moved && let Err(restore) = fs::rename(&old, dst) {
            return Err(Error::OldProgram {
                old,
                dst: dst.to_owned(),
                restore,
                source,
            });
        }
        return Err(Error::file("replace", dst)(source));
    }
    remove_old(&old);
    Ok(())
}

/// Windows keeps a running program locked, so a failed removal only warns.
fn remove_old(old: &Path) {
    if let Err(err) = fs::remove_file(old)
        && err.kind() != io::ErrorKind::NotFound
    {
        eprintln!(
            "{}",
            line(http::report(Warning::OldRemove {
                path: old.to_owned(),
                err,
            }))
        );
    }
}

/// The binary path as the hook command writes it. Windows uses forward slashes.
fn hook_path(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text
    }
}

/// Remove only this tool's hook entries. Returns the settings file, or `None`
/// when no settings file exists.
pub fn uninstall(config: &Config) -> Result<Option<PathBuf>, Error> {
    let path = config.settings_path();
    if !path.exists() {
        return Ok(None);
    }
    let mut settings = store::read_settings(&path)?;
    if settings
        .get("hooks")
        .and_then(|h| h.get("PreToolUse"))
        .is_some()
    {
        let pre = without_ours(pre_tool_use(&settings)?);
        set_pre_tool_use(&mut settings, pre)?;
    }
    store::save_json(&path, &Value::Object(settings), store::file_mode(&path))?;
    Ok(Some(path))
}

fn pre_tool_use(settings: &Map<String, Value>) -> Result<Vec<Value>, Error> {
    match settings.get("hooks").and_then(|h| h.get("PreToolUse")) {
        None => Ok(Vec::new()),
        Some(Value::Array(list)) => Ok(list.clone()),
        Some(_) => Err(Error::BadSettings {
            part: "hooks.PreToolUse",
            kind: "a list",
        }),
    }
}

fn set_pre_tool_use(settings: &mut Map<String, Value>, pre: Vec<Value>) -> Result<(), Error> {
    let hooks = settings.entry("hooks").or_insert_with(|| json!({}));
    let Some(map) = hooks.as_object_mut() else {
        return Err(Error::BadSettings {
            part: "hooks",
            kind: "an object",
        });
    };
    map.insert("PreToolUse".to_owned(), Value::Array(pre));
    Ok(())
}

/// Our commands: the current binary (`.../.fideslayer/fideslayer merge check`),
/// and the older merge-hook binary and Python script.
fn is_ours(hook: &Value) -> bool {
    hook.get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| {
            c.contains("fideslayer/merge-hook")
                || c.contains(&format!(
                    "fideslayer{}\" {HOOK_ARGS}",
                    std::env::consts::EXE_SUFFIX
                ))
        })
}

/// Drop our hooks from each matcher entry. An entry left with no hooks is dropped.
/// An entry that had no hooks, or an empty list, is kept as it was.
fn without_ours(entries: Vec<Value>) -> Vec<Value> {
    let mut kept = Vec::new();
    for entry in entries {
        let Some(inner) = entry.get("hooks").and_then(Value::as_array).cloned() else {
            kept.push(entry);
            continue;
        };
        let left: Vec<Value> = inner.iter().filter(|h| !is_ours(h)).cloned().collect();
        if !left.is_empty() || inner.is_empty() {
            let mut entry = entry;
            entry["hooks"] = Value::Array(left);
            kept.push(entry);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_program_error_names_both_paths() {
        let err = Error::OldProgram {
            old: "fideslayer.exe.old".into(),
            dst: "fideslayer.exe".into(),
            restore: io::Error::other("busy"),
            source: io::Error::other("busy"),
        };
        let text = crate::http::report(err);
        assert!(
            text.contains("fideslayer.exe.old") && text.contains("rename"),
            "{text}"
        );
        assert!(text.contains("(trace code: "), "{text}");
    }
}
