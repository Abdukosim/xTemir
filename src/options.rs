//! Global Options: a category tree on the left, the page on the right.

use std::path::PathBuf;

use eframe::egui::{self, Key, RichText};
use zeroize::{Zeroize, Zeroizing};

use crate::app::App;
use crate::backup;
use crate::dialogs::{MIN_PASSWORD, secret};
use crate::keybind;
use crate::keystore::KeePass;
use crate::settings::{Gateway, Proxy, ProxyKind};
use crate::theme;
use crate::vault::Vault;
use widgets::{empty_note, group_row, item_row, panel};

mod backups;
mod extra;
mod servers;
pub(crate) mod widgets;
use widgets::{
    card_begin, card_end, helper, path_field, path_field_move, primary, row, seg, seg_group,
    slider, switch,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    FontColors,
    Audit,
    Paths,
    MasterPassword,
    Lock,
    Credentials,
    /// The entries of the KeePass database.
    KeepassEntries,
    Backup,
    Backups,
    Icons,
    Snippets,
    Appearance,
    /// Where the tab bar and the Session Manager are.
    Layout,
    /// Looks of the tab bar module.
    TabBar,
    /// The server status banner.
    Status,
    Servers,
    Tags,
    SessionsPanel,
    Logging,
    SshKex,
    SshHostKeys,
    SshCiphers,
    SshOptions,
    Sftp,
    Tools,
    Proxies,
    /// Gateways from plugins (a bastion with its own menu).
    Gateways,
    Updates,
    Plugins,
    About,
    Command,
    Scrolling,
    CopyPaste,
    Keys,
}

/// The groups on the left (always all visible), and the pages of each group,
/// which are shown as tabs above the page.
type Group = (&'static str, &'static [(Page, &'static str)]);
const TREE: [Group; 9] = [
    (
        "General",
        &[
            (Page::General, "Language and startup"),
            (Page::Paths, "Paths"),
            (Page::Backup, "Export / Import"),
            (Page::Backups, "Backup & Restore"),
            (Page::Updates, "Updates"),
        ],
    ),
    (
        "Window",
        &[
            (Page::Appearance, "Theme and colors"),
            (Page::Layout, "Tabs and panels"),
            (Page::TabBar, "Tab bar"),
            (Page::Status, "Server status"),
            (Page::Icons, "Icons"),
        ],
    ),
    (
        "Sessions panel",
        &[
            (Page::SessionsPanel, "Sessions panel"),
            (Page::Tags, "Tags"),
        ],
    ),
    (
        "Terminal",
        &[
            (Page::FontColors, "Font and colors"),
            (Page::Scrolling, "Scrolling"),
            (Page::CopyPaste, "Copy & Paste"),
            (Page::Keys, "Keyboard"),
            (Page::Command, "Local shell"),
            (Page::Snippets, "Snippets"),
            (Page::Logging, "Session logging"),
        ],
    ),
    (
        "Connection",
        &[
            (Page::SshOptions, "SSH"),
            (Page::SshKex, "Key exchange"),
            (Page::SshHostKeys, "Host keys"),
            (Page::SshCiphers, "Ciphers"),
            (Page::Sftp, "Files (SFTP)"),
            (Page::Proxies, "Proxies"),
        ],
    ),
    (
        "Security",
        &[
            (Page::MasterPassword, "Master Password"),
            (Page::Lock, "Lock"),
            (Page::Audit, "Audit and known hosts"),
            (Page::Tools, "Key generator"),
        ],
    ),
    (
        "KeePass",
        &[
            (Page::Credentials, "Database"),
            (Page::Servers, "Servers"),
            (Page::KeepassEntries, "Entries"),
        ],
    ),
    ("Plugins", &[(Page::Plugins, "Plugins")]),
    ("About", &[(Page::About, "About")]),
];

/// A text-size slider that applies the size when the handle is let go.
/// Changing it while dragging resizes the page under the pointer, which
/// makes the handle jump back and forth.
fn size_slider(ui: &mut egui::Ui, salt: &str, value: &mut f32) -> egui::Response {
    let id = ui.make_persistent_id(salt);
    let mut shown = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(*value);
    let response = slider(ui, egui::Slider::new(&mut shown, 9.0..=24.0).step_by(1.0));
    if response.dragged() {
        ui.data_mut(|d| d.insert_temp(id, shown));
    } else {
        ui.data_mut(|d| d.remove_temp::<f32>(id));
        *value = shown;
    }
    response
}

/// A small line drawing for each of the groups.
fn nav_glyph(p: &egui::Painter, r: egui::Rect, group: usize, c: egui::Color32) {
    use egui::{Stroke, pos2};
    let st = Stroke::new(1.5, c);
    let (l, t, rt, b) = (r.left(), r.top(), r.right(), r.bottom());
    let (cx, cy) = (r.center().x, r.center().y);
    match group {
        // General: sliders
        0 => {
            for (i, k) in [0.25_f32, 0.5, 0.75].iter().enumerate() {
                let y = t + r.height() * k;
                p.line_segment([pos2(l, y), pos2(rt, y)], st);
                let x = l + r.width() * [0.65_f32, 0.3, 0.55][i];
                p.circle_filled(pos2(x, y), 2.2, c);
            }
        }
        // Window: a window frame
        1 => {
            p.rect_stroke(r, 2.0, st, egui::StrokeKind::Inside);
            p.line_segment([pos2(l, t + 4.0), pos2(rt, t + 4.0)], st);
        }
        // Sessions panel: list
        2 => {
            for k in [0.15_f32, 0.5, 0.85] {
                let y = t + r.height() * k;
                p.circle_filled(pos2(l + 1.5, y), 1.4, c);
                p.line_segment([pos2(l + 5.0, y), pos2(rt, y)], st);
            }
        }
        // Terminal: > _
        3 => {
            p.line_segment([pos2(l, t + 2.0), pos2(cx - 1.0, cy)], st);
            p.line_segment([pos2(cx - 1.0, cy), pos2(l, b - 2.0)], st);
            p.line_segment([pos2(cx + 1.0, b - 2.0), pos2(rt, b - 2.0)], st);
        }
        // Connection: two linked nodes
        4 => {
            p.circle_stroke(pos2(l + 2.5, b - 2.5), 2.5, st);
            p.circle_stroke(pos2(rt - 2.5, t + 2.5), 2.5, st);
            p.line_segment([pos2(l + 4.5, b - 4.5), pos2(rt - 4.5, t + 4.5)], st);
        }
        // Security: a padlock
        5 => {
            let body = egui::Rect::from_min_max(pos2(l + 1.0, cy), pos2(rt - 1.0, b));
            p.rect_stroke(body, 2.0, st, egui::StrokeKind::Inside);
            p.line_segment([pos2(cx - 3.0, cy), pos2(cx - 3.0, t + 3.0)], st);
            p.line_segment([pos2(cx + 3.0, cy), pos2(cx + 3.0, t + 3.0)], st);
            p.line_segment([pos2(cx - 3.0, t + 3.0), pos2(cx + 3.0, t + 3.0)], st);
        }
        // KeePass: a key
        6 => {
            p.circle_stroke(pos2(l + 4.0, cy), 3.5, st);
            p.line_segment([pos2(l + 7.5, cy), pos2(rt, cy)], st);
            p.line_segment([pos2(rt - 2.5, cy), pos2(rt - 2.5, cy + 3.5)], st);
            p.line_segment([pos2(rt - 6.0, cy), pos2(rt - 6.0, cy + 2.5)], st);
        }
        // Plugins: a block
        7 => {
            p.rect_stroke(r.shrink(1.0), 2.0, st, egui::StrokeKind::Inside);
            p.line_segment([pos2(cx, t + 1.0), pos2(cx, b - 1.0)], st);
            p.line_segment([pos2(l + 1.0, cy), pos2(rt - 1.0, cy)], st);
        }
        // About: i in a circle
        _ => {
            p.circle_stroke(r.center(), r.width() / 2.0, st);
            p.line_segment([pos2(cx, cy), pos2(cx, b - 3.5)], st);
            p.circle_filled(pos2(cx, t + 3.5), 1.1, c);
        }
    }
}

/// One row of the group list: a filled row with an accent bar on the left when chosen.
fn nav_item(ui: &mut egui::Ui, selected: bool, text: &str, group: usize) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
    let v = ui.visuals();
    let accent = v.selection.bg_fill;
    if selected {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius {
                nw: 0,
                sw: 0,
                ne: 6,
                se: 6,
            },
            accent.gamma_multiply(0.18),
        );
        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height()));
        ui.painter().rect_filled(bar, 0.0, accent);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, 6.0, v.widgets.hovered.weak_bg_fill);
    }
    let color = if selected {
        v.strong_text_color()
    } else {
        v.text_color()
    };
    let icon_color = if selected {
        accent
    } else {
        v.weak_text_color()
    };
    nav_glyph(
        ui.painter(),
        egui::Rect::from_center_size(
            rect.left_center() + egui::vec2(20.0, 0.0),
            egui::Vec2::splat(14.0),
        ),
        group,
        icon_color,
    );
    ui.painter().text(
        rect.left_center() + egui::vec2(38.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(13.0),
        color,
    );
    resp
}

/// The group a page belongs to (Gateways live in Connection).
fn group_of(page: Page) -> usize {
    if page == Page::Gateways {
        return 4;
    }
    TREE.iter()
        .position(|(_, pages)| pages.iter().any(|(p, _)| *p == page))
        .unwrap_or(0)
}

/// The groups on the left: never scrolls, never moves.
fn category_tree(ui: &mut egui::Ui, page: &mut Page, search: &mut String) {
    let current = group_of(*page);
    // The search is in the middle of a row as high as the tabs at its right.
    let width = ui.available_width();
    let (row, _) = ui.allocate_exact_size(egui::vec2(width, TABS_H), egui::Sense::hover());
    ui.put(
        egui::Rect::from_center_size(row.center(), egui::vec2(width, 30.0)),
        egui::TextEdit::singleline(search)
            .hint_text(crate::lang::tr("Search settings..."))
            .desired_width(width)
            .min_size(egui::vec2(width, 30.0))
            .align(egui::Align2::LEFT_CENTER)
            .margin(egui::Margin::symmetric(10, 4)),
    );
    let line = ui.visuals().widgets.noninteractive.bg_stroke.color;
    ui.painter().hline(
        row.x_range().expand(10.0),
        row.bottom(),
        egui::Stroke::new(1.0, line),
    );
    ui.add_space(8.0);
    ui.spacing_mut().item_spacing.y = 3.0;
    let q = search.trim().to_lowercase();
    let mut shown = 0;
    for (i, (group, pages)) in TREE.iter().enumerate() {
        if !q.is_empty() {
            let hit = crate::lang::tr(group).to_lowercase().contains(&q)
                || pages
                    .iter()
                    .any(|(_, n)| crate::lang::tr(n).to_lowercase().contains(&q));
            if !hit {
                continue;
            }
        }
        shown += 1;
        if nav_item(ui, i == current, &crate::lang::tr(group), i).clicked() && i != current {
            *page = pages[0].0;
        }
    }
    if shown == 0 {
        helper(ui, crate::lang::tr("No matching sections."));
    }
}

/// Height of the row with the search and the tabs.
const TABS_H: f32 = 46.0;

/// The pages of the chosen group as tabs above the page, the
/// chosen one with an accent line under it.
fn page_tabs(ui: &mut egui::Ui, page: &mut Page, gateways: Option<&str>) {
    let (_, pages) = TREE[group_of(*page)];
    let extra = gateways.filter(|_| group_of(*page) == 4);
    let mut items: Vec<(Page, String)> = pages
        .iter()
        .map(|&(p, n)| (p, crate::lang::tr(n).to_string()))
        .collect();
    if let Some(name) = extra {
        items.push((Page::Gateways, name.to_string()));
    }
    let line = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let width = ui.available_width();
    let (bar, _) = ui.allocate_exact_size(egui::vec2(width, TABS_H), egui::Sense::hover());
    ui.painter().line_segment(
        [bar.left_bottom(), bar.right_bottom()],
        egui::Stroke::new(1.0, line),
    );
    let mut x = bar.left() + 24.0;
    // Many tabs, or long words: they move closer together, then get smaller.
    let words = |size: f32| -> f32 {
        let font = egui::FontId::proportional(size);
        let wide = |name: &String| {
            let galley = ui
                .painter()
                .layout_no_wrap(name.clone(), font.clone(), line);
            galley.size().x
        };
        items.iter().map(|(_, name)| wide(name)).sum()
    };
    let room = width - 36.0;
    let count = items.len() as f32;
    let size = (13.0 * (room - 14.0 * count) / words(13.0).max(1.0)).clamp(10.0, 13.0);
    let pad = ((room - words(size)) / count - 6.0).clamp(8.0, 24.0);
    for (p, name) in items {
        let sel = *page == p;
        let color = if sel {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        let font = egui::FontId::proportional(size);
        let galley = ui.painter().layout_no_wrap(name, font, color);
        let rect = egui::Rect::from_min_size(
            egui::pos2(x, bar.top()),
            egui::vec2(galley.size().x + pad, TABS_H),
        );
        let r = ui.interact(
            rect,
            ui.make_persistent_id(("page tab", p as u8)),
            egui::Sense::click(),
        );
        let color = if sel {
            color
        } else if r.hovered() {
            ui.visuals().text_color()
        } else {
            color
        };
        ui.painter().galley(
            egui::pos2(
                rect.left() + pad / 2.0,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            color,
        );
        if sel {
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 6.0, rect.bottom() - 2.0),
                    egui::pos2(rect.right() - 6.0, rect.bottom()),
                ),
                egui::CornerRadius {
                    nw: 2,
                    ne: 2,
                    sw: 0,
                    se: 0,
                },
                ui.visuals().selection.bg_fill,
            );
        }
        if r.clicked() {
            *page = p;
        }
        x = rect.right() + 6.0;
    }
}

#[derive(Default)]
struct KeePassForm {
    database: String,
    key_file: String,
    password: Zeroizing<String>,
    repeat: Zeroizing<String>,
    error: String,
    /// Result of copying the old group (Settings > KeePass).
    legacy_note: String,
    filter: String,
    /// Entries page: the group chosen on the left (`None` = all).
    group: Option<String>,
    /// The entry chosen in the list.
    selected: Option<String>,
    /// Whether the password of the chosen entry is shown (hides itself).
    reveal: crate::reveal::Reveal,
}

#[derive(Default)]
struct MasterForm {
    current: Zeroizing<String>,
    new: Zeroizing<String>,
    repeat: Zeroizing<String>,
    error: String,
}

#[derive(Default)]
struct FileForm {
    path: String,
    password: Zeroizing<String>,
    repeat: Zeroizing<String>,
    with_settings: bool,
    /// Export: the sessions and settings. Import: not used.
    with_config: bool,
    /// Export: the KeePass database. Import: restore it when the file has one.
    with_db: bool,
    message: String,
    failed: bool,
}

struct GatewayEdit {
    index: Option<usize>,
    draft: Gateway,
    port: String,
    sftp_port: String,
    /// A new password to save into KeePass for the gateway.
    password: Zeroizing<String>,
    /// A one-time code key to save into the KeePass entry.
    otp_key: Zeroizing<String>,
    search: String,
    error: String,
}

struct ProxyEdit {
    /// `None` for a new proxy.
    index: Option<usize>,
    draft: Proxy,
    port: String,
    search: String,
    error: String,
}

pub struct OptionsState {
    page: Page,
    /// Text typed in the search box above the groups.
    search: String,
    keepass: KeePassForm,
    master: MasterForm,
    keygen: KeygenForm,
    export: FileForm,
    import: FileForm,
    servers: servers::ServersState,
    proxy: Option<ProxyEdit>,
    proxy_selected: Option<usize>,
    gateway: Option<GatewayEdit>,
    gateway_selected: Option<usize>,
    /// The settings as they were when the window opened (for Cancel).
    original: crate::settings::Settings,
    /// "Reset to Defaults" waits for a second click.
    confirm_reset: bool,
    /// Moving the configuration paths (Paths page).
    reloc: Reloc,
    backups: backups::BackupsForm,
    /// Where the window was dragged to, from the centre of the app.
    pub offset: egui::Vec2,
}

/// What the Paths page is doing: a folder was chosen and files clash, or the
/// last move ended.
#[derive(Default)]
struct Reloc {
    pending: Option<Pending>,
    message: String,
    failed: bool,
    /// The paths in the settings changed: Cancel must not bring the old ones back.
    moved: bool,
}

/// A move waiting for the user's confirmation.
struct Pending {
    kind: RelocKind,
    /// The folder the files go to (for the configuration: the `xtemir`
    /// folder inside the one that was picked).
    dir: PathBuf,
    reset: bool,
    names: Vec<String>,
    bytes: u64,
    clash: Vec<String>,
    warning: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum RelocKind {
    /// Sessions and settings: the whole configuration folder.
    Config,
    Passwords,
}

struct KeygenForm {
    kind: crate::keygen::KeyType,
    passphrase: String,
    again: String,
    comment: String,
    made: Option<crate::keygen::Generated>,
    kind_made: crate::keygen::KeyType,
    message: String,
    failed: bool,
    work:
        Option<std::sync::Arc<std::sync::Mutex<Option<Result<crate::keygen::Generated, String>>>>>,
}

impl KeygenForm {
    fn new() -> Self {
        let user = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "user".into());
        let host = sysinfo::System::host_name().unwrap_or_else(|_| "xTemir".into());
        Self {
            kind: crate::keygen::KeyType::Ed25519,
            passphrase: String::new(),
            again: String::new(),
            comment: format!("{user}@{host}"),
            made: None,
            kind_made: crate::keygen::KeyType::Ed25519,
            message: String::new(),
            failed: false,
            work: None,
        }
    }
}

/// Writes a key file; a private key is readable by its owner only.
fn save_key_file(
    title: &str,
    name: &str,
    text: &str,
    private: bool,
) -> Option<Result<String, String>> {
    let path = rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(name)
        .save_file()?;
    let result = std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()));
    #[cfg(unix)]
    if private && result.is_ok() {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = private;
    Some(result.map(|_| path.display().to_string()))
}

/// Tools: makes an SSH key pair, as an OpenSSH key and as a PuTTY .ppk file.
fn page_tools(ui: &mut egui::Ui, form: &mut KeygenForm) {
    page_title(ui, &crate::lang::tr("Key generator"));
    ui.label(crate::lang::tr(
        "Makes a key pair for logging in without a password. Save the private key \
         (OpenSSH, or .ppk for PuTTY) and put the public key into ~/.ssh/authorized_keys \
         on the server.",
    ));
    ui.add_space(6.0);
    if let Some(work) = &form.work {
        let done = work.lock().ok().and_then(|mut w| w.take());
        if let Some(result) = done {
            form.work = None;
            match result {
                Ok(made) => {
                    form.kind_made = form.kind;
                    form.made = Some(made);
                    form.message.clear();
                    form.failed = false;
                }
                Err(e) => {
                    form.message = e;
                    form.failed = true;
                }
            }
        } else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
    let busy = form.work.is_some();
    egui::Grid::new("keygen form")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(crate::lang::tr("Type"));
            egui::ComboBox::from_id_salt("keygen type")
                .selected_text(
                    crate::keygen::KeyType::ALL
                        .iter()
                        .find(|(k, _)| *k == form.kind)
                        .map_or("", |(_, n)| *n),
                )
                .show_ui(ui, |ui| {
                    for (k, name) in crate::keygen::KeyType::ALL {
                        ui.selectable_value(&mut form.kind, k, name);
                    }
                });
            ui.end_row();
            ui.label(crate::lang::tr("Comment"));
            ui.add(egui::TextEdit::singleline(&mut form.comment).desired_width(300.0));
            ui.end_row();
            ui.label(crate::lang::tr("Passphrase"));
            ui.add(
                egui::TextEdit::singleline(&mut form.passphrase)
                    .password(true)
                    .hint_text(crate::lang::tr("empty: no passphrase"))
                    .desired_width(300.0),
            );
            ui.end_row();
            ui.label(crate::lang::tr("Repeat passphrase"));
            ui.add(
                egui::TextEdit::singleline(&mut form.again)
                    .password(true)
                    .desired_width(300.0),
            );
            ui.end_row();
        });
    ui.add_space(6.0);
    let mismatch = form.passphrase != form.again;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !busy && !mismatch,
                egui::Button::new(crate::lang::tr("Generate")),
            )
            .clicked()
        {
            let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
            form.work = Some(slot.clone());
            form.message.clear();
            let (kind, pass, comment) = (form.kind, form.passphrase.clone(), form.comment.clone());
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let result =
                    crate::keygen::generate(kind, &pass, &comment).map_err(|e| e.to_string());
                if let Ok(mut s) = slot.lock() {
                    *s = Some(result);
                }
                ctx.request_repaint();
            });
        }
        if busy {
            ui.spinner();
            helper(
                ui,
                crate::lang::tr("Making the key (RSA can take a while)…"),
            );
        } else if mismatch {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                crate::lang::tr("The passphrases are not the same"),
            );
        }
    });
    if !form.message.is_empty() {
        let color = if form.failed {
            ui.visuals().error_fg_color
        } else {
            ui.visuals().text_color()
        };
        ui.colored_label(color, crate::lang::msg(&form.message));
    }
    let kind = form.kind_made;
    let Some(made) = &form.made else {
        return;
    };
    ui.add_space(8.0);
    crate::menu::title(ui, crate::lang::tr("Public key"));
    helper(
        ui,
        format!("{}  {}", crate::lang::tr("Fingerprint"), made.fingerprint),
    );
    let mut shown = made.public.clone();
    ui.add(
        egui::TextEdit::multiline(&mut shown)
            .font(egui::TextStyle::Monospace)
            .desired_rows(4)
            .desired_width(f32::INFINITY),
    );
    ui.add_space(4.0);
    let stem = kind.file_stem();
    let mut note = None;
    ui.horizontal_wrapped(|ui| {
        if ui.button(crate::lang::tr("Copy public key")).clicked() {
            ui.ctx().copy_text(made.public.clone());
            note = Some(Ok(crate::lang::tr("Public key copied")));
        }
        if ui.button(crate::lang::tr("Save public key…")).clicked() {
            note = save_key_file(
                "Save the public key",
                &format!("{stem}.pub"),
                &format!("{}\n", made.public),
                false,
            )
            .map(|r| r.map(|p| format!("{} {p}", crate::lang::tr("Saved"))));
        }
        if ui
            .button(crate::lang::tr("Save private key (OpenSSH)…"))
            .clicked()
        {
            note = save_key_file("Save the private key", stem, &made.openssh_private, true)
                .map(|r| r.map(|p| format!("{} {p}", crate::lang::tr("Saved"))));
        }
        if ui
            .button(crate::lang::tr("Save private key (PuTTY .ppk)…"))
            .clicked()
        {
            note = save_key_file(
                "Save the PuTTY key",
                &format!("{stem}.ppk"),
                &made.ppk,
                true,
            )
            .map(|r| r.map(|p| format!("{} {p}", crate::lang::tr("Saved"))));
        }
    });
    if let Some(result) = note {
        form.failed = result.is_err();
        form.message = result.unwrap_or_else(|e| e);
    }
}

