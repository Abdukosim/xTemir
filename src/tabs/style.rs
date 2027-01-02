//! Looks of the tab bar, its settings and the colours file `tabs_theme.toml`.

use egui::Color32;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

macro_rules! choice {
    ($name:ident { $($(#[$meta:meta])* $var:ident => $text:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            #[default]
            $($(#[$meta])* $var),+
        }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            pub fn name(self) -> &'static str {
                match self { $($name::$var => $text),+ }
            }
        }
    };
}

// The looks that are gone are still read, as the nearest one of these.
choice!(Look {
    #[serde(alias = "pill", alias = "chrome", alias = "boxed")]
    Classic => "Classic",
    Compact => "Compact",
    #[serde(alias = "underline")]
    Minimal => "Minimal",
});
choice!(Proto { Text => "Text (• SSH)", Badge => "Badge", Dot => "Colour dot", Off => "Off" });
choice!(Prod { Chip => "Red label", Dot => "Red dot", Off => "Off" });
choice!(Close { Right => "Right", Left => "Left", Hover => "Only on hover" });
choice!(Width { Auto => "Automatic", Fixed => "Fixed", Range => "Minimum and maximum" });

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabBarSettings {
    /// Which defaults the saved values were made with (see `migrate`).
    #[serde(default = "first_revision")]
    pub revision: u8,
    pub look: Look,
    pub proto: Proto,
    pub prod: Prod,
    /// The connection state of a tab: the colour of its icon, or a dot.
    pub host_dot: bool,
    pub close: Close,
    pub width: Width,
    pub fixed_width: f32,
    pub min_width: f32,
    pub max_width: f32,
    /// A dot on tabs in the background that printed something or rang.
    pub news: bool,
    /// `#rrggbb`; empty takes the accent of tabs_theme.toml.
    pub accent: String,
}

impl Default for TabBarSettings {
    fn default() -> Self {
        Self {
            revision: REVISION,
            look: Look::Classic,
            proto: Proto::Off,
            prod: Prod::Chip,
            host_dot: true,
            close: Close::Hover,
            width: Width::Auto,
            fixed_width: 170.0,
            min_width: 110.0,
            max_width: 240.0,
            news: true,
            accent: String::new(),
        }
    }
}

const REVISION: u8 = 1;

/// A file without a revision was saved before there was one.
fn first_revision() -> u8 {
    0
}

impl TabBarSettings {
    /// Once: the old defaults, which were saved with everything else, move to
    /// the new ones (no protocol text, the close button only on hover).
    pub fn migrate(&mut self) {
        if self.revision >= REVISION {
            return;
        }
        self.revision = REVISION;
        if self.proto == Proto::Text {
            self.proto = Proto::Off;
        }
        if self.close == Close::Right {
            self.close = Close::Hover;
        }
    }
}

/// Colours of the tabs as they are drawn: those of the theme, with the ones of
/// `tabs_theme.toml` over them.
#[derive(Clone, PartialEq)]
pub struct TabTheme {
    pub bar: Color32,
    pub active: Color32,
    pub hover: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub prod: Color32,
    pub border: Color32,
    pub ssh: Color32,
    pub rdp: Color32,
    pub vnc: Color32,
    pub terminal: Color32,
    pub other: Color32,
    /// Corner radius of Compact tabs.
    pub radius: f32,
}

impl TabTheme {
    /// Colour of a protocol label such as `SSH`.
    pub fn proto_color(&self, label: &str) -> Color32 {
        match label.to_ascii_uppercase().as_str() {
            "SSH" | "SFTP" => self.ssh,
            "RDP" => self.rdp,
            "VNC" => self.vnc,
            "TERMINAL" => self.terminal,
            _ => self.other,
        }
    }
}

/// What `tabs_theme.toml` sets; `None` follows the theme.
#[derive(Clone, PartialEq, Default)]
pub struct TabColors {
    bar: Option<Color32>,
    active: Option<Color32>,
    hover: Option<Color32>,
    text: Option<Color32>,
    dim: Option<Color32>,
    accent: Option<Color32>,
    prod: Option<Color32>,
    border: Option<Color32>,
    ssh: Option<Color32>,
    rdp: Option<Color32>,
    vnc: Option<Color32>,
    terminal: Option<Color32>,
    other: Option<Color32>,
    radius: Option<f32>,
}

impl TabColors {
    /// The colours to draw with on a theme.
    pub fn on(&self, p: &crate::theme::Palette) -> TabTheme {
        let mix = |t: f32| p.panel.lerp_to_gamma(p.text, t);
        TabTheme {
            bar: self.bar.unwrap_or(p.panel),
            active: self.active.unwrap_or(
                p.panel
                    .lerp_to_gamma(p.accent, if p.dark { 0.2 } else { 0.16 }),
            ),
            hover: self.hover.unwrap_or(mix(0.1)),
            text: self.text.unwrap_or(p.text),
            dim: self.dim.unwrap_or(p.weak_text),
            accent: self.accent.unwrap_or(p.accent),
            prod: self.prod.unwrap_or(p.error),
            border: self.border.unwrap_or(p.line),
            ssh: self.ssh.unwrap_or(p.accent),
            rdp: self.rdp.unwrap_or(p.ok),
            vnc: self.vnc.unwrap_or(p.info),
            terminal: self.terminal.unwrap_or(p.warn),
            other: self.other.unwrap_or(p.weak_text),
            radius: self.radius.unwrap_or(6.0),
        }
    }
}

pub const THEME_FILE: &str = "tabs_theme.toml";

pub fn theme_path(sessions: &Path) -> PathBuf {
    sessions.with_file_name(THEME_FILE)
}

/// The file with every key, to start from.
pub fn template() -> String {
    String::from(
        "# Colours of the tab bar (Options > Window > Tab bar). Every key is optional.\n\
         # Colours are \"#rrggbb\"; \"\" means automatic (follows the theme).\n\
         bar = \"\"\n\
         active = \"\"\n\
         hover = \"\"\n\
         text = \"\"\n\
         dim = \"\"\n\
         accent = \"\"\n\
         prod = \"\"\n\
         border = \"\"\n\
         \n# Protocol labels\n\
         ssh = \"\"\n\
         rdp = \"\"\n\
         vnc = \"\"\n\
         terminal = \"\"\n\
         other = \"\"\n\
         \n# Corner radius (Compact)\nradius = 6\n",
    )
}

/// The fixed colours that older versions wrote into the file by themselves.
/// Nobody chose them, so they count as automatic.
const OLD_DEFAULTS: &[(&str, &str)] = &[
    ("bar", "#211c18"),
    ("tab", "#2e2721"),
    ("active", "#3e342b"),
    ("hover", "#342c25"),
    ("text", "#e8dccd"),
    ("dim", "#a09486"),
    ("accent", "#e8943c"),
    ("prod", "#e25448"),
    ("border", "#463c32"),
    ("ssh", "#78be8c"),
    ("rdp", "#6ea0e6"),
    ("vnc", "#be8cdc"),
    ("terminal", "#dcbe64"),
    ("other", "#9aa5b1"),
];

#[derive(Deserialize, Default)]
struct ThemeFile {
    bar: Option<String>,
    active: Option<String>,
    hover: Option<String>,
    text: Option<String>,
    dim: Option<String>,
    accent: Option<String>,
    prod: Option<String>,
    border: Option<String>,
    ssh: Option<String>,
    rdp: Option<String>,
    vnc: Option<String>,
    terminal: Option<String>,
    other: Option<String>,
    radius: Option<f32>,
}

fn parse(text: &str) -> Result<TabColors, String> {
    let f: ThemeFile = toml::from_str(text).map_err(|e| e.to_string())?;
    let read = |v: &Option<String>, key: &str| -> Result<Option<Color32>, String> {
        let Some(v) = v.as_deref().map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(None);
        };
        if OLD_DEFAULTS.contains(&(key, v.to_lowercase().as_str())) {
            return Ok(None);
        }
        crate::tabcolor::parse(v)
            .map(Some)
            .ok_or_else(|| format!("{key}: \"{v}\" is not a colour like #rrggbb"))
    };
    Ok(TabColors {
        bar: read(&f.bar, "bar")?,
        active: read(&f.active, "active")?,
        hover: read(&f.hover, "hover")?,
        text: read(&f.text, "text")?,
        dim: read(&f.dim, "dim")?,
        accent: read(&f.accent, "accent")?,
        prod: read(&f.prod, "prod")?,
        border: read(&f.border, "border")?,
        ssh: read(&f.ssh, "ssh")?,
        rdp: read(&f.rdp, "rdp")?,
        vnc: read(&f.vnc, "vnc")?,
        terminal: read(&f.terminal, "terminal")?,
        other: read(&f.other, "other")?,
        radius: f.radius.map(|r| r.clamp(0.0, 20.0)),
    })
}

/// Reads the colours file (it is written with the defaults when missing).
/// The second value is a problem to show; the defaults are used then.
pub fn load(path: &Path) -> (TabColors, Option<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => match parse(&text) {
            Ok(t) => (t, None),
            Err(e) => (TabColors::default(), Some(format!("{THEME_FILE}: {e}"))),
        },
        Err(_) => {
            let _ = std::fs::write(path, template());
            (TabColors::default(), None)
        }
    }
}

