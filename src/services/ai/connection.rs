//! Opt-in Claude Code status line. Only the previous status line goes into Topbar's backup.
use crate::config;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

const BACKUP: &str = "claude-status-backup.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Unknown,
    Missing,
    Available,
    Custom(u64),
    Connected,
    Managed {
        restore: bool,
        revision: u64,
    },
    Failed,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Backup {
    path: PathBuf,
    previous: Option<Value>,
    installed: Value,
}

pub fn update(change: Option<Connection>) -> Connection {
    let path = super::home("CLAUDE_CONFIG_DIR", ".claude").join("settings.json");
    if !path.parent().is_some_and(Path::is_dir) {
        return Connection::Missing;
    }
    let run = || -> Result<Connection> {
        let command = command(&std::env::current_exe()?)?;
        let backup = config::load_json::<Option<Backup>>(BACKUP);
        apply(&path, &command, change, backup, |b| {
            config::save_json(BACKUP, b);
            ensure!(config::load_json::<Option<Backup>>(BACKUP).as_ref() == Some(b), "backup failed");
            Ok(())
        })
    };
    run().unwrap_or_else(|e| {
        crate::log!("Claude status line: {e}");
        Connection::Failed
    })
}

fn command(exe: &Path) -> Result<String> {
    let path = exe.to_str().context("invalid executable path")?.replace('\\', "/");
    ensure!(!path.contains(['$', '`', '%', '!', '"', '\r', '\n']), "unsupported shell characters in executable path");
    Ok(format!(r#""{path}" --claude-status"#))
}

fn inspect(line: Option<&Value>, command: &str, backup: Option<&Backup>) -> Connection {
    let Some(line) = line else { return Connection::Available };
    let mut hash = DefaultHasher::new();
    line.hash(&mut hash);
    if line["type"] == "command" && line["command"] == command {
        if let Some(b) = backup.filter(|b| b.installed == *line) {
            b.previous.hash(&mut hash);
            return Connection::Managed { restore: b.previous.is_some(), revision: hash.finish() };
        }
        return Connection::Connected;
    }
    Connection::Custom(hash.finish())
}

fn read(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(raw) => Ok(raw),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok("{}".into()),
        Err(e) => Err(e.into()),
    }
}

fn apply(path: &Path, command: &str, change: Option<Connection>, backup: Option<Backup>, save: impl FnOnce(&Backup) -> Result<()>) -> Result<Connection> {
    let raw = read(path)?;
    let settings: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
    let line = settings.as_object().context("expected settings object")?.get("statusLine");
    let backup = backup.filter(|b| b.path == path);
    let current = inspect(line, command, backup.as_ref());
    // The user may have changed status lines while the confirmation menu was open.
    if change != Some(current) {
        return Ok(current);
    }
    let (next, backup) = match current {
        Connection::Available | Connection::Custom(_) => {
            let installed = json!({"type": "command", "command": command});
            // Reconnecting after moving Topbar should still restore the original command.
            let previous = match backup {
                Some(old) if Some(&old.installed) == line => old.previous,
                _ => line.cloned(),
            };
            let b = Backup { path: path.to_owned(), previous, installed: installed.clone() };
            save(&b)?;
            (Some(installed), Some(b))
        }
        Connection::Managed { .. } => (backup.and_then(|b| b.previous), None),
        _ => return Ok(current),
    };
    let updated = edit(&raw, next.as_ref())?;
    let temp = path.with_file_name(format!("settings.topbar-{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
    let write = || -> Result<()> {
        file.write_all(updated.as_bytes())?;
        file.sync_all()?;
        drop(file);
        ensure!(read(path)? == raw, "settings changed");
        Ok(fs::rename(&temp, path)?)
    };
    if let Err(e) = write() {
        let _ = fs::remove_file(temp);
        return Err(e);
    }
    Ok(inspect(next.as_ref(), command, backup.as_ref()))
}

/// Keep the rest of settings.json byte-for-byte, including unrecognised settings and key order.
fn edit(raw: &str, next: Option<&Value>) -> Result<String> {
    let mut rest = raw.split_once('{').context("expected object")?.1.trim_start();
    let mut comma = None;
    let mut span = None;
    while !rest.starts_with('}') {
        let key_start = raw.len() - rest.len();
        let mut keys = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        let key = keys.next().context("missing key")??;
        rest = rest[keys.byte_offset()..].trim_start().strip_prefix(':').context("missing colon")?.trim_start();
        let start = raw.len() - rest.len();
        let mut values = serde_json::Deserializer::from_str(rest).into_iter::<serde::de::IgnoredAny>();
        values.next().context("missing value")??;
        let end = start + values.byte_offset();
        rest = raw[end..].trim_start();
        if key == "statusLine" {
            ensure!(span.is_none(), "duplicate status line");
            span = Some(if next.is_some() {
                start..end
            } else if let Some(prev) = comma {
                prev..end
            } else if rest.starts_with(',') {
                key_start..raw.len() - rest.len() + 1
            } else {
                key_start..end
            });
        }
        let Some(after) = rest.strip_prefix(',') else { break };
        comma = Some(raw.len() - rest.len());
        rest = after.trim_start();
    }
    let mut result = raw.to_owned();
    let value = next.map(serde_json::to_string).transpose()?.unwrap_or_default();
    if let Some(span) = span {
        result.replace_range(span, &value);
    } else if next.is_some() {
        let end = raw.trim_end().strip_suffix('}').context("expected object")?.trim_end();
        let comma = if end.ends_with('{') { "" } else { "," };
        result.insert_str(end.len(), &format!("{comma}\n  \"statusLine\": {value}"));
    }
    let checked: Value = serde_json::from_str(result.trim_start_matches('\u{feff}'))?;
    ensure!(checked.get("statusLine") == next, "status line change failed");
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::ai::tests::Dir;

    #[test]
    fn quotes_install_path() -> Result<()> {
        assert_eq!(command(Path::new(r"C:\Program Files\Topbar\topbar.exe"))?, r#""C:/Program Files/Topbar/topbar.exe" --claude-status"#);
        assert!(command(Path::new(r"C:\$test\topbar.exe")).is_err());
        Ok(())
    }

    #[test]
    fn add_and_remove_only_the_top_level_setting() -> Result<()> {
        let new = json!({"command":"topbar"});
        for raw in ["{}", "{\r\n}", r#"{"other": ["}", {"statusLine":true}], "number":1.00}"#] {
            let installed = edit(raw, Some(&new))?;
            assert_eq!(edit(&installed, None)?.split_whitespace().collect::<String>(), raw.split_whitespace().collect::<String>());
        }
        for raw in [r#"{"statusLine":{},"a":1}"#, r#"{"a":1,"statusLine":{},"b":2}"#, r#"{"a":1,"statusLine":{}}"#] {
            let mut expected: Value = serde_json::from_str(raw)?;
            expected.as_object_mut().unwrap().remove("statusLine");
            assert_eq!(serde_json::from_str::<Value>(&edit(raw, None)?)?, expected);
        }
        Ok(())
    }

    #[test]
    fn replace_and_restore_custom_status_line() -> Result<()> {
        let dir = Dir::new("connection");
        let p = dir.0.join("settings.json");
        let raw = r#"{"env": {"key": "a,\"b"}, "statusLine":{"command":"other","type":"command"}, "unrelated":true}"#;
        fs::write(&p, raw)?;
        let custom = apply(&p, "topbar", None, None, |_| unreachable!())?;
        assert!(matches!(custom, Connection::Custom(_)));
        assert_eq!(read(&p)?, raw);
        let mut backup = None;
        let connected = apply(&p, "topbar", Some(custom), None, |b| {
            backup = Some(b.clone());
            Ok(())
        })?;
        assert!(matches!(connected, Connection::Managed { restore: true, .. }));
        assert_eq!(read(&p)?, raw.replace("other", "topbar"));
        fs::write(&p, read(&p)?.replace("true", "false"))?;
        assert_eq!(apply(&p, "topbar", Some(connected), backup, |_| unreachable!())?, custom);
        assert_eq!(read(&p)?, raw.replace("true", "false"));
        Ok(())
    }

    #[test]
    fn refuses_stale_or_unsafe_changes() -> Result<()> {
        let dir = Dir::new("connection-errors");
        let p = dir.0.join("settings.json");
        let raw = r#"{"statusLine":{"command":"new"}}"#;
        fs::write(&p, raw)?;
        let now = apply(&p, "topbar", Some(Connection::Available), None, |_| unreachable!())?;
        assert!(matches!(now, Connection::Custom(_)));
        assert!(apply(&p, "topbar", Some(now), None, |_| anyhow::bail!("disk full")).is_err());
        assert_eq!(read(&p)?, raw);
        for bad in ["{", "[]", "null"] {
            fs::write(&p, bad)?;
            assert!(apply(&p, "topbar", Some(Connection::Available), None, |_| unreachable!()).is_err());
            assert_eq!(read(&p)?, bad);
        }
        Ok(())
    }
}
