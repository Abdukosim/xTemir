//! Hands a saved password to `ssh`.
//!
//! `ssh` runs xTemir again as its askpass helper. The helper asks the main
//! program over a loopback connection, so the password is never put in the
//! environment, on a command line or in a file. It is given out once, and
//! only for the password prompt of this session's own user and host.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use zeroize::Zeroizing;

use crate::config::Session;

/// Tells the `xTemir` binary to act as the password prompt of `ssh`.
pub const ASKPASS_ENV: &str = "XTEMIR_ASKPASS";
const PORT_ENV: &str = "XTEMIR_ASKPASS_PORT";
const TOKEN_ENV: &str = "XTEMIR_ASKPASS_TOKEN";
/// Set when the prompt window may offer to save the password.
const SAVE_ENV: &str = "XTEMIR_ASKPASS_SAVE";
/// Starts a request to save the typed password instead of asking for one.
const SAVE_MARK: char = '\u{2}';

/// How long `ssh` may take to reach the password prompt.
const LIFETIME: Duration = Duration::from_secs(180);
const LIMIT: u64 = 4096;
/// What the proxy helper sends in place of an `ssh` prompt.
const PROXY_PROMPT: &str = "\u{1}proxy password";

/// Environment for an `ssh` whose prompts go to xTemir's own window.
pub fn window_prompts() -> Vec<(String, String)> {
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    vec![
        ("SSH_ASKPASS".into(), exe.to_string_lossy().into_owned()),
        ("SSH_ASKPASS_REQUIRE".into(), "force".into()),
        (ASKPASS_ENV.into(), "1".into()),
    ]
}

/// Whether `prompt` asks for the login password of `user` on `host`.
/// Anything else (a jump host, a key passphrase, a one time code, a host key
/// question) must not receive the password.
fn is_password_prompt(prompt: &str, user: &str, host: &str) -> bool {
    let prompt = prompt.trim_end();
    // `password` method: "user@host's password:".
    // `keyboard-interactive`: "(user@host) Password:".
    let target = if let Some(target) = prompt.strip_suffix("'s password:") {
        target
    } else if let Some((target, rest)) = prompt.strip_prefix('(').and_then(|p| p.split_once(") ")) {
        if !rest.eq_ignore_ascii_case("password:") {
            return false;
        }
        target
    } else {
        return false;
    };
    let Some((asked_user, asked_host)) = target.rsplit_once('@') else {
        return false;
    };
    let user_matches = if user.is_empty() {
        // `ssh` picked the name; it cannot contain these.
        !asked_user.is_empty() && !asked_user.contains(['(', ')', ' '])
    } else {
        asked_user == user
    };
    user_matches && asked_host.eq_ignore_ascii_case(host)
}

/// Whether `prompt` asks for a one-time code (a second factor) of this login.
fn is_code_prompt(prompt: &str, user: &str, host: &str) -> bool {
    let prompt = prompt.trim();
    // `keyboard-interactive` adds "(user@host) " in front.
    let text = match prompt.strip_prefix('(').and_then(|p| p.split_once(") ")) {
        Some((target, rest)) => {
            let Some((asked_user, asked_host)) = target.rsplit_once('@') else {
                return false;
            };
            if (!user.is_empty() && asked_user != user) || !asked_host.eq_ignore_ascii_case(host) {
                return false;
            }
            rest
        }
        None => prompt,
    };
    let text = text
        .trim()
        .trim_end_matches(':')
        .trim()
        .to_ascii_lowercase();
    matches!(
        text.as_str(),
        "verification code"
            | "enter verification code"
            | "authenticator code"
            | "one-time password"
            | "one time password"
            | "otp"
            | "token"
            | "enter token"
            | "two-factor code"
            | "2fa code"
            | "mfa code"
            | "totp"
    )
}

/// A password the user typed in the prompt window and asked to save.
pub struct Saved {
    pub name: String,
    pub host: String,
    pub user: String,
    pub password: Zeroizing<String>,
}

static SAVED: std::sync::Mutex<Vec<Saved>> = std::sync::Mutex::new(Vec::new());

