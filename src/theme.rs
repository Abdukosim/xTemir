//! Terminal colour schemes.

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

const STANDARD: [u32; 16] = [
    0x1c1f26, 0xcd4a4a, 0x4eb05c, 0xc7a23a, 0x4a7fd6, 0xa862c4, 0x3aa7b5, 0xc4c8d0, 0x686f7d,
    0xf06c6c, 0x71d47f, 0xecc85a, 0x6fa3f5, 0xcb85e6, 0x5ccbda, 0xf4f6fa,
];
const SOLARIZED: [u32; 16] = [
    0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5, 0x586e75,
    0xcb4b16, 0x859900, 0xb58900, 0x268bd2, 0x6c71c4, 0x2aa198, 0x93a1a1,
];

const fn scheme(
    name: &'static str,
    background: u32,
    foreground: u32,
    cursor: u32,
    selection: u32,
    ansi: [u32; 16],
) -> Scheme {
    Scheme {
        name,
        background: rgb(background),
        foreground: rgb(foreground),
        cursor: rgb(cursor),
        selection: rgb(selection),
        ansi,
    }
}

pub const SCHEMES: &[Scheme] = &[
    scheme("xTemir", 0x1f1c19, 0xe9e2d6, 0xc8803a, 0x4a3a2b, STANDARD),
    scheme("Dark", 0x101216, 0xd0d4da, 0xd0d4da, 0x2d4f7c, STANDARD),
    scheme(
        "Desert",
        0x333333,
        0xffffff,
        0xf0e68c,
        0x6b6b2f,
        [
            0x4d4d4d, 0xff6b6b, 0x9acd32, 0xf0e68c, 0x87ceeb, 0xffa0a0, 0xffd700, 0xf5deb3,
            0x7f7f7f, 0xff8787, 0x98fb98, 0xffff9e, 0xadd8ff, 0xffc0c0, 0xffe34d, 0xffffff,
        ],
    ),
    scheme(
        "Monokai",
        0x272822,
        0xf8f8f2,
        0xf8f8f0,
        0x49483e,
        [
            0x272822, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf8f8f2,
            0x75715e, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf9f8f5,
        ],
    ),
    scheme(
        "GitHub Light",
        0xffffff,
        0x1f2328,
        0x1f2328,
        0xb6e3ff,
        [
            0x24292f, 0xcf222e, 0x116329, 0x953800, 0x0550ae, 0x8250df, 0x1b7c83, 0x6e7781,
            0x57606a, 0xa40e26, 0x1a7f37, 0x633c01, 0x0969da, 0x6639ba, 0x136e75, 0x8c959f,
        ],
    ),
    scheme(
        "Solarized Dark",
        0x002b36,
        0x93a1a1,
        0x93a1a1,
        0x0f4b5a,
        SOLARIZED,
    ),
    scheme(
        "Solarized Light",
        0xfdf6e3,
        0x073642,
        0x073642,
        0xe6d9a8,
        [
            0x073642, 0xc42724, 0x5c6e00, 0x8a6800, 0x1a6fae, 0xb02a6f, 0x1a7a72, 0x6b6a5e,
            0x4f666e, 0xa5371a, 0x4d5c00, 0x735700, 0x125a8f, 0x5b60b0, 0x14665f, 0x839496,
        ],
    ),
    scheme(
        "One Light",
        0xfafafa,
        0x232429,
        0x232429,
        0xd3dcf5,
        [
            0x232429, 0xca1243, 0x35792f, 0x8f5e00, 0x3161d6, 0x9c239a, 0x0a7285, 0x6a6c74,
            0x4f525d, 0xa80f38, 0x2a6325, 0x754d00, 0x2450b5, 0x831d81, 0x085d6d, 0x8e9099,
        ],
    ),
    scheme(
        "Catppuccin Latte",
        0xeff1f5,
        0x303246,
        0x303246,
        0xd5c4f5,
        [
            0x303246, 0xd20f39, 0x2b7a1c, 0xa24a00, 0x1e55d0, 0x8839ef, 0x0f7278, 0x6c6f85,
            0x5c5f77, 0xb00d30, 0x236517, 0x873e00, 0x1746ad, 0x6f2ac9, 0x0b5d62, 0x8c8fa1,
        ],
    ),
    scheme(
        "Gruvbox Light",
        0xfbf1c7,
        0x282828,
        0x282828,
        0xeac98a,
        [
            0x282828, 0x9d0006, 0x5f5b0a, 0x8f5a0c, 0x076678, 0x8f3f71, 0x3a6b47, 0x665c54,
            0x504945, 0x7c0005, 0x4c4908, 0x75490a, 0x055260, 0x74325b, 0x2e5639, 0x7c6f64,
        ],
    ),
    scheme(
        "Dracula",
        0x282a36,
        0xf8f8f2,
        0xf8f8f2,
        0x44475a,
        [
            0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2,
            0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff,
        ],
    ),
    scheme(
        "Nord",
        0x2e3440,
        0xd8dee9,
        0xd8dee9,
        0x434c5e,
        [
            0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
            0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4,
        ],
    ),
    scheme(
        "Lime Dark",
        0x000000,
        0xc9d4c3,
        0xccff00,
        0x3d4f00,
        [
            0x141b15, 0xff6b5e, 0xa4e22e, 0xe6d84a, 0x6ab0f3, 0xc792ea, 0x4fd6b8, 0xc6cfc0,
            0x465046, 0xff8a7e, 0xccff00, 0xf5ea6a, 0x8cc8ff, 0xdcaaff, 0x7ff0d4, 0xf6fff0,
        ],
    ),
    scheme(
        "Gruvbox Dark",
        0x282828,
        0xebdbb2,
        0xfabd2f,
        0x504945,
        [
            0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
            0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2,
        ],
    ),
    scheme(
        "Green on Black",
        0x000000,
        0x33ff66,
        0x33ff66,
        0x14532d,
        STANDARD,
    ),
];

