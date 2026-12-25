//! Ship the same references used by developers, with their relative links and Cargo paths intact.
use super::*;
use ring::digest::{SHA256, digest};

const TRACKING: &str = "mod-docs.json";
type Versions = BTreeMap<String, String>;

macro_rules! bundle {
    ($($file:literal),* $(,)?) => {
        &[
            ("AGENTS.md", include_bytes!("../../../assets/mods-agents.md")),
            ("README.md", include_bytes!("../../../assets/mods-readme.md")),
            $((concat!("docs/",$file),include_bytes!(concat!("../../../",$file)))),*
        ]
    };
}

const FILES: &[(&str, &[u8])] = bundle![
    "MODS.md",
    "examples/mods/tasks.json",
    "examples/mods/vitals.json",
    "examples/mods/build.json",
    "examples/mods/build.data.json",
    "plugin-sdk/README.md",
    "plugin-sdk/Cargo.toml",
    "plugin-sdk/src/lib.rs",
    "plugin-sdk/new.ps1",
    "plugin-sdk/starter.rs",
    "examples/plugins/game_stats/Cargo.toml",
    "examples/plugins/game_stats/Cargo.lock",
    "examples/plugins/game_stats/src/lib.rs",
];

fn fingerprint(bytes: &[u8]) -> String {
    digest(&SHA256, bytes).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

// Only replace a file if it still matches the last copy supplied by Topbar.
fn provision(dir: &Path, versions: &mut Versions, name: &str, bytes: &[u8]) -> Result<bool> {
    let path = dir.join(name);
    let new = fingerprint(bytes);
    let exists = path.try_exists()?;
    if exists {
        let old = versions.get(name);
        if old == Some(&new) || !path.is_file() || path.metadata()?.len() > 1024 * 1024 {
            return Ok(false);
        }
        let current = fingerprint(&std::fs::read(&path)?);
        if current == new {
            versions.insert(name.into(), new);
            return Ok(true);
        }
        if old != Some(&current) {
            return Ok(false);
        }
    }
    install::publish(&path, exists, |f| Ok(f.write_all(bytes)?), |_| Ok(()))?;
    Ok(versions.insert(name.into(), new.clone()).as_ref() != Some(&new))
}

pub(super) fn sync(dir: &Path) {
    let mut versions: Versions = config::load_json(TRACKING);
    let mut changed = false;
    for &(name, bytes) in FILES {
        match provision(dir, &mut versions, name, bytes) {
            Ok(updated) => changed |= updated,
            Err(e) => crate::log!("mod docs {name}: {e:#}"),
        }
    }
    if changed {
        config::save_json(TRACKING, &versions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ships_agent_instructions_at_the_mods_root() {
        let instructions = FILES.iter().find(|(name, _)| *name == "AGENTS.md").unwrap().1;
        let text = std::str::from_utf8(instructions).unwrap();
        for command in ["--check-mod", "cargo test", "cargo build", "$bar sim", "--install-plugin"] {
            assert!(text.contains(command), "missing {command}");
        }
    }

    #[test]
    fn refreshes_stock_files_preserves_edits_and_restores_missing_files() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("topbar-guides-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let mut versions = Versions::new();
        let path = dir.join("README.md");
        std::fs::write(&path, "personal")?;
        assert!(!provision(&dir, &mut versions, "README.md", b"original")?);
        assert_eq!(std::fs::read_to_string(&path)?, "personal");
        std::fs::remove_file(&path)?;
        assert!(provision(&dir, &mut versions, "README.md", b"original")?);
        assert!(!provision(&dir, &mut versions, "README.md", b"original")?);
        assert!(provision(&dir, &mut versions, "README.md", b"updated")?);
        assert_eq!(std::fs::read_to_string(&path)?, "updated");
        std::fs::write(&path, "my notes")?;
        assert!(!provision(&dir, &mut versions, "README.md", b"next")?);
        assert_eq!(std::fs::read_to_string(&path)?, "my notes");
        std::fs::remove_file(&path)?;
        provision(&dir, &mut versions, "README.md", b"updated")?;
        assert_eq!(std::fs::read_to_string(&path)?, "updated");
        std::fs::remove_file(path)?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn all_relative_guide_links_resolve_inside_the_bundle() {
        let link = regex::Regex::new(r"\]\(([^)]+)\)").unwrap();
        for &(name, bytes) in FILES.iter().filter(|(name, _)| name.ends_with(".md")) {
            for c in link.captures_iter(std::str::from_utf8(bytes).unwrap()) {
                if c[1].starts_with("https://") {
                    continue;
                }
                let mut path = Path::new(name).parent().unwrap().to_path_buf();
                for part in c[1].split('/') {
                    if part == ".." {
                        assert!(path.pop());
                    } else {
                        path.push(part);
                    }
                }
                assert!(FILES.iter().any(|(f, _)| Path::new(f) == path), "{name} links to {}", &c[1]);
            }
        }
    }
}
