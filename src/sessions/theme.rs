//! The look of the Sessions panel, read from `sessions_theme.toml` in the
//! settings folder. Every value has a default (the look the panel always had),
//! so a missing, partial or broken file never breaks the panel.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::Color32;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub const FILE: &str = "sessions_theme.toml";
const TEMPLATE: &str = include_str!("default_theme.toml");

/// `"#rrggbb"` / `"#rrggbbaa"`; empty or unreadable means "automatic".
mod hex {
    use super::*;

    pub fn parse(text: &str) -> Option<Color32> {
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

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Color32>, D::Error> {
        Ok(parse(&String::deserialize(d)?))
    }

    pub fn serialize<S: Serializer>(c: &Option<Color32>, s: S) -> Result<S::Ok, S::Error> {
        match c {
            Some(c) => s.serialize_str(&format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                c.r(),
                c.g(),
                c.b(),
                c.a()
            )),
            None => s.serialize_str(""),
        }
    }
}

type Col = Option<Color32>;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Panel {
    #[serde(with = "hex")]
    pub fill: Col,
    pub margin_x: f32,
    pub margin_y: f32,
    pub min_width: f32,
    pub max_width: f32,
    pub title_size: f32,
    pub count_radius: f32,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Controls {
    pub radius: f32,
    pub stroke: f32,
    pub bevel: bool,
    pub heights: [f32; 3],
    pub footer_icon_side: [f32; 3],
    pub footer_icon_font: [f32; 3],
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Section {
    pub arrows: bool,
    pub strong: bool,
    pub dim: f32,
    #[serde(with = "hex")]
    pub color: Col,
    pub line: bool,
    #[serde(with = "hex")]
    pub line_color: Col,
    pub space_above: f32,
    pub space_below: f32,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    /// "cards", "flat" or "compact"; empty = the choice in Options.
    pub style: String,
    /// Overrides the Options switch when set.
    pub background: Option<bool>,
    pub border: bool,
    #[serde(with = "hex")]
    pub border_color: Col,
    #[serde(with = "hex")]
    pub fill: Col,
    pub shine: bool,
    pub accent_width: f32,
    pub accent_radius: f32,
    pub extra_height: f32,
    pub gap_above: f32,
    pub icon_extra: f32,
    #[serde(with = "hex")]
    pub count_color: Col,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    #[serde(with = "hex")]
    pub selected_fill: Col,
    #[serde(with = "hex")]
    pub selected_text: Col,
    #[serde(with = "hex")]
    pub hover_fill: Col,
    #[serde(with = "hex")]
    pub name_color: Col,
    #[serde(with = "hex")]
    pub host_color: Col,
    pub height_add: [f32; 3],
    #[serde(with = "hex")]
    pub dot_open: Col,
    pub dot_size: f32,
    pub dot_closed_size: f32,
    pub stripe_width: f32,
    #[serde(with = "hex")]
    pub star_color: Col,
    pub badge_font: f32,
    pub badge_radius: f32,
    pub prod_glow: bool,
    pub button_side: f32,
    pub button_radius: f32,
    #[serde(with = "hex")]
    pub button_connect: Col,
    #[serde(with = "hex")]
    pub button_sftp: Col,
    #[serde(with = "hex")]
    pub button_props: Col,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recent {
    pub row_height: f32,
    pub time_size: f32,
    pub icon: String,
    pub radius: f32,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tags {
    pub font: f32,
    pub radius: f32,
    pub stroke: f32,
    pub fill_alpha: f32,
    #[serde(with = "hex")]
    pub text_on: Col,
}

/// The Modern Hub (the Sessions tab with cards).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hub {
    pub side_width: f32,
    pub card_min_width: f32,
    pub card_gap: f32,
    pub card_radius: f32,
    pub card_padding: f32,
    pub name_size: f32,
    pub host_size: f32,
    pub button_radius: f32,
    #[serde(with = "hex")]
    pub card_fill: Col,
    #[serde(with = "hex")]
    pub card_border: Col,
    #[serde(with = "hex")]
    pub side_fill: Col,
    #[serde(with = "hex")]
    pub selected_fill: Col,
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SessionsTheme {
    pub panel: Panel,
    pub controls: Controls,
    pub section: Section,
    pub group: Group,
    pub row: Row,
    pub recent: Recent,
    pub tags: Tags,
    pub hub: Hub,
}

/// Older versions wrote these colours into the file by themselves: nobody
/// chose them, so they count as automatic.
fn drop_old(c: &mut Col, r: u8, g: u8, b: u8) {
    if *c == Some(Color32::from_rgb(r, g, b)) {
        *c = None;
    }
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            fill: None,
            margin_x: 10.0,
            margin_y: 8.0,
            min_width: 170.0,
            max_width: 480.0,
            title_size: 15.0,
            count_radius: 9.0,
        }
    }
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            radius: 6.0,
            stroke: 1.5,
            bevel: true,
            heights: [24.0, 28.0, 34.0],
            footer_icon_side: [24.0, 30.0, 38.0],
            footer_icon_font: [14.0, 17.0, 22.0],
        }
    }
}
impl Default for Section {
    fn default() -> Self {
        Self {
            arrows: true,
            strong: true,
            dim: 0.85,
            color: None,
            line: true,
            line_color: None,
            space_above: 6.0,
            space_below: 2.0,
        }
    }
}
impl Default for Group {
    fn default() -> Self {
        Self {
            style: String::new(),
            background: None,
            border: true,
            border_color: None,
            fill: None,
            shine: true,
            accent_width: 3.0,
            accent_radius: 6.0,
            extra_height: 10.0,
            gap_above: 2.0,
            icon_extra: 2.0,
            count_color: None,
        }
    }
}
impl Default for Row {
    fn default() -> Self {
        Self {
            selected_fill: None,
            selected_text: None,
            hover_fill: None,
            name_color: None,
            host_color: None,
            height_add: [7.0, 12.0, 20.0],
            dot_open: None,
            dot_size: 4.0,
            dot_closed_size: 3.5,
            stripe_width: 3.0,
            star_color: None,
            badge_font: 9.5,
            badge_radius: 4.0,
            prod_glow: true,
            button_side: 22.0,
            button_radius: 4.0,
            button_connect: None,
            button_sftp: None,
            button_props: None,
        }
    }
}
impl Default for Recent {
    fn default() -> Self {
        Self {
            row_height: 24.0,
            time_size: 12.0,
            icon: "⏱".into(),
            radius: 5.0,
        }
    }
}
impl Default for Tags {
    fn default() -> Self {
        Self {
            font: 10.0,
            radius: 4.0,
            stroke: 1.0,
            fill_alpha: 0.25,
            text_on: None,
        }
    }
}

