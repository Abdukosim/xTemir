//! Colour themes of the interface and of the terminal.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32};

#[derive(Clone)]
pub struct Scheme {
    pub name: &'static str,
    pub background: Color32,
    pub foreground: Color32,
    pub cursor: Color32,
    pub selection: Color32,
    /// The 16 ANSI colours.
    pub ansi: [u32; 16],
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Scheme {
    pub fn ansi(&self, index: usize) -> Color32 {
        rgb(self.ansi[index & 15])
    }
}

/// One theme file: colours of the interface, of the terminal, or both.
pub struct Theme {
    /// What the settings keep for an interface theme.
    pub key: &'static str,
    pub name: &'static str,
    pub palette: Option<Palette>,
    pub scheme: Option<Scheme>,
    /// The file of a theme of the user; `None` for a built-in one.
    pub file: Option<PathBuf>,
    /// The file as it is written, for export.
    pub text: String,
}

/// The built-in themes, in the order of the terminal colour list.
const BUILTIN: &[&str] = &[
    include_str!("../assets/themes/term-xtemir.toml"),
    include_str!("../assets/themes/term-dark.toml"),
    include_str!("../assets/themes/term-desert.toml"),
    include_str!("../assets/themes/term-monokai.toml"),
    include_str!("../assets/themes/github-light.toml"),
    include_str!("../assets/themes/term-solarized-dark.toml"),
    include_str!("../assets/themes/solarized-light.toml"),
    include_str!("../assets/themes/one-light.toml"),
    include_str!("../assets/themes/catppuccin-latte.toml"),
    include_str!("../assets/themes/gruvbox-light.toml"),
    include_str!("../assets/themes/term-dracula.toml"),
    include_str!("../assets/themes/term-nord.toml"),
    include_str!("../assets/themes/term-lime-dark.toml"),
    include_str!("../assets/themes/term-gruvbox-dark.toml"),
    include_str!("../assets/themes/term-green-on-black.toml"),
    include_str!("../assets/themes/dark.toml"),
    include_str!("../assets/themes/warm-dark.toml"),
    include_str!("../assets/themes/refined-dark.toml"),
    include_str!("../assets/themes/refined-nord.toml"),
    include_str!("../assets/themes/midnight.toml"),
    include_str!("../assets/themes/nord.toml"),
    include_str!("../assets/themes/lime-dark.toml"),
    include_str!("../assets/themes/gruvbox-dark.toml"),
];

fn builtin() -> &'static [Theme] {
    static THEMES: std::sync::LazyLock<Vec<Theme>> = std::sync::LazyLock::new(|| {
        BUILTIN
            .iter()
            .map(|text| parse(text).expect("a built-in theme parses"))
            .collect()
    });
    &THEMES
}

/// Themes the user keeps as files in the `themes` folder.
static CUSTOM: std::sync::Mutex<Vec<&'static Theme>> = std::sync::Mutex::new(Vec::new());

/// The built-in themes followed by those of the user.
pub fn themes() -> Vec<&'static Theme> {
    let custom = CUSTOM.lock().map(|c| c.clone()).unwrap_or_default();
    builtin().iter().chain(custom).collect()
}

/// The terminal colour schemes.
pub fn all() -> Vec<&'static Scheme> {
    themes()
        .into_iter()
        .filter_map(|t| t.scheme.as_ref())
        .collect()
}

pub fn find(name: &str) -> &'static Scheme {
    // The old "Light" scheme is GitHub Light now.
    let name = if name == "Light" {
        "GitHub Light"
    } else {
        name
    };
    let all = all();
    all.iter().find(|s| s.name == name).unwrap_or(&all[0])
}

/// The interface themes of Options: key and name.
pub fn interface_themes() -> Vec<(&'static str, &'static str)> {
    let custom = CUSTOM.lock().map(|c| c.clone()).unwrap_or_default();
    let (own, builtin) = THEMES.split_last().expect("the list is not empty");
    builtin
        .iter()
        .copied()
        .chain(
            custom
                .iter()
                .filter(|t| t.palette.is_some())
                .map(|t| (t.key, t.name)),
        )
        .chain([*own])
        .collect()
}

/// The terminal scheme that comes with an interface theme.
pub fn theme_scheme(key: &str) -> Option<&'static str> {
    themes()
        .into_iter()
        .find(|t| t.palette.is_some() && t.key == key)
        .and_then(|t| t.scheme.as_ref())
        .map(|s| s.name)
}

