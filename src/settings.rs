//! Program settings, without secrets. Kept apart from the sessions so that
//! they apply before the master password is entered.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyKind {
    #[default]
    Http,
    Socks5,
    Socks4,
}

impl ProxyKind {
    pub const ALL: [Self; 3] = [Self::Http, Self::Socks5, Self::Socks4];

    pub fn label(self) -> &'static str {
        match self {
            Self::Http => "HTTP / HTTPS (CONNECT)",
            Self::Socks5 => "SOCKS 5",
            Self::Socks4 => "SOCKS 4/4a",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::Http => "HTTP/HTTPS",
            Self::Socks5 => "SOCKS5",
            Self::Socks4 => "SOCKS4",
        }
    }

    /// Word used on the helper's command line.
    pub fn word(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Socks5 => "socks5",
            Self::Socks4 => "socks4",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.word() == word)
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Http => 8080,
            Self::Socks5 | Self::Socks4 => 1080,
        }
    }
}

/// Where a snippet in the global list applies. Host snippets live in the
/// session instead, so this has no `Host`.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum SnippetScope {
    /// Every host.
    #[default]
    Global,
    /// Hosts in this group (and its subgroups).
    Group(String),
    /// Hosts that have this tag.
    Tag(String),
}

/// A saved command that can be sent to the active terminal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snippet {
    /// Stable id (empty in files written before ids existed).
    pub id: String,
    pub name: String,
    pub text: String,
    /// Press Enter after the text.
    pub enter: bool,
    /// Where it applies (global list only).
    pub scope: SnippetScope,
    /// Ask before sending.
    pub confirm: bool,
}

impl Default for Snippet {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            text: String::new(),
            enter: true,
            scope: SnippetScope::Global,
            confirm: false,
        }
    }
}

/// A gateway (a bastion with its own menu, from a gateway plugin) that
/// sessions can be reached through.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gateway {
    pub name: String,
    /// The `protocol` of the gateway plugin that knows its menu.
    pub plugin: String,
    pub host: String,
    pub port: u16,
    /// Empty: the user name of the KeePass entry.
    pub user: String,
    /// KeePass entry that holds the login (and the password) for the gateway.
    pub keepass_entry: String,
    /// Where files are fetched through the gateway; empty: same as `host`.
    pub sftp_host: String,
    pub sftp_port: u16,
    /// Login for files; `{user}` and `{target}` are filled in. Empty: the
    /// user of the session.
    pub sftp_user: String,
    /// Empty: the entry of the gateway.
    pub sftp_entry: String,
    /// The gateway asks for a one-time code: use the TOTP secret of the login entry.
    pub totp: bool,
}

impl Default for Gateway {
    fn default() -> Self {
        Self {
            name: String::new(),
            plugin: String::new(),
            host: String::new(),
            port: 22,
            user: String::new(),
            keepass_entry: String::new(),
            sftp_host: String::new(),
            sftp_port: 22,
            sftp_user: String::new(),
            sftp_entry: String::new(),
            totp: false,
        }
    }
}

/// A proxy server that sessions can go through.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Proxy {
    pub name: String,
    pub kind: ProxyKind,
    /// More ways to talk to the same proxy: they are tried one after another.
    pub more_kinds: Vec<ProxyKind>,
    pub host: String,
    pub port: u16,
    pub user: String,
    /// KeePass entry that holds the proxy password.
    pub keepass_entry: String,
}

impl Proxy {
    /// Every protocol to try, in order.
    pub fn kinds(&self) -> Vec<ProxyKind> {
        let mut out = vec![self.kind];
        for k in &self.more_kinds {
            if !out.contains(k) {
                out.push(*k);
            }
        }
        out
    }

    pub fn kinds_label(&self) -> String {
        self.kinds()
            .iter()
            .map(|k| k.short())
            .collect::<Vec<_>>()
            .join(" + ")
    }

    /// Sets the protocols from a selection (at least one stays).
    pub fn set_kinds(&mut self, chosen: &[ProxyKind]) {
        let chosen: Vec<ProxyKind> = ProxyKind::ALL
            .into_iter()
            .filter(|k| chosen.contains(k))
            .collect();
        if let Some((first, rest)) = chosen.split_first() {
            self.kind = *first;
            self.more_kinds = rest.to_vec();
        }
    }
}

impl Default for Proxy {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: ProxyKind::Http,
            more_kinds: Vec::new(),
            host: String::new(),
            port: 8080,
            user: String::new(),
            keepass_entry: String::new(),
        }
    }
}

