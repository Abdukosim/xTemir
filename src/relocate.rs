//! Moving the configuration folder (sessions, settings, plugins, themes) and
//! the KeePass database to another place.
//!
//! Nothing here deletes anything: files are copied, compared byte for byte
//! with the originals, and the old place is left as it was. Files already in
//! the target are copied to a backup folder before they are replaced.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// File in the default folder that remembers where the sessions folder was
/// moved to. It always stays in the default folder.
pub const POINTER: &str = "paths.json";

/// Result of a copy.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub copied: usize,
    /// Where replaced files were saved, if any were.
    pub backup: Option<PathBuf>,
}

fn same_place(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// `child` lies in one of the known folders of `parent` (plugins, themes…),
/// which would make the copy copy itself.
fn inside_known(child: &Path, parent: &Path) -> bool {
    let (c, p) = match (fs::canonicalize(child), fs::canonicalize(parent)) {
        (Ok(c), Ok(p)) => (c, p),
        _ => (child.to_path_buf(), parent.to_path_buf()),
    };
    c.strip_prefix(&p).ok().is_some_and(|rest| {
        rest.components()
            .next()
            .is_some_and(|f| KNOWN_DIRS.iter().any(|d| f.as_os_str() == *d))
    })
}

/// Files of the configuration folder that xTemir owns. Nothing else in a
/// folder is ever moved, whatever else lies there.
pub const KNOWN_FILES: &[&str] = &[
    "sessions.json",
    "settings.json",
    crate::tabs::restore::FILE,
    "tabs_theme.toml",
    "sessions_theme.toml",
    "status_theme.toml",
    "interrupted.json",
    "transfer-history.json",
    "audit.log",
    crate::snapshot::STATE,
];

/// Folders of the configuration folder that xTemir owns.
pub const KNOWN_DIRS: &[&str] = &[
    "plugins", "themes", "lang", "icons", "fonts", "logs", "snippets", "keepass", "keys",
];

/// The folder made inside the one the user picks.
pub const SUBDIR: &str = "xtemir";

/// What was moved last (for Undo) and the human-readable log, both kept in
/// the default folder, which always stays in place.
pub const LAST: &str = "relocate-last.json";
pub const LOG: &str = "relocate-log.txt";

fn is_backup(name: &str) -> bool {
    name.starts_with("xtemir-backup-")
}

fn is_known_file(name: &str) -> bool {
    let base = name.strip_suffix(".bak").unwrap_or(name);
    KNOWN_FILES.contains(&base) || name.ends_with(".kdbx")
}

/// A file that will be moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub rel: PathBuf,
    pub size: u64,
}

/// The xTemir files of `src` (relative names, sizes). Only the known files and
/// folders are listed; links are not followed.
pub fn plan(src: &Path) -> Vec<Item> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(src) else {
        return out;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_file() && is_known_file(&name) {
            let size = entry.metadata().map_or(0, |m| m.len());
            out.push(Item {
                rel: PathBuf::from(&name),
                size,
            });
        } else if kind.is_dir() && KNOWN_DIRS.contains(&name.as_str()) {
            walk(src, Path::new(&name), &mut out);
        }
    }
    out
}

fn walk(root: &Path, rel: &Path, out: &mut Vec<Item>) {
    let Ok(entries) = fs::read_dir(root.join(rel)) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_backup(&name) {
            continue;
        }
        let rel = rel.join(&name);
        match entry.file_type() {
            Ok(t) if t.is_dir() => walk(root, &rel, out),
            Ok(t) if t.is_file() => out.push(Item {
                size: entry.metadata().map_or(0, |m| m.len()),
                rel,
            }),
            _ => {}
        }
    }
}

/// Where the configuration goes when the user picks `chosen`: always a
/// `xtemir` folder inside it, so the picked folder itself is never the
/// configuration folder. The default folder is used as it is.
pub fn target_for(chosen: &Path, default_dir: Option<&Path>) -> PathBuf {
    let own_name = chosen
        .file_name()
        .is_some_and(|n| n == SUBDIR || n == "xtemir-config");
    if own_name || default_dir.is_some_and(|d| same_place(d, chosen)) {
        chosen.to_path_buf()
    } else {
        chosen.join(SUBDIR)
    }
}

