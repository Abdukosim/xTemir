//! Finds sessions files left behind in other places (the old `tabterm`
//! folder, the default folder after a move, backups) so that hosts do not
//! stay hidden when the configuration path changes.

use std::fs;
use std::path::{Path, PathBuf};

use crate::config::{Loaded, Store};
use crate::settings::Settings;

/// A sessions file somewhere else that holds hosts.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub path: PathBuf,
    pub sessions: usize,
    /// Gateways and proxies (KronPAM etc.) of the settings next to it that
    /// the current settings lack; filled by `only_new`.
    pub servers: usize,
}

fn same(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// How many sessions a plain sessions file holds; `None` if it is missing,
/// unreadable or encrypted.
pub fn count(path: &Path) -> Option<usize> {
    match Store::load(path) {
        Ok(Loaded::Plain(store)) if path.exists() => Some(store.sessions.len()),
        _ => None,
    }
}

/// The files of one config folder that may hold sessions: the file itself, its
/// `.bak` and the backups made by Change… (`xtemir-backup-*`).
fn files_in(dir: &Path, out: &mut Vec<PathBuf>) {
    out.push(dir.join("sessions.json"));
    out.push(dir.join("sessions.json.bak"));
    if let Ok(entries) = fs::read_dir(dir) {
        let mut backups: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("xtemir-backup-")
            })
            .map(|e| e.path().join("sessions.json"))
            .collect();
        backups.sort();
        out.extend(backups);
    }
}

/// Plain sessions files with hosts in `dirs` and next to `current`, other than
/// `current` itself. The biggest come first.
pub fn find(current: &Path, dirs: &[PathBuf]) -> Vec<Candidate> {
    let mut files = Vec::new();
    if let Some(dir) = current.parent() {
        files_in(dir, &mut files);
    }
    for dir in dirs {
        files_in(dir, &mut files);
    }
    let mut found: Vec<Candidate> = Vec::new();
    for path in files {
        if same(&path, current) || found.iter().any(|c| same(&c.path, &path)) {
            continue;
        }
        if let Some(sessions) = count(&path).filter(|n| *n > 0) {
            found.push(Candidate {
                path,
                sessions,
                servers: 0,
            });
        }
    }
    found.sort_by_key(|c| std::cmp::Reverse(c.sessions));
    found
}

/// The folders worth looking in: the old `tabterm` one and the default one.
pub fn default_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = Store::default_dir() {
        dirs.push(dir);
    }
    if let Some(old) = directories::ProjectDirs::from("", "", "tabterm") {
        dirs.push(old.config_dir().to_path_buf());
    }
    dirs
}

/// Adds the gateways and proxies of `old` that `new` lacks (same name counts
/// as the same one); nothing is removed or replaced. Returns how many.
pub fn merge_settings(old: &Settings, new: &mut Settings) -> usize {
    let mut added = 0;
    for g in &old.gateways {
        if !new.gateways.iter().any(|e| e.name == g.name) {
            new.gateways.push(g.clone());
            added += 1;
        }
    }
    for p in &old.proxies {
        if !new.proxies.iter().any(|e| e.name == p.name) {
            new.proxies.push(p.clone());
            added += 1;
        }
    }
    added
}

/// For a store that already has hosts: the candidates of `find` reduced to
/// what is new (sessions missing from `store`, gateways and proxies missing
/// from `settings`); those with nothing new are dropped.
pub fn only_new(found: Vec<Candidate>, store: &Store, settings: &Settings) -> Vec<Candidate> {
    let mut out = Vec::new();
    for mut c in found {
        if let Ok(Loaded::Plain(old)) = Store::load(&c.path) {
            c.sessions = old
                .sessions
                .iter()
                .filter(|s| {
                    !store
                        .sessions
                        .iter()
                        .any(|e| e.name == s.name && e.folder == s.folder)
                })
                .count();
        }
        let mut probe = settings.clone();
        c.servers = merge_settings(&Settings::load(&Settings::path_for(&c.path)), &mut probe);
        if c.sessions > 0 || c.servers > 0 {
            out.push(c);
        }
    }
    out
}

