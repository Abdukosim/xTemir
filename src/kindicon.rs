//! Thin single-colour outline icons for groups and hosts in the Sessions
//! panel, drawn with the painter so that they follow the text colour.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, vec2};

use crate::icons::{Glyph, Look};

/// A saved kind with this prefix names an icon of the Tabler set.
pub const TABLER: &str = "tb-";

/// Whether "Icon set" in Options > Sessions panel says Tabler.
static USE_TABLER: AtomicBool = AtomicBool::new(false);

pub fn set_tabler(on: bool) {
    USE_TABLER.store(on, Ordering::Relaxed);
}

pub fn tabler_on() -> bool {
    USE_TABLER.load(Ordering::Relaxed)
}

/// The whole SVG of every Tabler icon, in white so that it can be tinted.
static PICTURES: LazyLock<HashMap<&str, Arc<[u8]>>> = LazyLock::new(|| {
    crate::tabler::ICONS
        .iter()
        .flat_map(|(_, icons)| icons.iter())
        .map(|(name, shapes)| {
            let svg = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" \
                 viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"#fff\" stroke-width=\"1.75\" \
                 stroke-linecap=\"round\" stroke-linejoin=\"round\">{}</svg>",
                shapes.replace("currentColor", "#fff")
            );
            (*name, Arc::from(svg.into_bytes()))
        })
        .collect()
});

/// The Tabler picture that stands for a built-in kind.
fn tabler_for(kind: &str) -> &'static str {
    match kind {
        "history" => "history",
        "linux" => "brand-linux",
        "windows" => "brand-windows",
        "server" => "server",
        "storage" => "device-floppy",
        "nutanix" => "topology-star-3",
        "gateway" => "shield-lock",
        "network" => "network",
        "database" => "database",
        "cloud" => "cloud",
        "sftp" => "arrows-left-right",
        "star" => "star",
        _ => "folder",
    }
}

/// Paints a Tabler icon; false for a name that the set does not have.
fn tabler(ui: &egui::Ui, rect: Rect, name: &str, color: Color32) -> bool {
    let Some(svg) = PICTURES.get(name) else {
        return false;
    };
    egui::Image::from_bytes(format!("bytes://xtemir-tabler-{name}.svg"), svg.clone())
        .tint(color)
        .paint_at(ui, rect);
    true
}

/// The icon of one host: the one chosen in its properties, else the one its
/// protocol and names give.
pub fn session_icon(
    ui: &egui::Ui,
    rect: Rect,
    s: &crate::config::Session,
    color: Color32,
    dir: &Path,
) {
    if s.icon.is_empty() {
        draw(ui, rect, kind_for_session(s), color);
    } else {
        paint_look(ui, rect, &Look::parse(&s.icon), dir);
    }
}

/// A saved look painted into `rect`.
pub fn paint_look(ui: &egui::Ui, rect: Rect, look: &Look, dir: &Path) {
    match &look.glyph {
        Glyph::Kind(k) => draw(ui, rect, k, look.color),
        Glyph::Char(c) => {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                c,
                egui::FontId::proportional(rect.height()),
                look.color,
            );
        }
        Glyph::Image(name) => {
            // Only plain file names lead into the icons folder.
            if Path::new(name).file_name().and_then(|n| n.to_str()) == Some(name) {
                egui::Image::new(format!("file://{}", dir.join(name).display())).paint_at(ui, rect);
            }
        }
    }
}

/// Every icon that a group can have, in the order of the picker.
pub const KINDS: &[(&str, &str)] = &[
    ("folder", "Folder"),
    ("history", "History (clock)"),
    ("linux", "Linux"),
    ("windows", "Windows"),
    ("server", "Server"),
    ("storage", "Storage (disk)"),
    ("nutanix", "Nutanix (cluster)"),
    ("gateway", "Gateway (shield)"),
    ("network", "Network"),
    ("database", "Database"),
    ("cloud", "Cloud"),
    ("sftp", "SFTP (arrows)"),
    ("star", "Star"),
];

/// The icon a group gets from its name when nobody chose one.
pub fn kind_for_group(name: &str) -> &'static str {
    let n = name.rsplit('/').next().unwrap_or(name).to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["history", "recent"]) {
        "history"
    } else if has(&["linux", "ubuntu", "debian", "rhel", "centos", "bsd", "unix"]) {
        "linux"
    } else if has(&["windows", "win ", "microsoft", "rdp"]) {
        "windows"
    } else if has(&["nutanix", "cluster", "hci", "vmware", "esx", "proxmox"]) {
        "nutanix"
    } else if has(&["storage", "nas", "san", "disk", "backup"]) {
        "storage"
    } else if has(&["pam", "vault", "gateway", "bastion"]) {
        "gateway"
    } else if has(&["network", "switch", "router", "firewall", "cisco", "net"]) {
        "network"
    } else if has(&["database", "db", "sql", "oracle", "mongo", "redis"]) {
        "database"
    } else if has(&["cloud", "aws", "azure", "gcp"]) {
        "cloud"
    } else if has(&["sftp", "ftp", "files"]) {
        "sftp"
    } else if has(&["favorite", "favourite", "star"]) {
        "star"
    } else {
        "folder"
    }
}