/// `Err` when `chosen` can never hold a configuration folder (a drive root or
/// the home folder).
pub fn check_chosen(chosen: &Path) -> Result<()> {
    if chosen.parent().is_none() || chosen.file_name().is_none() {
        bail!("Choose a folder, not the root of a drive.");
    }
    if let Some(home) = directories::UserDirs::new().map(|d| d.home_dir().to_path_buf())
        && same_place(&home, chosen)
    {
        bail!("Choose a folder inside your home folder, not the home folder itself.");
    }
    Ok(())
}

/// A personal folder (Documents, Desktop, Downloads…) when `dir` is one.
pub fn personal_name(dir: &Path) -> Option<&'static str> {
    let user = directories::UserDirs::new()?;
    let list: [(&str, Option<&Path>); 8] = [
        ("Documents", user.document_dir()),
        ("Desktop", user.desktop_dir()),
        ("Downloads", user.download_dir()),
        ("Pictures", user.picture_dir()),
        ("Music", user.audio_dir()),
        ("Videos", user.video_dir()),
        ("Public", user.public_dir()),
        ("Templates", user.template_dir()),
    ];
    list.into_iter()
        .find(|(_, d)| d.is_some_and(|d| same_place(d, dir)))
        .map(|(n, _)| n)
}

/// Names (relative) of the planned files that already exist in `dst`.
pub fn conflicts(files: &[Item], dst: &Path) -> Vec<PathBuf> {
    files
        .iter()
        .filter(|i| dst.join(&i.rel).exists())
        .map(|i| i.rel.clone())
        .collect()
}

fn stamp() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
        .to_string()
}

/// Copies one file next to its place, checks the copy, then renames it in.
fn copy_checked(from: &Path, to: &Path) -> Result<()> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = to.with_extension("xtemir-part");
    // Compared with what was read, not with the file again: a log that grows
    // while it is copied is not an error.
    let data = fs::read(from).with_context(|| format!("cannot copy {}", from.display()))?;
    fs::write(&tmp, &data).with_context(|| format!("cannot write {}", tmp.display()))?;
    #[cfg(unix)]
    fs::set_permissions(&tmp, fs::metadata(from)?.permissions())?;
    if fs::read(&tmp)? != data {
        let _ = fs::remove_file(&tmp);
        bail!("the copy of {} differs from the original", from.display());
    }
    fs::rename(&tmp, to)?;
    Ok(())
}

/// Copies one file to `dst` (a file path). An existing `dst` needs
/// `overwrite`, and is saved in a `xtemir-backup-<time>` folder beside it.
pub fn copy_file(src: &Path, dst: &Path, overwrite: bool) -> Result<Report> {
    if !src.is_file() {
        return Ok(Report::default());
    }
    if same_place(src, dst) {
        bail!("the new place is the same as the old one");
    }
    let mut report = Report::default();
    if dst.exists() {
        if !overwrite {
            bail!("{} already exists", dst.display());
        }
        let dir = dst
            .parent()
            .unwrap_or(Path::new(""))
            .join(format!("xtemir-backup-{}", stamp()));
        fs::create_dir_all(&dir)?;
        copy_checked(dst, &dir.join(dst.file_name().unwrap_or_default()))?;
        report.backup = Some(dir);
    }
    copy_checked(src, dst)?;
    report.copied = 1;
    Ok(report)
}

/// Copies `files` of `src` into `dst`. Files that exist in `dst` need
/// `overwrite` and are backed up first. `src` is not changed.
pub fn copy_files(src: &Path, dst: &Path, files: &[Item], overwrite: bool) -> Result<Report> {
    if same_place(src, dst) {
        bail!("the new place is the same as the old one");
    }
    if inside_known(dst, src) {
        bail!("the new place cannot be inside a folder that is being moved");
    }
    if dst.exists() && !dst.is_dir() {
        bail!("{} is not a folder", dst.display());
    }
    let rels: Vec<_> = files.iter().map(|i| i.rel.clone()).collect();
    let clash = conflicts(files, dst);
    if !clash.is_empty() && !overwrite {
        bail!("{} file(s) already exist in the new place", clash.len());
    }
    fs::create_dir_all(dst)?;
    let mut report = Report::default();
    if !clash.is_empty() {
        let backup = dst.join(format!("xtemir-backup-{}", stamp()));
        for rel in &clash {
            copy_checked(&dst.join(rel), &backup.join(rel))?;
        }
        report.backup = Some(backup);
    }
    for rel in &rels {
        copy_checked(&src.join(rel), &dst.join(rel))?;
        report.copied += 1;
    }
    Ok(report)
}

