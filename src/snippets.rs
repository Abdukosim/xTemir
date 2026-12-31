//! Snippets: which ones apply to a host, and `{variable}` filling.
//!
//! Priority when two have the same name: host > group / tag > global.

use std::collections::BTreeMap;

use crate::config::Session;
use crate::settings::{Snippet, SnippetScope};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Global,
    Group,
    Tag,
    Host,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Origin::Global => "GLOBAL",
            Origin::Group => "GROUP",
            Origin::Tag => "TAG",
            Origin::Host => "HOST",
        }
    }

    fn rank(self) -> u8 {
        match self {
            Origin::Global => 0,
            Origin::Group | Origin::Tag => 1,
            Origin::Host => 2,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Resolved {
    pub snippet: Snippet,
    pub origin: Origin,
    /// Position in its own list (the session's, or the global one).
    pub index: usize,
}

fn in_group(folder: &str, group: &str) -> bool {
    let group = group.trim().trim_matches('/');
    !group.is_empty()
        && (folder == group
            || folder
                .strip_prefix(group)
                .is_some_and(|rest| rest.starts_with('/')))
}

/// The snippets that apply to a host, one per name.
pub fn resolve_with(
    global: &[Snippet],
    host: &[Snippet],
    folder: &str,
    tags: &[String],
) -> Vec<Resolved> {
    let mut out: Vec<Resolved> = Vec::new();
    let mut put = |snippet: &Snippet, origin: Origin, index: usize| {
        match out.iter_mut().find(|r| r.snippet.name == snippet.name) {
            Some(old) if old.origin.rank() >= origin.rank() => {}
            Some(old) => {
                *old = Resolved {
                    snippet: snippet.clone(),
                    origin,
                    index,
                }
            }
            None => out.push(Resolved {
                snippet: snippet.clone(),
                origin,
                index,
            }),
        }
    };
    for (i, s) in global.iter().enumerate() {
        match &s.scope {
            SnippetScope::Global => put(s, Origin::Global, i),
            SnippetScope::Group(g) if in_group(folder, g) => put(s, Origin::Group, i),
            SnippetScope::Tag(t)
                if tags.iter().any(|x| x.eq_ignore_ascii_case(t.trim())) =>
            {
                put(s, Origin::Tag, i)
            }
            _ => {}
        }
    }
    for (i, s) in host.iter().enumerate() {
        put(s, Origin::Host, i);
    }
    out
}

/// The snippets for the session of the active tab; without one, the global ones.
pub fn resolve(global: &[Snippet], session: Option<&Session>) -> Vec<Resolved> {
    match session {
        Some(s) => resolve_with(global, &s.snippets, &s.folder, &s.tag_list()),
        None => resolve_with(global, &[], "", &[]),
    }
}

/// `{host} {user} {port} {name}` and the host's own `vars`.
pub fn known_vars(session: &Session) -> BTreeMap<String, String> {
    let mut m = session.vars.clone();
    m.insert("host".into(), session.host.clone());
    m.insert("user".into(), session.user.clone());
    m.insert("port".into(), session.port.to_string());
    m.insert("name".into(), session.name.clone());
    m.retain(|k, v| !(v.is_empty() && matches!(k.as_str(), "host" | "user")));
    m
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Fills `{name}` from `vars`. Returns the text and the names that were not
/// found (left as written). `${HOME}` and `{ not a name }` stay untouched.
pub fn expand(text: &str, vars: &BTreeMap<String, String>) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut missing: Vec<String> = Vec::new();
    let mut rest = text;
    let mut prev: Option<char> = None;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let before = rest[..open].chars().last().or(prev);
        let after = &rest[open + 1..];
        let name = after.find('}').map(|c| &after[..c]);
        match name {
            Some(n) if before != Some('$') && is_ident(n) => {
                if let Some(v) = vars.get(n) {
                    out.push_str(v);
                } else {
                    out.push('{');
                    out.push_str(n);
                    out.push('}');
                    if !missing.iter().any(|m| m == n) {
                        missing.push(n.to_string());
                    }
                }
                rest = &after[n.len() + 1..];
                prev = Some('}');
            }
            _ => {
                out.push('{');
                rest = after;
                prev = Some('{');
            }
        }
    }
    out.push_str(rest);
    (out, missing)
}

/// The text as typed into the terminal: lines joined with Enter.
pub fn to_input(text: &str, enter: bool) -> String {
    let mut t = text.replace("\r\n", "\n").replace('\n', "\r");
    if enter && !t.ends_with('\r') {
        t.push('\r');
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sn(name: &str, text: &str, scope: SnippetScope) -> Snippet {
        Snippet {
            name: name.into(),
            text: text.into(),
            scope,
            ..Default::default()
        }
    }

    fn tags(t: &[&str]) -> Vec<String> {
        t.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn host_beats_group_beats_global() {
        let global = vec![
            sn("up", "global", SnippetScope::Global),
            sn("up", "group", SnippetScope::Group("Prod".into())),
            sn("only-global", "g", SnippetScope::Global),
        ];
        let host = vec![sn("up", "host", SnippetScope::Global)];
        let r = resolve_with(&global, &host, "Prod/Web", &tags(&[]));
        let up = r.iter().find(|r| r.snippet.name == "up").unwrap();
        assert_eq!((up.snippet.text.as_str(), up.origin), ("host", Origin::Host));
        assert_eq!(r.len(), 2);
        let r = resolve_with(&global, &[], "Prod/Web", &tags(&[]));
        let up = r.iter().find(|r| r.snippet.name == "up").unwrap();
        assert_eq!((up.snippet.text.as_str(), up.origin), ("group", Origin::Group));
        let r = resolve_with(&global, &[], "Test", &tags(&[]));
        let up = r.iter().find(|r| r.snippet.name == "up").unwrap();
        assert_eq!(up.origin, Origin::Global);
    }

    #[test]
    fn group_and_tag_filters() {
        let global = vec![
            sn("a", "1", SnippetScope::Group("Prod".into())),
            sn("b", "2", SnippetScope::Tag("prod".into())),
        ];
        assert!(resolve_with(&global, &[], "Production", &tags(&[])).is_empty());
        assert!(resolve_with(&global, &[], "", &tags(&["DEV"])).is_empty());
        let r = resolve_with(&global, &[], "Prod", &tags(&["PROD"]));
        assert_eq!(r.len(), 2);
        assert_eq!(r[1].origin, Origin::Tag);
    }

    #[test]
    fn expands_variables() {
        let mut vars = BTreeMap::new();
        vars.insert("host".to_string(), "h1".to_string());
        vars.insert("service".to_string(), "nginx".to_string());
        let (t, miss) = expand("ssh {host} {service} ${HOME} {a b} {}", &vars);
        assert_eq!(t, "ssh h1 nginx ${HOME} {a b} {}");
        assert!(miss.is_empty());
        let (t, miss) = expand("{x} {y} {x}", &vars);
        assert_eq!(t, "{x} {y} {x}");
        assert_eq!(miss, ["x", "y"]);
    }

    #[test]
    fn builtin_vars_come_from_session() {
        let mut s = Session {
            name: "web".into(),
            host: "10.0.0.5".into(),
            user: "root".into(),
            port: 2222,
            ..Default::default()
        };
        s.vars.insert("service".into(), "nginx".into());
        let (t, miss) = expand("{user}@{host}:{port} {name} {service}", &known_vars(&s));
        assert_eq!(t, "root@10.0.0.5:2222 web nginx");
        assert!(miss.is_empty());
    }

    #[test]
    fn old_format_is_global() {
        let s: Vec<Snippet> =
            serde_json::from_str(r#"[{"name":"x","text":"ls","enter":false}]"#).unwrap();
        assert_eq!(s[0].scope, SnippetScope::Global);
        assert!(!s[0].confirm && !s[0].enter && s[0].id.is_empty());
        let r = resolve_with(&s, &[], "any", &[]);
        assert_eq!(r[0].origin, Origin::Global);
    }

    #[test]
    fn input_lines() {
        assert_eq!(to_input("a\nb", true), "a\rb\r");
        assert_eq!(to_input("a\r\n", false), "a\r");
    }
}
