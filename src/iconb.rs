//! The colour set of the menus and tool bars, drawn on a 16 by 16 grid:
//! solid shapes in six colours, white signs, no gradients. The pictures not
//! drawn here are made from the glossy ones in `iconset`.

const BLUE: &str = "#4285f4";
const AMBER: &str = "#f5b13d";
const TEAL: &str = "#22b59f";
const GREEN: &str = "#3fb96a";
const RED: &str = "#ec5b57";
const GRAY: &str = "#8d99b0";

fn terminal() -> String {
    format!(
        r##"<rect x="1.5" y="2" width="13" height="12" rx="2.4" fill="{BLUE}"/><path d="M4.4 5.6l2.6 2.4-2.6 2.4M8.4 10.6h3.2" stroke="#fff" stroke-width="1.5" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##
    )
}

fn folder() -> String {
    format!(
        r##"<path d="M1.5 4.2a1.2 1.2 0 0 1 1.2-1.2h3.4l1.4 1.6h5.8a1.2 1.2 0 0 1 1.2 1.2v6.8a1.2 1.2 0 0 1-1.2 1.2H2.7a1.2 1.2 0 0 1-1.2-1.2z" fill="{AMBER}"/><path d="M1.5 6.8h13" stroke="#fff" stroke-width="1"/>"##
    )
}

fn plus_badge() -> String {
    format!(
        r##"<circle cx="12" cy="12" r="3.9" fill="{GREEN}"/><path d="M12 10v4M10 12h4" stroke="#fff" stroke-width="1.5" stroke-linecap="round"/>"##
    )
}

fn file() -> String {
    format!(
        r##"<path d="M4 1.5h5.5L13 5v8.5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1z" fill="{GRAY}"/><path d="M9.5 1.5V5H13z" fill="#fff"/><path d="M5.2 8h5.6M5.2 10.8h5.6" stroke="#fff" stroke-width="1.3" stroke-linecap="round"/>"##
    )
}

fn sftp() -> String {
    format!(
        r##"<rect x="1.5" y="1.5" width="13" height="13" rx="2.6" fill="{TEAL}"/><path d="M5.5 12V4M3.5 6l2-2 2 2M10.5 4v8M8.5 10l2 2 2-2" stroke="#fff" stroke-width="1.5" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##
    )
}

fn gear() -> String {
    let mut teeth = String::new();
    for k in 0..8 {
        teeth += &format!(
            r##"<rect x="6.9" y="1" width="2.2" height="3.4" rx=".6" transform="rotate({} 8 8)"/>"##,
            k * 45
        );
    }
    format!(
        r##"<g fill="{GRAY}"><circle cx="8" cy="8" r="4.9"/>{teeth}</g><circle cx="8" cy="8" r="2" fill="#fff"/>"##
    )
}

fn tray(down: bool) -> String {
    let arrow = if down {
        "M8 1.8v6.6M5 5.4l3 3 3-3"
    } else {
        "M8 8.4V1.8M5 4.8l3-3 3 3"
    };
    format!(
        r##"<rect x="2" y="10" width="12" height="4.5" rx="1.3" fill="{BLUE}"/><path d="M6.2 12.2h3.6" stroke="#fff" stroke-width="1.3" stroke-linecap="round"/><path d="{arrow}" stroke="{GREEN}" stroke-width="1.9" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##
    )
}

fn bin() -> String {
    format!(
        r##"<path d="M3.6 5.2h8.8l-.8 8.4a1.2 1.2 0 0 1-1.2 1.1H5.6a1.2 1.2 0 0 1-1.2-1.1z" fill="{RED}"/><rect x="2" y="3.2" width="12" height="1.9" rx=".95" fill="{RED}"/><path d="M6.2 3.2v-.8a.9.9 0 0 1 .9-.9h1.8a.9.9 0 0 1 .9.9v.8" stroke="{RED}" stroke-width="1.3" fill="none"/><path d="M6.3 7.2v5M9.7 7.2v5" stroke="#fff" stroke-width="1.3" stroke-linecap="round"/>"##
    )
}

fn rename() -> String {
    format!(
        r##"<rect x="1.5" y="4" width="11.5" height="9.5" rx="2" fill="{TEAL}"/><path d="M3.8 10.6h3" stroke="#fff" stroke-width="1.3" stroke-linecap="round"/><path d="M13.6 1.6l1.8 1.8-6 6-2.4.6.6-2.4z" fill="{GREEN}"/>"##
    )
}

fn info() -> String {
    format!(
        r##"<circle cx="8" cy="8" r="6.6" fill="{BLUE}"/><circle cx="8" cy="4.9" r="1.1" fill="{GREEN}"/><path d="M8 7.3v4.6" stroke="#fff" stroke-width="1.9" stroke-linecap="round"/>"##
    )
}

fn reconnect() -> String {
    format!(
        r##"<circle cx="8" cy="8" r="6.7" fill="{GREEN}"/><g stroke="#fff" stroke-width="1.5" fill="none" stroke-linecap="round"><path d="M11.4 6.2A3.8 3.8 0 0 0 4.6 6.4"/><path d="M4.6 9.8a3.8 3.8 0 0 0 6.8.2"/></g><path d="M12 3.6v3.2H8.8zM4 12.4V9.2h3.2z" fill="#fff"/>"##
    )
}

/// The picture of a menu entry drawn by hand, if there is one.
pub fn picture(key: &str) -> Option<String> {
    Some(match key {
        "New Local Terminal" | "Open Terminal" => terminal(),
        "Group" | "Open" => folder(),
        "New Folder" | "New Group…" | "New Subgroup" => folder() + &plus_badge(),
        "Connection Log" | "View" => file(),
        "Open SFTP" => sftp(),
        "Global Options…" | "Session Settings" | "SSH Options…" => gear(),
        "Upload" => tray(false),
        "Download" => tray(true),
        "Delete" | "Delete Group" => bin(),
        "Rename" | "Rename Tab" | "Name and Icon" => rename(),
        "About xTemir" | "Properties" => info(),
        "Reconnect" | "Refresh" => reconnect(),
        _ => return None,
    })
}
