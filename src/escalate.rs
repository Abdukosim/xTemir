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
    match kind {
        "off" => false,
        "su" => {
            low == "password:" || low == "password" || low.ends_with("password:") && low.len() < 24
        }
        "doas" => low.starts_with("doas (") && low.contains("password"),
        "custom" => !custom.trim().is_empty() && low.contains(&custom.trim().to_lowercase()),
        _ => {
            low.contains("[sudo] password")
                || low.starts_with("[sudo]") && low.ends_with(':')
                || low.starts_with("password for ") && low.ends_with(':')
        }
    }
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
        assert!(!is_prompt("", "", "user@srv:~$ "));
        assert!(is_prompt("su", "", "Password:"));
        assert!(!is_prompt("su", "", "[sudo] password for user:"));
        assert!(is_prompt("doas", "", "doas (user@srv) password:"));
        assert!(is_prompt("custom", "Enter secret", "Please Enter Secret:"));
        assert!(!is_prompt("custom", "", "password:"));
        assert!(!is_prompt("off", "", "[sudo] password for user:"));
    }
}