fn home_file(name: &str) -> String {
    directories::UserDirs::new()
        .map(|d| d.home_dir().join(name))
        .unwrap_or_else(|| PathBuf::from(name))
        .display()
        .to_string()
}

/// The KeePass entry that most likely is the login of the gateway `name`:
/// same title, else one title that starts the other (`Gateway` for
/// `Gateway-and`). Entries with an address come first.
pub fn guess_gateway_entry<'a>(
    entries: &'a [crate::keystore::Found],
    name: &str,
) -> Option<&'a crate::keystore::Found> {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return None;
    }
    let score = |f: &crate::keystore::Found| -> u8 {
        let title = f.title.trim().to_lowercase();
        let near = title.len() >= 3 && (name.starts_with(&title) || title.starts_with(&name));
        let base = if title == name {
            4
        } else if near {
            2
        } else {
            return 0;
        };
        base + u8::from(f.target().is_some())
    };
    entries
        .iter()
        .filter(|f| score(f) > 0)
        .max_by_key(|f| score(f))
}

impl OptionsState {
    /// The gateways page with a new gateway called `name` to fill in; the
    /// address and login come from a matching KeePass entry when it is open.
    pub fn new_gateway(app: &App, name: &str) -> Self {
        let mut state = Self::new(Page::Gateways, app);
        let plugin = app
            .plugins
            .iter()
            .find(|p| p.is_gateway() && app.settings.plugins_enabled.contains(&p.manifest.protocol))
            .map(|p| p.manifest.protocol.clone())
            .unwrap_or_default();
        let mut draft = Gateway {
            name: name.to_string(),
            plugin,
            ..Gateway::default()
        };
        if let Some(keepass) = &app.keepass {
            let entries = keepass.entries();
            if let Some(entry) = guess_gateway_entry(&entries, name) {
                draft.keepass_entry = entry.id.clone();
                draft.user = entry.user.clone();
                if let Some((host, port)) = entry.target() {
                    draft.host = host;
                    draft.port = port;
                }
            }
        }
        state.gateway = Some(GatewayEdit {
            index: None,
            port: draft.port.to_string(),
            sftp_port: draft.sftp_port.to_string(),
            draft,
            password: Zeroizing::default(),
            otp_key: Zeroizing::default(),
            search: String::new(),
            error: String::new(),
        });
        state
    }

    pub fn new(page: Page, app: &App) -> Self {
        let mut database = app.settings.keepass_database.clone();
        if database.is_empty() {
            database = app
                .path
                .with_file_name("passwords.kdbx")
                .display()
                .to_string();
        }
        Self {
            page,
            search: String::new(),
            keepass: KeePassForm {
                database,
                key_file: app.settings.keepass_key_file.clone(),
                ..Default::default()
            },
            master: MasterForm::default(),
            reloc: Reloc::default(),
            backups: Default::default(),
            keygen: KeygenForm::new(),
            export: FileForm {
                path: home_file("xtemir-export.json"),
                with_config: true,
                with_db: true,
                ..Default::default()
            },
            import: FileForm {
                path: home_file("xtemir-export.json"),
                with_settings: true,
                with_db: true,
                ..Default::default()
            },
            servers: Default::default(),
            proxy: None,
            proxy_selected: None,
            gateway: None,
            gateway_selected: None,
            original: app.settings.clone(),
            confirm_reset: false,
            offset: egui::Vec2::ZERO,
        }
    }
}

fn note(ui: &mut egui::Ui, text: &str, failed: bool) {
    if text.is_empty() {
        return;
    }
    if failed {
        ui.colored_label(ui.visuals().error_fg_color, crate::lang::msg(text));
    } else {
        ui.label(crate::lang::msg(text));
    }
}

fn page_keys(ui: &mut egui::Ui, settings: &mut crate::settings::Settings) {
    page_title(ui, &crate::lang::tr("Keybindings"));
    let mut card = card_begin(ui, "Terminal Keys");
    let outer = ui;
    let ui = &mut card.content_ui;
    switch(
        ui,
        &mut settings.keyboard.backspace_ctrl_h,
        crate::lang::tr("Backspace sends Ctrl-H (8) instead of 127"),
    );
    switch(
        ui,
        &mut settings.keyboard.rxvt_home_end,
        crate::lang::tr("Home and End send ESC [ 1 ~ and ESC [ 4 ~ (rxvt)"),
    );
    row(ui, &crate::lang::tr("Function keys"), |ui| {
        let current = crate::keys::FunctionKeys::ALL
            .iter()
            .find(|(f, _)| *f == settings.keyboard.function)
            .map_or("", |(_, n)| *n);
        egui::ComboBox::from_id_salt("fn_keys")
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (f, name) in crate::keys::FunctionKeys::ALL {
                    ui.selectable_value(&mut settings.keyboard.function, f, name);
                }
            });
    });
    helper(
        ui,
        crate::lang::tr(
            "Change these only if a server or device sends the wrong characters (for example \
         Backspace showing ^H, or Home and End not working). The defaults are what most \
         systems expect. Keys pressed with Shift, Ctrl or Alt keep the xterm form.",
        ),
    );
    card_end(card, outer);
    let mut card = card_begin(outer, "Panes & Editable Shortcuts");
    let ui = &mut card.content_ui;
    helper(
        ui,
        crate::lang::tr(
            "Panes work like tmux: press the prefix key, release it, then press one key. \
             Press the prefix twice to send it to the program (also for a tmux on the server).",
        ),
    );
    row(ui, &crate::lang::tr("Prefix"), |ui| {
        let name = |p: &str| match p {
            "ctrl+b" => "Ctrl+B",
            "ctrl+a" => "Ctrl+A",
            "ctrl+space" => "Ctrl+Space",
            _ => "Off",
        };
        egui::ComboBox::from_id_salt("pane prefix")
            .selected_text(name(&settings.pane_prefix))
            .show_ui(ui, |ui| {
                for p in ["ctrl+b", "ctrl+a", "ctrl+space", "off"] {
                    ui.selectable_value(&mut settings.pane_prefix, p.to_string(), name(p));
                }
            });
    });
    let capture_id = ui.make_persistent_id("key capture");
    let note_id = ui.make_persistent_id("key note");
    let mut capturing: Option<String> = ui.data(|d| d.get_temp(capture_id));
    let mut note: String = ui.data(|d| d.get_temp(note_id)).unwrap_or_default();
    // The key that was pressed while one is being asked for.
    let pressed = capturing.is_some().then(|| {
        ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            })
        })
    });
    if let (Some(id), Some(Some((key, mods)))) = (capturing.clone(), pressed) {
        if key == egui::Key::Escape && !mods.any() {
            capturing = None;
            note.clear();
        } else {
            let combo = keybind::Combo {
                ctrl: mods.ctrl,
                shift: mods.shift,
                alt: mods.alt,
                key,
            };
            let function_key = matches!(
                key,
                egui::Key::F1
                    | egui::Key::F2
                    | egui::Key::F3
                    | egui::Key::F4
                    | egui::Key::F5
                    | egui::Key::F6
                    | egui::Key::F7
                    | egui::Key::F8
                    | egui::Key::F9
                    | egui::Key::F10
                    | egui::Key::F11
                    | egui::Key::F12
            );
            if !(mods.ctrl || mods.alt || function_key) {
                note = "Use Ctrl or Alt together with a key, so that typing is not caught.".into();
            } else if let Some(other) = keybind::taken_by(&settings.keys, &id, &combo) {
                note = format!("{} is already used for {other}.", combo.label());
            } else {
                if combo.text() == keybind::default_of(&id) {
                    settings.keys.remove(&id);
                } else {
                    settings.keys.insert(id, combo.text());
                }
                capturing = None;
                note.clear();
            }
        }
    }
    egui::Grid::new("keys")
        .num_columns(4)
        .spacing([16.0, 6.0])
        .striped(true)
        .show(ui, |ui| {
            for (id, name, default) in keybind::ACTIONS {
                ui.label(crate::lang::tr(name));
                let current = keybind::combo(&settings.keys, id);
                let asking = capturing.as_deref() == Some(id);
                let text = if asking {
                    "Press the keys…".to_string()
                } else {
                    current.map_or("Off".to_string(), |c| c.label())
                };
                if ui
                    .add_sized(
                        [170.0, 22.0],
                        egui::Button::new(RichText::new(text).monospace()).selected(asking),
                    )
                    .on_hover_text(crate::lang::tr(
                        "Click, then press the new shortcut. Esc cancels.",
                    ))
                    .clicked()
                {
                    capturing = (!asking).then(|| id.to_string());
                    note.clear();
                }
                if ui
                    .add_enabled(
                        settings.keys.contains_key(id),
                        egui::Button::new(crate::lang::tr("Default")),
                    )
                    .on_hover_text(
                        keybind::Combo::parse(default).map_or(String::new(), |c| c.label()),
                    )
                    .clicked()
                {
                    settings.keys.remove(id);
                }
                if ui
                    .add_enabled(current.is_some(), egui::Button::new(crate::lang::tr("Off")))
                    .clicked()
                {
                    settings.keys.insert(id.to_string(), "none".into());
                }
                ui.end_row();
            }
        });
    if !note.is_empty() {
        ui.colored_label(ui.visuals().warn_fg_color, crate::lang::msg(&note));
    }
    card_end(card, outer);
    let mut card = card_begin(outer, "Fixed Shortcuts");
    let ui = &mut card.content_ui;
    egui::Grid::new("fixed keys")
        .num_columns(2)
        .spacing([24.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            for (action, keys) in [
                ("Split: side by side", "prefix  %"),
                ("Split: one above the other", "prefix  \""),
                ("Move to the pane", "prefix  arrows"),
                ("Next pane", "prefix  o"),
                ("Close pane", "prefix  x"),
                ("Zoom pane (toggle)", "prefix  z"),
                ("New local terminal", "prefix  c"),
                ("Next / previous tab", "prefix  n / p"),
                ("Go to tab 1-9", "prefix  1 ... 9"),
                ("Paste", "Shift+Insert"),
                ("Edit file in SFTP", "F4"),
                ("View file in SFTP", "F3"),
                ("Save in the editor", "Ctrl+S"),
            ] {
                ui.label(crate::lang::tr(action));
                ui.label(
                    RichText::new(keys)
                        .monospace()
                        .color(ui.visuals().selection.bg_fill),
                );
                ui.end_row();
            }
        });
    card_end(card, outer);
    let ui = outer;
    ui.data_mut(|d| {
        match capturing {
            Some(id) => {
                d.insert_temp(capture_id, id);
            }
            None => d.remove::<String>(capture_id),
        }
        d.insert_temp(note_id, note);
    });
}

fn page_about(ui: &mut egui::Ui, sessions: &str) {
    let v = ui.visuals().clone();
    egui::Frame::new()
        .fill(v.faint_bg_color)
        .stroke(egui::Stroke::new(
            1.0,
            v.widgets.noninteractive.bg_stroke.color,
        ))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(24, 28))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                let (icon, _) =
                    ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                if let Some(texture) = crate::about::logo(ui.ctx()) {
                    ui.put(
                        icon,
                        egui::Image::new(&texture).fit_to_exact_size(icon.size()),
                    );
                }
                ui.label(RichText::new("xTemir").size(22.0).strong());
                let text = format!(
                    "{} {}",
                    crate::lang::tr("Version"),
                    env!("CARGO_PKG_VERSION")
                );
                let galley = ui.painter().layout_no_wrap(
                    text,
                    egui::FontId::proportional(11.0),
                    ui.visuals().selection.bg_fill,
                );
                let (pill, _) = ui.allocate_exact_size(
                    galley.size() + egui::vec2(18.0, 6.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect(
                    pill,
                    255,
                    ui.visuals().selection.bg_fill.gamma_multiply(0.12),
                    egui::Stroke::new(1.0, ui.visuals().selection.bg_fill.gamma_multiply(0.4)),
                    egui::StrokeKind::Inside,
                );
                ui.painter().galley(
                    pill.center() - galley.size() / 2.0,
                    galley,
                    ui.visuals().selection.bg_fill,
                );
                ui.scope(|ui| {
                    ui.set_max_width(460.0);
                    helper(
                        ui,
                        crate::lang::tr(
                            "A tabbed SSH and serial session manager for Windows and Linux. \
                             Written for users who wanted tabs in PuTTY.",
                        ),
                    );
                    helper(
                        ui,
                        crate::lang::tr(
                            "No telemetry. Passwords are saved only in your KeePass database.",
                        ),
                    );
                });
                ui.add_space(4.0);
                let (line, _) =
                    ui.allocate_exact_size(egui::vec2(420.0, 1.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(line, 0.0, v.widgets.noninteractive.bg_stroke.color);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 330.0).max(0.0) / 2.0);
                    helper(ui, crate::lang::tr("Source repository:"));
                    ui.hyperlink_to(
                        RichText::new("Abdukosim / xTemir").strong(),
                        "https://github.com/Abdukosim/xTemir",
                    );
                });
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 330.0).max(0.0) / 2.0);
                    helper(ui, crate::lang::tr("License:"));
                    ui.label(RichText::new("PolyForm Noncommercial 1.0.0").strong());
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 520.0).max(0.0) / 2.0);
                    let mut text = sessions.to_string();
                    ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(400.0)
                            .margin(egui::Margin::symmetric(10, 6)),
                    );
                    if ui.button(crate::lang::tr("Copy Path")).clicked() {
                        ui.ctx().copy_text(sessions.to_string());
                    }
                });
            });
        });
}

/// A drop-down with the entries of the KeePass database.
fn entry_picker(
    ui: &mut egui::Ui,
    id: &str,
    entries: &[crate::keystore::Found],
    value: &mut String,
    search: &str,
    none: &str,
) {
    let describe = |title: &str, user: &str| {
        if user.is_empty() {
            title.to_string()
        } else {
            format!("{title} ({user})")
        }
    };
    let current = entries
        .iter()
        .find(|e| e.id == *value)
        .map_or_else(|| none.to_string(), |e| describe(&e.title, &e.user));
    egui::ComboBox::from_id_salt(id)
        .width(280.0)
        .truncate()
        .selected_text(current)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, String::new(), none);
            let wanted = search.to_lowercase();
            for entry in entries {
                let text = describe(&entry.title, &entry.user);
                if entry.matches(&wanted) {
                    ui.selectable_value(value, entry.id.clone(), text);
                }
            }
        });
}

/// A titled card of an options page.
/// Draws in a given part of the window. What does not fit there never makes
/// the window itself larger, so it cannot move when the page changes.
fn inside(ui: &mut egui::Ui, place: egui::UiBuilder, add: impl FnOnce(&mut egui::Ui)) {
    add(&mut ui.new_child(place));
}

fn options_card(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    let v = ui.visuals().clone();
    egui::Frame::new()
        .fill(v.faint_bg_color)
        .stroke(egui::Stroke::new(
            1.0,
            v.widgets.noninteractive.bg_stroke.color,
        ))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(20, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.horizontal(|ui| {
                let (bar, _) = ui.allocate_exact_size(egui::vec2(3.0, 14.0), egui::Sense::hover());
                ui.painter().rect_filled(
                    bar,
                    egui::CornerRadius::same(2),
                    ui.visuals().selection.bg_fill,
                );
                ui.label(
                    RichText::new(crate::lang::tr(title))
                        .size(13.0)
                        .strong()
                        .color(ui.visuals().strong_text_color()),
                );
            });
            add(ui);
        });
    ui.add_space(16.0);
}

/// The tab above the page already names it.
fn page_title(_ui: &mut egui::Ui, _text: &str) {}

impl App {
    /// Save / Cancel of an open proxy or gateway form, in a fixed row above the
    /// scrolling page. Returns true when the edit has ended.
    fn edit_bar(&mut self, ui: &mut egui::Ui, state: &mut OptionsState) {
        let (title, error) = match state.page {
            Page::Proxies => match &state.proxy {
                Some(f) => (
                    if f.index.is_some() {
                        "Edit Proxy"
                    } else {
                        "New Proxy"
                    },
                    f.error.clone(),
                ),
                None => return,
            },
            Page::Gateways => match &state.gateway {
                Some(f) => (
                    if f.index.is_some() {
                        "Edit Server"
                    } else {
                        "New Server"
                    },
                    f.error.clone(),
                ),
                None => return,
            },
            _ => return,
        };
        let (mut save, mut cancel) = (false, false);
        ui.horizontal(|ui| {
            ui.label(RichText::new(crate::lang::tr(title)).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                cancel = ui.button(crate::lang::tr("Cancel")).clicked();
                save = ui
                    .add(
                        egui::Button::new(
                            RichText::new(crate::lang::tr("Save"))
                                .color(crate::theme::on(ui.visuals().selection.bg_fill)),
                        )
                        .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                note(ui, &error, true);
            });
        });
        if cancel {
            state.proxy = None;
            state.gateway = None;
        } else if save {
            self.save_open_edit(state);
        }
        ui.add_space(4.0);
    }

    /// Saves the open proxy or gateway form; closes it when it worked.
    fn save_open_edit(&mut self, state: &mut OptionsState) -> bool {
        if let Some(mut f) = state.proxy.take() {
            if self.proxy_save(&mut f) {
                return true;
            }
            state.proxy = Some(f);
            return false;
        }
        if let Some(mut f) = state.gateway.take() {
            self.save_gateway(&mut f);
            if f.error.is_empty() {
                return true;
            }
            state.gateway = Some(f);
            return false;
        }
        true
    }