pub fn dir_of(sessions: &Path) -> PathBuf {
    sessions.with_file_name("themes")
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ThemeFile {
    /// Only in the built-in themes; a theme of the user goes by its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    name: String,
    // A file with only terminal colours may have them at the top, without
    // `[terminal]`, as older versions wrote it.
    #[serde(skip_serializing)]
    background: Option<String>,
    #[serde(skip_serializing)]
    foreground: Option<String>,
    #[serde(skip_serializing)]
    cursor: Option<String>,
    #[serde(skip_serializing)]
    selection: Option<String>,
    #[serde(skip_serializing)]
    ansi: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    interface: Option<InterfaceColors>,
    #[serde(skip_serializing_if = "Option::is_none")]
    terminal: Option<TerminalColors>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct InterfaceColors {
    panel: String,
    window: String,
    sunken: String,
    faint: String,
    text: String,
    weak_text: String,
    line: String,
    button: String,
    button_hover: String,
    accent: String,
    ok: Option<String>,
    warn: Option<String>,
    error: Option<String>,
    info: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct TerminalColors {
    background: String,
    foreground: String,
    cursor: Option<String>,
    selection: Option<String>,
    /// 16 colours: black, red, green, yellow, blue, magenta, cyan, white, then
    /// the same eight in their bright form.
    ansi: Vec<String>,
}

fn color(text: &str) -> Result<u32, String> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return Err(format!("\"{text}\" is not a colour like #rrggbb"));
    }
    u32::from_str_radix(hex, 16).map_err(|_| format!("\"{text}\" is not a colour like #rrggbb"))
}

fn read(text: &str) -> Result<ThemeFile, String> {
    let mut file: ThemeFile = toml::from_str(text).map_err(|e| e.to_string())?;
    file.name = file.name.trim().to_string();
    if file.name.is_empty() {
        return Err("the name is empty".into());
    }
    if file.terminal.is_none()
        && let (Some(background), Some(foreground), Some(ansi)) = (
            file.background.take(),
            file.foreground.take(),
            file.ansi.take(),
        )
    {
        file.terminal = Some(TerminalColors {
            background,
            foreground,
            cursor: file.cursor.take(),
            selection: file.selection.take(),
            ansi,
        });
    }
    if file.interface.is_none() && file.terminal.is_none() {
        return Err("no colours: it needs [interface] or [terminal]".into());
    }
    Ok(file)
}

fn palette_of(c: &InterfaceColors) -> Result<Palette, String> {
    let get = |t: &str| color(t).map(rgb);
    let panel = get(&c.panel)?;
    let dark = luminance(panel) < 128.0;
    let status = |t: &Option<String>, on_dark: u32, on_light: u32| match t {
        Some(t) => get(t),
        None => Ok(rgb(if dark { on_dark } else { on_light })),
    };
    Ok(Palette {
        dark,
        panel,
        window: get(&c.window)?,
        sunken: get(&c.sunken)?,
        faint: get(&c.faint)?,
        text: get(&c.text)?,
        weak_text: get(&c.weak_text)?,
        line: get(&c.line)?,
        button: get(&c.button)?,
        button_hover: get(&c.button_hover)?,
        accent: get(&c.accent)?,
        ok: status(&c.ok, 0x5dbb74, 0x2f7a3f)?,
        warn: status(&c.warn, 0xe6b04a, 0x8a5d00)?,
        error: status(&c.error, 0xf0777b, 0xb93a30)?,
        info: status(&c.info, 0xab93f0, 0x6a4fb0)?,
    })
}

fn scheme_of(name: &'static str, c: &TerminalColors) -> Result<Scheme, String> {
    if c.ansi.len() != 16 {
        return Err(format!("ansi needs 16 colours, found {}", c.ansi.len()));
    }
    let mut ansi = [0u32; 16];
    for (slot, text) in ansi.iter_mut().zip(&c.ansi) {
        *slot = color(text)?;
    }
    let foreground = color(&c.foreground)?;
    let or = |t: &Option<String>, d: u32| t.as_deref().map(color).unwrap_or(Ok(d));
    Ok(Scheme {
        name,
        background: rgb(color(&c.background)?),
        foreground: rgb(foreground),
        cursor: rgb(or(&c.cursor, foreground)?),
        selection: rgb(or(&c.selection, 0x2d4f7c)?),
        ansi,
    })
}

fn parse(text: &str) -> Result<Theme, String> {
    let file = read(text)?;
    // Kept for the rest of the run; a theme file is small.
    let name: &'static str = Box::leak(file.name.clone().into_boxed_str());
    let key = match &file.id {
        Some(id) => &*Box::leak(id.clone().into_boxed_str()),
        None => name,
    };
    Ok(Theme {
        key,
        name,
        palette: file.interface.as_ref().map(palette_of).transpose()?,
        scheme: file
            .terminal
            .as_ref()
            .map(|c| scheme_of(name, c))
            .transpose()?,
        file: None,
        text: text.to_string(),
    })
}

/// Names a theme of the user cannot have.
fn reserved(name: &str) -> bool {
    name == "Light"
        || THEMES.iter().any(|(k, n)| *k == name || *n == name)
        || builtin().iter().any(|t| t.name == name)
}

/// The themes of a folder, in the order of their files, and what could not be
/// read.
fn read_dir(dir: &Path) -> (Vec<Theme>, Vec<String>) {
    let mut problems = Vec::new();
    let mut found: Vec<Theme> = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    for path in files {
        let label = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let label = label.unwrap_or_default();
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| parse(&t))
        {
            Ok(mut theme) => {
                if reserved(theme.name) || found.iter().any(|t| t.name == theme.name) {
                    problems.push(format!("{label}: the name \"{}\" is taken", theme.name));
                } else {
                    // The id belongs to the built-in themes.
                    theme.key = theme.name;
                    theme.file = Some(path);
                    found.push(theme);
                }
            }
            Err(e) => problems.push(format!("{label}: {e}")),
        }
    }
    (found, problems)
}

