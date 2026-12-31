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

fn inside(child: &Path, parent: &Path) -> bool {
    match (fs::canonicalize(child), fs::canonicalize(parent)) {
        (Ok(c), Ok(p)) => c.starts_with(p),
        _ => child.starts_with(parent),
    }
}

/// Names (relative) of the files of `src` that already exist in `dst`.
pub fn conflicts(src: &Path, dst: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk(src, Path::new(""), &mut |rel, _| {
        if dst.join(rel).exists() {
            out.push(rel.to_path_buf());
        }
    });
    out
}

fn walk(root: &Path, rel: &Path, f: &mut dyn FnMut(&Path, &Path)) {
    let Ok(entries) = fs::read_dir(root.join(rel)) else {
        return;
    };
    let mut names: Vec<_> = entries.flatten().collect();
    names.sort_by_key(|e| e.file_name());
    for entry in names {
        let rel = rel.join(entry.file_name());
        let path = root.join(&rel);
        if entry.file_name() == POINTER {
            continue;
        }
        match entry.file_type() {
            Ok(t) if t.is_dir() => walk(root, &rel, f),
            Ok(t) if t.is_file() => f(&rel, &path),
            _ => {}
        }
    }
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
    fs::copy(from, &tmp).with_context(|| format!("cannot copy {}", from.display()))?;
    if fs::read(from)? != fs::read(&tmp)? {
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

/// Copies the whole folder `src` into `dst`. Files that exist in `dst` need
/// `overwrite` and are backed up first. `src` is not changed.
pub fn copy_dir(src: &Path, dst: &Path, overwrite: bool) -> Result<Report> {
    if !src.is_dir() {
        fs::create_dir_all(dst)?;
        return Ok(Report::default());
    }
    if same_place(src, dst) {
        bail!("the new place is the same as the old one");
    }
    if inside(dst, src) {
        bail!("the new place cannot be inside the old folder");
    }
    let clash = conflicts(src, dst);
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
    let mut files = Vec::new();
    walk(src, Path::new(""), &mut |rel, _| {
        files.push(rel.to_path_buf())
    });
    // Backups of earlier moves are not carried along.
    for rel in files.iter().filter(|r| {
        !r.starts_with("xtemir-backup-") && !r.to_string_lossy().contains("xtemir-backup-")
    }) {
        copy_checked(&src.join(rel), &dst.join(rel))?;
        report.copied += 1;
    }
    Ok(report)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xtemir-reloc-{name}-{}", stamp()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn copies_folder_and_keeps_original() {
        let root = tmp("copy");
        let (a, b) = (root.join("a"), root.join("b"));
        fs::create_dir_all(a.join("plugins/x")).unwrap();
        fs::write(a.join("sessions.json"), "S").unwrap();
        fs::write(a.join("plugins/x/plugin.toml"), "P").unwrap();
        fs::write(a.join(POINTER), "{}").unwrap();
        let r = copy_dir(&a, &b, false).unwrap();
        assert_eq!(r.copied, 2);
        assert_eq!(
            fs::read_to_string(b.join("plugins/x/plugin.toml")).unwrap(),
            "P"
        );
        assert!(!b.join(POINTER).exists());
        assert!(a.join("sessions.json").exists());
    }

    #[test]
    fn existing_files_need_overwrite_and_are_backed_up() {
        let root = tmp("clash");
        let (a, b) = (root.join("a"), root.join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("sessions.json"), "new").unwrap();
        fs::write(b.join("sessions.json"), "old").unwrap();
        assert_eq!(conflicts(&a, &b), [PathBuf::from("sessions.json")]);
        assert!(copy_dir(&a, &b, false).is_err());
        assert_eq!(fs::read_to_string(b.join("sessions.json")).unwrap(), "old");
        let r = copy_dir(&a, &b, true).unwrap();
        assert_eq!(fs::read_to_string(b.join("sessions.json")).unwrap(), "new");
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
        fs::write(a.join("f"), "x").unwrap();
        assert!(copy_dir(&a, &a, true).is_err());
        assert!(copy_dir(&a, &a.join("inner"), true).is_err());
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
            Path::new("/new").join("passwords.kdbx").display().to_string()
        );
        assert_eq!(rebase("/elsewhere/p.kdbx", from, to), None);
    }
}