/// A side of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Top, Side::Bottom, Side::Left, Side::Right];

    pub fn name(self) -> &'static str {
        match self {
            Side::Top => "Top",
            Side::Bottom => "Bottom",
            Side::Left => "Left",
            Side::Right => "Right",
        }
    }

    /// Left and right hold a list from top to bottom.
    pub fn is_vertical(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

/// How frames look (Options > Window > Frame style).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrameLook {
    /// 1..=5.
    pub style: u8,
    pub thickness: f32,
    pub radius: f32,
    /// `#rrggbb`, empty: automatic.
    pub color: String,
}

impl Default for FrameLook {
    fn default() -> Self {
        Self {
            style: 1,
            thickness: 1.0,
            radius: 6.0,
            color: String::new(),
        }
    }
}

/// One tag (PROD, TEST, ...) and how it is marked.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TagDef {
    pub name: String,
    /// `#rrggbb`.
    pub color: String,
    /// A warning bar above the terminal of a host with this tag.
    pub banner: bool,
    /// A coloured frame around the terminal.
    pub border: bool,
    /// Text of the bar; empty: the general text.
    pub banner_text: String,
    /// Font size of the tag label in points.
    pub font_size: u8,
    /// Fill behind the label, `#rrggbb`; empty is transparent.
    pub bg: String,
    /// Opacity of the label in percent.
    pub opacity: u8,
    /// Show this tag on tabs.
    pub on_tab: bool,
}

impl Default for TagDef {
    fn default() -> Self {
        Self {
            name: String::new(),
            color: "#6b8cd6".into(),
            banner: false,
            border: false,
            banner_text: String::new(),
            font_size: 11,
            bg: String::new(),
            opacity: 100,
            on_tab: true,
        }
    }
}

/// Hosts whose name or address matches `pattern` get `tag` by themselves.
#[derive(Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TagRule {
    pub pattern: String,
    pub tag: String,
}

/// Options > Window > Tags.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TagSettings {
    pub defs: Vec<TagDef>,
    pub rules: Vec<TagRule>,
    /// Tag labels in the Sessions panel.
    pub badge_in_tree: bool,
    /// Frame around the terminal of tags that ask for one.
    pub border_on_alert: bool,
    /// Typing in such a terminal needs one click on "Unlock" first.
    pub confirm_typing: bool,
    /// Every paste into such a terminal asks first.
    pub alert_paste: bool,
    /// Tag labels on the tabs, and their border.
    pub tab_show: bool,
    pub tab_border: bool,
    /// Tab tags: own size and opacity, border and fill colors (empty: the tag's own / transparent).
    pub tab_font_size: u8,
    pub tab_opacity: u8,
    pub tab_border_color: String,
    pub tab_bg: String,
    /// The warning bar: on, general text, and whether it names the host.
    pub banner_on: bool,
    pub banner_text: String,
    pub banner_show_host: bool,
}

impl Default for TagSettings {
    fn default() -> Self {
        let def = |name: &str, color: &str, alert: bool| TagDef {
            name: name.into(),
            color: color.into(),
            banner: alert,
            border: alert,
            banner_text: String::new(),
            ..TagDef::default()
        };
        Self {
            defs: vec![
                def("PROD", "#e5484d", true),
                def("TEST", "#e8a317", false),
                def("DEV", "#36b5a8", false),
            ],
            rules: Vec::new(),
            badge_in_tree: true,
            border_on_alert: true,
            confirm_typing: false,
            alert_paste: false,
            tab_show: true,
            tab_border: true,
            tab_font_size: 10,
            tab_opacity: 90,
            tab_border_color: String::new(),
            tab_bg: String::new(),
            banner_on: true,
            banner_text: "WARNING — PRODUCTION SERVER".into(),
            banner_show_host: true,
        }
    }
}

/// The Modern Hub module: on/off and what its tab shows.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HubSettings {
    /// The Hub module is on (toolbar button and tab).
    pub enabled: bool,
    /// The Hub opens as cards (true) or as rows. Replaced by `style`.
    pub default_grid: bool,
    /// Look: 0 tree + cards, 1 table, 2 filter chips + cards.
    pub style: u8,
    /// The narrowest a card may get, in points (more cards per row when smaller).
    pub card_min_width: f32,
    /// The Sessions panel stays open beside the Hub tab.
    pub panel_open: bool,
    /// Cards and rows show the `user@host:port` line.
    pub show_address: bool,
    /// Cards and rows show the group (folder) of a session.
    pub show_folder: bool,
    /// Cards and rows show the tags.
    pub show_tags: bool,
    /// The protocol badge (SSH, RDP, ...).
    pub show_badge: bool,
    /// The SFTP button of cards and rows.
    pub show_sftp: bool,
    /// The group tree at the left of the Hub.
    pub show_groups: bool,
}

