//! The tab bar module: looks, its own settings and the colours file
//! `tabs_theme.toml`. The module is a built-in one and can be switched off in
//! Options > Plugins; off, the tabs keep the plain look.

use egui::Color32;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

macro_rules! choice {
    ($name:ident { $($var:ident => $text:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            #[default]
            $($var),+
        }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            pub fn name(self) -> &'static str {
                match self { $($name::$var => $text),+ }
            }
        }
    };
}

choice!(Look {
    Pill => "Pill",
    Underline => "Underline",
    Chrome => "Classic / Chrome",
    Compact => "Compact",
    Boxed => "Boxed",
});
choice!(Height { Normal => "Normal", Small => "Compact", Large => "Large" });
choice!(Proto { Text => "Text (• SSH)", Badge => "Badge", Dot => "Colour dot", Off => "Off" });
choice!(Prod { Chip => "Red label", Dot => "Red dot", Off => "Off" });
choice!(Close { Right => "Right", Left => "Left", Hover => "Only on hover" });
choice!(Width { Auto => "Automatic", Fixed => "Fixed", Range => "Minimum and maximum" });

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabBarSettings {
    /// The module is on (Options > Plugins).
    pub enabled: bool,
    pub look: Look,
    pub height: Height,
    pub proto: Proto,
    pub prod: Prod,
    /// The status dot of a tab (not with the colour dot of the protocol).
    pub host_dot: bool,
    pub close: Close,
    pub width: Width,
    pub fixed_width: f32,
    pub min_width: f32,
    pub max_width: f32,
    /// `#rrggbb`; empty takes the accent of tabs_theme.toml.
    pub accent: String,
}

impl Default for TabBarSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            look: Look::Pill,
            height: Height::Normal,
            proto: Proto::Text,
            prod: Prod::Chip,
            host_dot: true,
            close: Close::Right,
            width: Width::Auto,
            fixed_width: 170.0,
            min_width: 110.0,
            max_width: 240.0,
            accent: String::new(),
        }
    }
}

impl TabBarSettings {
    /// Vertical padding factor of the height choice.
    pub fn pad_factor(&self) -> f32 {
        match self.height {
            Height::Small => 0.55,
            Height::Normal => 1.0,
            Height::Large => 1.5,
        }
    }
}

/// Colours of the tabs, read from `tabs_theme.toml` (every key is optional).
#[derive(Clone, PartialEq)]
pub struct TabTheme {
    pub bar: Color32,
    pub tab: Color32,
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
    /// Corner radius of Boxed and Compact tabs.
    pub radius: f32,
}

fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

impl Default for TabTheme {
    fn default() -> Self {
        Self {
            bar: rgb(0x211c18),
            tab: rgb(0x2e2721),
            active: rgb(0x3e342b),
            hover: rgb(0x342c25),
            text: rgb(0xe8dccd),
            dim: rgb(0xa09486),
            accent: rgb(0xe8943c),
            prod: rgb(0xe25448),
            border: rgb(0x463c32),
            ssh: rgb(0x78be8c),
            rdp: rgb(0x6ea0e6),
            vnc: rgb(0xbe8cdc),
            terminal: rgb(0xdcbe64),
            other: rgb(0x9aa5b1),
            radius: 6.0,
        }
    }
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

pub const THEME_FILE: &str = "tabs_theme.toml";

pub fn theme_path(sessions: &Path) -> PathBuf {
    sessions.with_file_name(THEME_FILE)
}

/// The file with every key, to start from.
pub fn template() -> String {
    let t = TabTheme::default();
    let hex = |c: Color32| format!("\"#{:02x}{:02x}{:02x}\"", c.r(), c.g(), c.b());
    format!(
        "# Colours of the tab bar (Options > Window > Tab bar). Every key is optional;\n\
         # a missing one keeps the value shown here. Colours are #rrggbb.\n\
         bar = {}\ntab = {}\nactive = {}\nhover = {}\ntext = {}\ndim = {}\n\
         accent = {}\nprod = {}\nborder = {}\n\n# Protocol labels\nssh = {}\nrdp = {}\n\
         vnc = {}\nterminal = {}\nother = {}\n\n# Corner radius (Boxed, Compact)\nradius = {}\n",
        hex(t.bar),
        hex(t.tab),
        hex(t.active),
        hex(t.hover),
        hex(t.text),
        hex(t.dim),
        hex(t.accent),
        hex(t.prod),
        hex(t.border),
        hex(t.ssh),
        hex(t.rdp),
        hex(t.vnc),
        hex(t.terminal),
        hex(t.other),
        t.radius
    )
}

#[derive(Deserialize, Default)]
struct ThemeFile {
    bar: Option<String>,
    tab: Option<String>,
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

fn parse(text: &str) -> Result<TabTheme, String> {
    let f: ThemeFile = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut t = TabTheme::default();
    let set = |slot: &mut Color32, v: &Option<String>, key: &str| -> Result<(), String> {
        if let Some(v) = v {
            *slot = crate::tabcolor::parse(v)
                .ok_or_else(|| format!("{key}: \"{v}\" is not a colour like #rrggbb"))?;
        }
        Ok(())
    };
    set(&mut t.bar, &f.bar, "bar")?;
    set(&mut t.tab, &f.tab, "tab")?;
    set(&mut t.active, &f.active, "active")?;
    set(&mut t.hover, &f.hover, "hover")?;
    set(&mut t.text, &f.text, "text")?;
    set(&mut t.dim, &f.dim, "dim")?;
    set(&mut t.accent, &f.accent, "accent")?;
    set(&mut t.prod, &f.prod, "prod")?;
    set(&mut t.border, &f.border, "border")?;
    set(&mut t.ssh, &f.ssh, "ssh")?;
    set(&mut t.rdp, &f.rdp, "rdp")?;
    set(&mut t.vnc, &f.vnc, "vnc")?;
    set(&mut t.terminal, &f.terminal, "terminal")?;
    set(&mut t.other, &f.other, "other")?;
    if let Some(r) = f.radius {
        t.radius = r.clamp(0.0, 20.0);
    }
    Ok(t)
}

/// Reads the colours file (it is written with the defaults when missing).
/// The second value is a problem to show; the defaults are used then.
pub fn load(path: &Path) -> (TabTheme, Option<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => match parse(&text) {
            Ok(t) => (t, None),
            Err(e) => (TabTheme::default(), Some(format!("{THEME_FILE}: {e}"))),
        },
        Err(_) => {
            let _ = std::fs::write(path, template());
            (TabTheme::default(), None)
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

    #[test]
    fn template_parses_back() {
        assert!(parse(&template()).unwrap() == TabTheme::default());
    }

    #[test]
    fn partial_file_and_bad_colour() {
        let t = parse("accent = \"#ff0000\"").unwrap();
        assert_eq!(t.accent, Color32::from_rgb(255, 0, 0));
        assert_eq!(t.bar, TabTheme::default().bar);
        assert!(parse("accent = \"red\"").is_err());
    }
}