/// Themes the user keeps as files in the `themes` folder.
static CUSTOM: std::sync::Mutex<Vec<&'static Scheme>> = std::sync::Mutex::new(Vec::new());

/// The built-in schemes followed by the custom ones.
pub fn all() -> Vec<&'static Scheme> {
    let custom = CUSTOM.lock().map(|c| c.clone()).unwrap_or_default();
    SCHEMES.iter().chain(custom).collect()
}

pub fn find(name: &str) -> &'static Scheme {
    // The old "Light" scheme is GitHub Light now.
    let name = if name == "Light" {
        "GitHub Light"
    } else {
        name
    };
    all()
        .into_iter()
        .find(|s| s.name == name)
        .unwrap_or(&SCHEMES[0])
}

pub fn dir_of(sessions: &std::path::Path) -> std::path::PathBuf {
    sessions.with_file_name("themes")
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ThemeFile {
    name: String,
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

fn parse(text: &str) -> Result<Scheme, String> {
    let file: ThemeFile = toml::from_str(text).map_err(|e| e.to_string())?;
    let name = file.name.trim();
    if name.is_empty() {
        return Err("the name is empty".into());
    }
    if file.ansi.len() != 16 {
        return Err(format!("ansi needs 16 colours, found {}", file.ansi.len()));
    }
    let mut ansi = [0u32; 16];
    for (slot, text) in ansi.iter_mut().zip(&file.ansi) {
        *slot = color(text)?;
    }
    let foreground = color(&file.foreground)?;
    Ok(Scheme {
        // Kept for the rest of the run; a theme file is small.
        name: Box::leak(name.to_string().into_boxed_str()),
        background: rgb(color(&file.background)?),
        foreground: rgb(foreground),
        cursor: rgb(file
            .cursor
            .as_deref()
            .map(color)
            .transpose()?
            .unwrap_or(foreground)),
        selection: rgb(file
            .selection
            .as_deref()
            .map(color)
            .transpose()?
            .unwrap_or(0x2d4f7c)),
        ansi,
    })
}

/// Reads every `*.toml` file of the folder; returns what could not be read.
pub fn load_custom(dir: &std::path::Path) -> Vec<String> {
    let mut problems = Vec::new();
    let mut found: Vec<&'static Scheme> = Vec::new();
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
            Ok(scheme) => {
                if SCHEMES.iter().any(|s| s.name == scheme.name)
                    || found.iter().any(|s| s.name == scheme.name)
                {
                    problems.push(format!("{label}: the name \"{}\" is taken", scheme.name));
                } else {
                    found.push(Box::leak(Box::new(scheme)));
                }
            }
            Err(e) => problems.push(format!("{label}: {e}")),
        }
    }
    if let Ok(mut custom) = CUSTOM.lock() {
        *custom = found;
    }
    problems
}