    /// Draws the dialog; returns false when it should close.
    pub fn options_ui(&mut self, ui: &mut egui::Ui, state: &mut OptionsState) -> bool {
        let mut keep = true;
        // Escape closes the window above this one, not both.
        let inner_open = state.reloc.pending.is_some() || state.backups.restore.is_some();
        let gateway_label = self.gateway_label();
        let total_w = ui.available_width();
        let body_h = (ui.ctx().content_rect().height() - 190.0).clamp(380.0, 700.0);
        let line = ui.visuals().widgets.noninteractive.bg_stroke.color;
        let panel = ui.visuals().panel_fill;
        widgets::style_window(ui);
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

        // Title bar: logo, name and version, a close button.
        let (bar, bar_resp) =
            ui.allocate_exact_size(egui::vec2(total_w, 36.0), egui::Sense::click_and_drag());
        if bar_resp.dragged() {
            state.offset += bar_resp.drag_delta();
        }
        ui.painter().rect_filled(
            bar,
            egui::CornerRadius {
                nw: 8,
                ne: 8,
                sw: 0,
                se: 0,
            },
            ui.visuals().extreme_bg_color,
        );
        ui.painter().line_segment(
            [bar.left_bottom(), bar.right_bottom()],
            egui::Stroke::new(1.0, line),
        );
        let logo = egui::Rect::from_center_size(
            bar.left_center() + egui::vec2(21.0, 0.0),
            egui::Vec2::splat(18.0),
        );
        if let Some(texture) = crate::about::logo(ui.ctx()) {
            // Painted, not added: a widget would move the rest of the window up
            // under the title bar.
            egui::Image::new(&texture).paint_at(ui, logo);
        }
        ui.painter().text(
            bar.left_center() + egui::vec2(38.0, 0.0),
            egui::Align2::LEFT_CENTER,
            format!(
                "xTemir: {} — v{}",
                crate::lang::tr("Settings"),
                env!("CARGO_PKG_VERSION")
            ),
            egui::FontId::proportional(12.5),
            ui.visuals().text_color(),
        );
        let close = egui::Rect::from_center_size(
            bar.right_center() - egui::vec2(26.0, 0.0),
            egui::vec2(28.0, 22.0),
        );
        let close_resp = ui.interact(
            close,
            ui.make_persistent_id("options close"),
            egui::Sense::click(),
        );
        if close_resp.hovered() {
            ui.painter().rect_filled(close, 4.0, crate::theme::error());
        }
        ui.painter().text(
            close.center(),
            egui::Align2::CENTER_CENTER,
            "×",
            egui::FontId::proportional(15.0),
            if close_resp.hovered() {
                crate::theme::on(crate::theme::error())
            } else {
                ui.visuals().weak_text_color()
            },
        );
        let mut cancel = false;
        if close_resp.clicked() {
            keep = false;
        }

        let side_w = 220.0;
        let main_w = (total_w - side_w - 1.0).max(300.0);
        {
            // Fixed rects: the left panel is exactly side_w wide and the right
            // column starts at its right edge, so they can never overlap.
            let (body, _) =
                ui.allocate_exact_size(egui::vec2(total_w, body_h), egui::Sense::hover());
            let side = egui::Rect::from_min_size(body.min, egui::vec2(side_w, body_h));
            let main_rect = egui::Rect::from_min_max(
                egui::pos2(side.right() + 1.0, body.top()),
                body.right_bottom(),
            );
            // Left: search and the eight groups.
            ui.painter().rect_filled(side, 0.0, panel);
            ui.painter().line_segment(
                [side.right_top(), side.right_bottom()],
                egui::Stroke::new(1.0, line),
            );
            inside(
                ui,
                egui::UiBuilder::new()
                    .max_rect(side.shrink2(egui::vec2(10.0, 0.0)))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| {
                    ui.set_clip_rect(side.intersect(ui.clip_rect()));
                    category_tree(ui, &mut state.page, &mut state.search)
                },
            );
            // Reset lives at the bottom of the side list, far from OK, and asks first.
            let reset_area = egui::Rect::from_min_max(
                egui::pos2(side.left() + 10.0, side.bottom() - 74.0),
                egui::pos2(side.right() - 10.0, side.bottom() - 8.0),
            );
            inside(
                ui,
                egui::UiBuilder::new()
                    .max_rect(reset_area)
                    .layout(egui::Layout::bottom_up(egui::Align::Min)),
                |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    if state.confirm_reset {
                        ui.horizontal(|ui| {
                            if ui
                                .add(egui::Button::new(
                                    RichText::new(crate::lang::tr("Yes, reset"))
                                        .color(crate::theme::error()),
                                ))
                                .clicked()
                            {
                                let kept = &self.settings;
                                let mut fresh = crate::settings::Settings::default();
                                fresh.keepass_database = kept.keepass_database.clone();
                                fresh.keepass_key_file = kept.keepass_key_file.clone();
                                fresh.language = kept.language.clone();
                                self.settings = fresh;
                                state.confirm_reset = false;
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                state.confirm_reset = false;
                            }
                        });
                        ui.label(
                            RichText::new(crate::lang::tr("Reset ALL settings to defaults?"))
                                .size(12.0)
                                .color(ui.visuals().weak_text_color()),
                        );
                    } else if ui
                        .add(egui::Button::new(
                            RichText::new(crate::lang::tr("Reset to Defaults"))
                                .size(12.0)
                                .color(ui.visuals().weak_text_color()),
                        ))
                        .clicked()
                    {
                        state.confirm_reset = true;
                    }
                },
            );
            // Right: tabs of the group, then the page.
            inside(
                ui,
                egui::UiBuilder::new()
                    .max_rect(main_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| {
                    ui.set_clip_rect(main_rect.intersect(ui.clip_rect()));
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                    ui.set_width(main_w);
                    ui.set_height(body_h);
                    page_tabs(ui, &mut state.page, gateway_label.as_deref());
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(24, 0))
                        .show(ui, |ui| {
                            ui.set_width(main_w - 48.0);
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                            self.edit_bar(ui, state);
                        });
                    egui::ScrollArea::vertical()
                        .id_salt(("options page", state.page as u8))
                        .max_height(body_h - TABS_H)
                        .min_scrolled_height(body_h - TABS_H)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .inner_margin(egui::Margin {
                                    left: 24,
                                    right: 24,
                                    top: 20,
                                    bottom: 28,
                                })
                                .show(ui, |ui| {
                                    ui.set_width((main_w - 48.0 - 14.0).min(880.0));
                                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                                    let outer = &mut *ui;
                                    let mut card = flat_card_title(state.page)
                                        .map(|title| card_begin(outer, title));
                                    let ui: &mut egui::Ui = match card.as_mut() {
                                        Some(c) => &mut c.content_ui,
                                        None => &mut *outer,
                                    };
                                    match state.page {
                                        Page::Paths => self.page_paths(ui, &mut state.reloc),
                                        Page::MasterPassword => {
                                            self.page_master(ui, &mut state.master)
                                        }
                                        Page::Lock => self.page_lock(ui),
                                        Page::Credentials => {
                                            self.page_credentials(ui, &mut state.keepass)
                                        }
                                        Page::KeepassEntries => {
                                            self.page_keepass_entries(ui, &mut state.keepass)
                                        }
                                        Page::Backup => self.page_backup(
                                            ui,
                                            &mut state.export,
                                            &mut state.import,
                                        ),
                                        Page::Backups => self.page_backups(ui, &mut state.backups),
                                        Page::Icons => self.page_icons(ui),
                                        Page::Snippets => self.page_snippets(ui),
                                        Page::Appearance => self.page_appearance(ui, false),
                                        Page::FontColors => self.page_appearance(ui, true),
                                        Page::General => self.page_general(ui),
                                        Page::Audit => self.page_audit(ui),
                                        Page::Layout => self.page_layout(ui),
                                        Page::TabBar => self.page_tabbar(ui),
                                        Page::Status => crate::status::page(
                                            ui,
                                            &mut self.settings.status,
                                            &mut self.status.live,
                                        ),
                                        Page::Logging => self.page_logging(ui),
                                        Page::SshOptions => self.page_ssh(ui),
                                        Page::SshKex => self.page_kex(ui),
                                        Page::SshHostKeys => self.page_host_keys(ui),
                                        Page::SshCiphers => self.page_ciphers(ui),
                                        Page::Servers => self.page_servers(ui, &mut state.servers),
                                        Page::Tags => self.page_tags(ui),
                                        Page::SessionsPanel => self.page_sessions_panel(ui),
                                        Page::Sftp => self.page_files(ui),
                                        Page::Tools => page_tools(ui, &mut state.keygen),
                                        Page::Proxies => self.page_proxies(
                                            ui,
                                            &mut state.proxy,
                                            &mut state.proxy_selected,
                                        ),
                                        Page::Gateways => self.page_gateways(
                                            ui,
                                            &mut state.gateway,
                                            &mut state.gateway_selected,
                                        ),
                                        Page::Updates => self.page_updates(ui),
                                        Page::Plugins => self.page_plugins(ui),
                                        Page::About => {
                                            page_about(ui, &self.path.display().to_string())
                                        }
                                        Page::Command => self.page_command(ui),
                                        Page::Scrolling => self.page_scrolling(ui),
                                        Page::CopyPaste => self.page_copy_paste(ui),
                                        Page::Keys => page_keys(ui, &mut self.settings),
                                    }
                                    if let Some(card) = card {
                                        card_end(card, outer);
                                    }
                                });
                        });
                },
            );
        }

        // Bottom bar: status, Cancel, Save & Apply, OK.
        let (foot, _) = ui.allocate_exact_size(egui::vec2(total_w, 54.0), egui::Sense::hover());
        ui.painter().rect_filled(
            foot,
            egui::CornerRadius {
                nw: 0,
                ne: 0,
                sw: 8,
                se: 8,
            },
            panel,
        );
        ui.painter().line_segment(
            [foot.left_top(), foot.right_top()],
            egui::Stroke::new(1.0, line),
        );
        inside(
            ui,
            egui::UiBuilder::new()
                .max_rect(foot.shrink2(egui::vec2(20.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 0.0);
                let (dot, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                ui.painter()
                    .circle_filled(dot.center(), 3.5, crate::theme::ok());
                ui.label(
                    RichText::new(if state.gateway.is_some() || state.proxy.is_some() {
                        crate::lang::tr("An edit is open: OK saves it.")
                    } else {
                        crate::lang::tr("All changes saved automatically")
                    })
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 0.0);
                    if primary(ui, &crate::lang::tr("OK")).clicked() {
                        // An open edit that cannot be saved stays open: go to
                        // its page, where the reason is shown.
                        let page = if state.proxy.is_some() {
                            Page::Proxies
                        } else {
                            Page::Gateways
                        };
                        let had_edit = state.proxy.is_some() || state.gateway.is_some();
                        if self.save_open_edit(state) {
                            keep = false;
                        } else if had_edit {
                            state.page = page;
                        }
                    }
                    if ui
                        .add(
                            egui::Button::new(crate::lang::tr("Save & Apply"))
                                .min_size(egui::vec2(0.0, 28.0)),
                        )
                        .clicked()
                        && self.save_open_edit(state)
                    {
                        self.save_settings();
                        state.original = self.settings.clone();
                    }
                    if ui
                        .add(
                            egui::Button::new(crate::lang::tr("Cancel"))
                                .min_size(egui::vec2(0.0, 28.0)),
                        )
                        .clicked()
                    {
                        cancel = true;
                    }
                });
            },
        );
        if ui.input(|i| i.key_pressed(Key::Escape))
            && state.proxy.is_none()
            && state.gateway.is_none()
            && !inner_open
        {
            keep = false;
        }
        if std::mem::take(&mut state.reloc.moved) {
            let (now, original) = (&self.settings, &mut state.original);
            original.keepass_database = now.keepass_database.clone();
            original.keepass_key_file = now.keepass_key_file.clone();
        }
        if cancel {
            self.settings = state.original.clone();
            self.save_settings();
            return false;
        }
        if !keep {
            self.save_settings();
        }
        keep
    }

    fn page_paths(&mut self, ui: &mut egui::Ui, reloc: &mut Reloc) {
        page_title(ui, &crate::lang::tr("Configuration Paths"));
        let sessions = self.path.display().to_string();
        let settings = self.settings_path.display().to_string();
        let copy = crate::lang::tr("Copy Path");
        let change = crate::lang::tr("Change…");
        let reset = crate::lang::tr("Reset");
        let env = crate::config::Store::env_override();
        let moved = !env
            && crate::config::Store::default_dir()
                .is_some_and(|d| crate::relocate::read_pointer(&d).is_some());
        let database = self.settings.keepass_database.clone();
        let default_db = crate::config::Store::default_dir().map(|d| d.join("passwords.kdbx"));
        let db_moved = !database.is_empty()
            && default_db
                .as_ref()
                .is_some_and(|d| d.display().to_string() != database);
        let buttons = [copy.as_str(), change.as_str(), reset.as_str()];
        let mut action = None;
        let none = crate::lang::tr("(none)");
        options_card(ui, "Configuration paths", |ui| {
            let (c, r) = path_field_move(
                ui,
                &crate::lang::tr("Sessions"),
                &sessions,
                buttons,
                !env,
                moved,
            );
            if c {
                action = Some((RelocKind::Config, false));
            }
            if r {
                action = Some((RelocKind::Config, true));
            }
            let (c, r) = path_field_move(
                ui,
                &crate::lang::tr("Settings"),
                &settings,
                buttons,
                !env,
                moved,
            );
            if c {
                action = Some((RelocKind::Config, false));
            }
            if r {
                action = Some((RelocKind::Config, true));
            }
            let (c, r) = path_field_move(
                ui,
                &crate::lang::tr("Passwords"),
                if database.is_empty() {
                    &none
                } else {
                    &database
                },
                buttons,
                !database.is_empty(),
                db_moved,
            );
            if c {
                action = Some((RelocKind::Passwords, false));
            }
            if r {
                action = Some((RelocKind::Passwords, true));
            }
            let file = if self.path.is_file() {
                format!(
                    "{}: {} ({} {})",
                    crate::lang::tr("Sessions file"),
                    crate::lang::tr("found"),
                    self.store.sessions.len(),
                    crate::lang::tr("hosts")
                )
            } else {
                format!(
                    "{}: {}",
                    crate::lang::tr("Sessions file"),
                    crate::lang::tr("not found here yet; it is created on the first save")
                )
            };
            note(ui, &file, !self.path.is_file());
            helper(
                ui,
                format!(
                    "{}: {}",
                    crate::lang::tr("Folder in use"),
                    self.path
                        .parent()
                        .map(|d| d.display().to_string())
                        .unwrap_or_default()
                ),
            );
            if let Some(dir) = &self.moved_missing {
                note(
                    ui,
                    &format!(
                        "{} {}",
                        crate::lang::tr("The folder chosen before was not found:"),
                        dir.display()
                    ),
                    true,
                );
            }
            helper(
                ui,
                if env {
                    crate::lang::tr(
                        "The XTEMIR_CONFIG environment variable is set, so it decides where \
                         the sessions file is. Remove it to move the folder here.",
                    )
                } else {
                    crate::lang::tr(
                        "Sessions and settings live in one folder (with plugins and themes); \
                         Change… copies only the xTemir files into a xtemir folder inside the one you pick. The old files are kept.",
                    )
                },
            );
            helper(
                ui,
                if self.vault.is_some() {
                    "The sessions file is encrypted with the master password."
                } else {
                    "The sessions file is not encrypted. Set a master password to encrypt it."
                },
            );
            note(ui, &reloc.message, reloc.failed);
        });
        if let Some((kind, is_reset)) = action {
            reloc.message.clear();
            reloc.failed = false;
            let target = if is_reset {
                match kind {
                    RelocKind::Config => crate::config::Store::default_dir(),
                    RelocKind::Passwords => {
                        default_db.as_ref().and_then(|d| d.parent().map(Into::into))
                    }
                }
            } else {
                rfd::FileDialog::new().pick_folder()
            };
            if target.is_none() {
                reloc.message = crate::lang::tr("No folder was chosen. Nothing was moved.");
            }
            if let Some(dir) = target {
                match self.prepare_relocate(kind, &dir, is_reset) {
                    Ok(pending) => reloc.pending = Some(pending),
                    Err(e) => {
                        reloc.failed = true;
                        reloc.message = format!("{e:#}");
                    }
                }
            }
        }
        let default_dir = crate::config::Store::default_dir();
        if let Some(default_dir) = &default_dir {
            if crate::relocate::last(default_dir).is_some()
                && ui
                    .button(crate::lang::tr("Undo the last move"))
                    .on_hover_text(crate::lang::tr(
                        "Copies the files back to where they were. Nothing is deleted.",
                    ))
                    .clicked()
            {
                let done = self.undo_move_config();
                reloc.moved = true;
                reloc.failed = done.is_err();
                reloc.message = match done {
                    Ok(text) => text,
                    Err(e) => format!("{e:#}"),
                };
            }
            let log = crate::relocate::log_path(default_dir);
            if log.exists() {
                helper(
                    ui,
                    format!("{}: {}", crate::lang::tr("Move log"), log.display()),
                );
            }
        }
        let mut decision = None;
        if let Some(p) = &reloc.pending {
            // A modal like the settings themselves: a plain window would be
            // drawn behind them, where nobody can see or click it.
            let modal = egui::Modal::new(egui::Id::unique("move folder"))
                .frame(crate::ui::dialog_frame(ui.ctx()))
                .show(ui.ctx(), |ui| {
                    ui.set_width(480.0);
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                    ui.label(
                        RichText::new(crate::lang::tr("Move to this folder?"))
                            .size(15.0)
                            .strong(),
                    );
                    ui.label(format!("{}:", p.dir.display()));
                    ui.label(format!(
                        "{} {}, {}",
                        p.names.len(),
                        crate::lang::tr("files"),
                        crate::relocate::human_size(p.bytes)
                    ));
                    for name in p.names.iter().take(10) {
                        ui.monospace(name);
                    }
                    if p.names.len() > 10 {
                        ui.label(format!("… +{}", p.names.len() - 10));
                    }
                    if let Some(w) = &p.warning {
                        ui.colored_label(crate::theme::warn(), w);
                    }
                    if !p.clash.is_empty() {
                        ui.label(format!(
                            "{} {}",
                            p.clash.len(),
                            crate::lang::tr(
                                "files already exist there. They are saved first, in a xtemir-backup folder."
                            )
                        ));
                    }
                    ui.label(crate::lang::tr(
                        "Only the xTemir files listed here are copied. The old files are kept.",
                    ));
                    ui.horizontal(|ui| {
                        if primary(ui, &crate::lang::tr("Move")).clicked() {
                            decision = Some(true);
                        }
                        if ui.button(crate::lang::tr("Cancel")).clicked() {
                            decision = Some(false);
                        }
                    });
                });
            if modal.should_close() {
                decision = Some(false);
            }
        }
        if let Some(go) = decision
            && let Some(p) = reloc.pending.take()
            && go
        {
            self.finish_relocate(p.kind, &p.dir, true, p.reset, reloc);
            reloc.moved = true;
        }
    }

    /// What the move would do, for the confirmation window. For the
    /// configuration the target is always a `xtemir` folder inside the one
    /// that was picked, and only the known xTemir files are listed.
    fn prepare_relocate(
        &self,
        kind: RelocKind,
        picked: &std::path::Path,
        reset: bool,
    ) -> anyhow::Result<Pending> {
        use crate::relocate as r;
        match kind {
            RelocKind::Config => {
                if !reset {
                    r::check_chosen(picked)?;
                }
                let default_dir = crate::config::Store::default_dir();
                let target = r::target_for(picked, default_dir.as_deref());
                let old = self.path.parent().unwrap_or(std::path::Path::new(""));
                let files = r::plan(old);
                if files.is_empty() {
                    anyhow::bail!("No xTemir files were found in {}.", old.display());
                }
                let mut warning = r::personal_name(picked).map(|n| {
                    format!(
                        "{n} is a personal folder. xTemir uses only its own \"{}\" folder inside it and does not touch other files.",
                        r::SUBDIR
                    )
                });
                if target.is_dir()
                    && std::fs::read_dir(&target).is_ok_and(|mut d| d.next().is_some())
                    && warning.is_none()
                {
                    warning = Some(
                        "The folder is not empty. Files that are not xTemir's are left alone."
                            .into(),
                    );
                }
                Ok(Pending {
                    kind,
                    reset,
                    clash: r::conflicts(&files, &target)
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect(),
                    names: files.iter().map(|i| i.rel.display().to_string()).collect(),
                    bytes: files.iter().map(|i| i.size).sum(),
                    dir: target,
                    warning,
                })
            }
            RelocKind::Passwords => {
                let from = std::path::Path::new(&self.settings.keepass_database);
                let name = from.file_name().unwrap_or_default().to_owned();
                let file = picked.join(&name);
                Ok(Pending {
                    kind,
                    reset,
                    clash: if file.exists() {
                        vec![file.display().to_string()]
                    } else {
                        Vec::new()
                    },
                    names: vec![name.to_string_lossy().into_owned()],
                    bytes: std::fs::metadata(from).map_or(0, |m| m.len()),
                    dir: picked.to_path_buf(),
                    warning: None,
                })
            }
        }
    }

    fn finish_relocate(
        &mut self,
        kind: RelocKind,
        dir: &std::path::Path,
        replace: bool,
        reset: bool,
        reloc: &mut Reloc,
    ) {
        let done = match kind {
            RelocKind::Config => self.move_config(dir, replace, reset),
            RelocKind::Passwords => self.move_passwords(dir, replace),
        };
        reloc.failed = done.is_err();
        reloc.message = match done {
            Ok(text) => text,
            Err(e) => format!("{e:#}"),
        };
    }

    fn page_master(&mut self, ui: &mut egui::Ui, form: &mut MasterForm) {
        let active = self.vault.is_some();
        page_title(ui, &crate::lang::tr("Master Password"));
        ui.label(crate::lang::tr(
            "Encrypts the sessions file, and can open the KeePass database as well. \
             It cannot be recovered: if you forget it, the saved sessions are lost.",
        ));
        ui.add_space(6.0);
        egui::Grid::new("master")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                if active {
                    secret(ui, &crate::lang::tr("Current"), &mut form.current);
                }
                secret(ui, &crate::lang::tr("New"), &mut form.new);
                secret(ui, &crate::lang::tr("Repeat new"), &mut form.repeat);
            });
        note(ui, &form.error, true);
        ui.horizontal(|ui| {
            let set = ui
                .button(crate::lang::tr(if active { "Change" } else { "Set" }))
                .clicked();
            let remove = active && ui.button(crate::lang::tr("Remove")).clicked();
            if !(set || remove) {
                return;
            }
            if !self.can_save() {
                form.error = "The sessions file could not be read.".into();
            } else if self
                .vault
                .as_ref()
                .is_some_and(|v| !v.matches(&form.current))
            {
                form.error = "The current password is wrong.".into();
            } else if set && form.new.chars().count() < MIN_PASSWORD {
                form.error = format!("Use at least {MIN_PASSWORD} characters.");
            } else if set && *form.new != *form.repeat {
                form.error = "The new passwords differ.".into();
            } else {
                let vault = if set {
                    Vault::create(&form.new).map(Some)
                } else {
                    Ok(None)
                };
                let saved = vault.and_then(|vault| {
                    self.store.save(&self.path, vault.as_ref())?;
                    Ok(vault)
                });
                match saved {
                    Ok(vault) => {
                        self.vault = vault;
                        self.set_master(set.then_some(form.new.as_str()));
                        if set {
                            self.auto_keepass(&form.new.clone());
                        }
                        *form = MasterForm::default();
                        form.error = if set {
                            String::new()
                        } else {
                            "The master password was removed.".into()
                        };
                    }
                    Err(e) => form.error = format!("{e:#}"),
                }
            }
        });
        if self.vault.is_some() && self.settings.master_opens_keepass {
            ui.add_space(6.0);
            helper(
                ui,
                crate::lang::tr("This password is also tried on the KeePass database."),
            );
        }
    }

    fn page_credentials(&mut self, ui: &mut egui::Ui, form: &mut KeePassForm) {
        page_title(ui, &crate::lang::tr("Credentials"));
        ui.label(crate::lang::tr(
            "Saved server passwords are kept in a KeePass database. You can open it \
             with KeePass or KeePassXC. Drag a file here to choose it.",
        ));
        // A dropped .kdbx is the database, anything else a key file.
        for file in ui.input(|i| i.raw.dropped_files.clone()) {
            let path = file.path().to_path_buf();
            if path.as_os_str().is_empty() {
                continue;
            }
            let is_database = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("kdbx"));
            let target = if is_database {
                &mut form.database
            } else {
                &mut form.key_file
            };
            *target = path.display().to_string();
        }
        ui.add_space(6.0);
        let file = PathBuf::from(form.database.trim());
        let exists = file.is_file();
        let open = self.keepass.as_ref().is_some_and(|k| k.path() == file);
        let mut enter = false;
        egui::Grid::new("keepass")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Database"));
                ui.add(egui::TextEdit::singleline(&mut form.database).desired_width(330.0));
                ui.end_row();
                if exists {
                    ui.label(crate::lang::tr("Key file"));
                    ui.add(
                        egui::TextEdit::singleline(&mut form.key_file)
                            .hint_text(crate::lang::tr("optional"))
                            .desired_width(330.0),
                    );
                    ui.end_row();
                }
                if !open {
                    ui.label(crate::lang::tr("Password"));
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut *form.password)
                            .password(true)
                            .desired_width(220.0),
                    );
                    enter = exists && field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.end_row();
                    if !exists {
                        secret(ui, &crate::lang::tr("Repeat"), &mut form.repeat);
                    }
                }
            });
        helper(
            ui,
            if open {
                "Unlocked."
            } else if exists {
                "Locked."
            } else {
                "This file does not exist yet: it will be created."
            },
        );
        note(ui, &form.error, true);
        ui.horizontal(|ui| {
            if !open {
                let label = if exists { "Unlock" } else { "Create" };
                if ui.button(crate::lang::tr(label)).clicked() || enter {
                    let key_file = if exists { form.key_file.trim() } else { "" };
                    let result = if file.as_os_str().is_empty() {
                        Err(anyhow::anyhow!("Enter the file name."))
                    } else if exists {
                        KeePass::open(&file, &form.password, key_file)
                    } else if form.password.chars().count() < MIN_PASSWORD {
                        Err(anyhow::anyhow!("Use at least {MIN_PASSWORD} characters."))
                    } else if *form.password != *form.repeat {
                        Err(anyhow::anyhow!("The passwords differ."))
                    } else {
                        KeePass::create(&file, &form.password)
                    };
                    match result {
                        Ok(keepass) => {
                            self.keepass = Some(keepass);
                            self.settings.keepass_database = file.display().to_string();
                            self.settings.keepass_key_file = key_file.to_string();
                            self.save_settings();
                            form.password = Zeroizing::default();
                            form.repeat = Zeroizing::default();
                            form.error.clear();
                        }
                        Err(e) => form.error = format!("{e:#}"),
                    }
                }
                if let Some(master) = &self.master
                    && ui
                        .button(crate::lang::tr("Use master password"))
                        .on_hover_text(crate::lang::tr("Fills in the master password"))
                        .clicked()
                {
                    form.password = Zeroizing::new(master.to_string());
                    form.repeat = Zeroizing::new(master.to_string());
                }
            }
            if !self.settings.keepass_database.is_empty()
                && ui.button(crate::lang::tr("Stop using")).clicked()
            {
                // The file itself stays where it is.
                self.keepass = None;
                self.settings.keepass_database.clear();
                self.settings.keepass_key_file.clear();
                self.save_settings();
            }
            if open && ui.button(crate::lang::tr("Lock")).clicked() {
                self.lock_keepass();
            }
        });

        ui.add_space(8.0);
        ui.separator();
        if self.vault.is_some()
            && switch(
                ui,
                &mut self.settings.master_opens_keepass,
                crate::lang::tr("Unlock this database together with the master password"),
            )
            .on_hover_text(crate::lang::tr(
                "The database password is kept inside the encrypted sessions file, \
                     so it may differ from the master password.",
            ))
            .changed()
        {
            self.save_settings();
            let on = self.settings.master_opens_keepass;
            self.remember_keepass_password(on);
        }
        row(ui, &crate::lang::tr("Tag for hosts"), |ui| {
            let tag = ui.add(
                egui::TextEdit::singleline(&mut self.settings.keepass_tag)
                    .desired_width(120.0)
                    .hint_text("xTemir"),
            );
            if tag.lost_focus() {
                self.settings.keepass_tag = self.settings.keepass_tag.trim().to_string();
                self.save_settings();
            }
        });
        helper(
            ui,
            crate::lang::tr(
                "Entries with this tag are suggested when you type in \"Enter host\". \
             New passwords saved by xTemir get it automatically.",
            ),
        );
        row(ui, &crate::lang::tr("KeePass group"), |ui| {
            let group = ui.add(
                egui::TextEdit::singleline(&mut self.settings.keepass_group)
                    .desired_width(120.0)
                    .hint_text(crate::lang::tr("auto")),
            );
            if group.lost_focus() {
                self.settings.keepass_group = self.settings.keepass_group.trim().to_string();
                self.save_settings();
            }
        });
        helper(
            ui,
            crate::lang::tr(
                "Group for new entries. Empty = automatic: \"xTemir\", or the old \
             \"tabterm\" group when only that one exists. Existing entries are read from \
             every group and stay where they are.",
            ),
        );
        let can_copy = self.keepass.as_ref().is_some_and(|k| k.writable());
        if ui
            .add_enabled(
                can_copy,
                egui::Button::new(crate::lang::tr(
                    "Copy entries of the old \"tabterm\" group to xTemir",
                )),
            )
            .clicked()
        {
            let target = self.settings.keepass_group.clone();
            form.legacy_note = match self.keepass.as_mut().map(|k| k.copy_legacy_group(&target)) {
                Some(Ok((0, 0))) => "There is no \"tabterm\" group.".to_string(),
                Some(Ok((copied, skipped))) => format!(
                    "{copied} copied, {skipped} already there. Nothing was removed; \
                     the previous file is kept as .bak."
                ),
                Some(Err(e)) => format!("{e:#}"),
                None => "Unlock the database first.".to_string(),
            };
        }
        note(
            ui,
            &form.legacy_note,
            form.legacy_note.contains("rror") || form.legacy_note.contains("annot"),
        );
    }

    /// KeePass > Entries: groups on the left, entries in the middle, the
    /// chosen entry on the right. The password stays hidden until asked for
    /// and is never logged.
    fn page_keepass_entries(&mut self, ui: &mut egui::Ui, form: &mut KeePassForm) {
        page_title(ui, &crate::lang::tr("Entries"));
        let tag = self.settings.keepass_tag.trim().to_string();
        let shown = form.reveal.on(ui.ctx());
        let Some(keepass) = &mut self.keepass else {
            helper(
                ui,
                crate::lang::tr("The database is locked. Unlock it on the Database tab."),
            );
            return;
        };
        let entries = keepass.entries();
        let writable = keepass.writable();
        // Every group path with its parents.
        let mut groups: Vec<String> = Vec::new();
        for e in &entries {
            let mut path = String::new();
            for part in e.group.split('/').filter(|p| !p.is_empty()) {
                if !path.is_empty() {
                    path.push('/');
                }
                path.push_str(part);
                if !groups.contains(&path) {
                    groups.push(path.clone());
                }
            }
        }
        groups.sort_by_key(|g| g.to_lowercase());
        if let Some(g) = &form.group
            && !groups.contains(g)
        {
            form.group = None;
        }
        ui.add(
            egui::TextEdit::singleline(&mut form.filter)
                .hint_text(crate::lang::tr("Search: title, user, host, tag…"))
                .margin(egui::Margin::symmetric(8, 5))
                .desired_width(240.0),
        );
        ui.add_space(4.0);
        let in_group = |e: &crate::keystore::Found| match &form.group {
            None => true,
            Some(g) => e.group == *g || e.group.starts_with(&format!("{g}/")),
        };
        let height = (ui.available_height() - 40.0).max(200.0);
        let total = ui.available_width();
        let groups_w = (total * 0.22).clamp(110.0, 200.0);
        let list_w = (total * 0.36).clamp(150.0, 340.0);
        let col = egui::Layout::top_down(egui::Align::Min);
        let mut toggle = None;
        let mut pick = None;
        let mut group_pick: Option<Option<String>> = None;
        ui.horizontal_top(|ui| {
            ui.set_max_height(height);
            ui.allocate_ui_with_layout(egui::vec2(groups_w, height), col, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("keepass groups")
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show(ui, |ui| {
                        ui.set_width(groups_w - 10.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let all = crate::lang::tr("All");
                        if group_row(ui, form.group.is_none(), 0, &all, entries.len()).clicked() {
                            group_pick = Some(None);
                        }
                        for g in &groups {
                            let depth = g.matches('/').count();
                            let prefix = format!("{g}/");
                            let n = entries
                                .iter()
                                .filter(|e| e.group == *g || e.group.starts_with(&prefix))
                                .count();
                            let leaf = g.rsplit('/').next().unwrap_or(g);
                            let on = form.group.as_deref() == Some(g.as_str());
                            if group_row(ui, on, depth, leaf, n).clicked() {
                                group_pick = Some(Some(g.clone()));
                            }
                        }
                    });
            });
            ui.separator();
            ui.allocate_ui_with_layout(egui::vec2(list_w, height), col, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("keepass list")
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show(ui, |ui| {
                        ui.set_width(list_w - 10.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for e in entries.iter().filter(|e| in_group(e) && e.matches(&form.filter))
                        {
                            let sub = match (e.user.is_empty(), e.url.is_empty()) {
                                (false, false) => format!("{} · {}", e.user, e.url),
                                (false, true) => e.user.clone(),
                                _ => e.url.clone(),
                            };
                            let chosen = form.selected.as_deref() == Some(e.id.as_str());
                            let r = item_row(ui, chosen, "key", &e.title, &sub, &e.tags, false);
                            if r.clicked() {
                                pick = Some(e.id.clone());
                            }
                        }
                    });
            });
            ui.separator();
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), height), col, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("keepass detail")
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show(ui, |ui| panel(ui, |ui| {
                        let Some(e) = entries
                            .iter()
                            .find(|e| form.selected.as_deref() == Some(e.id.as_str()))
                        else {
                            empty_note(ui, &crate::lang::tr("Choose an entry to see it."));
                            return;
                        };
                        egui::Grid::new("keepass detail grid")
                            .num_columns(2)
                            .spacing([10.0, 6.0])
                            .show(ui, |ui| {
                                for (name, value) in [
                                    ("Title", &e.title),
                                    ("User", &e.user),
                                    ("URL", &e.url),
                                    ("Group", &e.group),
                                ] {
                                    ui.label(crate::lang::tr(name));
                                    ui.add(
                                        egui::Label::new(value.as_str())
                                            .selectable(true)
                                            .wrap(),
                                    );
                                    ui.end_row();
                                }
                                if !e.tags.is_empty() {
                                    ui.label(crate::lang::tr("Tags"));
                                    ui.label(e.tags.join(", "));
                                    ui.end_row();
                                }
                                ui.label(crate::lang::tr("Password"));
                                if shown {
                                    let mut text = keepass
                                        .password(&e.id)
                                        .map(|p| p.to_string())
                                        .unwrap_or_default();
                                    // Read only: edits are dropped.
                                    ui.add(
                                        egui::TextEdit::singleline(&mut text)
                                            .interactive(true)
                                            .desired_width(200.0),
                                    );
                                    text.zeroize();
                                } else {
                                    ui.label("••••••••");
                                }
                                ui.end_row();
                            });
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            let label = if shown { "Hide password" } else { "Show password" };
                            if ui.button(crate::lang::tr(label)).clicked() {
                                form.reveal.toggle();
                            }
                            if ui.button(crate::lang::tr("Copy password")).clicked()
                                && let Some(p) = keepass.password(&e.id)
                            {
                                ui.ctx().copy_text(p.to_string());
                            }
                            if ui.button(crate::lang::tr("Copy user")).clicked() {
                                ui.ctx().copy_text(e.user.clone());
                            }
                        });
                        if !tag.is_empty() {
                            ui.add_space(6.0);
                            let mut on = e.has_tag(&tag);
                            if ui
                                .add_enabled_ui(writable, |ui| {
                                    switch(ui, &mut on, format!("Tag \"{tag}\""))
                                })
                                .inner
                                .changed()
                            {
                                toggle = Some((e.id.clone(), on));
                            }
                            if !writable {
                                helper(
                                    ui,
                                    crate::lang::tr(
                                        "KDBX 3 databases are read only: tags cannot be changed here.",
                                    ),
                                );
                            }
                        }
                    }));
            });
        });
        if let Some(g) = group_pick {
            form.group = g;
        }
        if let Some(id) = pick {
            form.selected = Some(id);
            form.reveal.hide();
        }
        if let Some((id, on)) = toggle
            && let Err(e) = keepass.set_tag(&id, &tag, on)
        {
            form.error = format!("{e:#}");
        }
        note(ui, &form.error, true);
        ui.add_space(4.0);
        helper(
            ui,
            format!("{} {}", entries.len(), crate::lang::tr("entries")),
        );
    }

    fn page_backup(&mut self, ui: &mut egui::Ui, export: &mut FileForm, import: &mut FileForm) {
        page_title(ui, &crate::lang::tr("Export / Import"));
        helper(
            ui,
            crate::lang::tr(
                "Saves the sessions, groups, proxies and settings, and the KeePass database with \
                 the passwords, in one file, to move them to another computer.",
            ),
        );
        let mut card = card_begin(ui, "Export");
        let ui_outer = ui;
        let ui = &mut card.content_ui;
        switch(
            ui,
            &mut export.with_config,
            crate::lang::tr("Sessions, groups, proxies and settings"),
        );
        let has_db = !self.settings.keepass_database.trim().is_empty();
        ui.add_enabled_ui(has_db, |ui| {
            switch(
                ui,
                &mut export.with_db,
                crate::lang::tr("KeePass database (the passwords)"),
            )
            .on_disabled_hover_text(crate::lang::tr("No KeePass database is set up."));
        });
        let with_db = has_db && export.with_db;
        if with_db {
            helper(
                ui,
                crate::lang::tr(
                    "The database stays locked by its own master password. The export is \
                 encrypted too, so it needs a password below. The KeePass key file, if you \
                 use one, is included.",
                ),
            );
        }
        ui.add_space(4.0);
        egui::Grid::new("export")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("File"));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut export.path)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(330.0),
                    );
                    if ui.button(crate::lang::tr("Browse…")).clicked() {
                        let start = PathBuf::from(export.path.trim());
                        let mut dialog = rfd::FileDialog::new()
                            .set_title(crate::lang::tr("Save the export as"))
                            .add_filter(crate::lang::tr("xTemir export"), &["json"]);
                        if let Some(name) = start.file_name() {
                            dialog = dialog.set_file_name(name.to_string_lossy());
                        }
                        if let Some(dir) = start.parent().filter(|d| d.is_dir()) {
                            dialog = dialog.set_directory(dir);
                        }
                        if let Some(file) = dialog.save_file() {
                            export.path = file.display().to_string();
                        }
                    }
                });
                ui.end_row();
                secret(ui, &crate::lang::tr("Password"), &mut export.password);
                if !export.password.is_empty() {
                    secret(ui, &crate::lang::tr("Repeat"), &mut export.repeat);
                }
            });
        helper(
            ui,
            if with_db {
                "The password is required: it encrypts the whole file."
            } else {
                "A password is optional; with it the file is encrypted."
            },
        );
        ui.horizontal(|ui| {
            if ui.button(crate::lang::tr("Export")).clicked() {
                let path = PathBuf::from(export.path.trim());
                let password = (!export.password.is_empty()).then(|| export.password.as_str());
                let result = if !export.with_config && !with_db {
                    Err(anyhow::anyhow!("Choose what to export."))
                } else if with_db && password.is_none() {
                    Err(anyhow::anyhow!(
                        "Enter a password: the file holds the KeePass database."
                    ))
                } else if export.path.trim().is_empty() {
                    Err(anyhow::anyhow!("Enter the file name."))
                } else if path.exists() {
                    Err(anyhow::anyhow!(
                        "{} already exists. Choose another name or delete it.",
                        path.display()
                    ))
                } else if password.is_some() && export.password.chars().count() < MIN_PASSWORD {
                    Err(anyhow::anyhow!("Use at least {MIN_PASSWORD} characters."))
                } else if password.is_some() && *export.password != *export.repeat {
                    Err(anyhow::anyhow!("The passwords differ."))
                } else {
                    let db = std::path::PathBuf::from(self.settings.keepass_database.trim());
                    let key = std::path::PathBuf::from(self.settings.keepass_key_file.trim());
                    crate::audit::log("settings export", &path.display().to_string());
                    backup::export(
                        &path,
                        &self.store,
                        &self.settings,
                        backup::Parts {
                            config: export.with_config,
                            keepass: with_db.then_some(db.as_path()),
                            key_file: (with_db && !key.as_os_str().is_empty() && key.is_file())
                                .then_some(key.as_path()),
                        },
                        password,
                    )
                };
                export.failed = result.is_err();
                export.message = match result {
                    Ok(()) => format!("Saved to {}", path.display()),
                    Err(e) => format!("{e:#}"),
                };
            }
        });
        note(ui, &export.message, export.failed);
        card_end(card, ui_outer);
        let ui = ui_outer;
        let mut card = card_begin(ui, "Import");
        let ui_outer = ui;
        let ui = &mut card.content_ui;
        egui::Grid::new("import")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("File"));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut import.path)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(330.0),
                    );
                    if ui.button(crate::lang::tr("Browse…")).clicked() {
                        let start = PathBuf::from(import.path.trim());
                        let mut dialog = rfd::FileDialog::new()
                            .set_title(crate::lang::tr("Choose the export file"));
                        if let Some(dir) = start.parent().filter(|d| d.is_dir()) {
                            dialog = dialog.set_directory(dir);
                        }
                        if let Some(file) = dialog.pick_file() {
                            import.path = file.display().to_string();
                        }
                    }
                });
                ui.end_row();
                secret(ui, &crate::lang::tr("Password"), &mut import.password);
            });
        switch(
            ui,
            &mut import.with_settings,
            crate::lang::tr("Also take over the program settings"),
        );
        switch(
            ui,
            &mut import.with_db,
            crate::lang::tr("Restore the KeePass database, if the file has one"),
        );
        helper(
            ui,
            crate::lang::tr(
                "Only sessions that are missing are added; nothing is deleted. A restored \
             database is saved as a new file next to the sessions file; it is used only \
             when none is set up yet.",
            ),
        );
        if ui.button(crate::lang::tr("Import")).clicked() {
            let path = PathBuf::from(import.path.trim());
            let result = if !self.can_save() {
                Err(anyhow::anyhow!("The sessions file could not be read."))
            } else if backup::is_encrypted(&path).unwrap_or(false) && import.password.is_empty() {
                Err(anyhow::anyhow!(
                    "This file is encrypted: enter its password."
                ))
            } else {
                crate::audit::log("settings import", &path.display().to_string());
                backup::import(&path, &import.password)
            };
            match result {
                Ok(mut found) => {
                    let database = found.keepass.take();
                    let key_file = found.key_file.take();
                    let merged = backup::merge(
                        &mut self.store,
                        &mut self.settings,
                        found,
                        import.with_settings,
                    );
                    let mut restored = String::new();
                    if let (true, Some((name, bytes))) = (import.with_db, database) {
                        let dir = self.path.with_file_name("keepass");
                        restored = match backup::restore_keepass(
                            &dir,
                            &mut self.settings,
                            &name,
                            &bytes,
                            key_file.as_ref(),
                        ) {
                            Ok((path, true)) => {
                                format!(
                                    " KeePass database saved as {} and now in use.",
                                    path.display()
                                )
                            }
                            Ok((path, false)) => format!(
                                " KeePass database saved as {} (not switched on: another one is in use).",
                                path.display()
                            ),
                            Err(e) => format!(" The KeePass database was not restored: {e:#}"),
                        };
                    }
                    self.save();
                    self.save_settings();
                    self.apply_theme(ui.ctx());
                    self.apply_font(ui.ctx());
                    import.failed = false;
                    import.message = format!(
                        "Added {} session(s) and {} prox(ies); skipped {}.{restored}",
                        merged.sessions, merged.proxies, merged.skipped
                    );
                    import.password = Zeroizing::default();
                }
                Err(e) => {
                    import.failed = true;
                    import.message = format!("{e:#}");
                }
            }
        }
        note(ui, &import.message, import.failed);
        card_end(card, ui_outer);
    }

    fn page_logging(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Session logging"));
        ui.label(crate::lang::tr(
            "Everything a session shows (input and output, without colours) is written \
             to a log file. Logs may contain sensitive data: keep the folder private.",
        ));
        ui.add_space(8.0);
        let before = self.settings.clone();
        let default_dir = self.log_dir().display().to_string();
        switch(
            ui,
            &mut self.settings.log_sessions,
            crate::lang::tr("Write a log file for every session"),
        );
        ui.add_space(6.0);
        egui::Grid::new("logging")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Folder"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.log_dir)
                        .hint_text(default_dir)
                        .desired_width(360.0),
                );
                ui.end_row();
                ui.label(crate::lang::tr("Largest file"));
                ui.add(
                    egui::DragValue::new(&mut self.settings.log_max_mb)
                        .range(1..=1000)
                        .suffix(crate::lang::tr(" MB")),
                );
                ui.end_row();
                ui.label(crate::lang::tr("Keep for"));
                ui.add(
                    egui::DragValue::new(&mut self.settings.log_keep_days)
                        .range(1..=3650)
                        .suffix(crate::lang::tr(" days")),
                );
                ui.end_row();
            });
        helper(
            ui,
            crate::lang::tr(
                "A file that reaches the largest size continues in a new part. Older files \
             are deleted whenever a new log is started.",
            ),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button(crate::lang::tr("Delete old logs now")).clicked() {
                let n = crate::sessionlog::clean_old(&self.log_dir(), self.settings.log_keep_days);
                ui.data_mut(|d| {
                    d.insert_temp(
                        ui.make_persistent_id("log note"),
                        format!("Deleted {n} old log file(s)."),
                    )
                });
            }
            if ui.button(crate::lang::tr("Open folder")).clicked() {
                let dir = self.log_dir();
                let _ = std::fs::create_dir_all(&dir);
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab(format!("file://{}", dir.display())));
            }
        });
        if let Some(note) = ui.data(|d| d.get_temp::<String>(ui.make_persistent_id("log note"))) {
            helper(ui, note);
        }
        if self.settings != before {
            self.save_settings();
        }
    }

    fn page_general(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Language and startup"));
        options_card(ui, "Language", |ui| self.language_row(ui));
        if cfg!(windows) {
            options_card(ui, "System Tray", |ui| self.tray_row(ui));
        }
        options_card(ui, "Quick Connect History", |ui| {
            self.quick_history_card(ui)
        });
    }

    fn page_audit(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Audit and known hosts"));
        let before = self.settings.clone();
        let mut card = card_begin(ui, "Known Servers (known_hosts)");
        let outer = ui;
        self.known_hosts_card(&mut card.content_ui);
        card_end(card, outer);
        let mut card = card_begin(outer, "Audit Log");
        let ui = &mut card.content_ui;
        helper(
            ui,
            crate::lang::tr(
                "One line for each start, lock, connection, file transfer and change of sessions, with the time and the user of this computer. Passwords and keys are never written.",
            ),
        );
        switch(
            ui,
            &mut self.settings.audit_on,
            crate::lang::tr("Write the audit log"),
        );
        let audit_dir = self.settings_dir();
        row(ui, &crate::lang::tr("Largest file"), |ui| {
            ui.add(
                egui::DragValue::new(&mut self.settings.audit_max_mb)
                    .range(1..=1024)
                    .suffix(crate::lang::tr(" MB")),
            );
        });
        let used = crate::audit::size(&audit_dir);
        ui.horizontal(|ui| {
            ui.label(format!(
                "{}: {}",
                crate::lang::tr("Size now"),
                crate::files::view::size_text(used)
            ));
            if ui.button(crate::lang::tr("Open folder")).clicked() {
                let _ = std::fs::create_dir_all(&audit_dir);
                ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
                    "file://{}",
                    audit_dir.display()
                )));
            }
            if ui.button(crate::lang::tr("Clear audit log")).clicked() {
                crate::audit::clear(&audit_dir);
            }
        });
        helper(
            ui,
            format!(
                "{}: {}",
                crate::lang::tr("File"),
                crate::audit::file_in(&audit_dir).display()
            ),
        );
        helper(
            ui,
            crate::lang::tr(
                "When the file reaches the largest size, it continues in a new file; one older file is kept.",
            ),
        );
        card_end(card, outer);
        if self.settings != before {
            self.save_settings();
        }
    }

    fn page_command(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Command"));
        ui.label(crate::lang::tr("Program of \"New Local Terminal\" (File menu, Ctrl+Shift+T). Leave empty for the default."));
        ui.add_space(4.0);
        row(ui, &crate::lang::tr("Local shell"), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.settings.local_shell)
                    .hint_text(if cfg!(windows) { "cmd.exe" } else { "$SHELL" })
                    .desired_width(300.0),
            );
        });
        row(ui, &crate::lang::tr("Presets"), |ui| {
            let presets: &[&str] = if cfg!(windows) {
                &["cmd.exe", "powershell.exe", "pwsh.exe", "wsl.exe"]
            } else {
                &["/bin/bash", "/bin/zsh", "/bin/sh", "fish"]
            };
            for preset in presets {
                if ui.button(*preset).clicked() {
                    self.settings.local_shell = (*preset).to_string();
                }
            }
            if ui.button(crate::lang::tr("Default")).clicked() {
                self.settings.local_shell.clear();
            }
        });
        ui.add_space(4.0);
        helper(
            ui,
            crate::lang::tr(
                "Arguments may follow the program, separated by spaces (for example \
             `bash -l`). A saved session of the type \"Local shell\" can have its own command.",
            ),
        );
    }

    fn page_lock(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Lock"));
        ui.label(crate::lang::tr(
            "Locking hides every tab behind a password screen. The connections stay \
             open and keep running; the master password unlocks them again.",
        ));
        if self.vault.is_none() {
            ui.add_space(4.0);
            ui.colored_label(
                ui.visuals().warn_fg_color,
                crate::lang::tr(
                    "Locking needs a master password: set one under Master Password first.",
                ),
            );
        }
        ui.add_space(6.0);
        ui.label(crate::lang::tr("Lock after"));
        // A long slider: drag it and the minutes change.
        ui.spacing_mut().slider_width = (ui.available_width() - 150.0).clamp(200.0, 520.0);
        slider(
            ui,
            egui::Slider::new(&mut self.settings.lock_minutes, 0..=240)
                .clamping(egui::SliderClamping::Never)
                .custom_formatter(|n, _| {
                    if n == 0.0 {
                        "never".to_string()
                    } else {
                        format!("{n} min idle")
                    }
                })
                .custom_parser(|text| {
                    text.trim()
                        .trim_end_matches("idle")
                        .trim()
                        .trim_end_matches("min")
                        .trim()
                        .parse::<f64>()
                        .ok()
                }),
        )
        .on_hover_text(crate::lang::tr(
            "Idle means no key press and no mouse movement. 0 = never.",
        ));
        ui.add_space(6.0);
        if ui
            .add_enabled(
                self.vault.is_some(),
                egui::Button::new(crate::lang::tr("Lock now")),
            )
            .on_hover_text(crate::lang::tr(
                "Ctrl+Shift+L, or the padlock in the toolbar",
            ))
            .clicked()
        {
            self.lock_screen();
        }
    }

    fn page_scrolling(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Scrolling"));
        egui::Grid::new("scrolling").num_columns(2).show(ui, |ui| {
            ui.label(crate::lang::tr("Scrollback"));
            ui.add(
                egui::DragValue::new(&mut self.settings.scrollback)
                    .range(100..=100_000)
                    .speed(100)
                    .suffix(crate::lang::tr(" lines")),
            );
            ui.end_row();
        });
        helper(
            ui,
            crate::lang::tr(
                "A new size applies to new tabs. The scroll bar is on the right of the terminal.",
            ),
        );
    }

    fn page_copy_paste(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Copy & Paste"));
        let mut save = false;
        save |= switch(
            ui,
            &mut self.settings.copy_on_select,
            crate::lang::tr("Copy when a selection is made"),
        )
        .changed();
        save |= switch(
            ui,
            &mut self.settings.right_click_paste,
            crate::lang::tr("Right click pastes (instead of opening a menu)"),
        )
        .changed();
        helper(
            ui,
            crate::lang::tr("Middle click always pastes. Shift+Insert pastes with either setting."),
        );
        save |= switch(
            ui,
            &mut self.settings.paste_confirm_multiline,
            crate::lang::tr("Ask before pasting several lines"),
        )
        .changed();
        save |= switch(
            ui,
            &mut self.settings.paste_normalize_newlines,
            crate::lang::tr("Convert line breaks (CRLF, LF) to Enter"),
        )
        .changed();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Bracketed paste"));
            for (value, name) in [(0u8, "Auto"), (1, "Always"), (2, "Never")] {
                if ui
                    .selectable_label(
                        self.settings.bracketed_paste == value,
                        crate::lang::tr(name),
                    )
                    .clicked()
                {
                    self.settings.bracketed_paste = value;
                    save = true;
                }
            }
        });
        helper(
            ui,
            crate::lang::tr(
                "Auto: the text is wrapped when the program (vim, nano, zsh) asks for it, so \
                 nothing is auto-indented. Never: for devices that print the markers as text.",
            ),
        );
        save |= switch(
            ui,
            &mut self.settings.plain_paste,
            crate::lang::tr("Plain paste: no highlight, one Enter runs it"),
        )
        .on_hover_text(crate::lang::tr(
            "Sends the text as typed and leaves out its last line break, so the shell \
                 shows it unmarked and Enter runs it. Off: \"bracketed paste\", which a \
                 shell can show highlighted and waits for a second Enter. Programs that ask for \
                 bracketed paste (vim, nano) always get it, so nothing is auto-indented.",
        ))
        .changed();
        let delay = ui
            .horizontal(|ui| {
                ui.label(crate::lang::tr("Pause between pasted lines"));
                slider(
                    ui,
                    egui::Slider::new(&mut self.settings.paste_delay_ms, 0..=1000).suffix(" ms"),
                )
                .on_hover_text(crate::lang::tr(
                    "For switches and other devices that lose lines when many arrive at \
                         once. 0: paste everything at once.",
                ))
                .drag_stopped()
            })
            .inner;
        let chunk = ui
            .horizontal(|ui| {
                ui.label(crate::lang::tr("Bytes per paste piece"));
                slider(
                    ui,
                    egui::Slider::new(&mut self.settings.paste_chunk, 0..=4096).suffix(" B"),
                )
                .on_hover_text(crate::lang::tr(
                    "Long pastes are cut into pieces so a switch or router can keep up. \
                         0: automatic (long texts in 512-byte pieces). Lower for slow devices.",
                ))
                .drag_stopped()
            })
            .inner;
        if delay || chunk {
            save = true;
        }
        if save {
            self.save_settings();
        }
    }

    /// The Sessions module, listed with the plugins: on/off, its theme file.
    fn builtin_sessions_module(&mut self, ui: &mut egui::Ui) {
        let tr = crate::lang::tr;
        let theme = crate::plugin::dir_of(&self.path)
            .parent()
            .map(|p| p.join(crate::sessions::theme::FILE))
            .unwrap_or_else(|| std::path::PathBuf::from(crate::sessions::theme::FILE));
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                switch(ui, &mut self.settings.sessions_enabled, "");
                ui.label(RichText::new(tr("Sessions")).strong());
                helper(ui, tr("built-in module"));
            });
            helper(
                ui,
                tr("The hosts panel and the Hub tab. Its look is in sessions_theme.toml."),
            );
            ui.horizontal(|ui| {
                if ui.button(tr("Open theme file")).clicked() {
                    let _ = crate::files::view::open_default(&theme);
                }
                if ui.button(tr("Reset theme")).clicked() {
                    let _ = std::fs::write(&theme, include_str!("sessions/default_theme.toml"));
                }
                helper(ui, theme.display().to_string());
            });
        });
    }

    /// The Modern Hub module, listed with the plugins: on/off and its settings.
    fn builtin_tabbar_module(&mut self, ui: &mut egui::Ui) {
        let tr = crate::lang::tr;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                switch(ui, &mut self.settings.tabbar.enabled, "");
                ui.label(RichText::new(tr("Tab bar")).strong());
                helper(ui, tr("built-in module"));
            });
            helper(
                ui,
                tr("Five tab looks, protocol labels and own colours (tabs_theme.toml). Settings: Window > Tab bar."),
            );
        });
    }

    /// The server status module, listed with the plugins: on/off, its theme file.
    fn builtin_status_module(&mut self, ui: &mut egui::Ui) {
        let tr = crate::lang::tr;
        let before = self.settings.status.enabled;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                switch(ui, &mut self.settings.status.enabled, "");
                ui.label(RichText::new(tr("Server status")).strong());
                helper(ui, tr("built-in module"));
            });
            helper(
                ui,
                tr("CPU, memory, disks, network and more above the terminal of an SSH tab, read over SSH. Settings: Window > Server status. Look: status_theme.toml."),
            );
            ui.horizontal(|ui| {
                if ui.button(tr("Open theme file")).clicked() {
                    let _ = crate::files::view::open_default(self.status.live.path());
                }
                helper(ui, self.status.live.path().display().to_string());
            });
        });
        if self.settings.status.enabled != before {
            self.save_settings();
        }
    }

    fn builtin_hub_module(&mut self, ui: &mut egui::Ui) {
        let tr = crate::lang::tr;
        let theme = crate::plugin::dir_of(&self.path)
            .parent()
            .map(|p| p.join(crate::sessions::theme::FILE))
            .unwrap_or_else(|| std::path::PathBuf::from(crate::sessions::theme::FILE));
        let before = self.settings.hub.clone();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let h = &mut self.settings.hub;
            ui.horizontal(|ui| {
                switch(ui, &mut h.enabled, "");
                ui.label(RichText::new(tr("Modern Hub")).strong());
                helper(ui, tr("built-in module"));
            });
            helper(
                ui,
                tr("The Sessions as cards or rows in a tab. Opened with the toolbar button."),
            );
            ui.add_enabled_ui(h.enabled, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("Look"));
                    ui.selectable_value(&mut h.style, 1, tr("Table"));
                    ui.selectable_value(&mut h.style, 0, tr("Tree"));
                    ui.selectable_value(&mut h.style, 2, tr("Chips"));
                });
                ui.horizontal(|ui| {
                    ui.label(tr("Card width"));
                    ui.add(egui::Slider::new(&mut h.card_min_width, 200.0..=480.0).suffix(" px"));
                });
                ui.checkbox(
                    &mut h.panel_open,
                    tr("Keep the Sessions panel open beside the Hub"),
                );
                ui.label(tr("Shown on a card:"));
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut h.show_badge, tr("Protocol"));
                    ui.checkbox(&mut h.show_address, tr("Address"));
                    ui.checkbox(&mut h.show_folder, tr("Group"));
                    ui.checkbox(&mut h.show_tags, tr("Tags"));
                    ui.checkbox(&mut h.show_sftp, "SFTP");
                });
            });
            ui.horizontal(|ui| {
                if ui.button(tr("Open theme file")).clicked() {
                    let _ = crate::files::view::open_default(&theme);
                }
                helper(ui, tr("[hub] part: sizes, radius, colours"));
            });
        });
        if self.settings.hub != before {
            self.save_settings();
        }
    }

    fn page_plugins(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Plugins"));
        let dir = crate::plugin::dir_of(&self.path);
        let note_id = ui.make_persistent_id("plugins note");
        let path_id = ui.make_persistent_id("plugins path");
        let pick_id = ui.make_persistent_id("plugins pick");
        let mut note: String = ui.data(|d| d.get_temp(note_id)).unwrap_or_default();
        let mut typed: String = ui.data(|d| d.get_temp(path_id)).unwrap_or_default();
        let mut picked: String = ui.data(|d| d.get_temp(pick_id)).unwrap_or_default();

        ui.label(crate::lang::tr(
            "A plugin adds a protocol, for example RDP, by starting a program of this \
             computer in a tab. Switch on only plugins you trust: an enabled plugin \
             starts the program written in its plugin.toml.",
        ));
        ui.add_space(4.0);
        let mut sources: Vec<std::path::PathBuf> = ui.ctx().input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut typed)
                    .hint_text(crate::lang::tr(
                        "Plugin folder or plugin.toml (or drop it here)",
                    ))
                    .desired_width(300.0),
            );
            if ui.button(crate::lang::tr("Install")).clicked() && !typed.trim().is_empty() {
                sources.push(std::path::PathBuf::from(typed.trim()));
                typed.clear();
            }
            if ui
                .button(crate::lang::tr("Load file…"))
                .on_hover_text(crate::lang::tr("Choose a plugin.toml"))
                .clicked()
                && let Some(file) = rfd::FileDialog::new()
                    .set_title(crate::lang::tr("Choose a plugin file"))
                    .add_filter(crate::lang::tr("Plugin"), &["toml"])
                    .pick_file()
            {
                sources.push(file);
            }
            if ui
                .button(crate::lang::tr("Load folder…"))
                .on_hover_text(crate::lang::tr("Choose a folder that has a plugin.toml"))
                .clicked()
                && let Some(folder) = rfd::FileDialog::new()
                    .set_title(crate::lang::tr("Choose a plugin folder"))
                    .pick_folder()
            {
                sources.push(folder);
            }
            if ui
                .button(crate::lang::tr("Install examples"))
                .on_hover_text(crate::lang::tr(
                    "A Telnet plugin, to see how a plugin looks",
                ))
                .clicked()
            {
                note = match crate::plugin::install_bundled(&dir) {
                    Ok(0) => "The examples are already installed.".to_string(),
                    Ok(n) => format!("Installed {n} example plugin(s). Switch them on below."),
                    Err(e) => format!("{e:#}"),
                };
                self.reload_plugins();
            }
        });
        for source in sources {
            note = match crate::plugin::install(&dir, &source) {
                Ok(name) => format!("Installed {name}. Switch it on below."),
                Err(e) => format!("{e:#}"),
            };
            self.reload_plugins();
        }
        if !note.is_empty() {
            helper(ui, &note);
        }
        for problem in &self.plugin_problems {
            ui.colored_label(ui.visuals().error_fg_color, crate::lang::msg(problem));
        }
        ui.add_space(4.0);
        self.builtin_sessions_module(ui);
        ui.add_space(4.0);
        self.builtin_hub_module(ui);
        ui.add_space(4.0);
        self.builtin_tabbar_module(ui);
        ui.add_space(4.0);
        self.builtin_status_module(ui);
        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(240.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(228.0);
                    ui.set_min_height(230.0);
                    if self.plugins.is_empty() {
                        helper(ui, crate::lang::tr("No plugins installed."));
                    }
                    for plugin in &self.plugins {
                        let id = plugin.manifest.protocol.clone();
                        let mut on = self.settings.plugins_enabled.contains(&id);
                        ui.horizontal(|ui| {
                            if switch(ui, &mut on, "").changed() {
                                if on {
                                    self.settings.plugins_enabled.push(id.clone());
                                } else {
                                    self.settings.plugins_enabled.retain(|p| *p != id);
                                }
                            }
                            if ui
                                .selectable_label(picked == id, &plugin.manifest.name)
                                .clicked()
                            {
                                picked = id.clone();
                            }
                        });
                    }
                });
            });
            ui.vertical(|ui| {
                let found = self.plugins.iter().find(|p| p.manifest.protocol == picked);
                let Some(plugin) = found else {
                    helper(ui, crate::lang::tr("Choose a plugin to see what it does."));
                    return;
                };
                let m = &plugin.manifest;
                ui.label(RichText::new(&m.name).strong());
                if !m.description.is_empty() {
                    ui.label(crate::lang::msg(&m.description));
                }
                egui::Grid::new("plugin details")
                    .num_columns(2)
                    .spacing([12.0, 3.0])
                    .show(ui, |ui| {
                        helper(ui, crate::lang::tr("Protocol"));
                        ui.label(plugin.label());
                        ui.end_row();
                        if !m.version.is_empty() {
                            helper(ui, crate::lang::tr("Version"));
                            ui.label(&m.version);
                            ui.end_row();
                        }
                        if !m.author.is_empty() {
                            helper(ui, crate::lang::tr("Author"));
                            ui.label(&m.author);
                            ui.end_row();
                        }
                        helper(ui, crate::lang::tr("Folder"));
                        ui.label(plugin.dir.display().to_string());
                        ui.end_row();
                    });
                if !plugin.supported() {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        crate::lang::tr("This plugin has no program for this operating system."),
                    );
                }
                let in_use = self.store.sessions.iter().any(|s| s.protocol == m.protocol);
                ui.add_space(6.0);
                let protocol = m.protocol.clone();
                if ui
                    .add_enabled(!in_use, egui::Button::new(crate::lang::tr("Remove")))
                    .on_disabled_hover_text(crate::lang::tr("Sessions still use this protocol."))
                    .clicked()
                {
                    crate::plugin::remove(&dir, &protocol);
                    self.settings.plugins_enabled.retain(|p| *p != protocol);
                    picked.clear();
                    self.reload_plugins();
                }
            });
        });
        ui.data_mut(|d| {
            d.insert_temp(note_id, note);
            d.insert_temp(path_id, typed);
            d.insert_temp(pick_id, picked);
        });
    }

    fn page_snippets(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Snippets"));
        ui.label(crate::lang::tr(
            "Commands you use often. Pick one in the Snippets menu to type it into the \
             active terminal. Use {host} {user} {port} {name} for the host's values. Write a name like Linux/Disk usage to put it in a submenu. \
             They are saved as plain text: do not put passwords here.",
        ));
        if !self.settings.snippets_open
            && crate::ui::secondary(ui, crate::lang::tr("Open the Snippets panel")).clicked()
        {
            self.settings.snippets_open = true;
        }
        ui.add_space(6.0);
        let sel_id = ui.make_persistent_id("snippet selected");
        let snippets = &mut self.settings.snippets;
        let mut sel: usize = ui.data(|d| d.get_temp(sel_id)).unwrap_or(0);
        sel = sel.min(snippets.len().saturating_sub(1));
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(230.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(218.0);
                    egui::ScrollArea::vertical()
                        .max_height(300.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if snippets.is_empty() {
                                helper(ui, crate::lang::tr("No snippets yet."));
                            }
                            for (i, snippet) in snippets.iter().enumerate() {
                                let name = if snippet.name.trim().is_empty() {
                                    "(no name)"
                                } else {
                                    snippet.name.as_str()
                                };
                                if ui.selectable_label(sel == i, name).clicked() {
                                    sel = i;
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    if ui.button(crate::lang::tr("Add")).clicked() {
                        snippets.push(crate::settings::Snippet {
                            name: "New snippet".into(),
                            ..Default::default()
                        });
                        sel = snippets.len() - 1;
                    }
                    let has = !snippets.is_empty();
                    if ui
                        .add_enabled(has, egui::Button::new(crate::lang::tr("Copy")))
                        .clicked()
                    {
                        let mut copy = snippets[sel].clone();
                        copy.name.push_str(" copy");
                        snippets.insert(sel + 1, copy);
                        sel += 1;
                    }
                    if ui
                        .add_enabled(has, egui::Button::new(crate::lang::tr("Delete")))
                        .clicked()
                    {
                        snippets.remove(sel);
                        sel = sel.saturating_sub(1);
                    }
                });
                ui.horizontal(|ui| {
                    let has = !snippets.is_empty();
                    if ui
                        .add_enabled(
                            has && sel > 0,
                            egui::Button::new(crate::lang::tr("Move up")),
                        )
                        .clicked()
                    {
                        snippets.swap(sel, sel - 1);
                        sel -= 1;
                    }
                    if ui
                        .add_enabled(
                            has && sel + 1 < snippets.len(),
                            egui::Button::new(crate::lang::tr("Move down")),
                        )
                        .clicked()
                    {
                        snippets.swap(sel, sel + 1);
                        sel += 1;
                    }
                });
            });
            ui.add_space(8.0);
            ui.vertical(|ui| {
                let Some(snippet) = snippets.get_mut(sel) else {
                    helper(ui, crate::lang::tr("Add a snippet to edit it here."));
                    return;
                };
                ui.label(crate::lang::tr("Name"));
                ui.add(
                    egui::TextEdit::singleline(&mut snippet.name)
                        .hint_text(crate::lang::tr("Name, or Group/Name for a submenu"))
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                ui.label(crate::lang::tr("Command"));
                ui.add(
                    egui::TextEdit::multiline(&mut snippet.text)
                        .hint_text(crate::lang::tr("What is typed into the terminal"))
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(8)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                switch(
                    ui,
                    &mut snippet.enter,
                    crate::lang::tr("Press Enter after the text"),
                );
                switch(
                    ui,
                    &mut snippet.confirm,
                    crate::lang::tr("Ask before sending"),
                );
                use crate::settings::SnippetScope as Sc;
                let mut kind: u8 = match snippet.scope {
                    Sc::Global => 0,
                    Sc::Group(_) => 1,
                    Sc::Tag(_) => 2,
                };
                ui.label(crate::lang::tr("Scope"));
                seg_group(ui, |ui| {
                    ui.horizontal(|ui| {
                        seg(ui, &mut kind, 0, crate::lang::tr("Global (all hosts)"));
                        seg(ui, &mut kind, 1, crate::lang::tr("Group"));
                        seg(ui, &mut kind, 2, crate::lang::tr("Tag"));
                    });
                });
                let mut value = match &snippet.scope {
                    Sc::Global => String::new(),
                    Sc::Group(v) | Sc::Tag(v) => v.clone(),
                };
                if kind != 0 {
                    ui.add(
                        egui::TextEdit::singleline(&mut value)
                            .hint_text(crate::lang::tr(if kind == 1 {
                                "Group, e.g. Prod/Web"
                            } else {
                                "Tag, e.g. PROD"
                            }))
                            .desired_width(f32::INFINITY),
                    );
                }
                snippet.scope = match kind {
                    1 => Sc::Group(value),
                    2 => Sc::Tag(value),
                    _ => Sc::Global,
                };
                helper(
                    ui,
                    "Snippets of one host are edited in the Snippets panel under the terminal."
                        .to_string(),
                );
                let lines = snippet.text.lines().count();
                helper(
                    ui,
                    match (lines, snippet.enter) {
                        (0, _) => "Nothing is sent yet.".to_string(),
                        (1, true) => "Sends 1 line and runs it.".to_string(),
                        (1, false) => "Types 1 line; you press Enter.".to_string(),
                        (n, true) => format!("Sends {n} lines and runs them."),
                        (n, false) => format!("Types {n} lines; you press Enter."),
                    },
                );
            });
        });
        ui.data_mut(|d| d.insert_temp(sel_id, sel));
    }

    fn page_icons(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Icons"));
        let mut card = card_begin(ui, "Icon Style & Import");
        let outer = ui;
        let ui = &mut card.content_ui;
        ui.label(crate::lang::tr(
            "Import icons to use for groups and menus: PNG, SVG or ICO pictures, a ZIP \
             of them, or a program or library with icons (shell32.dll, imageres.dll, \
             an .exe). Use Browse, drop files on this window, or type a path.",
        ));
        ui.add_space(6.0);
        ui.strong(crate::lang::tr(
            "Icon style (menus and the right-click menu)",
        ));
        let mut style_changed = false;
        row(ui, &crate::lang::tr("Icon style"), |ui| {
            seg_group(ui, |ui| {
                for (key, name) in crate::iconset::STYLES {
                    style_changed |= seg(
                        ui,
                        &mut self.settings.icon_style,
                        (*key).to_string(),
                        crate::lang::tr(name),
                    )
                    .changed();
                }
                for name in crate::iconset::packs(&crate::icons::dir_of(&self.path)) {
                    style_changed |= seg(
                        ui,
                        &mut self.settings.icon_style,
                        format!("pack:{name}"),
                        name.clone(),
                    )
                    .changed();
                }
            });
        });
        row(ui, &crate::lang::tr("Icon size"), |ui| {
            seg_group(ui, |ui| {
                for (key, name) in crate::iconset::SIZES {
                    style_changed |= seg(
                        ui,
                        &mut self.settings.icon_size,
                        (*key).to_string(),
                        crate::lang::tr(name),
                    )
                    .changed();
                }
            });
        });
        let (_, preview) = crate::iconset::sizes(&self.settings.icon_size);
        ui.horizontal(|ui| {
            for key in [
                "New Local Terminal",
                "Quick Connect…",
                "New Session…",
                "New Group…",
                "Copy",
                "Paste",
                "Reconnect",
                "Open SFTP",
                "Split Vertically",
                "Delete",
                "Lock xTemir",
                "Global Options…",
            ] {
                if let Some(img) = crate::iconset::picture(ui, &self.settings.icon_style, key, true)
                {
                    ui.add(img.fit_to_exact_size(egui::vec2(preview, preview)));
                }
            }
        });
        helper(
            ui,
            crate::lang::tr(
                "Tango icons are in the public domain. Glossy icons are drawn for xTemir.",
            ),
        );
        if style_changed {
            self.save_settings();
        }
        ui.add_space(6.0);
        let dir = crate::icons::dir_of(&self.path);
        let note_id = ui.make_persistent_id("icons note");
        let path_id = ui.make_persistent_id("icons path");
        let mut note: String = ui.data(|d| d.get_temp(note_id)).unwrap_or_default();
        let mut typed: String = ui.data(|d| d.get_temp(path_id)).unwrap_or_default();

        let mut sources: Vec<std::path::PathBuf> = ui.ctx().input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut typed)
                    .hint_text(crate::lang::tr("File or folder with icons"))
                    .desired_width(330.0),
            );
            if ui.button(crate::lang::tr("Browse…")).clicked()
                && let Some(files) = rfd::FileDialog::new()
                    .add_filter(
                        crate::lang::tr("Icons, libraries and archives"),
                        &[
                            "png", "svg", "ico", "zip", "dll", "exe", "icl", "ocx", "cpl",
                        ],
                    )
                    .pick_files()
            {
                sources.extend(files);
            }
            if ui.button(crate::lang::tr("Import")).clicked() && !typed.trim().is_empty() {
                sources.push(std::path::PathBuf::from(typed.trim()));
                typed.clear();
            }
        });
        let pick_id = ui.make_persistent_id("icons pick");
        let mut pick: Option<(u64, String, Vec<crate::icons::Picture>)> =
            ui.data(|d| d.get_temp(pick_id));
        for source in sources {
            if crate::icons::holds_icons(&source) {
                // A library has hundreds of icons: the user picks.
                note = match crate::icons::pictures(&source) {
                    Ok(all) => {
                        let seq = pick.as_ref().map_or(0, |p| p.0) + 1;
                        let name = source
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        note = format!("{} icons in {name}. Click one to import it.", all.len());
                        pick = Some((seq, name, all));
                        continue;
                    }
                    Err(e) => format!("{e:#}"),
                };
                continue;
            }
            note = match crate::icons::import(&dir, &source) {
                Ok(1) => "Imported 1 icon.".to_string(),
                Ok(n) => format!("Imported {n} icons."),
                Err(e) => format!("{e:#}"),
            };
        }
        let mut close_pick = false;
        if let Some((seq, name, all)) = &pick {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(crate::lang::msg(&format!("Icons in {name}")));
                    if ui.button(crate::lang::tr("Import all")).clicked() {
                        let n = all
                            .iter()
                            .filter(|p| crate::icons::save(&dir, p).is_ok())
                            .count();
                        note = format!("Imported {n} icons.");
                    }
                    if ui.button(crate::lang::tr("Close")).clicked() {
                        close_pick = true;
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("icons pick list")
                    .max_height(220.0)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                            for p in all {
                                let image = egui::Image::from_bytes(
                                    format!("bytes://xtemir-pick/{seq}/{}", p.name),
                                    p.data.clone(),
                                )
                                .fit_to_exact_size(egui::vec2(32.0, 32.0));
                                if ui
                                    .add(egui::Button::image(image))
                                    .on_hover_text(&p.name)
                                    .clicked()
                                {
                                    note = match crate::icons::save(&dir, p) {
                                        Ok(n) => format!("Imported {n}."),
                                        Err(e) => format!("{e:#}"),
                                    };
                                }
                            }
                        });
                    });
            });
        }
        if close_pick {
            pick = None;
        }
        ui.data_mut(|d| match pick {
            Some(p) => {
                d.insert_temp(pick_id, p);
            }
            None => {
                d.remove_temp::<(u64, String, Vec<crate::icons::Picture>)>(pick_id);
            }
        });
        if !note.is_empty() {
            helper(ui, &note);
        }
        ui.add_space(6.0);
        let icons = crate::icons::list(&dir);
        card_end(card, outer);
        let mut card = card_begin(outer, "Icon for each entry");
        let ui = &mut card.content_ui;
        helper(
            ui,
            crate::lang::tr(
                "An icon picked here wins over the style above. Import icons first to pick your own.",
            ),
        );
        let mut changed = false;
        egui::ScrollArea::vertical()
            .id_salt("menu icons scroll")
            .max_height(260.0)
            .show(ui, |ui| {
                egui::Grid::new("menu icons")
                    .num_columns(3)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        for item in crate::iconset::keys() {
                            ui.label(crate::lang::tr(item));
                            let current = self.settings.menu_icons.get(item).cloned();
                            match &current {
                                Some(file) if icons.contains(file) => {
                                    crate::icons::image(ui, &dir, file, 16.0)
                                }
                                _ => {
                                    if let Some(img) = crate::iconset::picture(
                                        ui,
                                        &self.settings.icon_style,
                                        item,
                                        true,
                                    ) {
                                        ui.add(img.fit_to_exact_size(egui::vec2(16.0, 16.0)));
                                    } else {
                                        ui.label("");
                                    }
                                }
                            }
                            egui::ComboBox::from_id_salt(("menu icon", item))
                                .width(180.0)
                                .selected_text(
                                    current
                                        .clone()
                                        .unwrap_or_else(|| crate::lang::tr("Style default")),
                                )
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(
                                            current.is_none(),
                                            crate::lang::tr("Style default"),
                                        )
                                        .clicked()
                                    {
                                        self.settings.menu_icons.remove(item);
                                        changed = true;
                                    }
                                    for name in &icons {
                                        let on = current.as_deref() == Some(name.as_str());
                                        if ui.selectable_label(on, name).clicked() {
                                            self.settings
                                                .menu_icons
                                                .insert(item.to_string(), name.clone());
                                            changed = true;
                                        }
                                    }
                                });
                            ui.end_row();
                        }
                    });
            });
        if ui
            .button(crate::lang::tr("Reset all to the style"))
            .clicked()
        {
            self.settings.menu_icons.clear();
            changed = true;
        }
        if changed {
            self.save_settings();
        }
        ui.add_space(6.0);
        card_end(card, outer);
        let mut card = card_begin(outer, "Imported icons");
        let ui = &mut card.content_ui;
        if icons.is_empty() {
            helper(ui, crate::lang::tr("No imported icons yet."));
        }
        let mut remove = None;
        egui::Grid::new("imported icons")
            .num_columns(3)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                for name in &icons {
                    crate::icons::image(ui, &dir, name, 28.0);
                    ui.label(name);
                    if ui.button(crate::lang::tr("Remove")).clicked() {
                        remove = Some(name.clone());
                    }
                    ui.end_row();
                }
            });
        if let Some(name) = remove {
            crate::icons::remove(&dir, &name);
            // A group that used it goes back to the default.
            self.store
                .icons
                .retain(|_, look| look.as_str() != format!("img:{name}"));
            self.save();
            note = format!("Removed {name}.");
        }
        ui.data_mut(|d| {
            d.insert_temp(note_id, note);
            d.insert_temp(path_id, typed);
        });
        card_end(card, outer);
    }

    fn page_appearance(&mut self, ui: &mut egui::Ui, font_page: bool) {
        page_title(
            ui,
            &crate::lang::tr(if font_page {
                "Font and colors"
            } else {
                "Theme and colors"
            }),
        );
        let own = self.fonts_dir();
        self.fonts
            .get_or_insert_with(|| crate::fonts::SystemFonts::load(&own));
        let before = self.settings.clone();
        let dark = theme::is_dark(
            &self.settings.ui_theme,
            &theme::CustomColors {
                accent: self.settings.custom_accent.clone(),
                background: self.settings.custom_background.clone(),
                panel: self.settings.custom_panel.clone(),
                accent_override: self.settings.accent_override.clone(),
            },
        );
        let mut card = card_begin(
            ui,
            if font_page {
                "Appearance"
            } else {
                "Interface Theme"
            },
        );
        let outer = ui;
        let ui = &mut card.content_ui;
        egui::Grid::new("look")
            .num_columns(2)
            .min_col_width(190.0)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                if font_page {
                    ui.label(crate::lang::tr("Terminal font"));
                    let shown = |name: &str| {
                        if name.is_empty() {
                            crate::lang::tr("Built-in (Hack)")
                        } else {
                            name.to_string()
                        }
                    };
                    egui::ComboBox::from_id_salt("font")
                        .width(250.0)
                        .selected_text(shown(&self.settings.font))
                        .show_ui(ui, |ui| {
                            let names = self.fonts.iter().flat_map(|f| f.names().cloned());
                            for name in std::iter::once(String::new()).chain(names) {
                                let label = shown(&name);
                                ui.selectable_value(&mut self.settings.font, name, label);
                            }
                        });
                    ui.end_row();
                    ui.label("");
                    ui.horizontal(|ui| {
                        let note_id = ui.make_persistent_id("font note");
                        if ui
                            .button(crate::lang::tr("Import font…"))
                            .on_hover_text(crate::lang::tr(
                                "Copies a .ttf, .otf or .ttc file; it is offered above.",
                            ))
                            .clicked()
                            && let Some(file) = rfd::FileDialog::new()
                                .set_title(crate::lang::tr("Choose a font for the terminal"))
                                .add_filter(crate::lang::tr("Fonts"), &["ttf", "otf", "ttc"])
                                .pick_file()
                        {
                            let old: Vec<String> =
                                self.fonts.iter().flat_map(|f| f.names().cloned()).collect();
                            let note = match crate::fonts::SystemFonts::import(&own, &file) {
                                Ok(name) => {
                                    self.fonts = Some(crate::fonts::SystemFonts::load(&own));
                                    let new = self
                                        .fonts
                                        .iter()
                                        .flat_map(|f| f.names().cloned())
                                        .find(|n| !old.contains(n));
                                    match new {
                                        Some(family) => {
                                            self.settings.font = family.clone();
                                            format!("Imported {name}: {family}")
                                        }
                                        None => format!("Imported {name}."),
                                    }
                                }
                                Err(e) => format!("{e:#}"),
                            };
                            ui.data_mut(|d| d.insert_temp(note_id, note));
                        }
                        if let Some(note) = ui.data(|d| d.get_temp::<String>(note_id)) {
                            helper(ui, note);
                        }
                    });
                    ui.end_row();
                    ui.label(crate::lang::tr("Size"));
                    slider(
                        ui,
                        egui::Slider::new(&mut self.settings.font_size, 8.0..=32.0).step_by(1.0),
                    );
                    ui.end_row();
                }
                if !font_page {
                    ui.label(crate::lang::tr("Interface text"));
                    size_slider(ui, "ui size", &mut self.settings.ui_font_size)
                        .on_hover_text(crate::lang::tr("Menus, toolbar and dialogs"));
                    ui.end_row();
                }
                if font_page {
                    ui.label(crate::lang::tr("Opacity"));
                    slider(
                        ui,
                        egui::Slider::new(&mut self.settings.terminal_opacity, 20..=100)
                            .suffix(" %"),
                    )
                    .on_hover_text(crate::lang::tr(
                        "Below 100 % the terminal background lets the desktop show through. \
                     Needs a compositor (Windows has one; some Linux desktops do not).",
                    ));
                    ui.end_row();
                    ui.label(crate::lang::tr("Colors"));
                    egui::ComboBox::from_id_salt("scheme")
                        .width(250.0)
                        .selected_text(self.settings.scheme.as_str())
                        .show_ui(ui, |ui| {
                            for scheme in theme::all() {
                                ui.selectable_value(
                                    &mut self.settings.scheme,
                                    scheme.name.to_string(),
                                    scheme.name,
                                );
                            }
                        });
                    ui.end_row();
                }
            });
        if !font_page {
            self.theme_files(ui);
            self.look_section(ui);
            card_end(card, outer);
            let mut frame_card = card_begin(
                outer,
                if dark {
                    "Frame style (dark themes)"
                } else {
                    "Frame style (light themes)"
                },
            );
            self.look_frame(&mut frame_card.content_ui);
            card_end(frame_card, outer);
            return self.appearance_applied(outer.ctx(), &before);
        }
        ui.add_space(4.0);
        crate::options::widgets::switch(
            ui,
            &mut self.settings.highlight,
            crate::lang::tr("Color plain output with the colors above"),
        );
        helper(
            ui,
            crate::lang::tr(
                "For servers whose shell sends no colors: prompt, ls -l, errors, warnings, IP addresses and paths. Rows that the server colors itself and programs like vim stay as they are. One host can have its own choice in Session Properties > Appearance.",
            ),
        );
        self.term_type_card(ui);
        let scheme = theme::find(&self.settings.scheme);
        let size = self.settings.font_size;
        if font_page {
            egui::Frame::new()
                .fill(scheme.background)
                .corner_radius(6)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let text = |s: &str, c| RichText::new(s).monospace().size(size).color(c);
                    ui.label(text("user@server:~$ ls -l /var", scheme.foreground));
                    ui.horizontal(|ui| {
                        for (i, word) in ["red", "green", "yellow", "blue"].iter().enumerate() {
                            ui.label(text(word, scheme.ansi(i + 1)));
                        }
                    });
                });
        }
        card_end(card, outer);
        self.appearance_applied(outer.ctx(), &before);
    }

    /// Applies the font and the theme when the page changed them.
    fn appearance_applied(&mut self, ctx: &egui::Context, before: &crate::settings::Settings) {
        if self.settings.font != before.font {
            self.apply_font(ctx);
        }
        // A light theme brings its light terminal colours; leaving it takes
        // them away again.
        if self.settings.ui_theme != before.ui_theme {
            if let Some(scheme) = theme::light_scheme(&self.settings.ui_theme) {
                self.settings.scheme = scheme.into();
            } else if theme::light_scheme(&before.ui_theme) == Some(self.settings.scheme.as_str()) {
                self.settings.scheme = "xTemir".into();
            }
        }
        if self.settings.ui_theme != before.ui_theme
            || self.settings.custom_accent != before.custom_accent
            || self.settings.custom_background != before.custom_background
            || self.settings.custom_panel != before.custom_panel
            || self.settings.accent_override != before.accent_override
            || self.settings.frame_dark != before.frame_dark
            || self.settings.frame_light != before.frame_light
            || self.settings.widget_style != before.widget_style
            || self.settings.ui_font_size != before.ui_font_size
        {
            self.settings.dark_interface = theme::is_dark(
                &self.settings.ui_theme,
                &theme::CustomColors {
                    accent: self.settings.custom_accent.clone(),
                    background: self.settings.custom_background.clone(),
                    panel: self.settings.custom_panel.clone(),
                    accent_override: self.settings.accent_override.clone(),
                },
            );
            self.apply_theme(ctx);
        }
    }

    /// Theme, frame style and widget style of the interface; each change
    /// shows at once.
    fn look_section(&mut self, ui: &mut egui::Ui) {
        let hex_button = |ui: &mut egui::Ui, text: &mut String| {
            let mut c = crate::tabcolor::parse(text).unwrap_or(egui::Color32::GRAY);
            if ui.color_edit_button_srgba(&mut c).changed() {
                *text = crate::tabcolor::hex(c);
            }
        };
        egui::Grid::new("look theme")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Theme"));
                let name = theme::THEMES
                    .iter()
                    .find(|(k, _)| *k == self.settings.ui_theme)
                    .map_or("Dark", |(_, n)| *n);
                egui::ComboBox::from_id_salt("ui theme")
                    .width(200.0)
                    .selected_text(crate::lang::tr(name))
                    .show_ui(ui, |ui| {
                        for (key, name) in theme::THEMES {
                            ui.selectable_value(
                                &mut self.settings.ui_theme,
                                (*key).to_string(),
                                crate::lang::tr(name),
                            );
                        }
                    });
                ui.end_row();
                if self.settings.ui_theme == "custom" {
                    ui.label(crate::lang::tr("Accent color"));
                    hex_button(ui, &mut self.settings.custom_accent);
                    ui.end_row();
                    ui.label(crate::lang::tr("Background color"));
                    hex_button(ui, &mut self.settings.custom_background);
                    ui.end_row();
                    ui.label(crate::lang::tr("Panel color"));
                    hex_button(ui, &mut self.settings.custom_panel);
                    ui.end_row();
                } else {
                    ui.label(crate::lang::tr("Accent color"));
                    ui.horizontal(|ui| {
                        let own = theme::palette(
                            &self.settings.ui_theme,
                            &theme::CustomColors::default(),
                        )
                        .accent;
                        let current = crate::tabcolor::parse(&self.settings.accent_override);
                        if ui
                            .selectable_label(current.is_none(), crate::lang::tr("Theme default"))
                            .clicked()
                        {
                            self.settings.accent_override.clear();
                        }
                        for (hex, name) in theme::ACCENTS {
                            let c = crate::tabcolor::parse(hex).unwrap_or(own);
                            let (rect, resp) = ui
                                .allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
                            ui.painter().rect_filled(rect, 10.0, c);
                            if current == Some(c) {
                                ui.painter().circle_stroke(
                                    rect.center(),
                                    10.0,
                                    egui::Stroke::new(2.0, ui.visuals().strong_text_color()),
                                );
                            }
                            if resp.on_hover_text(crate::lang::tr(name)).clicked() {
                                self.settings.accent_override = (*hex).to_string();
                            }
                        }
                        let mut c = current.unwrap_or(own);
                        if ui.color_edit_button_srgba(&mut c).changed() {
                            self.settings.accent_override = crate::tabcolor::hex(c);
                        }
                    });
                    ui.end_row();
                }
                ui.label(crate::lang::tr("Widget style"));
                seg_group(ui, |ui| {
                    for (key, name) in theme::WIDGET_STYLES {
                        seg(
                            ui,
                            &mut self.settings.widget_style,
                            (*key).to_string(),
                            crate::lang::tr(name),
                        );
                    }
                });
                ui.end_row();
            });
    }

    /// The frame style card of the interface theme page.
    fn look_frame(&mut self, ui: &mut egui::Ui) {
        let hex_button = |ui: &mut egui::Ui, text: &mut String| {
            let mut c = crate::tabcolor::parse(text).unwrap_or(egui::Color32::GRAY);
            if ui.color_edit_button_srgba(&mut c).changed() {
                *text = crate::tabcolor::hex(c);
            }
        };
        let dark = theme::is_dark(
            &self.settings.ui_theme,
            &theme::CustomColors {
                accent: self.settings.custom_accent.clone(),
                background: self.settings.custom_background.clone(),
                panel: self.settings.custom_panel.clone(),
                accent_override: self.settings.accent_override.clone(),
            },
        );
        let look = if dark {
            &mut self.settings.frame_dark
        } else {
            &mut self.settings.frame_light
        };
        egui::Grid::new("look frame")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Style"));
                egui::ComboBox::from_id_salt("frame style")
                    .width(260.0)
                    .selected_text(format!(
                        "{}. {}",
                        look.style,
                        crate::lang::tr(
                            theme::FRAME_STYLES[usize::from(look.style.clamp(1, 5)) - 1]
                        )
                    ))
                    .show_ui(ui, |ui| {
                        for (i, name) in theme::FRAME_STYLES.iter().enumerate() {
                            ui.selectable_value(
                                &mut look.style,
                                i as u8 + 1,
                                format!("{}. {}", i + 1, crate::lang::tr(name)),
                            );
                        }
                    });
                ui.end_row();
                ui.label(crate::lang::tr("Thickness"));
                slider(
                    ui,
                    egui::Slider::new(&mut look.thickness, 0.0..=4.0).step_by(0.5),
                );
                ui.end_row();
                ui.label(crate::lang::tr("Corner radius"));
                slider(
                    ui,
                    egui::Slider::new(&mut look.radius, 0.0..=24.0).step_by(1.0),
                );
                ui.end_row();
                ui.label(crate::lang::tr("Color"));
                ui.horizontal(|ui| {
                    let mut auto = look.color.is_empty();
                    seg_group(ui, |ui| {
                        if seg(ui, &mut auto, true, crate::lang::tr("Automatic")).changed() {
                            look.color.clear();
                        }
                        if seg(ui, &mut auto, false, crate::lang::tr("Custom")).changed()
                            && look.color.is_empty()
                        {
                            look.color = "#3daee9".into();
                        }
                    });
                    if !look.color.is_empty() {
                        hex_button(ui, &mut look.color);
                    }
                });
                ui.end_row();
            });
        // A preview of the frame, on a card like the ones of the SFTP window.
        ui.add_space(6.0);
        let skin_fill = ui.visuals().window_fill;
        for active in [true, false] {
            theme::card(
                ui,
                Some(crate::theme::current().accent),
                skin_fill,
                active,
                egui::Margin::symmetric(10, 6),
                |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(if active {
                        crate::lang::tr("Active panel")
                    } else {
                        crate::lang::tr("Other panel")
                    });
                },
            );
            ui.add_space(4.0);
        }
    }

    fn page_layout(&mut self, ui: &mut egui::Ui) {
        use crate::settings::Side;
        page_title(ui, &crate::lang::tr("Tabs and panels"));
        let mut card = card_begin(ui, "Layout Positions");
        let outer = ui;
        let ui = &mut card.content_ui;
        row(ui, &crate::lang::tr("Tab bar"), |ui| {
            seg_group(ui, |ui| {
                for side in Side::ALL {
                    seg(
                        ui,
                        &mut self.settings.tab_bar,
                        side,
                        crate::lang::tr(side.name()),
                    );
                }
            });
        });
        helper(
            ui,
            crate::lang::tr(
                "Left and right show the tabs as a list; drag its edge to make it wider.",
            ),
        );
        row(ui, &crate::lang::tr("Session Manager"), |ui| {
            seg_group(ui, |ui| {
                seg(
                    ui,
                    &mut self.settings.manager_right,
                    false,
                    crate::lang::tr("Left"),
                );
                seg(
                    ui,
                    &mut self.settings.manager_right,
                    true,
                    crate::lang::tr("Right"),
                );
            });
        });
        switch(
            ui,
            &mut self.settings.sidebar_pinned,
            crate::lang::tr("Pin Session Manager"),
        );
        card_end(card, outer);
        let mut card = card_begin(outer, "Tabs");
        let ui = &mut card.content_ui;
        switch(
            ui,
            &mut self.settings.toolbar_labels,
            crate::lang::tr("Text beside the toolbar icons"),
        );
        switch(
            ui,
            &mut self.settings.toolbar_own_icons,
            crate::lang::tr("Toolbar uses the picked icon style (not thin outlines)"),
        );
        switch(
            ui,
            &mut self.settings.tab_icons,
            crate::lang::tr("Kind icon and number on tabs"),
        );
        row(ui, &crate::lang::tr("Tab size"), |ui| {
            let mut percent = (self.settings.tab_size * 100.0).round();
            ui.spacing_mut().slider_width = 260.0;
            if ui
                .add(
                    egui::Slider::new(&mut percent, 70.0..=180.0)
                        .suffix(" %")
                        .fixed_decimals(0),
                )
                .changed()
            {
                self.settings.tab_size = percent / 100.0;
            }
            if ui.small_button(crate::lang::tr("Reset")).clicked() {
                self.settings.tab_size = 1.0;
            }
        });
        {
            let (label, hint) = (
                "Tab color",
                "Tabs with no color of their own. Off keeps them plain.",
            );
            let text = &mut self.settings.tab_color;
            let mut on = crate::tabcolor::parse(text).is_some();
            let mut color = crate::tabcolor::parse(text).unwrap_or(crate::theme::current().accent);
            row(ui, &crate::lang::tr(label), |ui| {
                let was = on;
                switch(ui, &mut on, crate::lang::tr("Own"));
                let changed = ui.color_edit_button_srgba(&mut color).changed();
                if changed || on != was {
                    *text = if on {
                        crate::tabcolor::hex(color)
                    } else {
                        String::new()
                    };
                }
                helper(ui, crate::lang::tr(hint));
            });
        }
        card_end(card, outer);
    }

    /// The tab bar module: looks, and the colours file beside them.
    fn page_tabbar(&mut self, ui: &mut egui::Ui) {
        use crate::tabstyle::*;
        page_title(ui, &crate::lang::tr("Tab bar"));
        crate::menu::check(
            ui,
            &mut self.settings.tabbar.enabled,
            crate::lang::tr("Switch the tab bar module on (also in Plugins)"),
        );
        if !self.settings.tabbar.enabled {
            ui.weak(crate::lang::tr("Off: tabs have the plain look."));
            return;
        }
        ui.add_space(6.0);
        let outer = ui;
        let mut card = card_begin(outer, "Look");
        let ui = &mut card.content_ui;
        fn pick<T: Copy + PartialEq + 'static>(
            ui: &mut egui::Ui,
            label: &str,
            value: &mut T,
            all: &'static [T],
            name: fn(T) -> &'static str,
        ) {
            row(ui, &crate::lang::tr(label), |ui| {
                egui::ComboBox::from_id_salt(label)
                    .width(210.0)
                    .selected_text(crate::lang::tr(name(*value)))
                    .show_ui(ui, |ui| {
                        for v in all {
                            ui.selectable_value(value, *v, crate::lang::tr(name(*v)));
                        }
                    });
            });
        }
        let t = &mut self.settings.tabbar;
        pick(ui, "Style", &mut t.look, Look::ALL, Look::name);
        pick(ui, "Height", &mut t.height, Height::ALL, Height::name);
        pick(ui, "Protocol label", &mut t.proto, Proto::ALL, Proto::name);
        pick(ui, "PROD mark", &mut t.prod, Prod::ALL, Prod::name);
        pick(ui, "Close button", &mut t.close, Close::ALL, Close::name);
        pick(ui, "Tab width", &mut t.width, Width::ALL, Width::name);
        match t.width {
            Width::Fixed => {
                row(ui, &crate::lang::tr("Width"), |ui| {
                    ui.add(egui::Slider::new(&mut t.fixed_width, 100.0..=400.0).suffix(" px"));
                });
            }
            Width::Range => {
                row(ui, &crate::lang::tr("Minimum"), |ui| {
                    ui.add(egui::Slider::new(&mut t.min_width, 60.0..=300.0).suffix(" px"));
                });
                row(ui, &crate::lang::tr("Maximum"), |ui| {
                    ui.add(egui::Slider::new(&mut t.max_width, 120.0..=600.0).suffix(" px"));
                });
                t.max_width = t.max_width.max(t.min_width + 20.0);
            }
            Width::Auto => {}
        }
        switch(
            ui,
            &mut t.host_dot,
            crate::lang::tr("Status dot on tabs (a colour dot of the protocol replaces it)"),
        );
        {
            let mut own = crate::tabcolor::parse(&t.accent).is_some();
            let mut color = crate::tabcolor::parse(&t.accent)
                .unwrap_or(self.tab_theme.on(&theme::current()).accent);
            row(ui, &crate::lang::tr("Accent"), |ui| {
                let was = own;
                switch(ui, &mut own, crate::lang::tr("Own"));
                let changed = ui.color_edit_button_srgba(&mut color).changed();
                if changed || own != was {
                    t.accent = if own {
                        crate::tabcolor::hex(color)
                    } else {
                        String::new()
                    };
                }
                helper(ui, crate::lang::tr("Off: the accent of tabs_theme.toml"));
            });
        }
        if ui.small_button(crate::lang::tr("Reset the look")).clicked() {
            let enabled = t.enabled;
            *t = TabBarSettings::default();
            t.enabled = enabled;
        }
        card_end(card, outer);
        let mut card = card_begin(outer, "Colours (tabs_theme.toml)");
        let ui = &mut card.content_ui;
        helper(
            ui,
            crate::lang::tr(
                "The colours of the tabs are in their own file. Edit it in any editor, then press Reload.",
            ),
        );
        let file = theme_path(&self.path);
        helper(ui, file.display().to_string());
        ui.horizontal(|ui| {
            if ui.button(crate::lang::tr("Reload")).clicked() {
                self.reload_tab_theme();
            }
            if ui.button(crate::lang::tr("Open the file")).clicked() {
                if !file.exists() {
                    let _ = std::fs::write(&file, template());
                }
                let _ = crate::files::view::open_default(&file);
            }
            if ui.button(crate::lang::tr("Reset the colours")).clicked() {
                let _ = std::fs::write(&file, template());
                self.reload_tab_theme();
            }
        });
        if let Some(problem) = &self.tab_theme_problem {
            ui.colored_label(ui.visuals().error_fg_color, crate::lang::msg(problem));
        }
        card_end(card, outer);
    }

    /// The icon in the Windows tray (the choices only matter there).
    fn tray_row(&mut self, ui: &mut egui::Ui) {
        switch(
            ui,
            &mut self.settings.tray_minimize,
            crate::lang::tr("Minimize to the tray (the taskbar button goes away)"),
        );
        switch(
            ui,
            &mut self.settings.tray_close,
            crate::lang::tr("The close button hides the window in the tray"),
        );
        helper(
            ui,
            crate::lang::tr(
                "Connections keep running while the window is hidden. Click the tray icon to show it again; Quit in its menu really closes xTemir.",
            ),
        );
    }

    fn language_row(&mut self, ui: &mut egui::Ui) {
        let dir = crate::lang::dir_of(&self.path);
        let note_id = ui.make_persistent_id("language note");
        let languages = crate::lang::available(&dir);
        row(ui, &crate::lang::tr("Language"), |ui| {
            let shown = languages
                .iter()
                .find(|(code, _)| *code == self.settings.language)
                .map_or(self.settings.language.as_str(), |(_, name)| name.as_str());
            let mut chosen = None;
            egui::ComboBox::from_id_salt("language")
                .width(200.0)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (code, name) in &languages {
                        if ui
                            .selectable_label(*code == self.settings.language, name)
                            .clicked()
                        {
                            chosen = Some(code.clone());
                        }
                    }
                });
            if let Some(code) = chosen {
                let problem = crate::lang::select(&code, &dir);
                self.settings.language = code;
                ui.data_mut(|d| d.insert_temp(note_id, problem.unwrap_or_default()));
            }
        });
        path_field(
            ui,
            &crate::lang::tr("Language files path"),
            &dir.display().to_string(),
            &crate::lang::tr("Copy Path"),
        );
        ui.horizontal(|ui| {
            if ui
                .button(crate::lang::tr("New language file"))
                .on_hover_text(crate::lang::tr(
                    "Saves lang/new.toml with every text of the program; write the translations after the = signs, rename the file to a short code and choose it here.",
                ))
                .clicked()
            {
                let file = dir.join("new.toml");
                let note = if file.exists() {
                    format!("{} exists already.", file.display())
                } else if let Err(e) = std::fs::create_dir_all(&dir)
                    .and_then(|()| std::fs::write(&file, crate::lang::template()))
                {
                    format!("{e}")
                } else {
                    format!("Saved {}", file.display())
                };
                ui.data_mut(|d| d.insert_temp(note_id, note));
            }
            if ui.button(crate::lang::tr("Reload language")).clicked() {
                let problem = crate::lang::select(&self.settings.language, &dir);
                ui.data_mut(|d| d.insert_temp(note_id, problem.unwrap_or_default()));
            }
        });
        if let Some(note) = ui.data(|d| d.get_temp::<String>(note_id)) {
            helper(ui, note);
        }
    }

    /// Where the custom themes live, and the buttons to start and reload one.
    fn theme_files(&mut self, ui: &mut egui::Ui) {
        let dir = theme::dir_of(&self.path);
        let note_id = ui.make_persistent_id("theme note");
        ui.add_space(4.0);
        row(ui, &crate::lang::tr("Custom themes:"), |ui| {
            helper(ui, dir.display().to_string());
            if ui.small_button(crate::lang::tr("Copy path")).clicked() {
                ui.ctx().copy_text(dir.display().to_string());
            }
        });
        ui.horizontal(|ui| {
            if ui
                .button(crate::lang::tr("New theme file from these colors"))
                .on_hover_text(crate::lang::tr(
                    "Saves the colors shown below as a file you can edit.",
                ))
                .clicked()
            {
                let name = format!("My {}", self.settings.scheme);
                let file = dir.join(format!("{}.toml", name.replace(' ', "-").to_lowercase()));
                let text = theme::template(theme::find(&self.settings.scheme), &name);
                let note = if file.exists() {
                    format!("{} exists already.", file.display())
                } else if let Err(e) =
                    std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, text))
                {
                    format!("{e}")
                } else {
                    theme::load_custom(&dir);
                    format!("Saved {}", file.display())
                };
                ui.data_mut(|d| d.insert_temp(note_id, note));
            }
            if ui.button(crate::lang::tr("Reload themes")).clicked() {
                let problems = theme::load_custom(&dir);
                let note = if problems.is_empty() {
                    "Themes reloaded.".to_string()
                } else {
                    problems.join("  ")
                };
                ui.data_mut(|d| d.insert_temp(note_id, note));
            }
        });
        if let Some(note) = ui.data(|d| d.get_temp::<String>(note_id)) {
            helper(ui, note);
        }
    }

    fn page_files(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Files (SFTP)"));
        ui.label(crate::lang::tr(
            "Transfer behavior, the editor for server files, file conflicts and navigation of the SFTP window.",
        ));
        ui.add_space(6.0);
        let before = self.settings.clone();
        options_card(ui, "External Editor", |ui| {
            helper(
                ui,
                crate::lang::tr(
                    "Program that opens a file when you double-click it (or press F4) in the SFTP \
                 window, for example Notepad++. xTemir downloads the file to a private \
                 temporary folder, starts the program, and uploads the file again every \
                 time you save it. Leave empty to use the built-in editor.",
                ),
            );
            egui::Grid::new("files editor")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label(crate::lang::tr("Editor program"));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.sftp_editor)
                                .hint_text(r"C:\Program Files\Notepad++\notepad++.exe")
                                .desired_width(330.0),
                        );
                        if ui.button(crate::lang::tr("Browse…")).clicked()
                            && let Some(file) = rfd::FileDialog::new()
                                .set_title(crate::lang::tr("Choose the editor program"))
                                .pick_file()
                        {
                            self.settings.sftp_editor = file.display().to_string();
                        }
                    });
                    ui.end_row();
                    ui.label(crate::lang::tr("File types"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.sftp_editor_extensions)
                            .hint_text(crate::lang::tr("txt, conf, log, sh   (empty: every file)"))
                            .desired_width(330.0),
                    );
                    ui.end_row();
                    ui.label(crate::lang::tr("sftp-server (sudo)"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.sftp_server_path)
                            .hint_text(crate::lang::tr("empty: look in the usual places"))
                            .desired_width(330.0),
                    );
                    ui.end_row();
                });
            helper(
                ui,
                crate::lang::tr(
                    "\"Use sudo\" in the Remote menu (also offered when the server says permission \
                 denied) runs the file server of the remote side through sudo, as root. The \
                 path above is where that program is on the server; empty tries the usual ones.",
                ),
            );
        });
        options_card(ui, "File Transfers & Queues", |ui| {
            let names = [
                ("ask", "Prompt / Ask user"),
                ("skip", "Skip"),
                ("overwrite", "Overwrite"),
                ("resume", "Resume"),
                ("newer", "Overwrite if newer"),
            ];
            row(ui, &crate::lang::tr("When file already exists:"), |ui| {
                let shown = names
                    .iter()
                    .find(|(k, _)| *k == self.settings.sftp_exists)
                    .map_or("Prompt / Ask user", |(_, n)| *n);
                egui::ComboBox::from_id_salt("sftp exists")
                    .selected_text(crate::lang::tr(shown))
                    .show_ui(ui, |ui| {
                        for (key, name) in names {
                            ui.selectable_value(
                                &mut self.settings.sftp_exists,
                                key.to_string(),
                                crate::lang::tr(name),
                            );
                        }
                    });
            });
            helper(
                ui,
                crate::lang::tr(
                    "The answer for files of different size; the dialog still offers the others.",
                ),
            );
            switch(
                ui,
                &mut self.settings.sftp_skip_identical,
                crate::lang::tr("Skip identical files without asking"),
            );
            row(ui, &crate::lang::tr("Default transfer mode:"), |ui| {
                let modes = [
                    ("binary", "Binary"),
                    ("auto", "Auto (text files by their ending)"),
                    ("ascii", "ASCII (line ends are changed)"),
                ];
                let shown = modes
                    .iter()
                    .find(|(k, _)| *k == self.settings.sftp_mode)
                    .map_or("Binary", |(_, n)| *n);
                egui::ComboBox::from_id_salt("sftp mode")
                    .selected_text(crate::lang::tr(shown))
                    .show_ui(ui, |ui| {
                        for (key, name) in modes {
                            ui.selectable_value(
                                &mut self.settings.sftp_mode,
                                key.to_string(),
                                crate::lang::tr(name),
                            );
                        }
                    });
            });
            helper(
                ui,
                crate::lang::tr(
                    "Text mode: uploads send LF line ends, downloads on Windows get CR LF. Files \
                 that are not text must use Binary.",
                ),
            );
            switch(
                ui,
                &mut self.settings.sftp_mtime,
                crate::lang::tr("Preserve original timestamps and modified dates (mtime)"),
            );
            switch(
                ui,
                &mut self.settings.sftp_verify,
                crate::lang::tr(
                    "Verify file integrity (SHA-256) after transfer: reads the file back, slower",
                ),
            );
            row(
                ui,
                &crate::lang::tr("Global speed limit (KB/s, 0 = unlimited)"),
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.settings.sftp_limit_kbps)
                            .range(0..=1_000_000)
                            .speed(50.0),
                    );
                },
            );
            helper(
                ui,
                crate::lang::tr(
                    "Cut-off copies are always kept as .part files and can be resumed. The history \
                 of every file is in SFTP > Transfers and stays after closing.",
                ),
            );
        });
        options_card(ui, "Navigation & Behavior", |ui| {
            switch(
                ui,
                &mut self.settings.sftp_show_hidden,
                crate::lang::tr(
                    "Show hidden files and folders (dotfiles: .git, .env, .ssh, .config)",
                ),
            );
            switch(
                ui,
                &mut self.settings.sftp_confirm_delete,
                crate::lang::tr("Confirm before deleting files and directories"),
            );
            row(
                ui,
                &crate::lang::tr("Double-click action (server files):"),
                |ui| {
                    let actions = [("edit", "Edit"), ("view", "View"), ("download", "Download")];
                    let shown = actions
                        .iter()
                        .find(|(k, _)| *k == self.settings.sftp_dblclick)
                        .map_or("Edit", |(_, n)| *n);
                    egui::ComboBox::from_id_salt("sftp dblclick")
                        .selected_text(crate::lang::tr(shown))
                        .show_ui(ui, |ui| {
                            for (key, name) in actions {
                                ui.selectable_value(
                                    &mut self.settings.sftp_dblclick,
                                    key.to_string(),
                                    crate::lang::tr(name),
                                );
                            }
                        });
                },
            );
            row(
                ui,
                &crate::lang::tr("Exclude filter (inside folders):"),
                |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.sftp_exclude)
                            .hint_text(".git, node_modules, target, .DS_Store, *.tmp")
                            .desired_width(330.0),
                    );
                },
            );
            helper(
                ui,
                crate::lang::tr(
                    "Names left out when a folder is uploaded or downloaded; * and ? work. Files you choose yourself are always moved.",
                ),
            );
            ui.horizontal(|ui| {
                let count: usize = self.settings.sftp_bookmarks.values().map(Vec::len).sum();
                ui.label(format!("{count} {}", crate::lang::tr("bookmarks saved")));
                if ui
                    .add_enabled(
                        count > 0,
                        egui::Button::new(crate::lang::tr("Clear bookmarks")),
                    )
                    .clicked()
                {
                    self.settings.sftp_bookmarks.clear();
                }
            });
        });
        options_card(ui, "Storage & Temporary Files", |ui| {
            row(ui, &crate::lang::tr("Local temporary directory"), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.sftp_temp_dir)
                        .hint_text(std::env::temp_dir().display().to_string())
                        .desired_width(300.0),
                );
                if ui.button(crate::lang::tr("Browse…")).clicked()
                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                {
                    self.settings.sftp_temp_dir = dir.display().to_string();
                }
            });
            helper(
                ui,
                crate::lang::tr(
                    "Files opened from the server are kept here while they are open, and removed \
                 when the window closes.",
                ),
            );
        });
        if self.settings != before {
            self.save_settings();
        }
    }

    fn page_ciphers(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Ciphers"));
        let before = self.settings.clone();
        let mut changed = false;
        changed |= switch(
            ui,
            &mut self.settings.cipher_custom,
            crate::lang::tr("Use my own cipher order (all sessions)"),
        )
        .changed();
        helper(
            ui,
            crate::lang::tr(
                "The first one that the server supports is used. A session's own cipher \
             choice (Session Properties) overrides this list. Off: OpenSSH decides.",
            ),
        );
        if self.settings.cipher_custom {
            let mut order: Vec<String> = self.settings.cipher_order.clone();
            for c in crate::ssh::CIPHERS.iter().filter(|c| !c.0.is_empty()) {
                if !order.iter().any(|k| k == c.0) {
                    order.push(c.0.to_string());
                }
            }
            order.retain(|k| crate::ssh::cipher_list(k).is_some());
            let mut swap = None;
            let last = order.len().saturating_sub(1);
            for (n, key) in order.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mut on = !self.settings.cipher_off.contains(key);
                    if ui
                        .checkbox(&mut on, crate::ssh::cipher_label(key))
                        .changed()
                    {
                        self.settings.cipher_off.retain(|k| k != key);
                        if !on {
                            self.settings.cipher_off.push(key.clone());
                        }
                        changed = true;
                    }
                    if ui.add_enabled(n > 0, egui::Button::new("▲")).clicked() {
                        swap = Some((n, n - 1));
                    }
                    if ui.add_enabled(n < last, egui::Button::new("▼")).clicked() {
                        swap = Some((n, n + 1));
                    }
                });
            }
            if let Some((a, b)) = swap {
                order.swap(a, b);
                changed = true;
            }
            self.settings.cipher_order = order;
            helper(
                ui,
                crate::lang::tr(
                    "AES-GCM is fastest with hardware AES, ChaCha20 on devices without it, \
                 AES-CTR is for old servers.",
                ),
            );
        }
        let _ = changed;
        if self.settings != before {
            self.save_settings();
        }
    }

    fn quick_history_card(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;

        changed |= switch(
            ui,
            &mut self.settings.quick_history_on,
            crate::lang::tr("Remember the last 50 Quick Connect targets"),
        )
        .changed();
        changed |= switch(
            ui,
            &mut self.settings.quick_history_group,
            crate::lang::tr("Also save each target as a session in the History group"),
        )
        .changed();
        ui.horizontal(|ui| {
            ui.label(format!(
                "{} {}",
                self.settings.quick_history.len(),
                crate::lang::tr("saved")
            ));
            if ui.small_button(crate::lang::tr("Clear history")).clicked() {
                self.settings.quick_history.clear();
                changed = true;
            }
        });
        helper(
            ui,
            crate::lang::tr(
                "The History group holds only host, port and user, never passwords; delete sessions there any time. The list is part of the settings export.",
            ),
        );
        if changed {
            self.save_settings();
        }
    }

    fn term_type_card(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;

        row(ui, &crate::lang::tr("Terminal type (TERM)"), |ui| {
            egui::ComboBox::from_id_salt("term_type")
                .selected_text(self.settings.term_type.clone())
                .show_ui(ui, |ui| {
                    for t in [
                        "xterm-256color",
                        "xterm",
                        "xterm-color",
                        "screen-256color",
                        "tmux-256color",
                        "linux",
                        "vt220",
                        "vt100",
                        "ansi",
                    ] {
                        changed |= ui
                            .selectable_value(&mut self.settings.term_type, t.to_string(), t)
                            .changed();
                    }
                });
            changed |= ui
                .add(egui::TextEdit::singleline(&mut self.settings.term_type).desired_width(140.0))
                .changed();
        });
        helper(
            ui,
            crate::lang::tr(
                "Applies to new tabs. Old switches and routers may need vt100 or xterm. Use a \
             name the server knows.",
            ),
        );
        if changed {
            self.save_settings();
        }
    }

    fn known_hosts_card(&mut self, ui: &mut egui::Ui) {
        path_field(
            ui,
            &crate::lang::tr("File"),
            &crate::ssh::known_hosts_path(),
            &crate::lang::tr("Copy path"),
        );
        helper(
            ui,
            crate::lang::tr(
                "OpenSSH keeps the keys of the servers you trusted here. If a server was \
             reinstalled, remove its line (ssh-keygen -R <host>). A session can use \
             another file: Extra SSH options > UserKnownHostsFile=...",
            ),
        );
    }

    fn page_ssh(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("SSH2 Options"));
        let mut card = card_begin(ui, "SSH2 Options & Keep-Alive");
        let outer = ui;
        let ui = &mut card.content_ui;
        let changed = switch(
            ui,
            &mut self.settings.legacy_ssh,
            crate::lang::tr("Connect to old SSH servers (all sessions)"),
        )
        .changed();
        ui.add_space(4.0);
        helper(
            ui,
            crate::lang::tr(
                "Adds old key exchange (diffie-hellman-group1/14/exchange-sha1), CBC and 3DES \
             ciphers, ssh-rsa and ssh-dss host keys and hmac-sha1/md5. They stay behind \
             the modern ones and are less secure: use it for old switches, routers and \
             servers.",
            ),
        );
        helper(
            ui,
            crate::lang::tr("A single session can also enable this in its properties."),
        );
        helper(
            ui,
            crate::lang::tr("SSH protocol 1 is not supported by OpenSSH any more."),
        );
        ui.add_space(10.0);
        let mut changed = changed;
        row(ui, &crate::lang::tr("User name when none is given"), |ui| {
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut self.settings.default_user)
                        .desired_width(160.0),
                )
                .changed();
        });
        helper(
            ui,
            crate::lang::tr(
                "Used by sessions with an empty user name (and a KeePass entry without one) and by \
             Quick Connect targets without user@. Empty: the user of this computer.",
            ),
        );
        ui.add_space(10.0);
        row(ui, &crate::lang::tr("Send a keep-alive every"), |ui| {
            changed |= ui
                .add(
                    egui::DragValue::new(&mut self.settings.keepalive)
                        .range(0..=600)
                        .suffix(" s"),
                )
                .changed();
            ui.label(crate::lang::tr("(0 = off)"));
        });
        if ui
            .button(crate::lang::tr("Reset to default (30 s)"))
            .clicked()
        {
            self.settings.keepalive = 30;
            changed = true;
        }
        helper(
            ui,
            crate::lang::tr(
                "Firewalls and bank networks drop idle connections. A probe now and then keeps \
             them open, and ends a dead one after four missed probes.",
            ),
        );
        changed |= switch(
            ui,
            &mut self.settings.auto_reconnect,
            crate::lang::tr("Connect again when a connection that worked is lost"),
        )
        .changed();
        helper(
            ui,
            crate::lang::tr(
                "Up to 5 tries, 5 seconds apart, for tabs that were connected for at least 20 \
             seconds. A login script runs again. For a shell that survives a lost \
             connection, run tmux or screen on the server.",
            ),
        );
        card_end(card, outer);
        let mut card = card_begin(outer, "Anti-Idle");
        let ui = &mut card.content_ui;
        helper(
            ui,
            crate::lang::tr(
                "For servers and gateways that close a quiet session (for example a PAM \
             gateway's session timeout). Switch it on per session, in its properties. \
             Check that your organisation allows it.",
            ),
        );
        changed |= row(ui, &crate::lang::tr("Send after"), |ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - 150.0).clamp(160.0, 420.0);
            ui.add(
                egui::Slider::new(&mut self.settings.anti_idle_secs, 10..=900)
                    .clamping(egui::SliderClamping::Never)
                    .custom_formatter(|n, _| crate::lang::msg(&format!("{n} s quiet")))
                    .custom_parser(|text| {
                        text.trim()
                            .trim_end_matches("quiet")
                            .trim()
                            .trim_end_matches('s')
                            .trim()
                            .parse::<f64>()
                            .ok()
                    }),
            )
            .on_hover_text(crate::lang::tr(
                "Quiet means nothing was typed or sent in the tab.",
            ))
            .changed()
        });
        row(ui, &crate::lang::tr("Send"), |ui| {
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut self.settings.anti_idle_text)
                        .desired_width(160.0),
                )
                .on_hover_text(crate::lang::tr(
                    "\\0 is an invisible NUL character. Also: \\e \\r \\n \\b \\t \\xNN",
                ))
                .changed();
            if ui.button(crate::lang::tr("Default")).clicked() {
                self.settings.anti_idle_text = "\\0".into();
                changed = true;
            }
        });
        card_end(card, outer);
        if changed {
            self.save_settings();
        }
    }

    fn page_proxies(
        &mut self,
        ui: &mut egui::Ui,
        edit: &mut Option<ProxyEdit>,
        selected: &mut Option<usize>,
    ) {
        page_title(ui, &crate::lang::tr("Proxies"));
        ui.label(crate::lang::tr(
            "A session can connect through a proxy server: choose it in the session \
             properties. HTTP (CONNECT), SOCKS 5 and SOCKS 4/4a are supported.",
        ));
        ui.add_space(6.0);
        if let Some(form) = edit {
            if !self.proxy_form(ui, form) {
                *edit = None;
            }
            return;
        }
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_height(120.0);
            ui.set_width(ui.available_width());
            if self.settings.proxies.is_empty() {
                helper(ui, crate::lang::tr("No proxies yet."));
            }
            egui::Grid::new("proxy list")
                .num_columns(3)
                .striped(true)
                .spacing([14.0, 4.0])
                .show(ui, |ui| {
                    if !self.settings.proxies.is_empty() {
                        helper(ui, crate::lang::tr("Name"));
                        helper(ui, crate::lang::tr("Type"));
                        helper(ui, crate::lang::tr("Server"));
                        ui.end_row();
                    }
                    for (i, proxy) in self.settings.proxies.iter().enumerate() {
                        if ui
                            .selectable_label(*selected == Some(i), &proxy.name)
                            .clicked()
                        {
                            *selected = Some(i);
                        }
                        ui.label(proxy.kinds_label());
                        ui.label(format!("{}:{}", proxy.host, proxy.port));
                        ui.end_row();
                    }
                });
        });
        ui.horizontal(|ui| {
            if ui.button(crate::lang::tr("Add…")).clicked() {
                *edit = Some(ProxyEdit {
                    index: None,
                    draft: Proxy::default(),
                    port: Proxy::default().port.to_string(),
                    search: String::new(),
                    error: String::new(),
                });
            }
            let current = selected.filter(|&i| i < self.settings.proxies.len());
            if ui
                .add_enabled(
                    current.is_some(),
                    egui::Button::new(crate::lang::tr("Edit…")),
                )
                .clicked()
                && let Some(i) = current
            {
                let draft = self.settings.proxies[i].clone();
                *edit = Some(ProxyEdit {
                    index: Some(i),
                    port: draft.port.to_string(),
                    draft,
                    search: String::new(),
                    error: String::new(),
                });
            }
            if ui
                .add_enabled(
                    current.is_some(),
                    egui::Button::new(crate::lang::tr("Delete")),
                )
                .clicked()
                && let Some(i) = current
            {
                let gone = self.settings.proxies.remove(i).name;
                // Sessions must not keep pointing at a proxy that is gone.
                for session in &mut self.store.sessions {
                    if session.proxy == gone {
                        session.proxy.clear();
                    }
                }
                self.save();
                self.save_settings();
                *selected = None;
            }
        });
    }

    /// The form of one proxy. Returns false when it is finished.
    fn proxy_form(&mut self, ui: &mut egui::Ui, form: &mut ProxyEdit) -> bool {
        let keep = true;
        egui::Grid::new("proxy form")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Name"));
                ui.add(egui::TextEdit::singleline(&mut form.draft.name).desired_width(280.0));
                ui.end_row();
                ui.label(crate::lang::tr("Type"));
                ui.vertical(|ui| {
                    let mut chosen = form.draft.kinds();
                    let before = chosen.clone();
                    for kind in ProxyKind::ALL {
                        let mut on = chosen.contains(&kind);
                        if switch(ui, &mut on, kind.label()).changed() {
                            if on {
                                chosen.push(kind);
                            } else if chosen.len() > 1 {
                                chosen.retain(|k| *k != kind);
                            }
                        }
                    }
                    if chosen != before {
                        form.draft.set_kinds(&chosen);
                        if matches!(form.port.as_str(), "8080" | "1080") {
                            form.port = form.draft.kind.default_port().to_string();
                        }
                    }
                    helper(
                        ui,
                        crate::lang::tr("With several types, they are tried one after another."),
                    );
                });
                ui.end_row();
                ui.label(crate::lang::tr("Host"));
                ui.add(egui::TextEdit::singleline(&mut form.draft.host).desired_width(280.0));
                ui.end_row();
                ui.label(crate::lang::tr("Port"));
                ui.add(egui::TextEdit::singleline(&mut form.port).desired_width(80.0));
                ui.end_row();
                ui.label(crate::lang::tr("User"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.draft.user)
                        .hint_text(crate::lang::tr("none"))
                        .desired_width(280.0),
                );
                ui.end_row();
            });
        if !form.draft.user.is_empty() {
            self.proxy_password_picker(ui, form);
        }
        keep
    }

    /// Checks the proxy form and saves it. True when it is saved.
    fn proxy_save(&mut self, form: &mut ProxyEdit) -> bool {
        let mut done = false;
        form.error.clear();
        let mut draft = form.draft.clone();
        draft.name = draft.name.trim().to_string();
        draft.host = draft.host.trim().to_string();
        draft.user = draft.user.trim().to_string();
        if draft.user.is_empty() {
            draft.keepass_entry.clear();
        }
        let taken = self
            .settings
            .proxies
            .iter()
            .enumerate()
            .any(|(i, p)| p.name == draft.name && Some(i) != form.index);
        match form.port.trim().parse::<u16>() {
            _ if draft.name.is_empty() => form.error = "Enter a name.".into(),
            _ if taken => form.error = "A proxy with this name exists.".into(),
            Ok(port) if port > 0 => {
                draft.port = port;
                match crate::proxy::command(&draft) {
                    Ok(_) => {
                        match form.index {
                            Some(i) if i < self.settings.proxies.len() => {
                                let old = self.settings.proxies[i].name.clone();
                                for s in &mut self.store.sessions {
                                    if s.proxy == old {
                                        s.proxy.clone_from(&draft.name);
                                    }
                                }
                                self.save();
                                self.settings.proxies[i] = draft;
                            }
                            _ => self.settings.proxies.push(draft),
                        }
                        self.save_settings();
                        done = true;
                    }
                    Err(e) => form.error = format!("{e:#}"),
                }
            }
            _ => form.error = "Port must be 1-65535".into(),
        }
        done
    }

    fn proxy_password_picker(&mut self, ui: &mut egui::Ui, form: &mut ProxyEdit) {
        let Some(keepass) = &self.keepass else {
            helper(
                ui,
                crate::lang::tr(
                    "To use a saved password for the proxy, unlock the KeePass database \
                 (Credentials). Otherwise xTemir cannot supply it.",
                ),
            );
            return;
        };
        let entries = keepass.entries();
        let describe = |title: &str, user: &str| {
            if user.is_empty() {
                title.to_string()
            } else {
                format!("{title} ({user})")
            }
        };
        let current = entries
            .iter()
            .find(|e| e.id == form.draft.keepass_entry)
            .map(|e| describe(&e.title, &e.user))
            .unwrap_or_else(|| crate::lang::tr("None").to_string());
        egui::Grid::new("proxy password")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Find"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.search)
                        .hint_text(crate::lang::tr("narrows the list below"))
                        .desired_width(280.0),
                );
                ui.end_row();
                ui.label(crate::lang::tr("Password"));
                egui::ComboBox::from_id_salt("proxy entry")
                    .width(280.0)
                    .truncate()
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut form.draft.keepass_entry,
                            String::new(),
                            crate::lang::tr("None"),
                        );
                        let wanted = form.search.to_lowercase();
                        for entry in &entries {
                            let text = describe(&entry.title, &entry.user);
                            if entry.matches(&wanted) {
                                ui.selectable_value(
                                    &mut form.draft.keepass_entry,
                                    entry.id.clone(),
                                    text,
                                );
                            }
                        }
                    });
                ui.end_row();
            });
        helper(
            ui,
            crate::lang::tr("The proxy password is taken from this KeePass entry."),
        );
    }

    /// The gateway plugins that are installed and switched on.
    fn gateway_plugins(&self) -> Vec<&crate::plugin::Plugin> {
        self.plugins
            .iter()
            .filter(|p| {
                p.is_gateway() && self.settings.plugins_enabled.contains(&p.manifest.protocol)
            })
            .collect()
    }

    /// The name of the gateway page in the tree; none without a gateway plugin.
    fn gateway_label(&self) -> Option<String> {
        match self.gateway_plugins().as_slice() {
            [] => None,
            [one] => Some(one.label().to_string()),
            _ => Some("Gateways".to_string()),
        }
    }

    fn page_gateways(
        &mut self,
        ui: &mut egui::Ui,
        edit: &mut Option<GatewayEdit>,
        selected: &mut Option<usize>,
    ) {
        let title = self.gateway_label().unwrap_or_else(|| "Gateways".into());
        page_title(ui, &title);
        let plugins: Vec<(String, String)> = self
            .gateway_plugins()
            .iter()
            .map(|p| (p.manifest.protocol.clone(), p.label().to_string()))
            .collect();
        if plugins.is_empty() {
            ui.label(crate::lang::tr(
                "No gateway plugin is installed and switched on (Options > Plugins).",
            ));
            return;
        }
        ui.label(crate::lang::tr(
            "A gateway is a bastion server that you log in to first. A session goes \
             through it when you choose it in the session properties. The login is kept \
             in KeePass: change the password there once and all sessions follow.",
        ));
        ui.add_space(6.0);
        if let Some(form) = edit {
            if !self.gateway_form(ui, form, &plugins) {
                *edit = None;
            }
            return;
        }
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_height(120.0);
            ui.set_width(ui.available_width());
            if self.settings.gateways.is_empty() {
                helper(ui, crate::lang::tr("No servers yet."));
            }
            egui::Grid::new("gateway list")
                .num_columns(3)
                .striped(true)
                .spacing([14.0, 4.0])
                .show(ui, |ui| {
                    if !self.settings.gateways.is_empty() {
                        helper(ui, crate::lang::tr("Name"));
                        helper(ui, crate::lang::tr("Type"));
                        helper(ui, crate::lang::tr("Server"));
                        ui.end_row();
                    }
                    for (i, gateway) in self.settings.gateways.iter().enumerate() {
                        if ui
                            .selectable_label(*selected == Some(i), &gateway.name)
                            .clicked()
                        {
                            *selected = Some(i);
                        }
                        let kind = plugins
                            .iter()
                            .find(|(id, _)| *id == gateway.plugin)
                            .map_or(gateway.plugin.as_str(), |(_, l)| l.as_str());
                        ui.label(kind);
                        ui.label(format!("{}:{}", gateway.host, gateway.port));
                        ui.end_row();
                    }
                });
        });
        let note_id = egui::Id::unique("gateway restore note");
        ui.horizontal(|ui| {
            if let Some(old) = crate::oldimport::old_dir(&self.path)
                && ui
                    .button(crate::lang::tr("Restore from old tabterm"))
                    .clicked()
            {
                let note = self.restore_servers_from(&old.join("settings.json"));
                ui.data_mut(|d| d.insert_temp(note_id, note));
            }
            if ui.button(crate::lang::tr("Add…")).clicked() {
                let draft = Gateway {
                    plugin: plugins[0].0.clone(),
                    ..Gateway::default()
                };
                *edit = Some(GatewayEdit {
                    index: None,
                    port: draft.port.to_string(),
                    sftp_port: draft.sftp_port.to_string(),
                    draft,
                    password: Zeroizing::default(),
                    otp_key: Zeroizing::default(),
                    search: String::new(),
                    error: String::new(),
                });
            }
            let current = selected.filter(|&i| i < self.settings.gateways.len());
            if ui
                .add_enabled(
                    current.is_some(),
                    egui::Button::new(crate::lang::tr("Edit…")),
                )
                .clicked()
                && let Some(i) = current
            {
                let draft = self.settings.gateways[i].clone();
                *edit = Some(GatewayEdit {
                    index: Some(i),
                    port: draft.port.to_string(),
                    sftp_port: draft.sftp_port.to_string(),
                    draft,
                    password: Zeroizing::default(),
                    otp_key: Zeroizing::default(),
                    search: String::new(),
                    error: String::new(),
                });
            }
            if ui
                .add_enabled(
                    current.is_some(),
                    egui::Button::new(crate::lang::tr("Delete")),
                )
                .clicked()
                && let Some(i) = current
            {
                let gone = self.settings.gateways.remove(i).name;
                // Sessions must not go on to connect to a gateway that is gone.
                for session in &mut self.store.sessions {
                    if session.gateway == gone {
                        session.gateway.clear();
                    }
                }
                self.save();
                self.save_settings();
                *selected = None;
            }
        });
        if let Some(note) = ui.data(|d| d.get_temp::<String>(note_id)) {
            helper(ui, note);
        }
    }

    /// Adds the gateways and proxies of an old settings file that are missing
    /// here (nothing is removed or replaced). Says what happened.
    fn restore_servers_from(&mut self, old: &std::path::Path) -> String {
        if !old.is_file() {
            return format!("No settings file at {}.", old.display());
        }
        let old = crate::settings::Settings::load(old);
        let added = crate::recover::merge_settings(&old, &mut self.settings);
        if added > 0 {
            self.save_settings();
        }
        format!("Added {added} gateway(s) and proxy(ies) from the old settings.")
    }

    /// The form of one gateway. Returns false when it is finished.
    fn gateway_form(
        &mut self,
        ui: &mut egui::Ui,
        form: &mut GatewayEdit,
        plugins: &[(String, String)],
    ) -> bool {
        let keep = true;
        egui::Grid::new("gateway form")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Name"));
                ui.add(egui::TextEdit::singleline(&mut form.draft.name).desired_width(280.0));
                ui.end_row();
                if plugins.len() > 1 {
                    ui.label(crate::lang::tr("Type"));
                    let shown = plugins
                        .iter()
                        .find(|(id, _)| *id == form.draft.plugin)
                        .map_or("", |(_, l)| l.as_str());
                    egui::ComboBox::from_id_salt("gateway type")
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for (id, label) in plugins {
                                ui.selectable_value(&mut form.draft.plugin, id.clone(), label);
                            }
                        });
                    ui.end_row();
                }
                ui.label(crate::lang::tr("Address"));
                ui.add(egui::TextEdit::singleline(&mut form.draft.host).desired_width(280.0));
                ui.end_row();
                ui.label(crate::lang::tr("Port"));
                ui.add(egui::TextEdit::singleline(&mut form.port).desired_width(80.0));
                ui.end_row();
                ui.label(crate::lang::tr("Login"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.draft.user)
                        .hint_text(crate::lang::tr("or the user of the KeePass entry"))
                        .desired_width(280.0),
                );
                ui.end_row();
            });
        match &self.keepass {
            None => {
                helper(
                    ui,
                    crate::lang::tr(
                        "Unlock the KeePass database (Options > KeePass) to choose or save the \
                     password of this server.",
                    ),
                );
            }
            Some(keepass) => {
                let entries = keepass.entries();
                let writable = keepass.writable();
                egui::Grid::new("gateway password")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(crate::lang::tr("Find"));
                        ui.add(
                            egui::TextEdit::singleline(&mut form.search)
                                .hint_text(crate::lang::tr("narrows the lists"))
                                .desired_width(280.0),
                        );
                        ui.end_row();
                        ui.label(crate::lang::tr("KeePass entry"));
                        entry_picker(
                            ui,
                            "gateway entry",
                            &entries,
                            &mut form.draft.keepass_entry,
                            &form.search,
                            "None",
                        );
                        ui.end_row();
                        ui.label(crate::lang::tr("Password"));
                        ui.add_enabled(
                            writable,
                            egui::TextEdit::singleline(&mut *form.password)
                                .password(true)
                                .hint_text(crate::lang::tr(
                                    if form.draft.keepass_entry.is_empty() {
                                        "type to save it"
                                    } else {
                                        "leave empty to keep it"
                                    },
                                ))
                                .desired_width(280.0),
                        );
                        ui.end_row();
                    });
            }
        }
        switch(
            ui,
            &mut form.draft.totp,
            crate::lang::tr("2FA: type the one-time code from the KeePass entry (TOTP)"),
        )
        .on_hover_text(crate::lang::tr(
            "Add the secret to the entry as a custom field named TimeOtp-Secret-Base32. \
             The server asks for a code at login; xTemir answers it.",
        ));
        if form.draft.totp {
            crate::dialogs::otp_key_ui(ui, &mut form.otp_key);
        }
        ui.add_space(6.0);
        crate::menu::title(ui, crate::lang::tr("Files (SFTP)"));
        helper(
            ui,
            "Files may use another address, port and login. Leave empty to use the \
             address and the entry above. In the login, {user} is the user of the \
             session and {target} its host.",
        );
        egui::Grid::new("gateway sftp")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Address"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.draft.sftp_host)
                        .hint_text(crate::lang::tr("same as above"))
                        .desired_width(280.0),
                );
                ui.end_row();
                ui.label(crate::lang::tr("Port"));
                ui.add(egui::TextEdit::singleline(&mut form.sftp_port).desired_width(80.0));
                ui.end_row();
                ui.label(crate::lang::tr("Login"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.draft.sftp_user)
                        .hint_text(crate::lang::tr("the user of the session"))
                        .desired_width(280.0),
                );
                ui.end_row();
                if let Some(keepass) = &self.keepass {
                    let entries = keepass.entries();
                    ui.label(crate::lang::tr("KeePass entry"));
                    entry_picker(
                        ui,
                        "gateway sftp entry",
                        &entries,
                        &mut form.draft.sftp_entry,
                        &form.search,
                        "Same as the server",
                    );
                    ui.end_row();
                }
            });
        keep
    }

    /// Checks the form, saves a new password into KeePass and the gateway into
    /// the settings. Leaves `form.error` empty when it worked.
    fn save_gateway(&mut self, form: &mut GatewayEdit) {
        form.error.clear();
        let mut draft = form.draft.clone();
        draft.name = draft.name.trim().to_string();
        draft.host = draft.host.trim().to_string();
        draft.user = draft.user.trim().to_string();
        draft.sftp_host = draft.sftp_host.trim().to_string();
        draft.sftp_user = draft.sftp_user.trim().to_string();
        let taken = self
            .settings
            .gateways
            .iter()
            .enumerate()
            .any(|(i, g)| g.name == draft.name && Some(i) != form.index);
        let ports = (
            form.port.trim().parse::<u16>(),
            form.sftp_port.trim().parse::<u16>(),
        );
        let problem = if draft.name.is_empty() {
            Some("Enter a name.".to_string())
        } else if taken {
            Some("A server with this name exists.".to_string())
        } else if draft.host.is_empty() {
            Some("Enter the address.".to_string())
        } else if crate::plugin::check_value("The address", &draft.host).is_err()
            || (!draft.sftp_host.is_empty()
                && crate::plugin::check_value("The files address", &draft.sftp_host).is_err())
        {
            Some("The address has characters that are not allowed.".to_string())
        } else if draft.user.chars().any(char::is_control)
            || draft.sftp_user.chars().any(char::is_control)
        {
            Some("The login has characters that are not allowed.".to_string())
        } else {
            match ports {
                (Ok(a), Ok(b)) if a > 0 && b > 0 => {
                    draft.port = a;
                    draft.sftp_port = b;
                    None
                }
                _ => Some("Ports must be 1-65535.".to_string()),
            }
        };
        if let Some(problem) = problem {
            form.error = problem;
            return;
        }
        if !form.password.is_empty() {
            let tag = self.settings.keepass_tag.trim().to_string();
            let Some(keepass) = self.keepass.as_mut() else {
                form.error = "Unlock the KeePass database to save the password.".into();
                return;
            };
            let url = format!("ssh://{}:{}", draft.host, draft.port);
            match keepass.store(
                &draft.keepass_entry,
                &draft.name,
                &draft.user,
                &url,
                &form.password,
                &tag,
                &self.settings.keepass_group,
            ) {
                Ok(id) => draft.keepass_entry = id,
                Err(e) => {
                    form.error = format!("{e:#}");
                    return;
                }
            }
            form.password = Zeroizing::default();
        }
        if let Err(e) = self.save_otp(&draft.keepass_entry, &form.otp_key) {
            form.error = format!("{e:#}");
            return;
        }
        form.otp_key = Zeroizing::default();
        match form.index {
            Some(i) if i < self.settings.gateways.len() => {
                let old = self.settings.gateways[i].name.clone();
                for s in &mut self.store.sessions {
                    if s.gateway == old {
                        s.gateway.clone_from(&draft.name);
                    }
                }
                self.save();
                self.settings.gateways[i] = draft;
            }
            _ => self.settings.gateways.push(draft),
        }
        self.save_settings();
    }

    fn page_updates(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Check for Updates"));
        options_card(ui, "Check for Updates", |ui| {
            if switch(
                ui,
                &mut self.settings.check_updates,
                crate::lang::tr("Look for a new version when xTemir starts"),
            )
            .changed()
            {
                self.save_settings();
            }
            let busy = self.update_busy();
            ui.horizontal(|ui| {
                helper(
                    ui,
                    format!(
                        "{}: {}",
                        crate::lang::tr("Current version"),
                        env!("CARGO_PKG_VERSION")
                    ),
                );
                ui.add_space(12.0);
                if ui
                    .add_enabled(!busy, egui::Button::new(crate::lang::tr("Check now")))
                    .clicked()
                {
                    self.start_update_check(ui.ctx());
                }
                if busy {
                    ui.spinner();
                }
            });
            let text = self.update_status();
            if !text.is_empty() {
                ui.label(crate::lang::msg(&text));
            }
            if let Some(release) = self.update_available.clone()
                && ui.link(crate::lang::tr("Open the download page")).clicked()
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(release.url));
            }
            helper(
                ui,
                crate::lang::tr(
                    "This asks github.com for the latest release and nothing else is sent. \
                     Nothing is downloaded or installed automatically.",
                ),
            );
        });
    }
}