/// Passwords to be saved, handed to the program once.
pub fn take_saved() -> Vec<Saved> {
    std::mem::take(&mut *SAVED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A password waiting for one `ssh` to ask for it. Dropping it withdraws it.
pub struct Offer {
    /// The login password, for programs that are not `ssh` (FTP).
    plain: Option<Box<Zeroizing<String>>>,
    envs: Vec<(String, String)>,
    withdrawn: Arc<AtomicBool>,
}

impl Offer {
    /// `password` is for the server, `proxy_password` for the proxy.
    #[cfg(test)]
    pub fn new(
        session: &Session,
        password: Option<Zeroizing<String>>,
        proxy_password: Option<Zeroizing<String>>,
        otp: Option<crate::totp::Totp>,
        can_save: bool,
    ) -> Result<Self> {
        Self::with_code_tries(session, password, proxy_password, otp, can_save, 3)
    }

    /// Like `new`, but the one time code is given out at most `tries` times.
    pub fn with_code_tries(
        session: &Session,
        password: Option<Zeroizing<String>>,
        proxy_password: Option<Zeroizing<String>>,
        otp: Option<crate::totp::Totp>,
        can_save: bool,
        tries: u8,
    ) -> Result<Self> {
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("cannot open a local port")?;
        listener.set_nonblocking(true)?;
        let mut random = [0u8; 32];
        getrandom::fill(&mut random).context("no random numbers")?;
        let token: String = random.iter().map(|b| format!("{b:02x}")).collect();

        let mut envs = window_prompts();
        envs.push((PORT_ENV.into(), listener.local_addr()?.port().to_string()));
        envs.push((TOKEN_ENV.into(), token.clone()));
        if can_save {
            envs.push((SAVE_ENV.into(), "1".into()));
        }

        let plain = password.clone().map(Box::new);
        let withdrawn = Arc::new(AtomicBool::new(false));
        let stop = withdrawn.clone();
        let (user, host) = (session.user.clone(), session.host.clone());
        let name = session.name.clone();
        let (mut password, mut proxy_password) = (password, proxy_password);
        // A wrong code is asked again: the code may be given out a few times.
        let mut otp = otp.map(|t| (t, tries));
        std::thread::spawn(move || {
            let started = Instant::now();
            while !stop.load(Ordering::Relaxed)
                && started.elapsed() < LIFETIME
                && (password.is_some() || proxy_password.is_some() || otp.is_some() || can_save)
            {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = serve(
                            stream,
                            &token,
                            &user,
                            &host,
                            &mut password,
                            &mut proxy_password,
                            &mut otp,
                            can_save.then_some(&name),
                        );
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        });
        Ok(Self {
            plain,
            envs,
            withdrawn,
        })
    }

    pub fn password(&self) -> Option<&str> {
        self.plain.as_ref().map(|p| p.as_str())
    }

    pub fn envs(&self) -> &[(String, String)] {
        &self.envs
    }
}

impl Drop for Offer {
    fn drop(&mut self) {
        self.withdrawn.store(true, Ordering::Relaxed);
    }
}

/// Answers one request; a password that was given out is gone.
fn serve(
    mut stream: TcpStream,
    token: &str,
    user: &str,
    host: &str,
    password: &mut Option<Zeroizing<String>>,
    proxy_password: &mut Option<Zeroizing<String>>,
    otp: &mut Option<(crate::totp::Totp, u8)>,
    save_as: Option<&String>,
) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut request = String::new();
    Read::take(&mut stream, LIMIT).read_to_string(&mut request)?;
    let Some((given, prompt)) = request.split_once('\n') else {
        return Ok(());
    };
    if let Some(save) = prompt.strip_prefix(SAVE_MARK) {
        // "prompt\npassword": only the own password prompt may be saved.
        if given == token
            && let Some(name) = save_as
            && let Some((asked, typed)) = save.split_once('\n')
            && !typed.is_empty()
            && is_password_prompt(asked, user, host)
        {
            SAVED.lock().unwrap_or_else(|e| e.into_inner()).push(Saved {
                name: name.clone(),
                host: host.to_string(),
                user: user.to_string(),
                password: Zeroizing::new(typed.to_string()),
            });
            stream.write_all(b"P")?;
        } else {
            stream.write_all(b"N")?;
        }
        return Ok(());
    }
    if given == token
        && is_code_prompt(prompt, user, host)
        && let Some((totp, left)) = otp
        && *left > 0
    {
        *left -= 1;
        stream.write_all(b"P")?;
        stream.write_all(totp.now().as_bytes())?;
        return Ok(());
    }
    let slot = if given != token {
        None
    } else if prompt == PROXY_PROMPT {
        Some(proxy_password)
    } else if is_password_prompt(prompt, user, host) {
        Some(password)
    } else {
        None
    };
    match slot.and_then(Option::take) {
        Some(secret) => {
            stream.write_all(b"P")?;
            stream.write_all(secret.as_bytes())?;
        }
        None => stream.write_all(b"N")?,
    }
    Ok(())
}

fn request(port: u16, token: &str, prompt: &str) -> Option<Zeroizing<String>> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).ok()?;
    // The server side may wait for the next code to start.
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .ok()?;
    stream
        .write_all(format!("{token}\n{prompt}").as_bytes())
        .ok()?;
    stream.shutdown(std::net::Shutdown::Write).ok()?;
    let mut reply = Zeroizing::new(String::new());
    Read::take(&mut stream, LIMIT)
        .read_to_string(&mut reply)
        .ok()?;
    reply.strip_prefix('P').map(|p| Zeroizing::new(p.into()))
}

/// Used by the prompt window: whether it may offer "Save password".
pub fn can_save(prompt: &str) -> bool {
    std::env::var_os(SAVE_ENV).is_some()
        && std::env::var_os(PORT_ENV).is_some()
        && prompt.to_ascii_lowercase().contains("password")
        && !prompt.to_ascii_lowercase().contains("passphrase")
}

