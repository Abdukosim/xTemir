//! Saved sessions. Passwords are not kept here: see `keystore`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::vault::{Envelope, Vault};

/// Old algorithms for one host: follows the global option, or is forced on/off.
/// An older file holds a plain `true`/`false`: `true` stays on, `false` follows
/// the global option, as before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Legacy {
    #[default]
    Default,
    On,
    Off,
}

impl Legacy {
    /// Whether the old algorithms are used, given the global option.
    pub fn resolve(self, global: bool) -> bool {
        match self {
            Legacy::Default => global,
            Legacy::On => true,
            Legacy::Off => false,
        }
    }

    pub fn is_on(self) -> bool {
        self == Legacy::On
    }
}

impl Serialize for Legacy {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Legacy::Default => s.serialize_bool(false),
            Legacy::On => s.serialize_bool(true),
            Legacy::Off => s.serialize_str("off"),
        }
    }
}

impl<'de> Deserialize<'de> for Legacy {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Bool(bool),
            Text(String),
        }
        Ok(match Raw::deserialize(d)? {
            Raw::Bool(true) => Legacy::On,
            Raw::Bool(false) => Legacy::Default,
            Raw::Text(t) => match t.as_str() {
                "on" | "true" => Legacy::On,
                "off" => Legacy::Off,
                _ => Legacy::Default,
            },
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Session {
    pub name: String,
    /// Folder path separated by `/`, empty for the root.
    pub folder: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub identity_file: String,
    pub jump_host: String,
    /// Colours for plain terminal output: on, off, or the global option.
    pub highlight: Legacy,
    /// Allow old algorithms for old switches and appliances.
    pub legacy_algorithms: Legacy,
    /// The same for the file transfer (SFTP) of this host.
    pub legacy_sftp: Legacy,
    /// Per-host lists for the legacy mode, appended with `+` (empty = built-in list).
    pub legacy_kex: String,
    pub legacy_hostkeys: String,
    pub legacy_ciphers: String,
    pub legacy_macs: String,
    /// Id of the KeePass entry that holds the password, empty for none.
    pub keepass_entry: String,
    /// Name of a proxy from the settings, empty for a direct connection.
    pub proxy: String,
    /// Forward X11 (X.Org) so that graphical programs of the server open here.
    pub x11: bool,
    /// Trusted forwarding (`ssh -Y`): needed by some programs, but the server
    /// then has full access to the local X server.
    pub x11_trusted: bool,
    /// Shown at the top of the Sessions panel.
    pub favorite: bool,
    /// Icon chosen for this host, as `icons::Look` saves it; empty = automatic.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Labels such as PROD, TEST, DEV (comma separated); shown on rows and tabs.
    pub tags: String,
    /// SSH sessions only: opens the file window instead of a shell (SFTP).
    pub sftp_only: bool,
    /// Empty for SSH, `serial`, or the protocol of an enabled plugin.
    pub protocol: String,
    /// Serial line: port, speed and framing (see `serial.rs`).
    pub serial_port: String,
    /// Local shell: the program to run (empty = the default shell).
    pub command: String,
    pub baud: u32,
    pub data_bits: u8,
    pub parity: String,
    pub stop_bits: u8,
    pub flow: String,
    /// SSH: the login-script plugin that answers prompts after connecting.
    pub login_script: String,
    /// Settings of that login script: the values that are not secret.
    pub script_values: BTreeMap<String, String>,
    /// KeePass entry that gives the login script its user name and password.
    pub script_entry: String,
    /// Name of the gateway (Options > Connection) the session goes through.
    pub gateway: String,
    /// Extra `ssh -o` options, one `Name=Value` per line.
    pub ssh_options: String,
    /// The cipher family for the next connection: empty = automatic, or
    /// `aes-gcm`, `chacha20`, `aes-ctr` (see `ssh::CIPHERS`).
    pub cipher: String,
    /// Sends something now and then, so that the server's idle timeout does not end the session.
    pub anti_idle: bool,
    /// Answers a one-time code prompt from the KeePass entry's TOTP secret.
    pub totp: bool,
    /// Snippets of this host only (they win over group, tag and global ones).
    pub snippets: Vec<crate::settings::Snippet>,
    /// Values for `{name}` in snippets of this host.
    pub vars: BTreeMap<String, String>,
    /// The tool that asks for a password after login: empty = sudo, `su`,
    /// `doas`, `custom` or `off` (see `escalate`).
    pub escalation: String,
    /// `custom`: text that the prompt of the tool contains.
    pub escalation_prompt: String,
    /// The system of the server, which tells where its `sftp-server` is (for
    /// sudo in the SFTP window): empty = the default of the Options,
    /// `rhel`, `oracle`, `ubuntu`, `debian`, `freebsd`, `openbsd` or `custom`.
    pub server_os: String,
    /// The operating system of the server for the Status panel: empty = detect
    /// with `uname -s` on connecting, or `linux`, `openbsd`, `freebsd`,
    /// `netbsd`, `macos`, `other` (see `status::collect::OS_TYPES`).
    pub os_type: String,
    /// The path of `sftp-server` when `server_os` is `custom`.
    pub sftp_server: String,
    /// How the SFTP window starts: empty = normally (sudo is offered when
    /// access is denied), `sudo` = asks for the sudo password at once,
    /// `plain` = never offers sudo by itself.
    pub sftp_mode: String,
    /// TERM for this host; empty = the global setting (Options > SSH).
    pub term_type: String,
    /// Keyboard of this host; each empty = the global setting. Backspace:
    /// `del` (127) or `ctrl_h` (8); Home/End: `std` or `rxvt`; function keys:
    /// the key of a `keys::FunctionKeys`.
    pub key_backspace: String,
    pub key_home_end: String,
    pub key_function: String,
    /// Colours of this session's tabs; empty fields come from its group.
    pub style: TabStyle,
    /// RDP: the speed profile and switches saved for this host (the bar's
    /// "Save to Host Settings").
    pub rdp: crate::rdpbar::RdpProfile,
    /// Set when connecting: seconds between keep-alive probes (0 = off).
    #[serde(skip)]
    pub keepalive: u32,
    /// Set when connecting: the `ProxyCommand` for `proxy`. Never saved.
    #[serde(skip)]
    pub proxy_command: String,
}

/// Servers whose `sftp-server` has a known place: key, name, path. The
/// Linux entries come first, then the other Unix systems.
pub const SERVER_SYSTEMS: &[(&str, &str, &str)] = &[
    (
        "rhel",
        "RHEL / Rocky / Alma / CentOS",
        "/usr/libexec/openssh/sftp-server",
    ),
    ("oracle", "Oracle Linux", "/usr/libexec/openssh/sftp-server"),
    ("ubuntu", "Ubuntu", "/usr/lib/openssh/sftp-server"),
    ("debian", "Debian", "/usr/lib/openssh/sftp-server"),
    ("suse", "SUSE / openSUSE", "/usr/lib/ssh/sftp-server"),
    ("arch", "Arch Linux", "/usr/lib/ssh/sftp-server"),
    ("alpine", "Alpine Linux", "/usr/lib/ssh/sftp-server"),
    ("freebsd", "FreeBSD", "/usr/libexec/sftp-server"),
    ("openbsd", "OpenBSD", "/usr/libexec/sftp-server"),
    ("netbsd", "NetBSD", "/usr/libexec/sftp-server"),
    ("solaris", "Solaris / illumos", "/usr/lib/ssh/sftp-server"),
    ("aix", "AIX", "/usr/sbin/sftp-server"),
];

/// The TERM values offered in the lists.
pub const TERM_TYPES: &[&str] = &[
    "xterm-256color",
    "xterm",
    "xterm-color",
    "screen-256color",
    "tmux-256color",
    "linux",
    "vt220",
    "vt100",
    "ansi",
];

/// How many of `SERVER_SYSTEMS` are Linux; the rest are other Unix systems.
pub const LINUX_SYSTEMS: usize = 7;

impl Session {
    /// The KeePass entry with this session's password: its own, or the one of
    /// its login script (gateways keep the password there).
    pub fn password_entry(&self) -> &str {
        if self.keepass_entry.is_empty() {
            &self.script_entry
        } else {
            &self.keepass_entry
        }
    }

    /// The path of the `sftp-server` program for this server; `default` (the
    /// one of the Options, maybe empty) when the system is not chosen.
    pub fn sftp_server_path<'a>(&'a self, default: &'a str) -> &'a str {
        if self.server_os == "custom" {
            return self.sftp_server.trim();
        }
        SERVER_SYSTEMS
            .iter()
            .find(|(key, _, _)| *key == self.server_os)
            .map_or(default, |(_, _, path)| path)
    }

    /// The tags as a list: the ones written, then those that a rule gives.
    pub fn tag_list(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .tags
            .split([',', ';'])
            .map(|t| t.trim().to_uppercase())
            .filter(|t| !t.is_empty())
            .collect();
        for rule in &tag_settings().rules {
            let tag = rule.tag.trim().to_uppercase();
            if !tag.is_empty()
                && !out.contains(&tag)
                && (glob(&rule.pattern, &self.name) || glob(&rule.pattern, &self.host))
            {
                out.push(tag);
            }
        }
        out
    }

    /// The first tag of the host that asks for a warning bar or a frame.
    pub fn alert_tag(&self) -> Option<crate::settings::TagDef> {
        self.tag_list()
            .iter()
            .filter_map(|t| tag_def(t))
            .find(|d| d.banner || d.border)
    }

    /// Carries the PROD tag itself (not only some tag with a bar or frame).
    pub fn has_prod_tag(&self) -> bool {
        self.tag_list()
            .iter()
            .any(|t| t == "PROD" || t == "PRODUCTION")
    }

    pub fn is_ssh(&self) -> bool {
        self.protocol.is_empty()
    }

    /// FTP, or FTPS (explicit TLS).
    pub fn is_ftp(&self) -> bool {
        matches!(self.protocol.as_str(), "ftp" | "ftps")
    }

    pub fn is_serial(&self) -> bool {
        self.protocol == "serial"
    }

    pub fn is_local(&self) -> bool {
        self.protocol == "local"
    }

    /// Whether the data is safe to use, whatever protocol the session has.
    /// Plugin sessions only need a clean host; the plugin is checked on use.
    pub fn check(&self) -> anyhow::Result<()> {
        if self.is_ssh() {
            crate::ssh::args(self).map(|_| ())
        } else if self.is_local() {
            if self.command.chars().any(char::is_control) {
                anyhow::bail!("the command has characters that are not allowed");
            }
            Ok(())
        } else if self.is_serial() {
            crate::serial::SerialLine::from_session(self).map(|_| ())
        } else {
            crate::plugin::check_value("host name", &self.host)?;
            crate::plugin::check_value("user name", &self.user)
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        Self {
            name: String::new(),
            folder: String::new(),
            host: String::new(),
            port: 22,
            user: String::new(),
            identity_file: String::new(),
            jump_host: String::new(),
            highlight: Legacy::Default,
            legacy_algorithms: Legacy::Default,
            legacy_sftp: Legacy::Default,
            legacy_kex: String::new(),
            legacy_hostkeys: String::new(),
            legacy_ciphers: String::new(),
            legacy_macs: String::new(),
            keepass_entry: String::new(),
            proxy: String::new(),
            x11: false,
            x11_trusted: false,
            favorite: false,
            icon: String::new(),
            tags: String::new(),
            sftp_only: false,
            protocol: String::new(),
            serial_port: String::new(),
            command: String::new(),
            baud: 9600,
            data_bits: 8,
            parity: "none".into(),
            stop_bits: 1,
            flow: "none".into(),
            login_script: String::new(),
            script_values: BTreeMap::new(),
            script_entry: String::new(),
            gateway: String::new(),
            ssh_options: String::new(),
            cipher: String::new(),
            anti_idle: false,
            totp: false,
            snippets: Vec::new(),
            vars: BTreeMap::new(),
            escalation: String::new(),
            escalation_prompt: String::new(),
            server_os: String::new(),
            os_type: String::new(),
            sftp_server: String::new(),
            sftp_mode: String::new(),
            term_type: String::new(),
            key_backspace: String::new(),
            key_home_end: String::new(),
            key_function: String::new(),
            style: TabStyle::default(),
            rdp: crate::rdpbar::RdpProfile::default(),
            keepalive: 0,
            proxy_command: String::new(),
        }
    }
}

/// The colours of a session or a group: so that tabs of different servers
/// cannot be mistaken for each other. An empty field is inherited: from the
/// group of the session, then from the parent group, then from the Options.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TabStyle {
    /// Name of a terminal colour scheme.
    pub theme: String,
    /// Background of the terminal, `#rrggbb`: it replaces the theme's.
    pub background: String,
    /// Colour of the tab, `#rrggbb`.
    pub tab: String,
}

impl TabStyle {
    pub fn is_empty(&self) -> bool {
        self.theme.is_empty() && self.background.is_empty() && self.tab.is_empty()
    }

    /// This style, with its empty fields taken from `base`. A theme chosen
    /// here is not given the background of `base`.
    pub fn or(&self, base: &TabStyle) -> TabStyle {
        let pick = |own: &String, other: &String| {
            if own.is_empty() {
                other.clone()
            } else {
                own.clone()
            }
        };
        TabStyle {
            theme: pick(&self.theme, &base.theme),
            // A theme chosen here comes with its own background.
            background: if self.theme.is_empty() {
                pick(&self.background, &base.background)
            } else {
                self.background.clone()
            },
            tab: pick(&self.tab, &base.tab),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    /// Password of the KeePass database, kept only in the encrypted file so
    /// that the master password opens both. Never exported.
    pub keepass_password: String,
    /// The separate password of the backups, kept like the one above.
    pub backup_password: String,
    /// Folders are listed so that empty ones survive a restart.
    pub folders: Vec<String>,
    pub sessions: Vec<Session>,
    /// Folder path to icon character.
    pub icons: BTreeMap<String, String>,
    /// Folder path to the colours its sessions inherit.
    pub group_styles: BTreeMap<String, TabStyle>,
}

/// The sessions file as found on disk.
pub enum Loaded {
    Plain(Store),
    Locked(Envelope),
}

pub fn write_atomic(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Before the first write of a run, keeps the file as it was in
/// `sessions.json.bak`, so a bad start (empty list, wrong place) can never
/// destroy the hosts. An empty file does not replace a better backup.
fn backup_once(path: &Path) {
    use std::sync::{Mutex, OnceLock};
    static DONE: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();
    let done = DONE.get_or_init(Default::default);
    let Ok(mut done) = done.lock() else { return };
    if done.iter().any(|p| p == path) || !path.is_file() {
        return;
    }
    done.push(path.to_path_buf());
    let bak = path.with_extension("json.bak");
    let current = crate::recover::count(path);
    let kept = crate::recover::count(&bak);
    if current == Some(0) && kept.is_some_and(|n| n > 0) {
        return;
    }
    let _ = fs::copy(path, bak);
}

/// Trims each part of a folder path and drops empty parts.
pub fn normalize_folder(path: &str) -> String {
    path.split('/')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

impl Store {
    /// True when `XTEMIR_CONFIG` sets the place, which beats the settings.
    pub fn env_override() -> bool {
        std::env::var_os("XTEMIR_CONFIG")
            .or_else(|| std::env::var_os("TABTERM_CONFIG"))
            .is_some()
    }

    /// The folder used when nothing was moved: it also holds `paths.json`.
    pub fn default_dir() -> Option<PathBuf> {
        let new =
            directories::ProjectDirs::from("", "", "xtemir").map(|d| d.config_dir().to_path_buf());
        let old =
            directories::ProjectDirs::from("", "", "tabterm").map(|d| d.config_dir().to_path_buf());
        let new = new?;
        // First start after the rename: move the old folder (sessions,
        // settings, plugins). If that fails, keep using the old one.
        if !new.exists()
            && let Some(old) = old.filter(|o| o.exists())
        {
            if let Some(parent) = new.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::rename(&old, &new).is_err() {
                return Some(old);
            }
        }
        Some(new)
    }

    /// The folder chosen in Settings > Paths when it is gone (an unplugged
    /// drive, a deleted folder): the default one is used then.
    pub fn missing_moved_dir() -> Option<PathBuf> {
        if Self::env_override() {
            return None;
        }
        let moved = crate::relocate::read_pointer(&Self::default_dir()?)?;
        (!moved.is_dir()).then_some(moved)
    }

    pub fn default_path() -> PathBuf {
        // `TABTERM_CONFIG` is the name from before the rename to xTemir.
        if let Some(path) =
            std::env::var_os("XTEMIR_CONFIG").or_else(|| std::env::var_os("TABTERM_CONFIG"))
        {
            return path.into();
        }
        match Self::default_dir() {
            // A folder chosen in Settings > Paths, if it is still there.
            Some(dir) => match crate::relocate::read_pointer(&dir).filter(|d| d.is_dir()) {
                Some(moved) => moved.join("sessions.json"),
                None => dir.join("sessions.json"),
            },
            None => "xtemir-sessions.json".into(),
        }
    }

    pub fn load(path: &Path) -> Result<Loaded> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Loaded::Plain(Self::default()));
            }
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let context = || format!("cannot parse {}", path.display());
        let value: serde_json::Value = serde_json::from_str(&text).with_context(context)?;
        if value.get("tabterm_encrypted").is_some() {
            let envelope = serde_json::from_value(value).with_context(context)?;
            Ok(Loaded::Locked(envelope))
        } else {
            let store = serde_json::from_value(value).with_context(context)?;
            Ok(Loaded::Plain(store))
        }
    }

    pub fn unlock(envelope: &Envelope, password: &str) -> Result<(Self, Vault)> {
        let (vault, plain) = Vault::open(envelope, password)?;
        Ok((serde_json::from_slice(&plain)?, vault))
    }

    /// Writes to a temporary file first so a crash cannot truncate the list.
    /// With a vault the file is encrypted.
    pub fn save(&self, path: &Path, vault: Option<&Vault>) -> Result<()> {
        let text = match vault {
            Some(vault) => {
                serde_json::to_string_pretty(&vault.encrypt(&serde_json::to_vec(self)?)?)?
            }
            None => {
                // Without a master password the file is readable by anyone:
                // the passwords must not be in it.
                let mut value = serde_json::to_value(self)?;
                if let Some(object) = value.as_object_mut() {
                    object.remove("keepass_password");
                    object.remove("backup_password");
                }
                serde_json::to_string_pretty(&value)?
            }
        };
        backup_once(path);
        write_atomic(path, &text)
    }

    /// The colours a group gives its sessions: its own, then its parents'.
    pub fn group_style(&self, folder: &str) -> TabStyle {
        let mut style = TabStyle::default();
        let mut path = folder;
        while !path.is_empty() {
            if let Some(own) = self.group_styles.get(path) {
                style = style.or(own);
            }
            path = path.rsplit_once('/').map_or("", |(up, _)| up);
        }
        style
    }

    /// The colours of a session's tabs, with what its groups give it.
    pub fn style_of(&self, session: &Session) -> TabStyle {
        session.style.or(&self.group_style(&session.folder))
    }

    /// Sets the colours of a group; an empty style removes them.
    pub fn set_group_style(&mut self, folder: &str, style: TabStyle) {
        if style.is_empty() {
            self.group_styles.remove(folder);
        } else {
            self.group_styles.insert(folder.to_string(), style);
        }
    }

    /// Every folder that exists, including parents of nested ones.
    pub fn all_folders(&self) -> Vec<String> {
        let mut out = std::collections::BTreeSet::new();
        let used = self.sessions.iter().map(|s| &s.folder);
        for path in self.folders.iter().chain(used) {
            let mut prefix = String::new();
            for part in path.split('/').filter(|p| !p.is_empty()) {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                out.insert(prefix.clone());
            }
        }
        out.into_iter().collect()
    }

    /// Renames or moves a folder together with everything inside it.
    pub fn rename_folder(&mut self, from: &str, to: &str) {
        let to = normalize_folder(to);
        if from.is_empty() || to.is_empty() {
            return;
        }
        let moved = |path: &str| -> Option<String> {
            if path == from {
                Some(to.clone())
            } else {
                path.strip_prefix(from)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .map(|rest| format!("{to}/{rest}"))
            }
        };
        for folder in &mut self.folders {
            if let Some(new) = moved(folder) {
                *folder = new;
            }
        }
        for session in &mut self.sessions {
            if let Some(new) = moved(&session.folder) {
                session.folder = new;
            }
        }
        self.icons = std::mem::take(&mut self.icons)
            .into_iter()
            .map(|(path, icon)| (moved(&path).unwrap_or(path), icon))
            .collect();
        self.group_styles = std::mem::take(&mut self.group_styles)
            .into_iter()
            .map(|(path, style)| (moved(&path).unwrap_or(path), style))
            .collect();
        self.folders.sort();
        self.folders.dedup();
    }

    /// Moves sessions into a folder (`""` is the root). Folders left empty stay.
    pub fn move_sessions(&mut self, indices: &[usize], folder: &str) {
        for &i in indices {
            let Some(session) = self.sessions.get_mut(i) else {
                continue;
            };
            let old = std::mem::replace(&mut session.folder, folder.to_string());
            if !old.is_empty() && !self.folders.contains(&old) {
                self.folders.push(old);
            }
        }
    }

    pub fn folder_is_empty(&self, folder: &str) -> bool {
        let prefix = format!("{folder}/");
        !self
            .sessions
            .iter()
            .any(|s| s.folder == folder || s.folder.starts_with(&prefix))
    }

    pub fn remove_folder(&mut self, folder: &str) {
        let prefix = format!("{folder}/");
        self.folders
            .retain(|f| f != folder && !f.starts_with(&prefix));
        self.icons
            .retain(|f, _| f != folder && !f.starts_with(&prefix));
        self.group_styles
            .retain(|f, _| f != folder && !f.starts_with(&prefix));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(folder: &str) -> Session {
        Session {
            folder: folder.into(),
            ..Default::default()
        }
    }

    #[test]
    fn rename_moves_children_but_not_lookalikes() {
        let mut store = Store {
            folders: vec!["a".into(), "a/b".into(), "ab".into()],
            sessions: vec![session("a/b"), session("ab")],
            icons: [("a/b".to_string(), "x".to_string())].into(),
            ..Default::default()
        };
        store.rename_folder("a", "z");
        assert_eq!(store.folders, ["ab", "z", "z/b"]);
        assert_eq!(store.sessions[0].folder, "z/b");
        assert_eq!(store.sessions[1].folder, "ab");
        assert!(store.icons.contains_key("z/b"));
    }

    #[test]
    fn styles_are_inherited_from_groups() {
        let style = |theme: &str, tab: &str| TabStyle {
            theme: theme.into(),
            tab: tab.into(),
            ..Default::default()
        };
        let mut store = Store {
            group_styles: [
                ("prod".to_string(), style("Monokai", "#ff0000")),
                ("prod/db".to_string(), style("", "#00ff00")),
            ]
            .into(),
            ..Default::default()
        };
        let mut s = session("prod/db");
        assert_eq!(store.style_of(&s), style("Monokai", "#00ff00"));
        s.style.theme = "Nord".into();
        assert_eq!(store.style_of(&s), style("Nord", "#00ff00"));
        store.group_styles.get_mut("prod").unwrap().background = "#200000".into();
        assert_eq!(store.style_of(&s).background, "");
        s.style.theme.clear();
        assert_eq!(store.style_of(&s).background, "#200000");
        assert_eq!(store.style_of(&session("test")), TabStyle::default());
        store.rename_folder("prod", "live");
        assert_eq!(store.group_style("live/db").theme, "Monokai");
        store.remove_folder("live");
        assert!(store.group_styles.is_empty());
    }

    #[test]
    fn parents_are_listed() {
        let store = Store {
            sessions: vec![session("x/y/z")],
            ..Default::default()
        };
        assert_eq!(store.all_folders(), ["x", "x/y", "x/y/z"]);
    }

    fn plain(loaded: Loaded) -> Store {
        match loaded {
            Loaded::Plain(store) => store,
            Loaded::Locked(_) => panic!("encrypted"),
        }
    }

    #[test]
    fn save_and_load_plain_and_encrypted() {
        let dir = std::env::temp_dir().join(format!("xtemir-test-{}", std::process::id()));
        let path = dir.join("sessions.json");
        let store = Store {
            folders: vec!["f".into()],
            sessions: vec![session("secret-folder")],
            ..Default::default()
        };
        store.save(&path, None).unwrap();
        assert_eq!(plain(Store::load(&path).unwrap()).sessions, store.sessions);

        let vault = Vault::create("pw").unwrap();
        store.save(&path, Some(&vault)).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("secret-folder"));
        let Loaded::Locked(envelope) = Store::load(&path).unwrap() else {
            panic!("not encrypted");
        };
        assert_eq!(
            Store::unlock(&envelope, "pw").unwrap().0.sessions,
            store.sessions
        );

        fs::write(&path, "not json").unwrap();
        assert!(Store::load(&path).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_keeps_a_backup_of_the_file_it_replaces() {
        let dir = std::env::temp_dir().join(format!("xtemir-bak-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sessions.json");
        let mut store = Store::default();
        store.sessions.push(session(""));
        store.save(&path, None).unwrap();
        // First write of the run: nothing to back up yet, the next one copies.
        Store::default().save(&path, None).unwrap();
        let bak = path.with_extension("json.bak");
        assert_eq!(crate::recover::count(&bak), Some(1));
        assert_eq!(crate::recover::count(&path), Some(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn moving_keeps_emptied_folders() {
        let mut store = Store {
            sessions: vec![session("old")],
            ..Default::default()
        };
        store.move_sessions(&[0, 9], "new");
        assert_eq!(store.all_folders(), ["new", "old"]);
    }
}

fn tag_cell() -> &'static std::sync::RwLock<crate::settings::TagSettings> {
    static CELL: std::sync::OnceLock<std::sync::RwLock<crate::settings::TagSettings>> =
        std::sync::OnceLock::new();
    CELL.get_or_init(Default::default)
}

/// Hands the tag settings to the code that draws tags and picks them.
pub fn set_tag_settings(cfg: &crate::settings::TagSettings) {
    if let Ok(mut w) = tag_cell().write() {
        *w = cfg.clone();
    }
}

pub fn tag_settings() -> crate::settings::TagSettings {
    tag_cell().read().map(|r| r.clone()).unwrap_or_default()
}

/// How a tag is set up; PROD and PRODUCTION count as alerts when not listed.
pub fn tag_def(tag: &str) -> Option<crate::settings::TagDef> {
    let cfg = tag_cell().read().ok()?;
    if let Some(d) = cfg.defs.iter().find(|d| d.name.eq_ignore_ascii_case(tag)) {
        return Some(d.clone());
    }
    matches!(tag, "PROD" | "PRODUCTION").then(|| crate::settings::TagDef {
        name: tag.into(),
        color: "#e5484d".into(),
        banner: true,
        border: true,
        banner_text: String::new(),
        ..crate::settings::TagDef::default()
    })
}

/// `*` and `?` match, case does not matter.
pub fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.trim().to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    if p.is_empty() {
        return false;
    }
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod glob_tests {
    use super::glob;

    #[test]
    fn patterns_match_without_case() {
        assert!(glob("*prod*", "Web-PROD-1"));
        assert!(glob("db?.lan", "db1.lan"));
        assert!(!glob("*prod*", "staging"));
        assert!(!glob("", "x"));
    }
}

/// `#rrggbb` to a colour; `None` when it is not one.
pub fn parse_hex(text: &str) -> Option<eframe::egui::Color32> {
    let h = text.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(eframe::egui::Color32::from_rgb(
        (v >> 16) as u8,
        (v >> 8) as u8,
        v as u8,
    ))
}

/// The colour of a tag chip: set in Options > Window > Tags, else PROD red,
/// TEST/STAGING amber, DEV green.
pub fn tag_color(tag: &str) -> eframe::egui::Color32 {
    if let Some(def) = tag_def(tag) {
        return def_color(&def);
    }
    let p = crate::theme::current();
    match tag {
        "PROD" | "PRODUCTION" => p.error,
        "TEST" | "STAGING" | "BACKUP" => p.warn,
        "DEV" => p.ok,
        _ => p.accent,
    }
}

/// The colour of a tag as it is set up. The three colours that the program
/// puts in by itself take the red, amber and green of the theme, so that they
/// can be read on light and dark themes alike.
pub fn def_color(def: &crate::settings::TagDef) -> eframe::egui::Color32 {
    let p = crate::theme::current();
    match def.color.trim().to_ascii_lowercase().as_str() {
        "#e5484d" => p.error,
        "#e8a317" => p.warn,
        "#36b5a8" => p.ok,
        other => parse_hex(other).unwrap_or(p.accent),
    }
}

/// How a tag chip is drawn: border, fill (None: transparent), opacity 0..1 and font size.
pub struct TagLook {
    pub border: eframe::egui::Color32,
    pub fill: Option<eframe::egui::Color32>,
    pub opacity: f32,
    pub font: f32,
}

/// The look of a tag in the Sessions panel (`tab` false) or on a tab (`tab` true).
pub fn tag_look(tag: &str, tab: bool) -> TagLook {
    let base = tag_color(tag);
    let def = tag_def(tag).unwrap_or_default();
    let cfg = tag_settings();
    let (own_border, own_fill, opacity, font) = if tab {
        (
            parse_hex(&cfg.tab_border_color),
            parse_hex(&cfg.tab_bg),
            cfg.tab_opacity,
            cfg.tab_font_size,
        )
    } else {
        (None, parse_hex(&def.bg), def.opacity, def.font_size)
    };
    TagLook {
        border: own_border.unwrap_or(base),
        fill: own_fill.or_else(|| if tab { parse_hex(&def.bg) } else { None }),
        opacity: (opacity as f32 / 100.0).clamp(0.1, 1.0),
        font: font.clamp(6, 24) as f32,
    }
}

#[cfg(test)]
mod legacy_tests {
    use super::*;

    #[test]
    fn old_bool_values_migrate() {
        let s: Session = serde_json::from_str(r#"{"legacy_algorithms":true}"#).unwrap();
        assert_eq!(s.legacy_algorithms, Legacy::On);
        assert_eq!(s.legacy_sftp, Legacy::Default);
        let s: Session = serde_json::from_str(r#"{"legacy_algorithms":false}"#).unwrap();
        assert_eq!(s.legacy_algorithms, Legacy::Default);
        let s: Session = serde_json::from_str(r#"{"legacy_sftp":"off"}"#).unwrap();
        assert!(!s.legacy_sftp.resolve(true));
        let back: Session = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.legacy_sftp, Legacy::Off);
    }
}
