//! Privilege escalation prompts (sudo, su, doas or a custom tool) that the
//! terminal shows, and the KeePass field that holds their password.

/// Kinds of a session's `escalation` setting: key, name.
pub const KINDS: &[(&str, &str)] = &[
    ("", "sudo"),
    ("su", "su"),
    ("doas", "doas"),
    ("custom", "Custom tool"),
    ("off", "None"),
];

/// Does `line` (where the cursor is) ask for the password of this host's tool?
/// `custom` is a text that the prompt of a custom tool contains.
pub fn is_prompt(kind: &str, custom: &str, line: &str) -> bool {
    let low = line.trim().to_lowercase();
    // Chinese and Japanese prompts end with a full-width colon.
    let colon = low.ends_with(':') || low.ends_with('：');
    match kind {
        "off" => false,
        "su" => {
            rs_prompt("su", &low)
                || low == "password"
                || colon
                    && low.chars().count() < 24
                    && (low.ends_with("password:") || low == "пароль:")
        }
        "doas" => low.starts_with("doas (") && low.contains("password"),
        "custom" => !custom.trim().is_empty() && low.contains(&custom.trim().to_lowercase()),
        _ => {
            low.contains("[sudo] password")
                || low.starts_with("[sudo]") && colon
                || low.starts_with("password for ") && colon
                || rs_prompt("sudo", &low)
        }
    }
}

/// The prompt of sudo-rs (the sudo of Ubuntu 25.10 and later):
/// `[sudo: authenticate] Password:`. The tag is translated, and the same form
/// is used for one-time codes and visible questions, so the text after it has
/// to name a password.
fn rs_prompt(tool: &str, low: &str) -> bool {
    const WORDS: &[&str] = &[
        "password",
        "пароль",
        "parol",
        "passwort",
        "mot de passe",
        "contraseña",
        "密码",
        "パスワード",
    ];
    let Some((_, asked)) = low
        .strip_prefix('[')
        .and_then(|l| l.strip_prefix(tool))
        .and_then(|l| l.strip_prefix(':'))
        .and_then(|l| l.split_once(']'))
    else {
        return false;
    };
    (asked.ends_with(':') || asked.ends_with('：')) && WORDS.iter().any(|w| asked.contains(w))
}

/// The custom field of the KeePass entry that is tried first.
pub fn field(kind: &str) -> &'static str {
    if kind == "su" { "root" } else { "sudo" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts() {
        assert!(is_prompt("", "", "[sudo] password for user: "));
        assert!(is_prompt("", "", "[sudo] пароль для user:"));
        assert!(is_prompt("", "", "[sudo] user 的密码："));
        assert!(is_prompt("", "", "[sudo: authenticate] Password: "));
        assert!(is_prompt("", "", "[sudo: проверка] Пароль:"));
        assert!(!is_prompt(
            "",
            "",
            "[sudo: authenticate] Verification code:"
        ));
        assert!(!is_prompt(
            "",
            "",
            "[sudo: Authentication failed, try again.]"
        ));
        assert!(is_prompt("su", "", "[su: authenticate] Password:"));
        assert!(is_prompt("su", "", "Пароль:"));
        assert!(!is_prompt("", "", "Password:"));
        assert!(!is_prompt("", "", "user@srv:~$ "));
        assert!(is_prompt("su", "", "Password:"));
        assert!(!is_prompt("su", "", "[sudo] password for user:"));
        assert!(is_prompt("doas", "", "doas (user@srv) password:"));
        assert!(is_prompt("custom", "Enter secret", "Please Enter Secret:"));
        assert!(!is_prompt("custom", "", "password:"));
        assert!(!is_prompt("off", "", "[sudo] password for user:"));
    }
}