impl Default for HubSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            default_grid: true,
            style: 1,
            card_min_width: 280.0,
            panel_open: false,
            show_address: true,
            show_folder: true,
            show_tags: true,
            show_badge: true,
            show_sftp: true,
            show_groups: true,
        }
    }
}

/// How the Sessions panel lists the hosts.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionsLook {
    /// How the hosts are listed: 0 tree of groups, 1 compact list, 2 table.
    pub view: u8,
    /// The look of the list, with any view: 0 classic, 1 cards, 2 explorer,
    /// 3 coloured groups.
    pub style: u8,
    /// The title, the search box and the two buttons at the top of the panel.
    pub show_top: bool,
    /// 0 compact, 1 normal, 2 roomy.
    pub density: u8,
    /// The row of tag filter chips.
    pub tag_row: bool,
    /// The host name at the right of a row.
    pub show_address: bool,
    /// The cipher chip of a connected host.
    pub show_cipher: bool,
    /// Red glow and frame on rows with the PROD tag.
    pub prod_highlight: bool,
    /// Tags after the name instead of before it.
    pub tag_after: bool,
    /// The number of hosts at the right of a group header.
    pub show_counts: bool,
    /// 0 name A-Z, 1 name Z-A, 2 by host address, 3 last connected,
    /// 4 PROD first, 5 as saved, 6 by group, 7 by protocol.
    pub sort: u8,
    /// 0 connect, 1 open SFTP, 2 properties.
    pub dblclick: u8,
    /// Connect / SFTP / Properties buttons while the pointer is on a row.
    pub hover_buttons: bool,
    /// The FAVORITES list above the groups.
    pub show_favorites: bool,
    /// The colour stripe of a host's own colour.
    pub color_stripe: bool,
    /// The panel starts folded to its rail.
    pub start_folded: bool,
    /// Width of the panel in points; `width_rev` makes the panel take a new one.
    pub width: f32,
    pub width_rev: u32,
    /// The number of hosts next to the title.
    pub show_total: bool,
    pub show_search: bool,
    /// The `+ Session` and `+ Group` buttons.
    pub show_quick: bool,
    /// 0 host only, 1 user@host, 2 user@host:port.
    pub ip_format: u8,
    /// Font size of the host text at the right of a row.
    pub host_font: f32,
    /// The status dot at the right edge instead of the left.
    pub dot_right: bool,
    /// The protocol / system icon in front of a name.
    pub show_os_icon: bool,
    /// Long names go on a second line instead of ending with "…".
    pub wrap_names: bool,
    pub guide_lines: bool,
    pub group_icons: bool,
    /// 0 the built-in icons, 1 the Tabler icons.
    pub icon_set: u8,
    /// Opening a group closes its neighbours.
    pub auto_collapse: bool,
    pub show_history: bool,
    pub history_max: u32,
    /// Which groups are closed is kept between runs.
    pub remember_open: bool,
    /// 0 as created, 1 A-Z, 2 by number of hosts.
    pub group_sort: u8,
    /// 0 only select, 1 open in the active tab.
    pub single_click: u8,
    pub confirm_prod: bool,
    pub drag_drop: bool,
    /// Tags at the right edge of a row, in one even column.
    pub tags_right: bool,
    /// Extra height above and below the text of a row.
    pub row_pad: f32,
    /// Space left and right of a row.
    pub row_margin: f32,
    /// Space between two rows.
    pub row_gap: f32,
    pub row_radius: f32,
    /// Own background of every row (RGBA).
    pub row_bg_on: bool,
    pub row_bg: [u8; 4],
    /// Own colour of PROD rows instead of the PROD tag colour.
    pub prod_color_on: bool,
    pub prod_color: [u8; 3],
    /// Added to the size of the icon in front of a name.
    pub icon_delta: f32,
    pub group_radius: f32,
    /// Group header style: 0 cards, 1 flat, 2 compact.
    pub group_style: u8,
    /// Fill, shine and colour bar behind a group header; off = none of them.
    pub group_bg: bool,
    /// How strongly a group header takes its colour (0..1).
    pub group_tint: f32,
    /// Icon of a new group, saved as `kind:<name> #rrggbb`; empty = by name.
    pub new_group_icon: String,
    /// The RECENT SESSIONS list at the bottom of the panel.
    pub show_recent: bool,
    pub recent_max: u32,
    /// The Import / Export / Manage bar at the bottom of the panel.
    pub show_footer: bool,
    /// The star of a favorite host on its row.
    pub show_star: bool,
    /// Size of the search box, the buttons and the bottom icons: 0 small, 1 medium, 2 large.
    pub controls_size: u8,
}