/// One finished move, as kept for Undo and for the log.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Moved {
    pub time: String,
    pub from: PathBuf,
    pub to: PathBuf,
    pub files: Vec<PathBuf>,
    pub backup: Option<PathBuf>,
}

pub fn log_path(default_dir: &Path) -> PathBuf {
    default_dir.join(LOG)
}

/// Writes the move to the log (one line per file) and remembers it for Undo.
pub fn record(default_dir: &Path, moved: &Moved) -> Result<()> {
    use std::io::Write;
    fs::create_dir_all(default_dir)?;
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path(default_dir))?;
    writeln!(
        log,
        "[{}] {} -> {}",
        moved.time,
        moved.from.display(),
        moved.to.display()
    )?;
    for rel in &moved.files {
        writeln!(
            log,
            "  {} -> {}",
            moved.from.join(rel).display(),
            moved.to.join(rel).display()
        )?;
    }
    if let Some(backup) = &moved.backup {
        writeln!(log, "  replaced files saved in {}", backup.display())?;
    }
    crate::config::write_atomic(
        &default_dir.join(LAST),
        &serde_json::to_string_pretty(moved)?,
    )
}

/// The last move, if it can still be undone.
pub fn last(default_dir: &Path) -> Option<Moved> {
    let text = fs::read_to_string(default_dir.join(LAST)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Undo: copies the moved files back to where they came from (files there
/// are backed up first) and forgets the move. Nothing is deleted.
pub fn undo(default_dir: &Path) -> Result<(Moved, Report)> {
    let Some(moved) = last(default_dir) else {
        bail!("There is no move to undo.");
    };
    let files: Vec<Item> = moved
        .files
        .iter()
        .filter(|r| moved.to.join(r).is_file())
        .map(|r| Item {
            rel: r.clone(),
            size: 0,
        })
        .collect();
    let report = copy_files(&moved.to, &moved.from, &files, true)?;
    let _ = fs::remove_file(default_dir.join(LAST));
    Ok((moved, report))
}

pub fn now() -> String {
    stamp()
}

pub fn human_size(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1 << 20) as f64)
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    }
}

/// The pointer file in `default_dir`: where the sessions folder was moved to.
pub fn read_pointer(default_dir: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(default_dir.join(POINTER)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let dir = value.get("config_dir")?.as_str()?;
    (!dir.trim().is_empty()).then(|| PathBuf::from(dir))
}

/// Writes the pointer; `None` removes it (back to the default place).
pub fn write_pointer(default_dir: &Path, dir: Option<&Path>) -> Result<()> {
    let file = default_dir.join(POINTER);
    match dir {
        Some(dir) => {
            fs::create_dir_all(default_dir)?;
            let text = serde_json::json!({ "config_dir": dir.display().to_string() });
            crate::config::write_atomic(&file, &serde_json::to_string_pretty(&text)?)
        }
        None => match fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        },
    }
}

/// `path` with the folder `from` replaced by `to`, if it was inside `from`.
pub fn rebase(path: &str, from: &Path, to: &Path) -> Option<String> {
    let rest = Path::new(path).strip_prefix(from).ok()?;
    Some(to.join(rest).display().to_string())
}