/// Reads every `*.toml` file of the folder; returns what could not be read.
pub fn load_custom(dir: &Path) -> Vec<String> {
    let (found, problems) = read_dir(dir);
    if let Ok(mut custom) = CUSTOM.lock() {
        *custom = found
            .into_iter()
            .map(|t| &*Box::leak(Box::new(t)))
            .collect();
    }
    problems
}

/// `name`, or `name 2`, `name 3`… if the folder or xTemir has it already.
fn free_name(dir: &Path, name: &str) -> String {
    let taken = read_dir(dir).0;
    let used = |n: &str| reserved(n) || taken.iter().any(|t| t.name == n);
    if !used(name) {
        return name.to_string();
    }
    (2..)
        .map(|i| format!("{name} {i}"))
        .find(|n| !used(n))
        .expect("a free number")
}

/// Writes the theme of `text` under `name` to a new file of the folder.
fn add(dir: &Path, text: &str, name: &str) -> Result<String, String> {
    let mut file = read(text)?;
    file.id = None;
    file.name = free_name(dir, name);
    let text = toml::to_string_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stem: String = file
        .name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let path = std::iter::once(format!("{stem}.toml"))
        .chain((2..).map(|i| format!("{stem}-{i}.toml")))
        .map(|f| dir.join(f))
        .find(|p| !p.exists())
        .expect("a free file name");
    std::fs::write(path, text).map_err(|e| e.to_string())?;
    Ok(file.name)
}

/// Adds the theme of a file to the folder; returns the name it got.
pub fn import(dir: &Path, from: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(from).map_err(|e| e.to_string())?;
    // Refused before anything is written.
    let theme = parse(&text)?;
    add(dir, &text, theme.name)
}

/// A copy of any theme, as a theme of the user.
pub fn duplicate(dir: &Path, theme: &Theme) -> Result<String, String> {
    add(dir, &theme.text, &format!("{} copy", theme.name))
}

/// Renames a theme of the user; a built-in one keeps its name.
pub fn rename(dir: &Path, theme: &Theme, name: &str) -> Result<(), String> {
    let path = theme.file.as_ref().ok_or("a built-in theme stays")?;
    let name = name.trim();
    if name == theme.name {
        return Ok(());
    }
    if name.is_empty() {
        return Err("the name is empty".into());
    }
    if free_name(dir, name) != name {
        return Err(format!("the name \"{name}\" is taken"));
    }
    let mut file = read(&theme.text)?;
    file.id = None;
    file.name = name.to_string();
    let text = toml::to_string_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())
}

/// Removes the file of a theme of the user.
pub fn delete(theme: &Theme) -> Result<(), String> {
    let path = theme.file.as_ref().ok_or("a built-in theme stays")?;
    std::fs::remove_file(path).map_err(|e| e.to_string())
}

/// The colour with some transparency, so it blends with what is below.
fn tint(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// Colours of the interface (not of the terminal).
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub panel: Color32,
    pub window: Color32,
    pub sunken: Color32,
    pub faint: Color32,
    pub text: Color32,
    pub weak_text: Color32,
    pub line: Color32,
    pub button: Color32,
    pub button_hover: Color32,
    pub accent: Color32,
    /// Done, connected.
    pub ok: Color32,
    /// Needs a look: waiting, paused, weak.
    pub warn: Color32,
    /// Failed, dangerous, deletes.
    pub error: Color32,
    /// Busy or of another kind: connecting, moving.
    pub info: Color32,
}

/// The palette in use, for code that draws without the `Ui` at hand.
static CURRENT: std::sync::RwLock<Option<Palette>> = std::sync::RwLock::new(None);

/// The colours of the theme in use. Everything the program draws takes its
/// colours from here (or from the style of egui, which is made from it).
pub fn current() -> Palette {
    CURRENT
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .unwrap_or_else(|| palette("dark", &CustomColors::default()))
}

/// The green of the theme: connected, done.
pub fn ok() -> Color32 {
    current().ok
}

/// The amber of the theme: waiting, paused, weak.
pub fn warn() -> Color32 {
    current().warn
}

/// The red of the theme: failed, dangerous.
pub fn error() -> Color32 {
    current().error
}

/// The violet of the theme: connecting, busy.
pub fn info() -> Color32 {
    current().info
}

/// Text on a filled area: near black or white, whichever reads better.
pub fn on(fill: Color32) -> Color32 {
    let dark = Color32::from_rgb(0x14, 0x16, 0x1a);
    if contrast(fill, dark) >= contrast(fill, Color32::WHITE) {
        dark
    } else {
        Color32::WHITE
    }
}

/// The contrast of two opaque colours as WCAG counts it: 1 (none) to 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let part = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The built-in interface themes: key and name. "Custom" is the last one.
pub const THEMES: &[(&str, &str)] = &[
    ("dark", "Dark"),
    ("warm_dark", "Warm Dark / Ember"),
    ("refined_dark", "Dark (refined)"),
    ("github_light", "GitHub Light"),
    ("solarized_light", "Solarized Light"),
    ("one_light", "One Light"),
    ("catppuccin_latte", "Catppuccin Latte"),
    ("gruvbox_light", "Gruvbox Light"),
    ("refined_nord", "Nord (refined)"),
    ("midnight", "Midnight"),
    ("nord", "Nord / Slate"),
    ("lime_dark", "Lime Dark"),
    ("gruvbox_dark", "Gruvbox Dark"),
    ("custom", "Custom"),
];

