//! Interface languages. English is the text in the program; every other
//! language is a file of `"English text" = "translation"` lines. Uzbek and
//! Russian are built in; more files (or a changed `uz.toml`) go into the `lang` folder
//! next to the sessions file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use serde::Deserialize;

/// Built-in languages: code and file text.
const BUILTIN: &[(&str, &str)] = &[
    ("uz", include_str!("../lang/uz.toml")),
    ("ru", include_str!("../lang/ru.toml")),
];

/// The chosen language.
#[derive(Default)]
struct Table {
    strings: HashMap<String, String>,
    /// The texts with `{placeholders}`, see [`msg`].
    patterns: Vec<Pattern>,
    /// What [`msg`] found before.
    seen: Mutex<HashMap<String, String>>,
}

/// A text with `{placeholders}`, cut at them.
struct Pattern {
    /// The fixed parts; one more than there are placeholders.
    fixed: Vec<String>,
    names: Vec<String>,
    translation: String,
}

static TABLE: RwLock<Option<Table>> = RwLock::new(None);

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    name: String,
    #[serde(default)]
    strings: HashMap<String, String>,
}

pub fn dir_of(sessions: &Path) -> PathBuf {
    sessions.with_file_name("lang")
}

/// The text in the chosen language; the English text when it is not translated.
pub fn tr(text: &str) -> String {
    if let Ok(guard) = TABLE.read()
        && let Some(table) = guard.as_ref()
        && let Some(found) = table.strings.get(text)
        && !found.is_empty()
    {
        return found.clone();
    }
    text.to_string()
}

/// Cuts `"{} of {total}"` into its fixed parts and the names between them.
fn cut(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut fixed, mut names) = (Vec::new(), Vec::new());
    let mut rest = text;
    let mut part = String::new();
    while let Some(at) = rest.find('{') {
        let Some(len) = rest[at..].find('}') else {
            break;
        };
        let name = &rest[at + 1..at + len];
        if name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            part.push_str(&rest[..at]);
            fixed.push(std::mem::take(&mut part));
            names.push(name.to_string());
        } else {
            part.push_str(&rest[..=at + len]);
        }
        rest = &rest[at + len + 1..];
    }
    part.push_str(rest);
    fixed.push(part);
    (fixed, names)
}

impl Pattern {
    fn new(key: &str, translation: &str) -> Option<Self> {
        let (fixed, names) = cut(key);
        let letters = fixed.iter().flat_map(|f| f.chars());
        (!names.is_empty() && letters.filter(|c| c.is_alphabetic()).count() > 1).then(|| Self {
            fixed,
            names,
            translation: translation.to_string(),
        })
    }

    /// How much fixed text there is: the most exact pattern goes first.
    fn weight(&self) -> usize {
        self.fixed.iter().map(String::len).sum()
    }

    /// What stands at the placeholders of `text`, when it has this form.
    fn take<'a>(&self, text: &'a str) -> Option<Vec<&'a str>> {
        let (first, last) = (self.fixed.first()?, self.fixed.last()?);
        let inner = text.strip_prefix(first.as_str())?;
        let mut rest = inner.strip_suffix(last.as_str())?;
        let mut found = Vec::new();
        for part in &self.fixed[1..self.fixed.len() - 1] {
            let (before, after) = rest.split_once(part.as_str())?;
            found.push(before);
            rest = after;
        }
        found.push(rest);
        Some(found)
    }

    fn fill(&self, found: &[String]) -> String {
        let (fixed, names) = cut(&self.translation);
        let mut out = fixed[0].clone();
        let mut next = 0;
        for (name, after) in names.iter().zip(&fixed[1..]) {
            let at = if name.is_empty() {
                next += 1;
                Some(next - 1)
            } else {
                self.names.iter().position(|n| n == name)
            };
            out.push_str(at.and_then(|i| found.get(i)).map_or("", String::as_str));
            out.push_str(after);
        }
        out
    }
}

impl Table {
    fn new(strings: HashMap<String, String>) -> Self {
        let mut patterns: Vec<Pattern> = strings
            .iter()
            .filter(|(k, v)| k.contains('{') && !v.is_empty())
            .filter_map(|(k, v)| Pattern::new(k, v))
            .collect();
        patterns.sort_by_key(|p| std::cmp::Reverse(p.weight()));
        Self {
            strings,
            patterns,
            seen: Mutex::default(),
        }
    }

    fn message(&self, text: &str, depth: u8) -> Option<String> {
        if let Some(found) = self.strings.get(text).filter(|t| !t.is_empty()) {
            return Some(found.clone());
        }
        if depth == 0 {
            return None;
        }
        let deeper = |part: &str| {
            self.message(part, depth - 1)
                .unwrap_or_else(|| part.to_string())
        };
        // Every line of a longer text is a message of its own.
        if text.contains('\n') {
            let lines: Vec<String> = text.split('\n').map(deeper).collect();
            return Some(lines.join("\n"));
        }
        if let Some((pattern, found)) = self
            .patterns
            .iter()
            .find_map(|p| p.take(text).map(|found| (p, found)))
        {
            // A single word is a name or a number, never a message.
            let found: Vec<String> = found
                .into_iter()
                .map(|f| {
                    if f.contains(' ') {
                        deeper(f)
                    } else {
                        f.to_string()
                    }
                })
                .collect();
            return Some(pattern.fill(&found));
        }
        // "what failed: why"
        let (what, why) = text.split_once(": ")?;
        Some(format!("{}: {}", deeper(what), deeper(why)))
    }
}