impl Default for SessionsLook {
    fn default() -> Self {
        Self {
            view: 0,
            style: 0,
            show_top: true,
            density: 1,
            tag_row: true,
            show_address: true,
            show_cipher: true,
            prod_highlight: true,
            tag_after: false,
            show_counts: true,
            sort: 0,
            dblclick: 0,
            hover_buttons: true,
            show_favorites: true,
            color_stripe: true,
            start_folded: false,
            width: 250.0,
            width_rev: 0,
            show_total: true,
            show_search: true,
            show_quick: true,
            ip_format: 0,
            host_font: 11.0,
            dot_right: false,
            show_os_icon: true,
            wrap_names: false,
            guide_lines: true,
            group_icons: true,
            icon_set: 0,
            auto_collapse: false,
            show_history: true,
            history_max: 20,
            remember_open: true,
            group_sort: 1,
            single_click: 0,
            confirm_prod: false,
            drag_drop: true,
            tags_right: true,
            row_pad: 0.0,
            row_margin: 0.0,
            row_gap: 0.0,
            row_radius: 6.0,
            row_bg_on: false,
            row_bg: [255, 255, 255, 10],
            prod_color_on: false,
            prod_color: [0xe5, 0x48, 0x4d],
            icon_delta: 0.0,
            group_radius: 7.0,
            group_style: 0,
            group_bg: true,
            group_tint: 0.18,
            new_group_icon: String::new(),
            show_recent: true,
            recent_max: 5,
            show_footer: true,
            show_star: true,
            controls_size: 1,
        }
    }
}

/// An ordered list of algorithms for one OpenSSH option.
#[derive(Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AlgoPref {
    pub custom: bool,
    pub order: Vec<String>,
    pub off: Vec<String>,
}

impl AlgoPref {
    /// `order` brought up to date with what `ssh` knows: gone names dropped,
    /// new ones added at the end.
    pub fn merged(&self, known: &[String]) -> Vec<String> {
        let mut out: Vec<String> = self
            .order
            .iter()
            .filter(|n| known.contains(n))
            .cloned()
            .collect();
        for k in known {
            if !out.contains(k) {
                out.push(k.clone());
            }
        }
        out
    }