/// Short name of the protocol of a session, for the label on its tab.
pub fn proto_label(session: &crate::config::Session, plugin_label: Option<&str>) -> String {
    if session.is_local() {
        "Terminal".into()
    } else if session.protocol == "serial" {
        "Serial".into()
    } else if session.protocol.is_empty() {
        if session.sftp_only { "SFTP" } else { "SSH" }.into()
    } else {
        plugin_label
            .unwrap_or(&session.protocol)
            .to_ascii_uppercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nord() -> crate::theme::Palette {
        crate::theme::palette("nord", &Default::default())
    }

    #[test]
    fn the_template_and_the_old_defaults_follow_the_theme() {
        assert_eq!(parse(&template()).unwrap().on(&nord()).bar, nord().panel);
        let old: String = OLD_DEFAULTS
            .iter()
            .map(|(k, v)| format!("{k} = \"{v}\"\n"))
            .collect();
        assert!(parse(&old).unwrap() == TabColors::default());
    }

    #[test]
    fn removed_looks_and_old_defaults_move_over() {
        for (old, new) in [
            ("pill", Look::Classic),
            ("chrome", Look::Classic),
            ("boxed", Look::Classic),
            ("underline", Look::Minimal),
            ("compact", Look::Compact),
        ] {
            let json = format!(
                r#"{{"enabled":false,"look":"{old}","height":"large","proto":"text","close":"right"}}"#
            );
            let mut t: TabBarSettings = serde_json::from_str(&json).unwrap();
            t.migrate();
            assert!(t.look == new, "{old}");
            assert!(t.proto == Proto::Off && t.close == Close::Hover);
        }
        // Chosen after the change: kept as it is.
        let mut t = TabBarSettings {
            proto: Proto::Text,
            ..Default::default()
        };
        t.migrate();
        assert!(t.proto == Proto::Text);
    }

    #[test]
    fn partial_file_and_bad_colour() {
        let t = parse("accent = \"#ff0000\"").unwrap().on(&nord());
        assert_eq!(t.accent, Color32::from_rgb(255, 0, 0));
        assert_eq!(t.bar, nord().panel);
        assert!(parse("accent = \"red\"").is_err());
    }
}
