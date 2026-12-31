//! Brings the data of the program under its old name, `tabterm`, into xTemir:
//! sessions, settings, plugins and the rest of the old config folder.

use std::fs;
use std::path::{Path, PathBuf};

use crate::config::{Loaded, Store};

/// Files that are never copied: temporary and lock leftovers.
fn skipped(name: &str) -> bool {
    name.ends_with(".tmp") || name.ends_with(".lock")
}

/// The config folder of the old name, if it exists and is not the current one.
pub fn old_dir(current_sessions: &Path) -> Option<PathBuf> {
    let old = directories::ProjectDirs::from("", "", "tabterm")?
        .config_dir()
        .to_path_buf();
    let current = current_sessions.parent()?;
    (old.is_dir() && old != current).then_some(old)
}

/// Every file under `dir` as a path relative to it.
fn files(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            files(&path, base, out);
        } else if kind.is_file()
            && !skipped(&entry.file_name().to_string_lossy())
            && let Ok(rel) = path.strip_prefix(base)
        {
            out.push(rel.to_path_buf());
        }
    }
}

/// What importing would do: the files of the old folder (without the sessions
/// file, which is merged) and which of them already exist in the new one.
pub struct Plan {
    pub old: PathBuf,
    pub files: Vec<PathBuf>,
    pub existing: Vec<PathBuf>,
}

pub fn plan(old: &Path, new_dir: &Path) -> Plan {
    let mut all = Vec::new();
    files(old, old, &mut all);
    all.retain(|f| f != Path::new("sessions.json"));
    let existing = all
        .iter()
        .filter(|f| new_dir.join(f).exists())
        .cloned()
        .collect();
    Plan {
        old: old.to_path_buf(),
        files: all,
        existing,
    }
}

pub struct Report {
    pub sessions: usize,
    pub copied: usize,
    pub overwritten: usize,
    pub kept: usize,
    /// Gateways and proxies added from the old settings.
    pub servers: usize,
    /// The old sessions file is encrypted, so its sessions were not read.
    pub locked: bool,
}

/// Merges the old sessions into `store` (a session with the same folder and
/// name is kept as it is) and copies the other files. Existing files are
/// replaced only when `overwrite` is set.
pub fn run(
    plan: &Plan,
    sessions_path: &Path,
    store: &mut Store,
    overwrite: bool,
) -> std::io::Result<Report> {
    let new_dir = sessions_path.parent().unwrap_or(Path::new("."));
    let mut report = Report {
        sessions: 0,
        copied: 0,
        overwritten: 0,
        kept: 0,
        servers: 0,
        locked: false,
    };
    for rel in &plan.files {
        let to = new_dir.join(rel);
        let exists = to.exists();
        if exists && !overwrite {
            report.kept += 1;
            continue;
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(plan.old.join(rel), &to)?;
        if exists {
            report.overwritten += 1;
        } else {
            report.copied += 1;
        }
    }
    match Store::load(&plan.old.join("sessions.json")) {
        Ok(Loaded::Plain(old)) => {
            for s in old.sessions {
                let same = store
                    .sessions
                    .iter()
                    .any(|e| e.name == s.name && e.folder == s.folder);
                if same && !overwrite {
                    continue;
                }
                if same {
                    store
                        .sessions
                        .retain(|e| !(e.name == s.name && e.folder == s.folder));
                }
                store.sessions.push(s);
                report.sessions += 1;
            }
            for f in old.folders {
                if !store.folders.contains(&f) {
                    store.folders.push(f);
                }
            }
            for (k, v) in old.icons {
                store.icons.entry(k).or_insert(v);
            }
            for (k, v) in old.group_styles {
                store.group_styles.entry(k).or_insert(v);
            }
        }
        Ok(Loaded::Locked(_)) => report.locked = true,
        Err(_) => {}
    }
    // Gateways (KronPAM, ...) and proxies of the old settings that are missing
    // from the current ones are added; nothing is removed.
    let new_settings = crate::settings::Settings::path_for(sessions_path);
    let old_settings = plan.old.join("settings.json");
    if old_settings.is_file() {
        let mut current = crate::settings::Settings::load(&new_settings);
        let added = crate::recover::merge_settings(
            &crate::settings::Settings::load(&old_settings),
            &mut current,
        );
        if added > 0 {
            current
                .save(&new_settings)
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            report.servers = added;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_files_are_kept_unless_overwriting() {
        let root = std::env::temp_dir().join(format!("xtemir-old-{}", std::process::id()));
        let (old, new) = (root.join("old"), root.join("new"));
        fs::create_dir_all(old.join("plugins")).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join("settings.json"), "old").unwrap();
        fs::write(old.join("plugins/a.toml"), "p").unwrap();
        fs::write(old.join("x.tmp"), "t").unwrap();
        fs::write(new.join("settings.json"), "new").unwrap();
        let p = plan(&old, &new);
        assert_eq!(p.files.len(), 2);
        assert_eq!(p.existing, vec![PathBuf::from("settings.json")]);
        let mut store = Store::default();
        let r = run(&p, &new.join("sessions.json"), &mut store, false).unwrap();
        assert_eq!((r.copied, r.kept), (1, 1));
        assert_eq!(
            fs::read_to_string(new.join("settings.json")).unwrap(),
            "new"
        );
        let r = run(&p, &new.join("sessions.json"), &mut store, true).unwrap();
        assert_eq!(r.overwritten, 2);
        assert_eq!(
            fs::read_to_string(new.join("settings.json")).unwrap(),
            "old"
        );
        let _ = fs::remove_dir_all(root);
    }
}