impl Default for Hub {
    fn default() -> Self {
        Self {
            side_width: 220.0,
            card_min_width: 280.0,
            card_gap: 12.0,
            card_radius: 10.0,
            card_padding: 12.0,
            name_size: 15.0,
            host_size: 12.5,
            button_radius: 6.0,
            card_fill: None,
            card_border: None,
            side_fill: None,
            selected_fill: None,
        }
    }
}

fn limit(v: &mut f32, lo: f32, hi: f32, default: f32) {
    *v = if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        default
    };
}

impl SessionsTheme {
    /// Keeps every number in a range where the panel still draws sensibly.
    fn sanitize(&mut self) {
        let d = Self::default();
        let (p, dp) = (&mut self.panel, &d.panel);
        limit(&mut p.margin_x, 0.0, 60.0, dp.margin_x);
        limit(&mut p.margin_y, 0.0, 60.0, dp.margin_y);
        limit(&mut p.min_width, 100.0, 800.0, dp.min_width);
        limit(&mut p.max_width, 100.0, 1200.0, dp.max_width);
        p.max_width = p.max_width.max(p.min_width);
        limit(&mut p.title_size, 8.0, 40.0, dp.title_size);
        limit(&mut p.count_radius, 0.0, 30.0, dp.count_radius);
        let c = &mut self.controls;
        limit(&mut c.radius, 0.0, 30.0, 6.0);
        limit(&mut c.stroke, 0.0, 6.0, 1.5);
        for (v, dv) in c.heights.iter_mut().zip(d.controls.heights) {
            limit(v, 16.0, 80.0, dv);
        }
        for (v, dv) in c
            .footer_icon_side
            .iter_mut()
            .zip(d.controls.footer_icon_side)
        {
            limit(v, 16.0, 80.0, dv);
        }
        for (v, dv) in c
            .footer_icon_font
            .iter_mut()
            .zip(d.controls.footer_icon_font)
        {
            limit(v, 8.0, 60.0, dv);
        }
        let s = &mut self.section;
        limit(&mut s.dim, 0.0, 1.0, 0.85);
        limit(&mut s.space_above, 0.0, 60.0, 6.0);
        limit(&mut s.space_below, 0.0, 60.0, 2.0);
        let g = &mut self.group;
        limit(&mut g.accent_width, 0.0, 20.0, 3.0);
        limit(&mut g.accent_radius, 0.0, 30.0, 6.0);
        limit(&mut g.extra_height, 0.0, 60.0, 10.0);
        limit(&mut g.gap_above, 0.0, 60.0, 2.0);
        limit(&mut g.icon_extra, -8.0, 30.0, 2.0);
        let r = &mut self.row;
        for (v, dv) in r.height_add.iter_mut().zip(d.row.height_add) {
            limit(v, 0.0, 80.0, dv);
        }
        drop_old(&mut r.dot_open, 0x3f, 0xb9, 0x50);
        drop_old(&mut r.star_color, 0xf2, 0xb7, 0x2c);
        limit(&mut r.dot_size, 0.0, 20.0, 4.0);
        limit(&mut r.dot_closed_size, 0.0, 20.0, 3.5);
        limit(&mut r.stripe_width, 0.0, 20.0, 3.0);
        limit(&mut r.badge_font, 5.0, 30.0, 9.5);
        limit(&mut r.badge_radius, 0.0, 20.0, 4.0);
        limit(&mut r.button_side, 12.0, 60.0, 22.0);
        limit(&mut r.button_radius, 0.0, 30.0, 4.0);
        let r = &mut self.recent;
        limit(&mut r.row_height, 12.0, 80.0, 24.0);
        limit(&mut r.time_size, 6.0, 40.0, 12.0);
        limit(&mut r.radius, 0.0, 30.0, 5.0);
        let t = &mut self.tags;
        drop_old(&mut t.text_on, 0x14, 0x16, 0x1c);
        // The large chips that older files were written with.
        if t.radius == 7.0 && t.stroke == 1.5 {
            (t.radius, t.stroke) = (4.0, 1.0);
        }
        limit(&mut t.font, 7.0, 24.0, 10.0);
        limit(&mut t.radius, 0.0, 30.0, 4.0);
        limit(&mut t.stroke, 0.0, 6.0, 1.0);
        limit(&mut t.fill_alpha, 0.0, 1.0, 0.25);
        let h = &mut self.hub;
        limit(&mut h.side_width, 120.0, 600.0, 220.0);
        limit(&mut h.card_min_width, 180.0, 700.0, 280.0);
        limit(&mut h.card_gap, 0.0, 60.0, 12.0);
        limit(&mut h.card_radius, 0.0, 30.0, 10.0);
        limit(&mut h.card_padding, 2.0, 40.0, 12.0);
        limit(&mut h.name_size, 8.0, 40.0, 15.0);
        limit(&mut h.host_size, 8.0, 40.0, 12.5);
        limit(&mut h.button_radius, 0.0, 30.0, 6.0);
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut theme: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        theme.sanitize();
        Ok(theme)
    }
}

