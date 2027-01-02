//! Runs the backups of `snapshot` for the program: the schedule, the work on
//! its own thread, and a restore with the restart after it.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use eframe::egui;
use zeroize::Zeroizing;

use crate::app::App;
use crate::dialogs::Dialog;
use crate::snapshot::{self, Content, Entry, Every, Kind, Lock, Parts, Source, State};

/// After a failed automatic backup (a drive that is not there) it is tried
/// again this much later.
const RETRY: Duration = Duration::from_secs(3600);

pub struct Backups {
    pub state: State,
    /// Counts the finished backups, so that the list is read again.
    pub made: u64,
    job: Option<(Kind, Receiver<Result<Entry, String>>)>,
    retry: Option<Instant>,
    /// "Every start" was done in this run.
    started: bool,
}

impl Backups {
    pub fn new(dir: &Path) -> Self {
        Self {
            state: State::load(dir),
            made: 0,
            job: None,
            retry: None,
            started: false,
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
}

impl App {
    pub fn backup_folder(&self) -> PathBuf {
        let chosen = self.settings.backup.folder.trim();
        if !chosen.is_empty() {
            return chosen.into();
        }
        // The default folder stays in place when the configuration is moved.
        let dir = if crate::config::Store::env_override() {
            None
        } else {
            crate::config::Store::default_dir()
        };
        dir.unwrap_or_else(|| self.settings_dir()).join("backups")
    }

    /// What the next backup is encrypted with; `None`: nothing is set.
    pub fn backup_lock(&self) -> Result<Option<Lock>> {
        if self.settings.backup.separate {
            if self.store.backup_password.is_empty() {
                bail!("Enter the separate password for the backups.");
            }
            let password = Zeroizing::new(self.store.backup_password.clone());
            return Ok(Some(Lock::Password(password)));
        }
        Ok(self.vault.clone().map(Lock::Vault))
    }

    fn backup_source(&self, parts: Parts) -> Source {
        Source {
            store: self.store.clone(),
            settings: self.settings.clone(),
            dir: self.settings_dir(),
            log_dir: self.log_dir(),
            parts,
        }
    }

    pub fn start_backup(&mut self, kind: Kind, ctx: &egui::Context) {
        if self.backups.busy() {
            return;
        }
        // An unreadable sessions file must not become an empty backup.
        let lock = if self.can_save() {
            self.backup_lock()
        } else {
            Err(anyhow::anyhow!("The sessions file could not be read."))
        };
        let lock = match lock {
            Ok(lock) => lock,
            Err(e) => return self.backup_done(kind, Err(format!("{e:#}"))),
        };
        let source = self.backup_source(self.settings.backup.parts);
        let (folder, keep) = (self.backup_folder(), self.settings.backup.keep);
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let made = snapshot::make(&source, lock.as_ref(), kind, &folder, snapshot::now());
            if made.is_ok() && kind == Kind::Auto {
                snapshot::prune(&folder, keep);
            }
            let _ = tx.send(made.map_err(|e| format!("{e:#}")));
            ctx.request_repaint();
        });
        self.backups.job = Some((kind, rx));
    }

    fn backup_done(&mut self, kind: Kind, result: Result<Entry, String>) {
        let b = &mut self.backups;
        match result {
            Ok(entry) => {
                crate::audit::log("backup", &entry.path.display().to_string());
                b.state.error.clear();
                if kind == Kind::Auto {
                    b.state.last_auto = entry.manifest.time;
                    b.retry = None;
                }
            }
            Err(e) => {
                crate::audit::log("backup failed", &e);
                b.state.error = e;
                if kind == Kind::Auto {
                    b.retry = Some(Instant::now() + RETRY);
                }
            }
        }
        b.made += 1;
        let _ = self.backups.state.save(&self.settings_dir());
    }

    /// Every frame: takes the result of a backup and starts one that is due.
    pub fn backups_tick(&mut self, ctx: &egui::Context) {
        if let Some((kind, rx)) = &self.backups.job {
            let kind = *kind;
            match rx.try_recv() {
                Ok(result) => {
                    self.backups.job = None;
                    self.backup_done(kind, result);
                }
                Err(TryRecvError::Disconnected) => {
                    self.backups.job = None;
                    self.backup_done(kind, Err("The backup stopped unexpectedly.".into()));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        // While a dialog is open the settings may still change or be cancelled.
        if self.dialog.is_some() {
            return;
        }
        if !self.backups.state.restored.is_empty() {
            let text = std::mem::take(&mut self.backups.state.restored);
            let _ = self.backups.state.save(&self.settings_dir());
            self.dialog = Some(Dialog::Message(text));
            return;
        }
        let set = &self.settings.backup;
        if !set.auto {
            return;
        }
        // Nothing is drawn while nobody touches the program: look at the clock.
        ctx.request_repaint_after(Duration::from_secs(30));
        if self.backups.busy() || self.backups.retry.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let due = match set.every {
            Every::Start => !self.backups.started,
            every => snapshot::due(
                every,
                &set.at,
                &self.backups.state.last_auto,
                snapshot::now(),
            ),
        };
        if due {
            self.backups.started = true;
            self.start_backup(Kind::Auto, ctx);
        }
    }

    /// Backs up the current profile, restores, and restarts the program.
    pub fn restore_backup(
        &mut self,
        content: &Content,
        parts: Parts,
        replace: bool,
        ctx: &egui::Context,
    ) -> Result<()> {
        if !self.can_save() {
            bail!("The sessions file could not be read.");
        }
        // Everything that can change goes into the backup before it.
        let mut source = self.backup_source(Parts {
            keys: false,
            logs: parts.logs,
            ..Parts::default()
        });
        let db = PathBuf::from(source.settings.keepass_database.trim());
        source.parts.passwords = db.is_file();
        if !Path::new(source.settings.keepass_key_file.trim()).is_file() {
            source.settings.keepass_key_file.clear();
        }
        let lock = self.backup_lock()?;
        let folder = self.backup_folder();
        let before = snapshot::make(
            &source,
            lock.as_ref(),
            Kind::BeforeRestore,
            &folder,
            snapshot::now(),
        )
        .map_err(|e| {
            e.context("The current profile could not be backed up, so nothing was restored")
        })?;
        self.backups.made += 1;

        let dir = self.settings_dir();
        let (mut store, mut settings) = (self.store.clone(), self.settings.clone());
        let done = content.restore(parts, replace, &dir, &mut store, &mut settings)?;
        store.save(&self.path, self.vault.as_ref())?;
        settings.save(&self.settings_path)?;
        self.store = store;
        self.settings = settings;
        self.keepass = None;
        crate::audit::log("restore", &content.manifest.time);

        let mut text = format!(
            "The backup was restored: {} session(s), {} file(s).\nThe profile before it: {}",
            done.sessions,
            done.files,
            before.path.display()
        );
        if let Some(aside) = done.aside {
            text.push_str(&format!("\nReplaced files: {}", aside.display()));
        }
        if done.database_kept {
            text.push_str("\nThe KeePass database in use was kept. \"Replace everything\" takes the one of the backup.");
        }
        self.backups.state.restored = text;
        let _ = self.backups.state.save(&dir);
        self.restart(ctx);
        Ok(())
    }

    fn restart(&mut self, ctx: &egui::Context) {
        let started = std::env::current_exe().and_then(|exe| {
            std::process::Command::new(exe)
                .args(std::env::args_os().skip(1))
                .spawn()
        });
        // When it cannot start again, the message comes up in this window.
        if started.is_ok() {
            self.quit_now(ctx);
        }
    }
}