/// The user's own colours for the Custom theme.
#[derive(Clone, Default)]
pub struct CustomColors {
    pub accent: String,
    pub background: String,
    pub panel: String,
    /// Accent colour picked for any theme (`#rrggbb`); empty keeps the theme's own.
    pub accent_override: String,
}

/// Quick accent colours offered next to the colour picker.
pub const ACCENTS: &[(&str, &str)] = &[
    ("#c8793a", "Copper"),
    ("#d4a03c", "Amber"),
    ("#c4604f", "Terracotta"),
    ("#b5586f", "Rose"),
    ("#7f9a52", "Moss"),
    ("#3f9a8f", "Teal"),
    ("#4a86c5", "Blue"),
    ("#8a6fc0", "Violet"),
];

/// Light themes that are gone; GitHub Light took their place.
pub const REMOVED_LIGHT: &[&str] = &[
    "refined_light",
    "nord_light",
    "calm_soft",
    "light_clean",
    "light_soft",
    "kde_oxygen",
    "kde_breeze_light",
];

/// The theme to use for a saved name: a removed or unknown theme falls back
/// to a default (GitHub Light for the removed light themes).
pub fn known_theme(name: &str) -> &'static str {
    if let Some((k, _)) = interface_themes().into_iter().find(|(k, _)| *k == name) {
        return k;
    }
    if REMOVED_LIGHT.contains(&name) {
        "github_light"
    } else {
        "refined_dark"
    }
}

fn rgb3(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn parse_hex(text: &str) -> Option<Color32> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// An accent picked by the user, nudged so it stays readable on the theme:
/// a dark accent is lifted on a dark theme, a pale one is deepened on a light one.
fn readable_accent(a: Color32, dark: bool) -> Color32 {
    let l = luminance(a);
    if dark && l < 105.0 {
        a.lerp_to_gamma(Color32::WHITE, ((105.0 - l) / 160.0).min(0.5))
    } else if !dark && l > 165.0 {
        a.lerp_to_gamma(Color32::BLACK, ((l - 165.0) / 160.0).min(0.4))
    } else {
        a
    }
}

fn luminance(c: Color32) -> f32 {
    0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())
}

/// Whether the theme has a dark background.
pub fn is_dark(theme: &str, custom: &CustomColors) -> bool {
    palette(theme, custom).dark
}

pub fn palette(theme: &str, custom: &CustomColors) -> Palette {
    let theme = known_theme(theme);
    let mut p = base_palette(theme, custom);
    if theme != "custom"
        && let Some(a) = parse_hex(&custom.accent_override)
    {
        p.accent = readable_accent(a, p.dark);
    }
    p
}

fn base_palette(theme: &str, custom: &CustomColors) -> Palette {
    let c = rgb3;
    match theme {
        "custom" => {
            let accent = parse_hex(&custom.accent).unwrap_or(c(0x3d, 0xae, 0xe9));
            let back = parse_hex(&custom.background).unwrap_or(c(0x20, 0x26, 0x38));
            let panel = parse_hex(&custom.panel).unwrap_or(back);
            let dark = luminance(back) < 128.0;
            let up = |x: Color32, t: f32| {
                x.lerp_to_gamma(if dark { Color32::WHITE } else { Color32::BLACK }, t)
            };
            Palette {
                dark,
                panel,
                window: back,
                sunken: panel
                    .lerp_to_gamma(if dark { Color32::BLACK } else { Color32::WHITE }, 0.35),
                faint: up(panel, 0.04),
                text: if dark {
                    c(0xe6, 0xe9, 0xf0)
                } else {
                    c(0x23, 0x26, 0x29)
                },
                weak_text: if dark {
                    c(0x8f, 0x99, 0xad)
                } else {
                    c(0x6b, 0x73, 0x7b)
                },
                line: up(panel, 0.14),
                button: up(back, 0.06),
                button_hover: up(back, 0.12),
                accent,
                ok: rgb(if dark { 0x5dbb74 } else { 0x2f7a3f }),
                warn: rgb(if dark { 0xe6b04a } else { 0x8a5d00 }),
                error: rgb(if dark { 0xf0777b } else { 0xb93a30 }),
                info: rgb(if dark { 0xab93f0 } else { 0x6a4fb0 }),
            }
        }
        key => themes()
            .into_iter()
            .find(|t| t.key == key && t.palette.is_some())
            .or_else(|| builtin().iter().find(|t| t.key == "dark"))
            .and_then(|t| t.palette)
            .expect("the dark theme is built in"),
    }
}