/// A finished message (a status, an error, a count) in the chosen language.
///
/// The program makes its messages in English. Here they are recognised by the
/// texts with `{placeholders}` in the language file, and the values in them are
/// put into the translation. A text nobody translated comes back as it is.
pub fn msg(text: &str) -> String {
    if let Ok(guard) = TABLE.read()
        && let Some(table) = guard.as_ref()
        && !table.strings.is_empty()
        && text.chars().any(char::is_alphabetic)
    {
        let mut seen = table.seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = seen.get(text) {
            return found.clone();
        }
        let found = table.message(text, 4).unwrap_or_else(|| text.to_string());
        // Texts with changing numbers must not pile up.
        if seen.len() > 2000 {
            seen.clear();
        }
        seen.insert(text.to_string(), found.clone());
        return found;
    }
    text.to_string()
}

fn read(text: &str) -> Option<File> {
    toml::from_str(text).ok()
}

/// Languages that can be chosen: code and name. A file in `dir` wins over a
/// built-in language of the same code.
pub fn available(dir: &Path) -> Vec<(String, String)> {
    let mut list = vec![("en".to_string(), "English".to_string())];
    let mut add = |code: &str, name: String| {
        let name = if name.is_empty() {
            code.to_string()
        } else {
            name
        };
        if let Some(old) = list.iter_mut().find(|(c, _)| c == code) {
            old.1 = name;
        } else {
            list.push((code.to_string(), name));
        }
    };
    for (code, text) in BUILTIN {
        add(code, read(text).map(|f| f.name).unwrap_or_default());
    }
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let code = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if code == "en" || code.is_empty() {
            continue;
        }
        if let Some(file) = std::fs::read_to_string(&path).ok().and_then(|t| read(&t)) {
            add(&code, file.name);
        }
    }
    list
}

/// Switches to a language. Returns a problem with its file, if any.
pub fn select(code: &str, dir: &Path) -> Option<String> {
    let mut table = HashMap::new();
    let mut problem = None;
    if code != "en" {
        if let Some((_, text)) = BUILTIN.iter().find(|(c, _)| *c == code)
            && let Some(file) = read(text)
        {
            table = file.strings;
        }
        let path = dir.join(format!("{code}.toml"));
        if let Ok(text) = std::fs::read_to_string(&path) {
            match read(&text) {
                // The file adds to the built-in text and wins over it.
                Some(file) => table.extend(file.strings.into_iter().filter(|(_, v)| !v.is_empty())),
                None => problem = Some(format!("{} cannot be read.", path.display())),
            }
        }
    }
    if let Ok(mut guard) = TABLE.write() {
        *guard = Some(Table::new(table));
    }
    problem
}

/// A file with every English text, to translate into a new language.
pub fn template() -> String {
    let mut keys: Vec<String> = BUILTIN
        .iter()
        .filter_map(|(_, text)| read(text))
        .flat_map(|f| f.strings.into_keys())
        .collect();
    keys.sort();
    keys.dedup();
    let mut out = String::from("name = \"My language\"\n\n[strings]\n");
    for key in keys {
        let quoted = toml::Value::String(key).to_string();
        out.push_str(&format!("{quoted} = \"\"\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests that choose a language wait for each other.
    static CHOSEN: Mutex<()> = Mutex::new(());

    fn strings(code: &str) -> HashMap<String, String> {
        let (_, text) = BUILTIN.iter().find(|(c, _)| *c == code).unwrap();
        read(text).unwrap().strings
    }

    #[test]
    fn untranslated_text_stays_english_and_uzbek_and_russian_are_built_in() {
        let _one = CHOSEN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = Path::new("/nonexistent");
        assert!(select("uz", dir).is_none());
        assert_eq!(tr("Cancel"), "Bekor qilish");
        assert_eq!(tr("no such text"), "no such text");
        assert!(select("ru", dir).is_none());
        assert_eq!(tr("Cancel"), "Отмена");
        select("en", dir);
        assert_eq!(tr("Cancel"), "Cancel");
        let codes: Vec<String> = available(dir).into_iter().map(|(c, _)| c).collect();
        assert_eq!(codes, ["en", "uz", "ru"]);
        assert_eq!(crate::settings::Settings::default().language, "en");
    }

    #[test]
    fn messages_are_translated_with_their_values() {
        let _one = CHOSEN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = Path::new("/nonexistent");
        select("ru", dir);
        assert_eq!(msg("Cancel"), "Отмена");
        assert_eq!(msg("7 item(s)"), "Элементов: 7");
        assert_eq!(msg("2 of 9 selected, 1.5 MB"), "Выбрано 2 из 9, 1.5 MB");
        // The reason inside a message, and every line of a longer one.
        assert_eq!(
            msg("Cannot export: cannot write /tmp/a: file no longer exists\nUnlocked."),
            "Не удалось экспортировать: не удалось записать /tmp/a: файла больше нет\nОткрыта."
        );
        // Names are not messages.
        assert_eq!(msg("Connecting to Group"), "Подключение к Group");
        assert_eq!(msg("web-01.example"), "web-01.example");
        select("en", dir);
        assert_eq!(msg("7 item(s)"), "7 item(s)");
    }

    #[test]
    fn the_languages_have_the_same_texts_and_placeholders() {
        let names = |text: &str| {
            let (_, mut names) = cut(text);
            names.sort();
            names
        };
        let (uz, ru) = (strings("uz"), strings("ru"));
        for (one, other) in [(&uz, &ru), (&ru, &uz)] {
            for (key, text) in one {
                assert!(other.contains_key(key), "only in one language: {key}");
                assert!(!text.is_empty(), "no translation: {key}");
                assert_eq!(names(key), names(text), "placeholders: {key}");
            }
        }
    }
}
