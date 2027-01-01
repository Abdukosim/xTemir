//! A look at the other side after a transfer: is every file there, with the
//! size it has to have? It reads folder listings, not the files themselves, so
//! that it costs next to nothing.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;

use super::protocol::{Entry, Job, parent};

/// A server whose files can be looked at.
pub trait Look {
    fn names(&mut self, dir: &str) -> Result<Vec<Entry>>;
    /// The size of one file; `None`: it is not there. An error: not known.
    fn size(&mut self, path: &str) -> Result<Option<u64>>;
}

/// What the look found.
#[derive(Default, Debug, PartialEq)]
pub struct Check {
    /// Files that are there whole, and their bytes.
    pub files: usize,
    pub bytes: u64,
    /// Of these, the ones that were there before and were left as they were.
    pub same: Vec<(PathBuf, String)>,
    /// Files that were left as they were although the other side has another
    /// size (chosen by the user or a rule).
    pub left: usize,
    /// Files that were moved but are missing or have another size, and why.
    pub wrong: Vec<(Job, String)>,
    /// Files that the server did not tell about.
    pub unknown: usize,
}

/// Folders with fewer files than this are not listed: each file is asked for.
const FEW: usize = 4;

/// Looks for the files that got through; `true`: the file was left as it was.
pub fn look(jobs: Vec<(Job, bool)>, cancel: &AtomicBool, server: &mut dyn Look) -> Check {
    let mut check = Check::default();
    let mut folders: BTreeMap<String, Vec<(Job, bool)>> = BTreeMap::new();
    for (job, kept) in jobs {
        let folder = if job.upload { parent(&job.remote) } else { String::new() };
        folders.entry(folder).or_default().push((job, kept));
    }
    for (folder, jobs) in folders {
        let mut listed: HashMap<String, u64> = HashMap::new();
        let stopped = cancel.load(Ordering::Relaxed);
        if !stopped
            && jobs[0].0.upload
            && jobs.len() >= FEW
            && let Ok(entries) = server.names(&folder)
        {
            listed.extend(entries.into_iter().map(|e| (e.name, e.attributes.size)));
        }
        for (job, kept) in jobs {
            if cancel.load(Ordering::Relaxed) {
                check.unknown += 1;
                continue;
            }
            let found = if !job.upload {
                match std::fs::metadata(&job.local) {
                    Ok(m) => Ok(Some(m.len())),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    Err(e) => Err(e.into()),
                }
            } else {
                let name = job.remote.rsplit('/').next().unwrap_or_default();
                match listed.get(name) {
                    Some(size) if *size == job.size => Ok(Some(*size)),
                    // A listing can lack a size or spell a name in another
                    // way: the file itself decides.
                    _ => server.size(&job.remote),
                }
            };
            match found {
                Ok(Some(size)) if size == job.size => {
                    check.files += 1;
                    check.bytes += size;
                    if kept {
                        check.same.push((job.local, job.remote));
                    }
                }
                Ok(_) if kept => check.left += 1,
                Ok(Some(_)) => check
                    .wrong
                    .push((job, "the copy has another size than the original".into())),
                Ok(None) => check
                    .wrong
                    .push((job, "the file is not there after the copy".into())),
                Err(_) => check.unknown += 1,
            }
        }
    }
    check
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::protocol::Attributes;

    struct Fake {
        files: Vec<(&'static str, u64)>,
        lists: usize,
    }

    impl Look for Fake {
        fn names(&mut self, _: &str) -> Result<Vec<Entry>> {
            self.lists += 1;
            Ok(self
                .files
                .iter()
                .map(|(path, size)| Entry {
                    name: path.rsplit('/').next().unwrap().to_string(),
                    attributes: Attributes {
                        size: *size,
                        permissions: 0o100644,
                        modified: 0,
                        uid: 0,
                        gid: 0,
                    },
                })
                .collect())
        }
        fn size(&mut self, path: &str) -> Result<Option<u64>> {
            if path.ends_with("secret") {
                anyhow::bail!("no right");
            }
            Ok(self.files.iter().find(|f| f.0 == path).map(|f| f.1))
        }
    }

    fn job(name: &str, size: u64) -> Job {
        Job {
            local: format!("/l/{name}").into(),
            remote: format!("/r/{name}"),
            upload: true,
            size,
        }
    }

    #[test]
    fn missing_and_short_files_are_found() {
        let mut server = Fake {
            files: vec![("/r/a", 5), ("/r/b", 3), ("/r/kept", 7), ("/r/other", 1)],
            lists: 0,
        };
        let jobs = vec![
            (job("a", 5), false),
            (job("b", 9), false),
            (job("gone", 2), false),
            (job("kept", 7), true),
            (job("other", 8), true),
            (job("secret", 8), false),
        ];
        let check = look(jobs.clone(), &AtomicBool::new(false), &mut server);
        assert_eq!(server.lists, 1, "one listing for a folder");
        assert_eq!((check.files, check.bytes), (2, 12));
        assert_eq!(check.same, [("/l/kept".into(), "/r/kept".to_string())]);
        assert_eq!((check.left, check.unknown), (1, 1));
        let wrong: Vec<_> = check.wrong.iter().map(|(j, _)| j.remote.as_str()).collect();
        assert_eq!(wrong, ["/r/b", "/r/gone"]);

        // A cancel says nothing bad about files that were moved already.
        let check = look(jobs, &AtomicBool::new(true), &mut server);
        assert_eq!((check.unknown, check.wrong.len()), (6, 0));
    }
}