/// How the cards and frames look. Chosen in Options, read anywhere through
/// [`skin`].
#[derive(Clone)]
pub struct Skin {
    pub dark: bool,
    pub accent: Color32,
    pub line: Color32,
    pub panel: Color32,
    /// 1..=5, see [`FRAME_STYLES`].
    pub frame_style: u8,
    pub thickness: f32,
    pub radius: f32,
    /// `None`: the colour follows the session or the theme.
    pub frame_color: Option<Color32>,
    pub widget: Widget,
    /// The neon Lime Dark theme: picked rows are filled with the accent.
    pub lime: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Widget {
    Flat,
    Soft,
    Curve,
}

impl Widget {
    pub fn from_key(key: &str) -> Self {
        match key {
            "soft" => Widget::Soft,
            "curve" => Widget::Curve,
            _ => Widget::Flat,
        }
    }
}

pub const WIDGET_STYLES: &[(&str, &str)] =
    &[("flat", "Flat"), ("soft", "Soft"), ("curve", "Curve")];

pub const FRAME_STYLES: &[&str] = &[
    "Thin soft line",
    "Card with shadow, no line",
    "Two layers",
    "Accent line on top",
    "Active panel in the session color",
];

impl Default for Skin {
    fn default() -> Self {
        let p = palette("dark", &CustomColors::default());
        Skin {
            dark: true,
            accent: p.accent,
            line: p.line,
            panel: p.panel,
            frame_style: 1,
            thickness: 1.0,
            radius: 10.0,
            frame_color: None,
            widget: Widget::Flat,
            lime: false,
        }
    }
}

fn skin_id() -> egui::Id {
    egui::Id::NULL
}

pub fn set_skin(ctx: &egui::Context, skin: Skin) {
    ctx.data_mut(|d| d.insert_temp(skin_id(), skin));
}

pub fn skin(ctx: &egui::Context) -> Skin {
    ctx.data(|d| d.get_temp::<Skin>(skin_id()))
        .unwrap_or_default()
}

/// A card for a pane or a panel. `tint` is the colour of the session or side
/// (the frame colour of Options wins over it); `fill` is the background.
pub fn card<R>(
    ui: &mut egui::Ui,
    tint: Option<Color32>,
    fill: Color32,
    active: bool,
    margin: egui::Margin,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    card_joined(ui, tint, fill, active, margin, [false, false], add)
}

/// A card that touches another one: `square` says whether the corners at the
/// left and at the right side are square.
pub fn card_joined<R>(
    ui: &mut egui::Ui,
    tint: Option<Color32>,
    fill: Color32,
    active: bool,
    margin: egui::Margin,
    square: [bool; 2],
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    use egui::{CornerRadius, Frame, Shadow, Stroke};
    let skin = skin(ui.ctx());
    let color = skin.frame_color.or(tint).unwrap_or(skin.line);
    let accent = skin.frame_color.or(tint).unwrap_or(skin.accent);
    let mut radius = CornerRadius::same(skin.radius.round().clamp(0.0, 30.0) as u8);
    if square[0] {
        (radius.nw, radius.sw) = (0, 0);
    }
    if square[1] {
        (radius.ne, radius.se) = (0, 0);
    }
    let t = skin.thickness.max(0.0);
    let soft = |c: Color32, k: f32| c.gamma_multiply(k);
    match skin.frame_style {
        2 => Frame::new()
            .fill(fill)
            .corner_radius(radius)
            .inner_margin(margin)
            .shadow(Shadow {
                offset: [0, 2],
                blur: 10,
                spread: 0,
                color: Color32::from_black_alpha(if skin.dark { 140 } else { 55 }),
            })
            .show(ui, add),
        3 => {
            let r = Frame::new()
                .fill(skin.panel.lerp_to_gamma(color, 0.1))
                .stroke(Stroke::new(t, soft(color, if active { 0.9 } else { 0.5 })))
                .corner_radius(radius)
                .inner_margin(egui::Margin::same(3))
                .show(ui, |ui| {
                    Frame::new()
                        .fill(fill)
                        .stroke(Stroke::new(t, soft(color, 0.3)))
                        .corner_radius(CornerRadius::same(
                            skin.radius.round().clamp(0.0, 30.0).max(3.0) as u8 - 2,
                        ))
                        .inner_margin(margin)
                        .show(ui, add)
                        .inner
                });
            egui::InnerResponse::new(r.inner, r.response)
        }
        4 => {
            let r = Frame::new()
                .fill(fill)
                .stroke(Stroke::new(t, soft(color, if active { 0.9 } else { 0.45 })))
                .corner_radius(radius)
                .inner_margin(margin)
                .show(ui, add);
            let rect = r.response.rect;
            let w = (t * 2.0).max(2.0);
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    rect.left_top() + egui::vec2(radius.nw as f32 * 0.6, 0.0),
                    egui::pos2(rect.right() - radius.ne as f32 * 0.6, rect.top() + w),
                ),
                CornerRadius::same(1),
                accent,
            );
            r
        }
        // 5, 1, and anything unknown.
        style => {
            let (thick, on, off) = if style == 5 {
                ((t * 1.6).max(1.0), accent, soft(skin.line, 0.8))
            } else {
                (t * 1.5, soft(color, 0.95), soft(color, 0.45))
            };
            let r = Frame::new()
                .fill(fill)
                .stroke(Stroke::new(t, if active { on } else { off }))
                .corner_radius(radius)
                .inner_margin(margin)
                .show(ui, add);
            // The thicker line of the active card lies over the margin, so the
            // contents do not move when another card becomes active.
            if active && thick > t {
                ui.painter().rect_stroke(
                    r.response.rect,
                    radius,
                    Stroke::new(thick, on),
                    egui::StrokeKind::Inside,
                );
            }
            r
        }
    }
}

