//! Makes an SSH key pair for xTemir and puts the public key on a server
//! (what `ssh-copy-id` does), asking for the login password once.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::config::Session;

/// Where the key of xTemir is kept.
pub fn key_path() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default();
    let ssh = home.join(".ssh");
    // The key made before the rename keeps working.
    let old = ssh.join("tabterm_ed25519");
    if old.exists() {
        return old;
    }
    ssh.join("xtemir_ed25519")
}

/// Makes the key pair when it is not there yet; gives the public key line.
pub fn ensure_key() -> Result<String> {
    let path = key_path();
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let made = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "xTemir", "-f"])
            .arg(&path)
            .stdin(Stdio::null())
            .output()
            .context("cannot start `ssh-keygen`")?;
        if !made.status.success() {
            bail!(
                "ssh-keygen failed: {}",
                String::from_utf8_lossy(&made.stderr).trim()
            );
        }
    }
    let mut public = path.into_os_string();
    public.push(".pub");
    let line = std::fs::read_to_string(&public).context("cannot read the public key")?;
    let line = line.trim().to_string();
    if line.is_empty() || line.contains(['\n', '\r', '\'', '"']) {
        bail!("the public key file is not usable");
    }
    Ok(line)
}

/// Puts the public key into `~/.ssh/authorized_keys` of the server (once).
/// `envs` lets `ssh` ask for the password in a window of xTemir.
pub fn install(session: &Session, envs: &[(String, String)]) -> Result<()> {
    let public = ensure_key()?;
    // The key must not be used for this login: the password is what opens it.
    let plain = Session {
        identity_file: String::new(),
        x11: false,
        x11_trusted: false,
        ..session.clone()
    };
    let mut args = crate::ssh::args(&plain)?;
    let host = args.split_off(args.len() - 2);
    args.extend(["-o".into(), "PubkeyAuthentication=no".into()]);
    args.extend(host);
    args.push(
        "umask 077; mkdir -p ~/.ssh; k=$(cat); touch ~/.ssh/authorized_keys; \
         grep -qxF \"$k\" ~/.ssh/authorized_keys || echo \"$k\" >> ~/.ssh/authorized_keys"
            .into(),
    );
    let mut child = Command::new("ssh")
        .args(args)
        .envs(envs.iter().cloned())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot start `ssh`")?;
    if let Some(mut stdin) = child.stdin.take() {
        writeln!(stdin, "{public}")?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}