/// Used by the prompt window: asks the program to save a typed password.
pub fn save(prompt: &str, password: &str) {
    let (Some(port), Some(token)) = (
        std::env::var(PORT_ENV).ok().and_then(|p| p.parse().ok()),
        std::env::var(TOKEN_ENV).ok(),
    ) else {
        return;
    };
    let _ = request(port, &token, &format!("{SAVE_MARK}{prompt}\n{password}"));
}

/// Used by the proxy helper: the saved password of the proxy.
pub fn fetch_proxy_password() -> Option<Zeroizing<String>> {
    fetch(PROXY_PROMPT)
}

/// Used by the helper process: the saved password, if this prompt gets one.
pub fn fetch(prompt: &str) -> Option<Zeroizing<String>> {
    let port = std::env::var(PORT_ENV).ok()?.parse().ok()?;
    let token = std::env::var(TOKEN_ENV).ok()?;
    request(port, &token, prompt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_own_password_prompt_matches() {
        let ok = |p| is_password_prompt(p, "root", "Web1");
        assert!(ok("root@web1's password: "));
        assert!(ok("(root@web1) Password: "));
        assert!(ok("(root@web1) password:"));
        assert!(!ok("admin@web1's password: "));
        assert!(!ok("root@bastion's password: "));
        assert!(!ok("(root@bastion) Password: "));
        assert!(!ok("(root@web1) Verification code: "));
        // A server controls the text after the client's own prefix.
        assert!(!ok("(x@evil) root@web1's password: "));
        assert!(!ok("Enter passphrase for key '/home/a/.ssh/id': "));
        assert!(!ok(
            "Are you sure you want to continue connecting (yes/no/[fingerprint])? "
        ));
        assert!(is_password_prompt("me@h's password: ", "", "h"));
        assert!(!is_password_prompt("(a@evil) x@h's password: ", "", "h"));
    }

    #[test]
    fn code_prompts_are_recognised() {
        assert!(is_code_prompt("Verification code: ", "root", "web1"));
        assert!(is_code_prompt(
            "(root@web1) Verification code: ",
            "root",
            "Web1"
        ));
        assert!(is_code_prompt("(root@web1) OTP:", "", "web1"));
        assert!(!is_code_prompt(
            "(root@other) Verification code: ",
            "root",
            "web1"
        ));
        assert!(!is_code_prompt(
            "(admin@web1) Verification code: ",
            "root",
            "web1"
        ));
        assert!(!is_code_prompt("root@web1's password: ", "root", "web1"));
        assert!(!is_code_prompt(
            "Enter passphrase for key 'x': ",
            "root",
            "web1"
        ));
    }

    #[test]
    fn a_code_is_given_to_code_prompts_a_few_times() {
        let session = Session {
            host: "h".into(),
            user: "u".into(),
            ..Default::default()
        };
        let totp = crate::totp::Totp::new("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", "", "", "");
        let offer = Offer::new(&session, None, None, totp, false).unwrap();
        let var = |name: &str| {
            let (_, value) = offer.envs().iter().find(|(n, _)| n == name).unwrap();
            value.clone()
        };
        let port = var(PORT_ENV).parse().unwrap();
        let token = var(TOKEN_ENV);
        assert!(request(port, "guess", "Verification code: ").is_none());
        assert!(request(port, &token, "(x@evil) Verification code: ").is_none());
        let code = request(port, &token, "(u@h) Verification code: ").unwrap();
        assert_eq!(code.len(), 6);
        // A password prompt does not get a code.
        assert!(request(port, &token, "u@h's password: ").is_none());
    }

    #[test]
    fn handed_out_once_and_only_with_the_token() {
        let session = Session {
            host: "h".into(),
            user: "u".into(),
            ..Default::default()
        };
        let offer = Offer::new(
            &session,
            Some(Zeroizing::new("secret".into())),
            Some(Zeroizing::new("proxy secret".into())),
            None,
            false,
        )
        .unwrap();
        let var = |name: &str| {
            let (_, value) = offer.envs().iter().find(|(n, _)| n == name).unwrap();
            value.clone()
        };
        assert!(offer.envs().iter().all(|(_, v)| !v.contains("secret")));
        let port = var(PORT_ENV).parse().unwrap();
        let token = var(TOKEN_ENV);
        assert!(request(port, "guess", "u@h's password: ").is_none());
        assert!(request(port, &token, "u@other's password: ").is_none());
        let got = request(port, &token, "u@h's password: ").unwrap();
        assert_eq!(got.as_str(), "secret");
        // The second try is a retry after a wrong password: ask the user.
        assert!(request(port, &token, "u@h's password: ").is_none());
        // The proxy password is separate, and does not answer ssh prompts.
        assert!(request(port, "guess", PROXY_PROMPT).is_none());
        let got = request(port, &token, PROXY_PROMPT).unwrap();
        assert_eq!(got.as_str(), "proxy secret");
        assert!(request(port, &token, PROXY_PROMPT).is_none());
    }
}