/// The frame around a terminal in the colour of its session.
pub fn paint_terminal_frame(ui: &egui::Ui, rect: egui::Rect, session: Color32) {
    use egui::{CornerRadius, Stroke, StrokeKind};
    let skin = skin(ui.ctx());
    let color = skin.frame_color.unwrap_or(session);
    let radius = CornerRadius::same(skin.radius.round().clamp(0.0, 30.0) as u8);
    let t = skin.thickness.max(0.5);
    let rect = rect.shrink(1.0);
    let painter = ui.painter();
    match skin.frame_style {
        2 => {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(t, color.gamma_multiply(0.25)),
                StrokeKind::Inside,
            );
        }
        3 => {
            painter.rect_stroke(rect, radius, Stroke::new(t, color), StrokeKind::Inside);
            painter.rect_stroke(
                rect.shrink(t + 2.0),
                CornerRadius::same(radius.nw.saturating_sub(2)),
                Stroke::new(t, color.gamma_multiply(0.35)),
                StrokeKind::Inside,
            );
        }
        4 => {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(t, color.gamma_multiply(0.5)),
                StrokeKind::Inside,
            );
            painter.rect_filled(
                egui::Rect::from_min_max(
                    rect.left_top() + egui::vec2(8.0, 0.0),
                    egui::pos2(rect.right() - 8.0, rect.top() + (t * 2.0).max(2.0)),
                ),
                CornerRadius::same(1),
                color,
            );
        }
        _ => {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(if skin.frame_style == 5 { t * 1.6 } else { t }, color),
                StrokeKind::Inside,
            );
        }
    }
}

/// The light of the Soft and Curve widget styles: a gentle sheen over the
/// upper half of `rect` (already painted), and for Curve a dark edge below.
pub fn sheen(ui: &egui::Ui, rect: egui::Rect, radius: f32) {
    use egui::epaint::{Mesh, Vertex};
    let skin = skin(ui.ctx());
    if skin.widget == Widget::Flat || rect.height() < 6.0 {
        return;
    }
    let k = if skin.widget == Widget::Curve {
        1.0
    } else {
        0.5
    };
    let top = if skin.dark { 34.0 } else { 120.0 } * k;
    let inset = (radius * 0.6).min(rect.width() / 2.0);
    let r = egui::Rect::from_min_max(
        egui::pos2(rect.left() + inset, rect.top() + 1.0),
        egui::pos2(rect.right() - inset, rect.top() + rect.height() * 0.55),
    );
    let hi = Color32::from_white_alpha(top as u8);
    let lo = Color32::from_white_alpha(0);
    let uv = egui::epaint::WHITE_UV;
    let mut mesh = Mesh::default();
    for (pos, color) in [
        (r.left_top(), hi),
        (r.right_top(), hi),
        (r.right_bottom(), lo),
        (r.left_bottom(), lo),
    ] {
        mesh.vertices.push(Vertex { pos, uv, color });
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    ui.painter().add(egui::Shape::mesh(mesh));
    if skin.widget == Widget::Curve {
        let y = rect.bottom() - 1.5;
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + inset, y),
                egui::pos2(rect.right() - inset, y),
            ],
            egui::Stroke::new(
                1.0,
                Color32::from_black_alpha(if skin.dark { 70 } else { 38 }),
            ),
        );
    }
}