/// Text of a theme file for `scheme`, to start a custom theme from.
pub fn template(scheme: &Scheme, name: &str) -> String {
    let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let file = ThemeFile {
        name: name.to_string(),
        background: hex(scheme.background),
        foreground: hex(scheme.foreground),
        cursor: Some(hex(scheme.cursor)),
        selection: Some(hex(scheme.selection)),
        ansi: (0..16).map(|i| hex(scheme.ansi(i))).collect(),
    };
    toml::to_string_pretty(&file).unwrap_or_default()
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

/// The interface themes of Options: key and name.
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
    if let Some((k, _)) = THEMES.iter().find(|(k, _)| *k == name) {
        return k;
    }
    if REMOVED_LIGHT.contains(&name) {
        "github_light"
    } else {
        "refined_dark"
    }
}

/// The terminal scheme that goes with a light interface theme.
pub fn light_scheme(theme: &str) -> Option<&'static str> {
    match theme {
        "github_light" => Some("GitHub Light"),
        "solarized_light" => Some("Solarized Light"),
        "one_light" => Some("One Light"),
        "catppuccin_latte" => Some("Catppuccin Latte"),
        "gruvbox_light" => Some("Gruvbox Light"),
        _ => None,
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
        // Warm charcoal with an amber accent: soft contrast, no blue cast.
        "warm_dark" => Palette {
            dark: true,
            panel: c(0x26, 0x22, 0x1f),
            window: c(0x20, 0x1d, 0x1a),
            sunken: c(0x1a, 0x17, 0x15),
            faint: c(0x2d, 0x28, 0x24),
            text: c(0xe8, 0xe1, 0xd8),
            weak_text: c(0xa0, 0x95, 0x89),
            line: c(0x3b, 0x35, 0x2f),
            button: c(0x31, 0x2c, 0x27),
            button_hover: c(0x3b, 0x35, 0x2e),
            accent: c(0xd9, 0x92, 0x4a),
            ok: rgb(0x9dbb6a),
            warn: rgb(0xe0b04a),
            error: rgb(0xe8705f),
            info: rgb(0xb59ae0),
        },
        "refined_dark" => Palette {
            dark: true,
            panel: c(0x21, 0x24, 0x29),
            window: c(0x1d, 0x1f, 0x23),
            sunken: c(0x1b, 0x1d, 0x21),
            faint: c(0x1b, 0x1d, 0x21),
            text: c(0xd7, 0xda, 0xe0),
            weak_text: c(0x8b, 0x91, 0x9b),
            line: c(0x29, 0x2d, 0x32),
            button: c(0x27, 0x2b, 0x31),
            button_hover: c(0x2f, 0x34, 0x3b),
            accent: c(0x5b, 0x9b, 0xd5),
            ok: rgb(0x5dbb74),
            warn: rgb(0xe0b04a),
            error: rgb(0xec6a6e),
            info: rgb(0xa98bf0),
        },
        // The light themes follow the mockups (mockups/light).
        "github_light" => Palette {
            dark: false,
            panel: rgb(0xf6f8fa),
            window: rgb(0xffffff),
            sunken: rgb(0xffffff),
            faint: rgb(0xf6f8fa),
            text: rgb(0x1f2328),
            weak_text: rgb(0x59636e),
            line: rgb(0xd0d7de),
            button: rgb(0xf6f8fa),
            button_hover: rgb(0xeaeef2),
            accent: rgb(0x0969da),
            ok: rgb(0x116329),
            warn: rgb(0x953800),
            error: rgb(0xcf222e),
            info: rgb(0x8250df),
        },
        "solarized_light" => Palette {
            dark: false,
            panel: rgb(0xeee8d5),
            window: rgb(0xfdf6e3),
            sunken: rgb(0xfdf6e3),
            faint: rgb(0xeee8d5),
            text: rgb(0x073642),
            weak_text: rgb(0x4f666e),
            line: rgb(0xd3cbb3),
            button: rgb(0xeee8d5),
            button_hover: rgb(0xe4ddc8),
            accent: rgb(0x1a6fae),
            ok: rgb(0x5c6e00),
            warn: rgb(0x8a6800),
            error: rgb(0xc42724),
            info: rgb(0x5b60b0),
        },
        "one_light" => Palette {
            dark: false,
            panel: rgb(0xeaeaeb),
            window: rgb(0xfafafa),
            sunken: rgb(0xfafafa),
            faint: rgb(0xeaeaeb),
            text: rgb(0x232429),
            weak_text: rgb(0x5c5e66),
            line: rgb(0xd0d0d3),
            button: rgb(0xeaeaeb),
            button_hover: rgb(0xdfdfe1),
            accent: rgb(0x3b66d6),
            ok: rgb(0x35792f),
            warn: rgb(0x8f5e00),
            error: rgb(0xca1243),
            info: rgb(0xa626a4),
        },
        "catppuccin_latte" => Palette {
            dark: false,
            panel: rgb(0xe6e9ef),
            window: rgb(0xeff1f5),
            sunken: rgb(0xeff1f5),
            faint: rgb(0xe6e9ef),
            text: rgb(0x303246),
            weak_text: rgb(0x5c5f77),
            line: rgb(0xccd0da),
            button: rgb(0xe6e9ef),
            button_hover: rgb(0xdce0e8),
            accent: rgb(0x8839ef),
            ok: rgb(0x2b7a1c),
            warn: rgb(0xa24a00),
            error: rgb(0xd20f39),
            info: rgb(0x6f42c1),
        },
        "gruvbox_light" => Palette {
            dark: false,
            panel: rgb(0xf2e5bc),
            window: rgb(0xfbf1c7),
            sunken: rgb(0xfbf1c7),
            faint: rgb(0xf2e5bc),
            text: rgb(0x282828),
            weak_text: rgb(0x5a4f47),
            line: rgb(0xd5c4a1),
            button: rgb(0xf2e5bc),
            button_hover: rgb(0xebdbb2),
            accent: rgb(0xaf3a03),
            ok: rgb(0x5f5b0a),
            warn: rgb(0x8f5a0c),
            error: rgb(0x9d0006),
            info: rgb(0x8f3f71),
        },
        "refined_nord" => Palette {
            dark: true,
            panel: c(0x32, 0x38, 0x46),
            window: c(0x2e, 0x34, 0x40),
            sunken: c(0x2b, 0x30, 0x3b),
            faint: c(0x2b, 0x30, 0x3b),
            text: c(0xd8, 0xde, 0xe9),
            weak_text: c(0x8d, 0x97, 0xaa),
            line: c(0x3a, 0x42, 0x52),
            button: c(0x36, 0x3c, 0x4a),
            button_hover: c(0x3d, 0x45, 0x58),
            accent: c(0x88, 0xc0, 0xd0),
            ok: rgb(0xa3be8c),
            warn: rgb(0xebcb8b),
            error: rgb(0xe08791),
            info: rgb(0xc4a3be),
        },
        "midnight" => Palette {
            dark: true,
            panel: c(0x0b, 0x0e, 0x14),
            window: c(0x10, 0x14, 0x1c),
            sunken: c(0x07, 0x09, 0x0e),
            faint: c(0x0d, 0x11, 0x18),
            text: c(0xe8, 0xec, 0xf4),
            weak_text: c(0x7f, 0x8a, 0xa0),
            line: c(0x23, 0x2a, 0x3a),
            button: c(0x16, 0x1c, 0x28),
            button_hover: c(0x1f, 0x27, 0x38),
            accent: c(0x21, 0xd4, 0xfd),
            ok: rgb(0x3fd07a),
            warn: rgb(0xf0b93a),
            error: rgb(0xff6b70),
            info: rgb(0xab93ff),
        },
        "nord" => Palette {
            dark: true,
            panel: c(0x2e, 0x34, 0x40),
            window: c(0x3b, 0x42, 0x52),
            sunken: c(0x28, 0x2d, 0x37),
            faint: c(0x32, 0x39, 0x46),
            text: c(0xd8, 0xde, 0xe9),
            weak_text: c(0x8d, 0x97, 0xaa),
            line: c(0x43, 0x4c, 0x5e),
            button: c(0x3b, 0x42, 0x52),
            button_hover: c(0x43, 0x4c, 0x5e),
            accent: c(0x88, 0xc0, 0xd0),
            ok: rgb(0xa3be8c),
            warn: rgb(0xebcb8b),
            error: rgb(0xe08791),
            info: rgb(0xc4a3be),
        },
        // Mockup E: pure black with a neon #ccff00 accent and olive-lime outlines.
        "lime_dark" => Palette {
            dark: true,
            panel: c(0x00, 0x00, 0x00),
            window: c(0x00, 0x00, 0x00),
            sunken: c(0x00, 0x00, 0x00),
            faint: c(0x08, 0x0d, 0x03),
            text: c(0xe8, 0xf2, 0xd8),
            weak_text: c(0x93, 0xa6, 0x7a),
            line: c(0x3a, 0x4d, 0x08),
            button: c(0x0b, 0x12, 0x04),
            button_hover: c(0x16, 0x22, 0x06),
            accent: c(0xcc, 0xff, 0x00),
            ok: rgb(0x7ee068),
            warn: rgb(0xffb52e),
            error: rgb(0xff6b5e),
            info: rgb(0xc792ea),
        },
        // Gruvbox Dark: #282828 background, yellow #fabd2f accent.
        "gruvbox_dark" => Palette {
            dark: true,
            panel: c(0x28, 0x28, 0x28),
            window: c(0x3c, 0x38, 0x36),
            sunken: c(0x1d, 0x20, 0x21),
            faint: c(0x32, 0x30, 0x2f),
            text: c(0xeb, 0xdb, 0xb2),
            weak_text: c(0xa8, 0x99, 0x84),
            line: c(0x50, 0x49, 0x45),
            button: c(0x3c, 0x38, 0x36),
            button_hover: c(0x50, 0x49, 0x45),
            accent: c(0xfa, 0xbd, 0x2f),
            ok: rgb(0xb8bb26),
            warn: rgb(0xfe8019),
            error: rgb(0xfb6a55),
            info: rgb(0xd3869b),
        },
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
        // "dark" and anything unknown.
        _ => Palette {
            dark: true,
            panel: c(0x23, 0x28, 0x32),
            window: c(0x1d, 0x21, 0x29),
            sunken: c(0x17, 0x1b, 0x22),
            faint: c(0x2a, 0x30, 0x3c),
            text: c(0xe8, 0xeb, 0xf0),
            weak_text: c(0xa3, 0xac, 0xba),
            line: c(0x44, 0x4d, 0x5f),
            button: c(0x32, 0x39, 0x48),
            button_hover: c(0x3d, 0x46, 0x58),
            accent: c(0x4c, 0x9b, 0xe8),
            ok: rgb(0x52bd66),
            warn: rgb(0xe6b04a),
            error: rgb(0xf0686c),
            info: rgb(0xab8ff2),
        },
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

    #[test]
    fn a_template_reads_back_as_the_same_theme() {
        let text = template(find("Monokai"), "Copy of Monokai");
        let scheme = parse(&text).expect("the template parses");
        assert_eq!(scheme.name, "Copy of Monokai");
        assert_eq!(scheme.background, find("Monokai").background);
        assert_eq!(scheme.ansi, find("Monokai").ansi);
    }

    #[test]
    fn a_bad_theme_is_refused_with_a_reason() {
        assert!(
            parse("name = \"x\"\nbackground = \"#000000\"\nforeground = \"#ffffff\"\nansi = []")
                .is_err()
        );
        assert!(parse("name = \"\"\nbackground = \"#000\"").is_err());
    }

    #[test]
    fn every_light_theme_has_a_light_terminal_scheme() {
        for (key, name) in THEMES {
            let Some(scheme) = light_scheme(key) else {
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