/// The theme in use and the file it comes from; reloads when the file changes.
pub struct Live {
    pub theme: SessionsTheme,
    path: PathBuf,
    stamp: Option<SystemTime>,
    checked: Instant,
    /// Why the file was not used, shown at the top of the panel.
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
            theme: SessionsTheme::default(),
            path,
            stamp: None,
            checked: Instant::now(),
            error: None,
        };
        live.reload();
        live
    }

    fn stamp(&self) -> Option<SystemTime> {
        std::fs::metadata(&self.path)
            .and_then(|m| m.modified())
            .ok()
    }

    fn reload(&mut self) {
        self.stamp = self.stamp();
        match std::fs::read_to_string(&self.path) {
            Ok(text) => match SessionsTheme::parse(&text) {
                Ok(theme) => {
                    self.theme = theme;
                    self.error = None;
                }
                Err(e) => self.error = Some(e),
            },
            // No file (deleted): the defaults.
            Err(_) => {
                self.theme = SessionsTheme::default();
                self.error = None;
            }
        }
    }

    /// Call once per frame while the panel is shown: looks at the file about
    /// once a second.
    pub fn refresh(&mut self, ctx: &eframe::egui::Context) {
        ctx.request_repaint_after(Duration::from_secs(1));
        if self.checked.elapsed() < Duration::from_millis(900) {
            return;
        }
        self.checked = Instant::now();
        if self.stamp() != self.stamp {
            self.reload();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_file_is_the_default_look() {
        assert!(SessionsTheme::parse(TEMPLATE).unwrap() == SessionsTheme::default());
    }

    #[test]
    fn an_empty_or_partial_file_fills_in_defaults() {
        assert!(SessionsTheme::parse("").unwrap() == SessionsTheme::default());
        let t = SessionsTheme::parse("[row]\ndot_size = 6.0\n").unwrap();
        assert_eq!(t.row.dot_size, 6.0);
        assert_eq!(t.row.badge_font, 9.5);
    }

    #[test]
    fn a_broken_file_is_refused_and_numbers_are_kept_sane() {
        assert!(SessionsTheme::parse("[row\n").is_err());
        assert!(SessionsTheme::parse("[row]\ndot_size = \"big\"\n").is_err());
        let t = SessionsTheme::parse("[panel]\nmargin_x = 9999.0\nfill = \"nonsense\"\n").unwrap();
        assert_eq!(t.panel.margin_x, 60.0);
        assert!(t.panel.fill.is_none());
    }

    #[test]
    fn colours_read_with_and_without_alpha() {
        assert_eq!(hex::parse("#102030"), Some(Color32::from_rgb(16, 32, 48)));
        assert_eq!(
            hex::parse("10203040"),
            Some(Color32::from_rgba_unmultiplied(16, 32, 48, 64))
        );
        assert_eq!(hex::parse(""), None);
    }
}