/// The look of xTemir: rounded, soft colours.
pub fn style_interface(style: &mut egui::Style, p: &Palette, size: f32, widget: Widget) {
    use egui::{CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};
    let dark = p.dark;

    style.spacing.item_spacing = egui::vec2(6.0, 4.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.interact_size.y = (size + 11.0).max(22.0);
    // Menus and drop-down lists: air around the items, and between them.
    style.spacing.menu_margin = Margin::symmetric(10, 8);
    style.spacing.menu_spacing = 3.0;
    style.spacing.window_margin = Margin::same(10);
    style.spacing.indent = 16.0;
    // Bars that are always there, like in a Qt program.
    style.spacing.scroll = egui::style::ScrollStyle::solid();
    style.spacing.scroll.bar_width = 10.0;

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(size + 4.0, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(size, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(size, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new((size - 1.0).max(8.0), FontFamily::Proportional),
    );

    let v = &mut style.visuals;
    v.panel_fill = p.panel;
    v.window_fill = p.window;
    v.extreme_bg_color = p.sunken;
    v.faint_bg_color = p.faint;
    v.hyperlink_color = p.accent;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(6);
    v.window_shadow = egui::Shadow {
        offset: [0, 2],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 120 } else { 50 }),
    };
    v.popup_shadow = egui::Shadow {
        offset: [0, 1],
        blur: 6,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 110 } else { 40 }),
    };
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, on(p.accent));
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.error;
    v.text_cursor.stroke = Stroke::new(1.5, p.accent);

    let radius = CornerRadius::same(match widget {
        Widget::Flat => 6,
        Widget::Soft => 8,
        Widget::Curve => 5,
    });
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    // Also the rail of sliders and the box of check marks.
    w.inactive.bg_fill = p.line;
    w.inactive.weak_bg_fill = p.button;
    w.inactive.bg_stroke = Stroke::new(1.0, p.line);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.bg_fill = p.accent;
    w.hovered.weak_bg_fill = p.button_hover;
    w.hovered.bg_stroke = Stroke::new(1.0, p.weak_text);
    w.hovered.fg_stroke = Stroke::new(1.5, p.text);
    w.active.bg_fill = tint(p.accent, 80);
    w.active.weak_bg_fill = tint(p.accent, 80);
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.5, p.text);
    w.open.bg_fill = p.button_hover;
    w.open.weak_bg_fill = p.button_hover;
    w.open.bg_stroke = Stroke::new(1.0, p.line);
    w.open.fg_stroke = Stroke::new(1.0, p.text);
    for state in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    // Separators and group frames use the noninteractive stroke; keep them soft.
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    if widget == Widget::Curve {
        // A little relief: darker edges, a lit hover.
        let edge = p
            .line
            .lerp_to_gamma(Color32::BLACK, if dark { 0.35 } else { 0.18 });
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, edge);
        v.widgets.open.bg_stroke = Stroke::new(1.0, edge);
        v.widgets.hovered.weak_bg_fill = p.button_hover.lerp_to_gamma(Color32::WHITE, 0.06);
        style.spacing.scroll.bar_width = 12.0;
    }
    v.override_text_color = None;
    v.weak_text_color = Some(p.weak_text);
}