/// Points the paths that were inside `from` to `to`, where the file is there
/// too. Returns (KeePass paths changed, SSH key paths changed).
pub fn rebase_all(
    settings: &mut crate::settings::Settings,
    store: &mut crate::config::Store,
    from: &Path,
    to: &Path,
) -> (bool, bool) {
    let fix = |path: &mut String| match rebase(path, from, to) {
        Some(new) if Path::new(&new).is_file() => {
            *path = new;
            true
        }
        _ => false,
    };
    let database = fix(&mut settings.keepass_database);
    let key_file = fix(&mut settings.keepass_key_file);
    let mut keys = false;
    for session in &mut store.sessions {
        keys |= fix(&mut session.identity_file);
    }
    (database || key_file, keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xtemir-reloc-{name}-{}", stamp()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn files_of(dir: &Path) -> Vec<PathBuf> {
        plan(dir).into_iter().map(|i| i.rel).collect()
    }

    #[test]
    fn only_known_files_are_planned() {
        let root = tmp("plan");
        let a = root.join("a");
        fs::create_dir_all(a.join("plugins/x")).unwrap();
        fs::create_dir_all(a.join("Photos")).unwrap();
        fs::create_dir_all(a.join("plugins/xtemir-backup-1")).unwrap();
        fs::write(a.join("sessions.json"), "S").unwrap();
        fs::write(a.join("passwords.kdbx"), "K").unwrap();
        fs::write(a.join("plugins/x/plugin.toml"), "P").unwrap();
        fs::write(a.join("plugins/xtemir-backup-1/old"), "B").unwrap();
        fs::write(a.join("resume.docx"), "mine").unwrap();
        fs::write(a.join("Photos/me.jpg"), "mine").unwrap();
        fs::write(a.join(POINTER), "{}").unwrap();
        assert_eq!(
            files_of(&a),
            [
                PathBuf::from("passwords.kdbx"),
                Path::new("plugins").join("x").join("plugin.toml"),
                PathBuf::from("sessions.json"),
            ]
        );
    }

    #[test]
    fn copies_known_files_only_and_keeps_original() {
        let root = tmp("copy");
        let (a, b) = (root.join("a"), root.join("b"));
        fs::create_dir_all(a.join("plugins/x")).unwrap();
        fs::write(a.join("sessions.json"), "S").unwrap();
        fs::write(a.join("plugins/x/plugin.toml"), "P").unwrap();
        fs::write(a.join("private.txt"), "mine").unwrap();
        let r = copy_files(&a, &b, &plan(&a), false).unwrap();
        assert_eq!(r.copied, 2);
        assert_eq!(
            fs::read_to_string(b.join("plugins/x/plugin.toml")).unwrap(),
            "P"
        );
        assert!(!b.join("private.txt").exists());
        assert!(a.join("sessions.json").exists() && a.join("private.txt").exists());
    }

    #[test]
    fn target_is_a_subfolder_of_the_chosen_one() {
        let chosen = Path::new("/home/u/Documents");
        assert_eq!(
            target_for(chosen, Some(Path::new("/home/u/.config/xtemir"))),
            Path::new("/home/u/Documents/xtemir")
        );
        assert_eq!(
            target_for(Path::new("/d/xtemir"), None),
            Path::new("/d/xtemir")
        );
        assert_eq!(
            target_for(
                Path::new("/home/u/.config/xtemir"),
                Some(Path::new("/home/u/.config/xtemir"))
            ),
            Path::new("/home/u/.config/xtemir")
        );
        assert!(check_chosen(Path::new("/")).is_err());
    }

    #[test]
    fn existing_files_need_overwrite_and_are_backed_up() {
        let root = tmp("clash");
        let (a, b) = (root.join("a"), root.join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("sessions.json"), "new").unwrap();
        fs::write(b.join("sessions.json"), "old").unwrap();
        fs::write(b.join("other.txt"), "foreign").unwrap();
        let files = plan(&a);
        assert_eq!(conflicts(&files, &b), [PathBuf::from("sessions.json")]);
        assert!(copy_files(&a, &b, &files, false).is_err());
        assert_eq!(fs::read_to_string(b.join("sessions.json")).unwrap(), "old");
        let r = copy_files(&a, &b, &files, true).unwrap();
        assert_eq!(fs::read_to_string(b.join("sessions.json")).unwrap(), "new");
        assert_eq!(fs::read_to_string(b.join("other.txt")).unwrap(), "foreign");
        let backup = r.backup.unwrap();
        assert_eq!(
            fs::read_to_string(backup.join("sessions.json")).unwrap(),
            "old"
        );
    }

    #[test]
    fn refuses_same_and_nested_places() {
        let root = tmp("nest");
        let a = root.join("a");
        fs::create_dir_all(&a).unwrap();
        fs::write(a.join("sessions.json"), "x").unwrap();
        let files = plan(&a);
        assert!(copy_files(&a, &a, &files, true).is_err());
        assert!(copy_files(&a, &a.join("plugins").join("inner"), &files, true).is_err());
    }

    #[test]
    fn journal_and_undo_restore_without_deleting() {
        let root = tmp("undo");
        let (home, a, b) = (root.join("home"), root.join("a"), root.join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::write(a.join("sessions.json"), "v1").unwrap();
        let files = plan(&a);
        let r = copy_files(&a, &b, &files, false).unwrap();
        let moved = Moved {
            time: now(),
            from: a.clone(),
            to: b.clone(),
            files: files.iter().map(|i| i.rel.clone()).collect(),
            backup: r.backup,
        };
        record(&home, &moved).unwrap();
        assert!(
            fs::read_to_string(log_path(&home))
                .unwrap()
                .contains("sessions.json")
        );
        assert_eq!(last(&home), Some(moved));
        fs::write(b.join("sessions.json"), "v2").unwrap();
        let (m, r) = undo(&home).unwrap();
        assert_eq!(m.from, a);
        assert_eq!(r.copied, 1);
        assert_eq!(fs::read_to_string(a.join("sessions.json")).unwrap(), "v2");
        assert!(b.join("sessions.json").exists());
        assert!(last(&home).is_none());
        assert!(undo(&home).is_err());
    }

    #[test]
    fn single_file_copy_with_backup() {
        let root = tmp("file");
        let (a, b) = (root.join("p.kdbx"), root.join("sub/p.kdbx"));
        fs::write(&a, "db1").unwrap();
        assert_eq!(copy_file(&a, &b, false).unwrap().copied, 1);
        assert!(copy_file(&a, &b, false).is_err());
        fs::write(&a, "db2").unwrap();
        let r = copy_file(&a, &b, true).unwrap();
        assert_eq!(fs::read_to_string(&b).unwrap(), "db2");
        assert_eq!(
            fs::read_to_string(r.backup.unwrap().join("p.kdbx")).unwrap(),
            "db1"
        );
        assert_eq!(fs::read_to_string(&a).unwrap(), "db2");
    }

    #[test]
    fn pointer_roundtrip() {
        let root = tmp("ptr");
        assert_eq!(read_pointer(&root), None);
        write_pointer(&root, Some(Path::new("/x/y"))).unwrap();
        assert_eq!(read_pointer(&root), Some(PathBuf::from("/x/y")));
        write_pointer(&root, None).unwrap();
        assert_eq!(read_pointer(&root), None);
        write_pointer(&root, None).unwrap();
    }

    #[test]
    fn rebase_moves_paths_inside_the_old_folder_only() {
        let (from, to) = (Path::new("/old"), Path::new("/new"));
        assert_eq!(
            rebase("/old/passwords.kdbx", from, to).unwrap(),
            Path::new("/new")
                .join("passwords.kdbx")
                .display()
                .to_string()
        );
        assert_eq!(rebase("/elsewhere/p.kdbx", from, to), None);
    }

    /// After a move (and after Undo) nothing may point to a file that was not copied.
    #[test]
    fn paths_follow_only_copied_files() {
        let root = tmp("follow");
        let (a, b) = (root.join("a"), root.join("b"));
        fs::create_dir_all(a.join("keepass")).unwrap();
        fs::create_dir_all(a.join("keys")).unwrap();
        fs::write(a.join("keepass/p.kdbx"), "K").unwrap();
        fs::write(a.join("keys/id"), "I").unwrap();
        fs::write(a.join("my.keyx"), "not known").unwrap();
        fs::write(a.join("sessions_theme.toml"), "T").unwrap();
        copy_files(&a, &b, &plan(&a), false).unwrap();
        assert!(b.join("sessions_theme.toml").is_file());
        let text = |p: PathBuf| p.display().to_string();
        let mut settings = crate::settings::Settings {
            keepass_database: text(a.join("keepass").join("p.kdbx")),
            keepass_key_file: text(a.join("my.keyx")),
            ..Default::default()
        };
        let mut store = crate::config::Store::default();
        store.sessions.push(crate::config::Session {
            identity_file: text(a.join("keys").join("id")),
            ..Default::default()
        });
        assert_eq!(rebase_all(&mut settings, &mut store, &a, &b), (true, true));
        assert_eq!(
            settings.keepass_database,
            text(b.join("keepass").join("p.kdbx"))
        );
        assert_eq!(settings.keepass_key_file, text(a.join("my.keyx")));
        assert_eq!(
            store.sessions[0].identity_file,
            text(b.join("keys").join("id"))
        );
    }
}
