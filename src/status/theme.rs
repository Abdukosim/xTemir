//! The look and content of the status banner, read from `status_theme.toml`
//! in the settings folder. Every value has a default, so a missing, partial or
//! broken file never breaks the banner.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::Color32;
use serde::Deserialize;

pub const FILE: &str = "status_theme.toml";
pub const TEMPLATE: &str = include_str!("default_theme.toml");

/// The metrics the banner knows.
pub const BUILTIN: [&str; 7] = ["cpu", "memory", "disk", "net", "temp", "load", "uptime"];

pub fn parse_hex(text: &str) -> Option<Color32> {
    let t = text.trim().trim_start_matches('#');
    if !(t.len() == 6 || t.len() == 8) || !t.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&t[i..i + 2], 16).ok();
    let a = if t.len() == 8 { byte(6)? } else { 255 };
    Some(Color32::from_rgba_unmultiplied(
        byte(0)?,
        byte(2)?,
        byte(4)?,
        a,
    ))
}

#[derive(Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Custom {
    pub label: String,
    pub command: String,
}

#[derive(Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct General {
    pub metrics: Vec<String>,
    pub visible: usize,
    pub graphs: bool,
    pub history: usize,
    pub network_disks: bool,
    /// List every disk under the cards.
    pub disk_list: bool,
    /// Disks shown before "+N disks".
    pub disks_visible: usize,
    /// Also list tmpfs, udev, overlay and other memory or kernel file systems.
    pub virtual_disks: bool,
}

impl Default for General {
    fn default() -> Self {
        Self {
            metrics: BUILTIN.iter().map(|s| s.to_string()).collect(),
            visible: 6,
            graphs: true,
            history: 60,
            network_disks: true,
            disk_list: true,
            disks_visible: 4,
            virtual_disks: false,
        }
    }
}

#[derive(Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Look {
    pub fill: String,
    pub border: String,
    pub radius: f32,
    pub title_size: f32,
    pub value_size: f32,
    pub graph_height: f32,
    pub bar_height: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            fill: String::new(),
            border: String::new(),
            radius: 8.0,
            title_size: 15.0,
            value_size: 17.0,
            graph_height: 38.0,
            bar_height: 7.0,
        }
    }
}

#[derive(Clone, PartialEq, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Colors {
    pub ok: String,
    pub warn: String,
    pub crit: String,
    pub down: String,
    pub up: String,
    pub slow: String,
}

#[derive(Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Thresholds {
    pub warn: f32,
    pub crit: f32,
    pub disk_warn: f32,
    pub disk_crit: f32,
    pub temp_warn: f32,
    pub temp_crit: f32,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            warn: 70.0,
            crit: 90.0,
            disk_warn: 80.0,
            disk_crit: 90.0,
            temp_warn: 70.0,
            temp_crit: 85.0,
        }
    }
}

#[derive(Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct StatusTheme {
    pub general: General,
    pub look: Look,
    pub colors: Colors,
    pub thresholds: Thresholds,
    pub custom: Vec<Custom>,
}

impl StatusTheme {
    fn sanitize(&mut self) {
        let g = &mut self.general;
        g.visible = g.visible.clamp(1, 12);
        g.history = g.history.clamp(10, 600);
        g.disks_visible = g.disks_visible.clamp(1, 50);
        let mut seen = Vec::new();
        g.metrics.retain(|m| {
            let ok = BUILTIN.contains(&m.as_str()) && !seen.contains(m);
            if ok {
                seen.push(m.clone());
            }
            ok
        });
        self.custom
            .retain(|c| !c.label.trim().is_empty() && !c.command.trim().is_empty());
        self.custom.truncate(12);
        let l = &mut self.look;
        l.radius = l.radius.clamp(0.0, 20.0);
        l.title_size = l.title_size.clamp(10.0, 28.0);
        l.value_size = l.value_size.clamp(10.0, 32.0);
        l.graph_height = l.graph_height.clamp(16.0, 120.0);
        l.bar_height = l.bar_height.clamp(3.0, 16.0);
        let t = &mut self.thresholds;
        t.warn = t.warn.clamp(1.0, 100.0);
        t.crit = t.crit.clamp(t.warn, 100.0);
        t.disk_warn = t.disk_warn.clamp(1.0, 100.0);
        t.disk_crit = t.disk_crit.clamp(t.disk_warn, 100.0);
        t.temp_crit = t.temp_crit.clamp(1.0, 150.0);
        t.temp_warn = t.temp_warn.clamp(1.0, t.temp_crit);
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut theme: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        theme.sanitize();
        Ok(theme)
    }