/// Pages that are one card, and the card's title.
fn flat_card_title(page: Page) -> Option<&'static str> {
    Some(match page {
        Page::MasterPassword => "Master Password",
        Page::Lock => "Lock",
        Page::Logging => "Session Logging",
        Page::Command => "Command",
        Page::Scrolling => "Scrolling",
        Page::CopyPaste => "Copy & Paste",
        Page::Tools => "Key Generator",
        Page::Plugins => "Plugins",
        Page::Snippets => "Snippets",
        Page::Proxies => "Proxies",
        Page::SshCiphers => "Ciphers",
        Page::Credentials => "KeePass Database",
        _ => return None,
    })
}

#[cfg(test)]
mod gateway_guess_tests {
    use super::*;
    use crate::keystore::Found;

    fn entry(title: &str, url: &str) -> Found {
        Found {
            id: title.into(),
            title: title.into(),
            user: "u".into(),
            group: "Gateway".into(),
            url: url.into(),
            tags: vec![],
        }
    }

    #[test]
    fn a_missing_gateway_finds_its_keepass_entry() {
        let list = vec![
            entry("Other", "ssh://x:22"),
            entry("Gateway", "ssh://pam.example:2222"),
        ];
        let found = guess_gateway_entry(&list, "Gateway-and").unwrap();
        assert_eq!(found.id, "Gateway");
        assert_eq!(found.target(), Some(("pam.example".into(), 2222)));
        assert!(guess_gateway_entry(&list, "zzz").is_none());
        assert!(guess_gateway_entry(&list, "").is_none());
    }
}