    /// The option value, `None` when the list is not used or empty.
    pub fn list(&self, known: &[String]) -> Option<String> {
        if !self.custom {
            return None;
        }
        let names: Vec<String> = self
            .merged(known)
            .into_iter()
            .filter(|n| !self.off.contains(n))
            .collect();
        (!names.is_empty()).then(|| names.join(","))
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Monospace family name, empty for the built-in font.
    pub font: String,
    pub font_size: f32,
    pub scheme: String,
    /// Size of the tabs: 1.0 is the usual size, set in Options > Tabs and panels.
    pub tab_size: f32,
    /// Text beside the toolbar icons. Stored under a new key so that the old
    /// icon-only default does not carry over to existing settings.
    #[serde(rename = "toolbar_text")]
    pub toolbar_labels: bool,
    /// Toolbar icons from the picked icon style instead of thin outlines.
    pub toolbar_own_icons: bool,
    /// The row of buttons under the menu bar is shown.
    pub toolbar_visible: bool,
    /// Small kind icon and a number on tabs of the same name.
    pub tab_icons: bool,
    /// The tab bar module: looks and its own settings.
    pub tabbar: crate::tabs::style::TabBarSettings,
    /// The tabs of the last time are there again at the next start.
    pub restore_tabs: bool,
    /// Color for tabs that have none of their own (`#rrggbb`); empty keeps
    /// them plain. (Tab groups and their settings went in 0.6.38: their old
    /// keys are ignored.)
    pub tab_color: String,
    /// Interface language: `en`, `uz`, or the name of a file in the lang folder.
    pub language: String,
    /// Windows: minimizing hides the window in the tray.
    pub tray_minimize: bool,
    /// Windows: closing the window hides it in the tray instead of quitting.
    pub tray_close: bool,
    pub dark_interface: bool,
    /// Interface theme: `dark`, `github_light`, `midnight`,
    /// `nord` or `custom`. Empty (old settings): taken from `dark_interface`.
    pub ui_theme: String,
    /// Colours of the Custom theme (`#rrggbb`).
    pub custom_accent: String,
    pub custom_background: String,
    pub custom_panel: String,
    /// Accent colour for any theme (`#rrggbb`); empty keeps the theme's own.
    pub accent_override: String,
    /// Frames of cards and terminals, one set for dark and one for light themes.
    pub frame_dark: FrameLook,
    pub frame_light: FrameLook,
    /// `flat`, `soft` or `curve`.
    pub widget_style: String,
    /// Path of the KeePass database with the passwords, empty for none.
    pub keepass_database: String,
    pub keepass_key_file: String,
    /// Session Manager stays open (pinned) or slides in from the edge.
    pub sidebar_pinned: bool,
    /// A Dashboard tab opens when xTemir starts.
    pub dashboard_on_start: bool,
    /// Where the tabs are: along the top or bottom, or in a list at a side.
    pub tab_bar: Side,
    /// The Session Manager is at the right side of the window.
    pub manager_right: bool,
    /// Where the bar of a remote desktop is and how its picture is scaled.
    pub rdp_bar: crate::rdpbar::BarPlace,
    /// Old key exchange, ciphers and host keys for every session.
    pub legacy_ssh: bool,
    /// Own cipher preference for every session (a session's own choice wins).
    pub cipher_custom: bool,
    /// Cipher families (`ssh::CIPHERS` keys) from the most to the least wanted.
    pub cipher_order: Vec<String>,
    /// Families left out of the list.
    pub cipher_off: Vec<String>,
    /// Key exchange and host key lists, and when to renegotiate keys.
    pub kex: AlgoPref,
    pub hostkeys: AlgoPref,
    pub rekey_custom: bool,
    /// Data (MB, 0 = default) and time (minutes, 0 = none) before new keys.
    pub rekey_mb: u32,
    pub rekey_minutes: u32,
    pub tag_cfg: TagSettings,
    pub sessions_look: SessionsLook,
    pub hub: HubSettings,
    /// The server status banner.
    pub status: crate::status::StatusSettings,
    /// Session name to the time (seconds since 1970) it was last opened.
    pub last_connected: std::collections::BTreeMap<String, u64>,
    /// Groups that were closed in the Sessions panel (when remembered).
    pub closed_groups: Vec<String>,
    /// Seconds between keep-alive probes of SSH sessions (0 = off).
    pub keepalive: u32,
    /// User name for sessions and Quick Connect targets that have none; empty: the system user.
    pub default_user: String,
    /// Quick Connect: remember the last targets (`user@host:port`, never passwords).
    pub quick_history_on: bool,
    pub quick_history: Vec<String>,
    /// Also save each Quick Connect target as a session in the History group.
    pub quick_history_group: bool,
    /// The Keyboard page: Backspace, Home/End and function keys.
    pub keyboard: crate::keys::Layout,
    /// TERM sent to remote and local shells.
    pub term_type: String,
    /// Output without colours of its own is shown in the colours of the scheme.
    pub highlight: bool,
    /// Connect again when an SSH connection is lost.
    pub auto_reconnect: bool,
    /// Seconds of quiet before an anti-idle character is sent.
    pub anti_idle_secs: u32,
    /// What the anti-idle sends (`\\0`, `\\e`, `\\r`, `\\n`, `\\b`, `\\t`, `\\xNN` are understood).
    pub anti_idle_text: String,
    /// Right click pastes instead of opening the menu.
    pub right_click_paste: bool,
    /// Paste without bracketed paste markers and without the last line break.
    pub plain_paste: bool,
    /// Pause between the lines of a pasted text, in milliseconds (0 = none).
    pub paste_delay_ms: u32,
    /// Bytes per write of a long paste (0 = automatic: long texts go in small pieces).
    pub paste_chunk: u32,
    /// Bracketed paste: 0 = when the program asks for it, 1 = always, 2 = never.
    pub bracketed_paste: u8,
    /// Line breaks of a pasted text become Enter (CR).
    pub paste_normalize_newlines: bool,
    /// A paste of several lines asks first.
    pub paste_confirm_multiline: bool,
    /// A selection is copied when the mouse is released.
    pub copy_on_select: bool,
    pub proxies: Vec<Proxy>,
    pub gateways: Vec<Gateway>,
    /// Commands for the Snippets menu. Saved as plain text: no passwords here.
    pub snippets: Vec<Snippet>,
    /// The Snippets panel under the terminal is open.
    pub snippets_open: bool,
    /// Height of that panel.
    pub snippets_height: f32,
    /// Protocols of the plugins that are switched on.
    pub plugins_enabled: Vec<String>,
    /// The built-in Sessions module (panel and hub); on by default.
    pub sessions_enabled: bool,
    /// Program of local terminals; empty = cmd.exe on Windows, `$SHELL` elsewhere.
    pub local_shell: String,
    /// Key that starts a pane command, like tmux: `ctrl+b`, `ctrl+a`, `ctrl+space` or `off`.
    pub pane_prefix: String,
    /// Tag given to passwords saved by xTemir and searched by "Enter host".
    pub keepass_tag: String,
    /// Group of new KeePass entries; empty = automatic (`xTemir`, or the old
    /// `tabterm` group when only that one exists).
    pub keepass_group: String,
    /// Try the master password on the KeePass database too.
    pub master_opens_keepass: bool,
    /// SFTP and FTP copies skip files that are there already with the same size.
    pub sftp_skip_identical: bool,
    /// The "Transfers & Queue" panel of the SFTP window is shown.
    pub sftp_queue_panel: bool,
    /// The file panes of the SFTP window show the Type column.
    pub sftp_col_type: bool,
    /// The server pane shows the Owner/Group column.
    pub sftp_col_owner: bool,
    /// The most KB per second a transfer may move; 0 is no limit.
    pub sftp_limit_kbps: u32,
    /// The time window of the speed graph in minutes.
    pub sftp_graph_minutes: u32,
    /// Transfers wait until this time of day, `HH:MM`; empty starts at once.
    pub sftp_start_at: String,
    /// What a copy does with a file that is there already: `ask`, `skip`, `overwrite`, `resume` or `newer`.
    pub sftp_exists: String,
    /// Where files opened from the server are kept while they are open (empty: the temporary folder).
    pub sftp_temp_dir: String,
    /// The file panes list the files that start with a dot.
    pub sftp_show_hidden: bool,
    /// The Sessions panel shows each host's connection state (dot) and the cipher.
    pub host_status: bool,
    /// Ask before deleting files in the SFTP window.
    pub sftp_confirm_delete: bool,
    /// What a double-click on a file of the server does: `edit`, `view` or `download`.
    pub sftp_dblclick: String,
    /// Names left out when a folder is moved (comma separated, `*` and `?` work).
    pub sftp_exclude: String,
    /// A copy gets the modification time of the original.
    pub sftp_mtime: bool,
    /// After a copy, both files are read and their SHA-256 compared.
    pub sftp_verify: bool,
    /// `binary`, `auto` (text files by their ending) or `ascii` (line ends changed).
    pub sftp_mode: String,
    /// Favorite folders on the server, by `user@host:port`.
    pub sftp_bookmarks: std::collections::BTreeMap<String, Vec<String>>,
    /// The first-run offer of a master password was shown.
    pub master_offered: bool,
    /// Backup & Restore: the schedule, the folder and what is saved.
    pub backup: crate::snapshot::BackupSettings,
    /// Look for a new version on GitHub at start.
    pub check_updates: bool,
    /// Write what each session shows to a log file.
    pub log_sessions: bool,
    /// The audit log (security events, no secrets) and its size limit in MB.
    pub audit_on: bool,
    pub audit_max_mb: u32,
    /// Folder of the log files; empty means `logs` beside the sessions file.
    pub log_dir: String,
    pub log_max_mb: u32,
    pub log_keep_days: u32,
    /// Lines of history kept on screen per tab.
    pub scrollback: u32,
    /// Changed keyboard shortcuts: action id to text like `ctrl+shift+t`, or `none`.
    pub keys: std::collections::BTreeMap<String, String>,
    /// How solid the terminal background is, in percent (100 = opaque). Below
    /// that the desktop shows through the window.
    pub terminal_opacity: u8,
    /// Program that edits files from the SFTP window (empty: the built-in editor).
    pub sftp_editor: String,
    /// Path of the file server on the remote side for sudo (empty: look for it).
    pub sftp_server_path: String,
    /// Extensions (comma separated) opened in that program; empty means all files.
    pub sftp_editor_extensions: String,
    /// Icons of the items of the terminal menu: item name to icon file.
    /// The style of the menu and toolbar icons: `line`, `tango` or `glossy`.
    pub icon_style: String,
    /// 1 once this file was moved to the colour icon set (0 = not yet).
    pub icon_version: u8,
    /// The size of the menu and toolbar icons: `small`, `medium` or `large`.
    pub icon_size: String,
    pub menu_icons: std::collections::BTreeMap<String, String>,
    /// Lock the screen after this many idle minutes (0 = never).
    pub lock_minutes: u32,
    /// Size of the text of menus, toolbar and dialogs.
    pub ui_font_size: f32,
    /// Size of the text in the Session Manager.
    pub list_font_size: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font: String::new(),
            font_size: 14.0,
            scheme: "xTemir".into(),
            tab_size: 1.0,
            toolbar_labels: true,
            toolbar_own_icons: true,
            toolbar_visible: true,
            tab_icons: true,
            tabbar: Default::default(),
            tab_color: String::new(),
            language: "en".into(),
            tray_minimize: false,
            tray_close: false,
            dark_interface: false,
            ui_theme: String::new(),
            custom_accent: "#3daee9".into(),
            custom_background: "#20263a".into(),
            custom_panel: "#1b2030".into(),
            accent_override: String::new(),
            frame_dark: FrameLook::default(),
            frame_light: FrameLook::default(),
            widget_style: "flat".into(),
            keepass_database: String::new(),
            keepass_key_file: String::new(),
            sidebar_pinned: true,
            dashboard_on_start: true,
            tab_bar: Side::Top,
            restore_tabs: true,
            manager_right: false,
            rdp_bar: crate::rdpbar::BarPlace::default(),
            legacy_ssh: false,
            cipher_custom: false,
            cipher_order: Vec::new(),
            cipher_off: Vec::new(),
            kex: AlgoPref::default(),
            hostkeys: AlgoPref::default(),
            rekey_custom: false,
            rekey_mb: 0,
            rekey_minutes: 60,
            tag_cfg: TagSettings::default(),
            sessions_look: SessionsLook::default(),
            hub: HubSettings::default(),
            status: Default::default(),
            last_connected: Default::default(),
            closed_groups: Vec::new(),
            keepalive: 30,
            default_user: String::new(),
            quick_history_on: true,
            quick_history: Vec::new(),
            quick_history_group: true,
            keyboard: crate::keys::Layout::default(),
            term_type: "xterm-256color".into(),
            highlight: true,
            auto_reconnect: true,
            anti_idle_secs: 120,
            anti_idle_text: "\\0".into(),
            right_click_paste: false,
            plain_paste: true,
            paste_delay_ms: 0,
            paste_chunk: 0,
            bracketed_paste: 0,
            paste_normalize_newlines: true,
            paste_confirm_multiline: true,
            copy_on_select: true,
            proxies: Vec::new(),
            gateways: Vec::new(),
            snippets: Vec::new(),
            snippets_open: false,
            snippets_height: 206.0,
            plugins_enabled: Vec::new(),
            sessions_enabled: true,
            local_shell: String::new(),
            pane_prefix: "ctrl+b".into(),
            keepass_tag: "xTemir".into(),
            keepass_group: String::new(),
            master_opens_keepass: true,
            sftp_skip_identical: false,
            sftp_queue_panel: true,
            sftp_col_type: false,
            sftp_col_owner: false,
            sftp_limit_kbps: 0,
            sftp_graph_minutes: 5,
            sftp_start_at: String::new(),
            sftp_exists: "ask".into(),
            sftp_temp_dir: String::new(),
            sftp_show_hidden: true,
            host_status: true,
            sftp_confirm_delete: true,
            sftp_dblclick: "edit".into(),
            sftp_exclude: String::new(),
            sftp_mtime: true,
            sftp_verify: false,
            sftp_mode: "binary".into(),
            sftp_bookmarks: std::collections::BTreeMap::new(),
            master_offered: false,
            backup: Default::default(),
            check_updates: true,
            log_sessions: true,
            audit_on: true,
            audit_max_mb: 10,
            log_dir: String::new(),
            log_max_mb: 5,
            log_keep_days: 7,
            scrollback: 10000,
            lock_minutes: 0,
            keys: Default::default(),
            icon_style: "outline".into(),
            icon_version: 2,
            icon_size: "medium".into(),
            menu_icons: Default::default(),
            sftp_editor: String::new(),
            sftp_server_path: String::new(),
            sftp_editor_extensions: String::new(),
            terminal_opacity: 100,
            ui_font_size: 13.0,
            list_font_size: 13.0,
        }
    }
}