    pub fn color(&self, which: &str, level: Level) -> Color32 {
        let c = &self.colors;
        let p = crate::theme::current();
        // The text of the file, the colour older versions wrote into it by
        // themselves (it counts as automatic), and the one of the theme.
        let (text, old, auto) = match (which, level) {
            ("down", _) => (&c.down, "#88c0d0", p.accent),
            ("up", _) => (&c.up, "#b48ead", p.info),
            ("slow", _) => (&c.slow, "#ebcb8b", p.warn),
            (_, Level::Ok) => (&c.ok, "#a3be8c", p.ok),
            (_, Level::Warn) => (&c.warn, "#ebcb8b", p.warn),
            (_, Level::Crit) => (&c.crit, "#bf616a", p.error),
        };
        if text.trim().eq_ignore_ascii_case(old) {
            return auto;
        }
        parse_hex(text).unwrap_or(auto)
    }

    /// The level of a percentage.
    pub fn level(&self, pct: f32) -> Level {
        if pct >= self.thresholds.crit {
            Level::Crit
        } else if pct >= self.thresholds.warn {
            Level::Warn
        } else {
            Level::Ok
        }
    }

    /// The level of a disk: yellow from 80%, red from 90% by default.
    pub fn disk_level(&self, pct: f32) -> Level {
        if pct >= self.thresholds.disk_crit {
            Level::Crit
        } else if pct >= self.thresholds.disk_warn {
            Level::Warn
        } else {
            Level::Ok
        }
    }

    pub fn temp_level(&self, deg: f32) -> Level {
        if deg >= self.thresholds.temp_crit {
            Level::Crit
        } else if deg >= self.thresholds.temp_warn {
            Level::Warn
        } else {
            Level::Ok
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Crit,
}

/// The theme in use and the file it comes from; reloads when the file changes.
pub struct Live {
    pub theme: StatusTheme,
    path: PathBuf,
    stamp: Option<SystemTime>,
    checked: Instant,
    pub error: Option<String>,
}

impl Live {
    /// Reads the file in `dir`; writes the commented defaults when there is none.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        if !path.exists() && !dir.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(&path, TEMPLATE);
        }
        let mut live = Self {
            theme: StatusTheme::default(),
            path,
            stamp: None,
            checked: Instant::now(),
            error: None,
        };
        live.reload();
        live
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn stamp(&self) -> Option<SystemTime> {
        std::fs::metadata(&self.path)
            .and_then(|m| m.modified())
            .ok()
    }

    fn reload(&mut self) {
        self.stamp = self.stamp();
        match std::fs::read_to_string(&self.path) {
            Ok(text) => match StatusTheme::parse(&text) {
                Ok(theme) => {
                    self.theme = theme;
                    self.error = None;
                }
                Err(e) => self.error = Some(e),
            },
            Err(_) => {
                self.theme = StatusTheme::default();
                self.error = None;
            }
        }
    }

    /// Looks at the file about once a second. Returns true when it changed.
    pub fn refresh(&mut self) -> bool {
        if self.checked.elapsed() < Duration::from_millis(900) {
            return false;
        }
        self.checked = Instant::now();
        if self.stamp() != self.stamp {
            let before = self.theme.clone();
            self.reload();
            return before != self.theme;
        }
        false
    }

    /// Writes the defaults over the file.
    pub fn reset(&mut self) {
        let _ = std::fs::write(&self.path, TEMPLATE);
        self.reload();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_file_is_the_default() {
        assert!(StatusTheme::parse(TEMPLATE).unwrap() == StatusTheme::default());
    }

    #[test]
    fn partial_and_odd_files_are_made_sane() {
        let t = StatusTheme::parse("[general]\nmetrics=[\"net\",\"nope\",\"net\",\"cpu\"]\nvisible=99\n[thresholds]\nwarn=95\ncrit=10\n").unwrap();
        assert_eq!(t.general.metrics, vec!["net", "cpu"]);
        assert_eq!(t.general.visible, 12);
        assert!(t.thresholds.crit >= t.thresholds.warn);
        assert!(StatusTheme::parse("[general").is_err());
    }

    #[test]
    fn custom_commands_need_both_fields() {
        let t = StatusTheme::parse(
            "[[custom]]\nlabel=\"A\"\ncommand=\"echo 1\"\n[[custom]]\nlabel=\"B\"\n",
        )
        .unwrap();
        assert_eq!(t.custom.len(), 1);
    }
}