/// Adds the sessions and folders of `from` that `store` does not have yet
/// (same folder and name counts as the same). Returns how many were added.
pub fn merge(from: &Path, store: &mut Store) -> anyhow::Result<usize> {
    let Loaded::Plain(old) = Store::load(from)? else {
        anyhow::bail!("the file is protected by a master password");
    };
    let mut added = 0;
    for s in old.sessions {
        if !store
            .sessions
            .iter()
            .any(|e| e.name == s.name && e.folder == s.folder)
        {
            store.sessions.push(s);
            added += 1;
        }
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
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, names: &[&str]) {
        let sessions: Vec<_> = names
            .iter()
            .map(|n| serde_json::json!({ "name": n, "host": "h" }))
            .collect();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            serde_json::json!({ "sessions": sessions }).to_string(),
        )
        .unwrap();
    }

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xtemir-recover-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn finds_old_folder_and_backups_but_not_current() {
        let root = temp("find");
        let current = root.join("new/sessions.json");
        write(&current, &[]);
        write(&root.join("tabterm/sessions.json"), &["a", "b", "c"]);
        write(&root.join("new/sessions.json.bak"), &["a"]);
        write(&root.join("new/xtemir-backup-1/sessions.json"), &["a", "b"]);
        write(&root.join("empty/sessions.json"), &[]);
        let found = find(
            &current,
            &[
                root.join("tabterm"),
                root.join("empty"),
                root.join("missing"),
            ],
        );
        let counts: Vec<usize> = found.iter().map(|c| c.sessions).collect();
        assert_eq!(counts, vec![3, 2, 1]);
        assert!(found.iter().all(|c| !same(&c.path, &current)));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn current_file_is_not_a_candidate_and_missing_dirs_are_fine() {
        let root = temp("self");
        let current = root.join("sessions.json");
        write(&current, &["a"]);
        assert!(find(&current, &[root.clone(), root.join("nope")]).is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn merge_adds_only_missing_sessions() {
        let root = temp("merge");
        let old = root.join("old/sessions.json");
        write(&old, &["a", "b"]);
        let mut store = Store::default();
        assert_eq!(merge(&old, &mut store).unwrap(), 2);
        assert_eq!(merge(&old, &mut store).unwrap(), 0);
        assert_eq!(store.sessions.len(), 2);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn only_new_counts_missing_hosts_and_servers() {
        let root = temp("onlynew");
        let old = root.join("old/sessions.json");
        write(&old, &["a", "b", "c"]);
        let mut old_settings = Settings::default();
        old_settings.gateways.push(crate::settings::Gateway {
            name: "kron".into(),
            ..Default::default()
        });
        old_settings.save(&Settings::path_for(&old)).unwrap();
        let mut store = Store::default();
        let mut settings = Settings::default();
        // Only "a" exists in the new store, so the merge is additive.
        let one = root.join("one/sessions.json");
        write(&one, &["a"]);
        merge(&one, &mut store).unwrap();
        let found = vec![Candidate {
            path: old.clone(),
            sessions: 3,
            servers: 0,
        }];
        let n = only_new(found.clone(), &store, &settings);
        assert_eq!((n[0].sessions, n[0].servers), (2, 1));
        assert_eq!(merge(&old, &mut store).unwrap(), 2);
        assert_eq!(store.sessions.len(), 3);
        assert_eq!(
            merge_settings(&Settings::load(&Settings::path_for(&old)), &mut settings),
            1
        );
        assert_eq!(
            merge_settings(&Settings::load(&Settings::path_for(&old)), &mut settings),
            0
        );
        assert!(only_new(found, &store, &settings).is_empty());
        let _ = fs::remove_dir_all(root);
    }
}