/// The gateways and proxies that can still be read from a settings text that
/// as a whole does not parse: each entry on its own.
pub fn salvage_servers(text: &str) -> (Vec<Gateway>, Vec<Proxy>) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return (Vec::new(), Vec::new());
    };
    fn each<T: serde::de::DeserializeOwned>(value: &serde_json::Value, key: &str) -> Vec<T> {
        value
            .get(key)
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| serde_json::from_value(v.clone()).ok())
                    .collect()
            })
            .unwrap_or_default()
    }
    (each(&value, "gateways"), each(&value, "proxies"))
}

impl Settings {
    /// The OpenSSH `Ciphers` list of the global preference, if one is set.
    pub fn cipher_preference(&self) -> Option<String> {
        if !self.cipher_custom {
            return None;
        }
        let mut keys: Vec<&str> = self.cipher_order.iter().map(String::as_str).collect();
        for c in crate::ssh::CIPHERS.iter().filter(|c| !c.0.is_empty()) {
            if !keys.contains(&c.0) {
                keys.push(c.0);
            }
        }
        let list: Vec<&str> = keys
            .into_iter()
            .filter(|k| !self.cipher_off.iter().any(|o| o == k))
            .filter_map(crate::ssh::cipher_list)
            .collect();
        (!list.is_empty()).then(|| list.join(","))
    }