/// The icon of one host, from its protocol and what its names say.
pub fn kind_for_session(s: &crate::config::Session) -> &'static str {
    let text = format!("{} {}", s.name, s.folder).to_lowercase();
    if s.is_local() {
        "server"
    } else if s.protocol == "serial" {
        "network"
    } else if s.sftp_only {
        "sftp"
    } else if !s.gateway.is_empty() {
        "gateway"
    } else if matches!(
        s.server_os.as_str(),
        "rhel" | "oracle" | "ubuntu" | "debian" | "freebsd" | "openbsd"
    ) || text.contains("linux")
    {
        "linux"
    } else if text.contains("windows") || text.contains("win-") || text.contains("winsrv") {
        "windows"
    } else if text.contains("nutanix") {
        "nutanix"
    } else if text.contains("storage") {
        "storage"
    } else {
        "server"
    }
}

/// Draws `kind` inside `rect` with lines of `color`.
pub fn paint(painter: &egui::Painter, rect: Rect, kind: &str, color: Color32) {
    let kind = if kind == "kronpam" { "gateway" } else { kind }; // old saved name
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let w = (s / 12.0).clamp(1.0, 1.8);
    let st = Stroke::new(w, color);
    let p = |x: f32, y: f32| -> Pos2 { c + vec2(x * s, y * s) };
    let line = |pts: Vec<Pos2>| painter.add(Shape::line(pts, st));
    let closed = |pts: Vec<Pos2>| painter.add(Shape::closed_line(pts, st));
    let box_ = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        painter.rect_stroke(
            Rect::from_min_max(p(x0, y0), p(x1, y1)),
            r * s,
            st,
            egui::StrokeKind::Middle,
        );
    };
    let circ = |x: f32, y: f32, r: f32| {
        painter.circle_stroke(p(x, y), r * s, st);
    };
    let dot = |x: f32, y: f32| {
        painter.circle_filled(p(x, y), (w * 0.7).max(0.9), color);
    };
    match kind {
        "history" => {
            circ(0.0, 0.0, 0.42);
            line(vec![p(0.0, -0.22), p(0.0, 0.0), p(0.18, 0.12)]);
        }
        "linux" => {
            // A penguin: head, body, belly and feet.
            circ(0.0, -0.28, 0.17);
            line(vec![
                p(-0.17, -0.22),
                p(-0.34, 0.12),
                p(-0.3, 0.34),
                p(-0.1, 0.4),
            ]);
            line(vec![
                p(0.17, -0.22),
                p(0.34, 0.12),
                p(0.3, 0.34),
                p(0.1, 0.4),
            ]);
            line(vec![p(-0.14, 0.08), p(0.0, 0.3), p(0.14, 0.08)]);
            line(vec![p(-0.26, 0.42), p(-0.1, 0.42)]);
            line(vec![p(0.26, 0.42), p(0.1, 0.42)]);
            dot(-0.06, -0.3);
            dot(0.06, -0.3);
        }
        "windows" => {
            box_(-0.4, -0.36, -0.03, -0.03, 0.0);
            box_(0.03, -0.4, 0.4, -0.03, 0.0);
            box_(-0.4, 0.03, -0.03, 0.4, 0.0);
            box_(0.03, 0.03, 0.4, 0.4, 0.0);
        }
        "storage" => {
            box_(-0.4, -0.3, 0.4, 0.3, 0.08);
            line(vec![p(-0.4, 0.08), p(0.4, 0.08)]);
            dot(0.26, 0.19);
            dot(-0.26, -0.1);
        }
        "nutanix" => {
            // Three nodes joined as a cluster.
            closed(vec![p(0.0, -0.3), p(-0.3, 0.22), p(0.3, 0.22)]);
            for (x, y) in [(0.0, -0.3), (-0.3, 0.22), (0.3, 0.22)] {
                painter.circle_filled(p(x, y), 0.1 * s, color);
            }
        }
        "gateway" => {
            // A shield with a keyhole.
            closed(vec![
                p(0.0, -0.44),
                p(0.36, -0.28),
                p(0.32, 0.12),
                p(0.0, 0.44),
                p(-0.32, 0.12),
                p(-0.36, -0.28),
            ]);
            circ(0.0, -0.08, 0.08);
            line(vec![p(0.0, 0.0), p(0.0, 0.16)]);
        }
        "network" => {
            box_(-0.12, -0.42, 0.12, -0.2, 0.04);
            box_(-0.42, 0.2, -0.18, 0.42, 0.04);
            box_(0.18, 0.2, 0.42, 0.42, 0.04);
            line(vec![p(0.0, -0.2), p(0.0, 0.0)]);
            line(vec![p(-0.3, 0.2), p(-0.3, 0.0), p(0.3, 0.0), p(0.3, 0.2)]);
        }
        "database" => {
            line(vec![p(-0.34, -0.3), p(-0.34, 0.3)]);
            line(vec![p(0.34, -0.3), p(0.34, 0.3)]);
            let ell = |y: f32, down: bool| {
                let pts: Vec<Pos2> = (0..=16)
                    .map(|i| {
                        let a =
                            std::f32::consts::PI * i as f32 / 16.0 * if down { 1.0 } else { -1.0 };
                        p(-0.34 * a.cos(), y + 0.12 * a.sin())
                    })
                    .collect();
                line(pts);
            };
            for y in [0.0, 0.3] {
                ell(y, true);
            }
            let top: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let a = std::f32::consts::TAU * i as f32 / 24.0;
                    p(0.34 * a.cos(), -0.3 + 0.12 * a.sin())
                })
                .collect();
            line(top);
        }
        "cloud" => {
            let pts: Vec<Pos2> = vec![
                p(-0.3, 0.26),
                p(-0.42, 0.14),
                p(-0.36, -0.02),
                p(-0.2, -0.04),
                p(-0.14, -0.22),
                p(0.06, -0.3),
                p(0.22, -0.18),
                p(0.26, -0.02),
                p(0.42, 0.02),
                p(0.44, 0.2),
                p(0.32, 0.26),
            ];
            line(pts);
            line(vec![p(-0.3, 0.26), p(0.32, 0.26)]);
        }
        "sftp" => {
            line(vec![p(-0.4, -0.12), p(0.38, -0.12)]);
            line(vec![p(0.24, -0.26), p(0.38, -0.12), p(0.24, 0.02)]);
            line(vec![p(0.4, 0.2), p(-0.38, 0.2)]);
            line(vec![p(-0.24, 0.06), p(-0.38, 0.2), p(-0.24, 0.34)]);
        }
        "star" => {
            let mut pts = Vec::new();
            for i in 0..10 {
                let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 5.0;
                let r = if i % 2 == 0 { 0.44 } else { 0.2 };
                pts.push(p(r * a.cos(), r * a.sin()));
            }
            closed(pts);
        }
        "server" => {
            box_(-0.4, -0.4, 0.4, -0.06, 0.06);
            box_(-0.4, 0.06, 0.4, 0.4, 0.06);
            dot(-0.26, -0.23);
            dot(-0.26, 0.23);
            line(vec![p(0.02, -0.23), p(0.28, -0.23)]);
            line(vec![p(0.02, 0.23), p(0.28, 0.23)]);
        }
        _ => {
            // Folder.
            closed(vec![
                p(-0.42, -0.3),
                p(-0.1, -0.3),
                p(0.0, -0.2),
                p(0.42, -0.2),
                p(0.42, 0.34),
                p(-0.42, 0.34),
            ]);
        }
    }
}