/// Rows that are picked are tinted softly (the window colour with a little of
/// the accent) instead of filled with the accent; the text keeps its colour.
pub fn soft_selection(ui: &mut egui::Ui) {
    let lime = skin(ui.ctx()).lime;
    let k = if lime { 0.3 } else { 0.18 };
    let v = ui.visuals_mut();
    // Table rows paint the hover with the accent itself: bright yellow or lime
    // under light text. Keep it a soft tint, a notch below the picked row.
    let hover = if lime { 0.16 } else { 0.1 };
    v.widgets.hovered.bg_fill = v.window_fill.lerp_to_gamma(v.selection.bg_fill, hover);
    v.selection.bg_fill = v.window_fill.lerp_to_gamma(v.selection.bg_fill, k);
    v.selection.stroke.color = v.text_color();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xtemir-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        dir
    }

    #[test]
    fn a_theme_is_copied_renamed_imported_and_deleted() {
        let dir = folder("themes");
        let github = builtin().iter().find(|t| t.name == "GitHub Light").unwrap();
        assert_eq!(duplicate(&dir, github).unwrap(), "GitHub Light copy");
        assert_eq!(duplicate(&dir, github).unwrap(), "GitHub Light copy 2");
        let found = read_dir(&dir).0;
        assert_eq!(found.len(), 2);
        assert!(found[0].palette.is_some() && found[0].scheme.is_some());
        assert!(rename(&dir, &found[0], "Monokai").is_err());
        rename(&dir, &found[0], "Mine").unwrap();
        // An exported built-in theme comes back under another name.
        let exported = dir.join("export.txt");
        std::fs::write(&exported, &github.text).unwrap();
        assert_eq!(import(&dir, &exported).unwrap(), "GitHub Light 2");
        let found = read_dir(&dir).0;
        assert!(found.iter().any(|t| t.name == "Mine" && t.key == "Mine"));
        for theme in &found {
            delete(theme).unwrap();
        }
        assert!(read_dir(&dir).0.is_empty());
        assert!(delete(github).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_of_an_older_version_is_a_terminal_scheme() {
        let ansi = vec!["\"#000000\""; 16].join(",");
        let theme = parse(&format!(
            "name = \"Old\"\nbackground = \"#000000\"\nforeground = \"#ffffff\"\nansi = [{ansi}]"
        ))
        .unwrap();
        assert!(theme.palette.is_none());
        assert_eq!(theme.scheme.unwrap().name, "Old");
    }

    #[test]
    fn a_bad_theme_is_refused_with_a_reason() {
        assert!(
            parse("name = \"x\"\nbackground = \"#000000\"\nforeground = \"#ffffff\"\nansi = []")
                .is_err()
        );
        assert!(parse("name = \"x\"").is_err());
        assert!(parse("name = \"\"\nbackground = \"#000\"").is_err());
    }

    #[test]
    fn every_light_theme_has_a_light_terminal_scheme() {
        for (key, name) in THEMES {
            let Some(scheme) = theme_scheme(key) else {
                continue;
            };
            assert_eq!(scheme, *name);
            assert!(!palette(key, &CustomColors::default()).dark, "{key}");
            let s = find(scheme);
            assert_eq!(s.name, scheme);
            assert!(contrast(s.foreground, s.background) >= 7.0, "{key}");
            // Everything but the last, faint grey can be read.
            for i in 0..15 {
                let have = contrast(s.ansi(i), s.background);
                assert!(have >= 3.0, "{key}: ansi {i} {have:.2}");
            }
        }
        assert_eq!(find("Light").name, "GitHub Light");
    }

    /// Status colours, the accent and the quiet text can be read on every
    /// background of every theme, and text on a filled button too.
    #[test]
    fn every_theme_is_readable() {
        let mut bad = Vec::new();
        for (key, _) in THEMES {
            let p = palette(key, &CustomColors::default());
            for (back, b) in [
                ("panel", p.panel),
                ("window", p.window),
                ("sunken", p.sunken),
            ] {
                for (name, c, least) in [
                    ("text", p.text, 7.0),
                    ("weak", p.weak_text, 3.0),
                    ("accent", p.accent, 3.0),
                    ("ok", p.ok, 3.0),
                    ("warn", p.warn, 3.0),
                    ("error", p.error, 3.0),
                    ("info", p.info, 3.0),
                ] {
                    let have = contrast(c, b);
                    if have < least {
                        bad.push(format!("{key}: {name} on {back} {have:.2}"));
                    }
                }
            }
            for c in [p.accent, p.ok, p.warn, p.error] {
                assert!(contrast(on(c), c) >= 4.0, "{key}: text on {c:?}");
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn lime_dark_is_a_selectable_dark_theme() {
        assert_eq!(known_theme("lime_dark"), "lime_dark");
        let p = palette("lime_dark", &CustomColors::default());
        assert!(p.dark);
        assert_eq!(p.accent, Color32::from_rgb(0xcc, 0xff, 0x00));
    }

    #[test]
    fn gruvbox_dark_is_a_selectable_dark_theme() {
        assert_eq!(known_theme("gruvbox_dark"), "gruvbox_dark");
        assert!(THEMES.iter().any(|(k, _)| *k == "gruvbox_dark"));
        let p = palette("gruvbox_dark", &CustomColors::default());
        assert!(p.dark);
        assert_eq!(p.panel, Color32::from_rgb(0x28, 0x28, 0x28));
        assert_eq!(p.accent, Color32::from_rgb(0xfa, 0xbd, 0x2f));
    }

    #[test]
    fn gruvbox_dark_terminal_scheme_has_16_ansi_colours() {
        let s = find("Gruvbox Dark");
        assert_eq!(s.name, "Gruvbox Dark");
        assert_eq!(s.ansi.len(), 16);
        assert_eq!(s.ansi[14], 0x8ec07c);
        assert_eq!(s.ansi[11], 0xfabd2f);
    }

    #[test]
    fn removed_themes_fall_back_without_error() {
        for old in REMOVED_LIGHT {
            assert_eq!(known_theme(old), "github_light");
        }
        assert_eq!(known_theme("kde_breeze_dark"), "refined_dark");
        assert_eq!(known_theme("midnight"), "midnight");
        assert!(!palette("light_soft", &CustomColors::default()).dark);
    }

    #[test]
    fn the_accent_override_changes_only_the_accent() {
        let plain = palette("github_light", &CustomColors::default());
        let custom = CustomColors {
            accent_override: "#112233".into(),
            ..Default::default()
        };
        let p = palette("github_light", &custom);
        assert_eq!(p.accent, Color32::from_rgb(0x11, 0x22, 0x33));
        assert_eq!(p.window, plain.window);
        let bad = CustomColors {
            accent_override: "nope".into(),
            ..Default::default()
        };
        assert_eq!(palette("github_light", &bad).accent, plain.accent);
    }

    #[test]
    fn a_custom_theme_follows_its_background() {
        let mut custom = CustomColors {
            accent: "#ff8800".into(),
            background: "#f0f0f0".into(),
            panel: "#e8e8e8".into(),
            accent_override: String::new(),
        };
        assert!(!is_dark("custom", &custom));
        custom.background = "#101820".into();
        assert!(is_dark("custom", &custom));
        assert!(is_dark("midnight", &custom));
    }
}

/// Sets the style and the skin of the interface from the settings.
pub fn apply(ctx: &egui::Context, s: &crate::settings::Settings) {
    let custom = CustomColors {
        accent: s.custom_accent.clone(),
        background: s.custom_background.clone(),
        panel: s.custom_panel.clone(),
        accent_override: s.accent_override.clone(),
    };
    let p = palette(&s.ui_theme, &custom);
    ctx.set_theme(if p.dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
    let size = s.ui_font_size.clamp(8.0, 32.0);
    let widget = Widget::from_key(&s.widget_style);
    ctx.all_styles_mut(|style| {
        // Both the dark and the light style get the colours of the theme.
        style.visuals = if p.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        style_interface(style, &p, size, widget);
    });
    let look = if p.dark {
        &s.frame_dark
    } else {
        &s.frame_light
    };
    *CURRENT
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(p);
    set_skin(
        ctx,
        Skin {
            dark: p.dark,
            accent: p.accent,
            line: p.line,
            panel: p.panel,
            frame_style: look.style.clamp(1, 5),
            thickness: look.thickness.clamp(0.0, 4.0),
            radius: look.radius.clamp(0.0, 24.0),
            frame_color: crate::tabcolor::parse(&look.color),
            widget,
            lime: known_theme(&s.ui_theme) == "lime_dark",
        },
    );
}