    /// `RekeyLimit` value of the global setting.
    pub fn rekey_limit(&self) -> Option<String> {
        if !self.rekey_custom {
            return None;
        }
        let size = if self.rekey_mb == 0 {
            "default".to_string()
        } else {
            format!("{}M", self.rekey_mb)
        };
        let time = if self.rekey_minutes == 0 {
            "none".to_string()
        } else {
            format!("{}m", self.rekey_minutes)
        };
        Some(format!("{size} {time}"))
    }

    pub fn path_for(sessions: &Path) -> PathBuf {
        sessions.with_file_name("settings.json")
    }

    pub fn load(path: &Path) -> Self {
        let text = std::fs::read_to_string(path).ok();
        let mut settings: Self = text
            .as_deref()
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or_default();
        // One bad value must not drop the gateways and proxies with it.
        if let Some(text) = text.as_deref().filter(|t| !t.trim().is_empty())
            && serde_json::from_str::<Self>(text).is_err()
        {
            let (gateways, proxies) = salvage_servers(text);
            settings.gateways = gateways;
            settings.proxies = proxies;
        }
        settings.font_size = settings.font_size.clamp(8.0, 32.0);
        settings.tabbar.migrate();
        // Once: an older file moves to the colour icon set.
        if settings.icon_version < 1 {
            settings.icon_version = 1;
            settings.icon_style = "soft3d".into();
            settings.menu_icons.clear();
        }
        // Once: the thin line icons are the default again.
        if settings.icon_version < 2 {
            settings.icon_version = 2;
            if settings.icon_style == "soft3d" {
                settings.icon_style = "outline".into();
            }
        }
        // Light themes that are gone: GitHub Light, with its terminal colours
        // unless a scheme of the user's own choice is set.
        let was_light = crate::theme::REMOVED_LIGHT.contains(&settings.ui_theme.as_str())
            || (settings.ui_theme.is_empty() && path.exists() && !settings.dark_interface);
        if (was_light && settings.scheme == "xTemir") || settings.scheme == "Light" {
            settings.scheme = "GitHub Light".into();
        }
        if settings.ui_theme.is_empty() {
            settings.ui_theme = if !path.exists() {
                "warm_dark".into()
            } else if settings.dark_interface {
                "dark".into()
            } else {
                "github_light".into()
            };
        }
        // A theme that was removed (Light Clean, Light Soft, KDE) or is unknown.
        // The themes of the user are read first, so one of them is known.
        crate::theme::load_custom(&crate::theme::dir_of(path));
        settings.ui_theme = crate::theme::known_theme(&settings.ui_theme).into();
        crate::config::set_tag_settings(&settings.tag_cfg);
        settings
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        crate::config::set_tag_settings(&self.tag_cfg);
        crate::config::write_atomic(path, &serde_json::to_string_pretty(self)?)
    }
}