/// Like `paint`, but in the picked icon style: the thin-line styles draw
/// with the painter, the others use the picture of that style.
pub fn draw(ui: &egui::Ui, rect: Rect, kind: &str, color: Color32) {
    let kind = if kind == "kronpam" { "gateway" } else { kind }; // old saved name
    if let Some(name) = kind.strip_prefix(TABLER) {
        if !tabler(ui, rect, name, color) {
            // An icon of a newer version: the folder stands for it.
            paint(ui.painter(), rect, "folder", color);
        }
        return;
    }
    if tabler_on() && tabler(ui, rect, tabler_for(kind), color) {
        return;
    }
    let icons = crate::iconset::current(ui);
    if !crate::iconset::is_plain(&icons.style)
        && let Some(image) = crate::iconset::icon(ui, &icons, &format!("Kind {kind}"), true)
    {
        image.paint_at(ui, rect.shrink(rect.width() * 0.04));
        return;
    }
    paint(ui.painter(), rect, kind, color);
}

/// An icon of `size` points as its own widget.
pub fn show(ui: &mut egui::Ui, kind: &str, color: Color32, size: f32) {
    let kind = if kind == "kronpam" { "gateway" } else { kind }; // old saved name
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    draw(ui, rect.shrink(size * 0.08), kind, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tabler_picture_is_good_svg() {
        for (name, svg) in PICTURES.iter() {
            assert!(
                egui_extras::image::load_svg_bytes(svg, &Default::default()).is_ok(),
                "{name}"
            );
        }
        let count: usize = crate::tabler::ICONS.iter().map(|(_, l)| l.len()).sum();
        assert_eq!(PICTURES.len(), count, "a name is used twice");
        for (kind, _) in KINDS {
            assert!(PICTURES.contains_key(tabler_for(kind)), "{kind}");
        }
    }
}