#[cfg(test)]
mod look_tests {
    use super::*;

    #[test]
    fn an_old_settings_file_gets_a_theme_from_the_dark_flag() {
        let dir = std::env::temp_dir().join(format!("xtemir-look-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"dark_interface": true}"#).unwrap();
        assert_eq!(Settings::load(&path).ui_theme, "dark");
        std::fs::write(&path, r#"{"dark_interface": false}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.ui_theme, "github_light");
        assert_eq!(s.frame_light.style, 1);
        assert_eq!(s.scheme, "GitHub Light");
        // A terminal scheme the user chose stays.
        std::fs::write(&path, r#"{"ui_theme":"nord_light","scheme":"Monokai"}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.ui_theme, "github_light");
        assert_eq!(s.scheme, "Monokai");
        std::fs::write(
            &path,
            r##"{"ui_theme":"light_soft","accent_override":"#112233"}"##,
        )
        .unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.ui_theme, "github_light");
        assert_eq!(s.accent_override, "#112233");
        std::fs::write(&path, r#"{"ui_theme":"oxygen"}"#).unwrap();
        assert_eq!(Settings::load(&path).ui_theme, "refined_dark");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_old_file_moves_to_the_colour_icons_once() {
        let dir = std::env::temp_dir().join(format!("xtemir-icons-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"icon_style":"soft3d","icon_version":1}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!((s.icon_style.as_str(), s.icon_version), ("outline", 2));
        std::fs::write(&path, r#"{"icon_style":"tango","icon_version":1}"#).unwrap();
        assert_eq!(Settings::load(&path).icon_style, "tango");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod salvage_tests {
    use super::*;

    #[test]
    fn gateways_survive_a_bad_value_elsewhere() {
        let text = r#"{"font_size":"huge","gateways":[{"name":"Gateway-and","plugin":"kronpam","host":"h","port":2222},{"name":5}],"proxies":[]}"#;
        let (g, _) = salvage_servers(text);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "Gateway-and");
        assert_eq!(g[0].port, 2222);
        let dir = std::env::temp_dir().join(format!("xtemir-salv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, text).unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded.gateways.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
