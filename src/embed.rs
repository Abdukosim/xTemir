//! Plugin windows inside a tab (Windows).
//!
//! A plugin with `embed = true` is started as usual, with `XTEMIR_EMBED=1` in
//! its environment (it then opens a window without a frame). Its window is
//! found by process id, made a child of the main window with `SetParent`, and
//! moved over the tab area every frame. A window that is not placed in a frame
//! (another tab is shown, or a dialog is open) is hidden.
//!
//! Elsewhere there is no embedding: the plugin keeps its own window.

use eframe::egui;

#[cfg(windows)]
mod imp {
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicIsize, Ordering};

    use eframe::egui;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GWL_STYLE, GetClientRect, GetWindow, GetWindowLongPtrW,
        GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible, MoveWindow, SW_HIDE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
        SetParent, SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_CAPTION, WS_CHILD,
        WS_CLIPSIBLINGS, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    /// Diagnostics: `xtemir-embed.log` in the temp folder.
    pub fn log(text: &str) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::env::temp_dir().join("xtemir-embed.log"))
        {
            let _ = writeln!(f, "{text}");
        }
    }

    static PARENT: AtomicIsize = AtomicIsize::new(0);

    #[derive(Default)]
    struct State {
        /// Process id -> window that was made a child.
        windows: HashMap<u32, isize>,
        /// Process ids placed in this frame.
        placed: HashSet<u32>,
        tries: HashMap<u32, u32>,
        last: HashMap<u32, (i32, i32, i32, i32, u32)>,
    }

    static STATE: Mutex<Option<State>> = Mutex::new(None);

    pub fn set_parent(hwnd: isize) {
        log(&format!("main window = {hwnd:#x}"));
        PARENT.store(hwnd, Ordering::Relaxed);
    }

    struct Search {
        pid: u32,
        found: isize,
    }

    unsafe extern "system" fn each(hwnd: HWND, param: LPARAM) -> i32 {
        // SAFETY: `param` is the `Search` passed by `find`, alive during the call.
        let search = unsafe { &mut *(param as *mut Search) };
        let mut pid = 0u32;
        // SAFETY: plain queries on a handle that Windows just gave us.
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == search.pid
                && IsWindowVisible(hwnd) != 0
                && GetWindow(hwnd, GW_OWNER).is_null()
            {
                search.found = hwnd as isize;
                return 0;
            }
        }
        1
    }

    /// The top-level window of a process, if it has opened one.
    fn find(pid: u32) -> Option<isize> {
        let mut search = Search { pid, found: 0 };
        // SAFETY: the callback only uses `search`, which outlives the call.
        unsafe {
            EnumWindows(Some(each), &mut search as *mut Search as LPARAM);
        }
        (search.found != 0).then_some(search.found)
    }

    fn adopt(pid: u32, parent: isize) -> Option<isize> {
        let child = find(pid)?;
        let hwnd = child as HWND;
        // SAFETY: both handles are live windows; the child belongs to a plugin
        // that xTemir started.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let style = (style
                & !(WS_POPUP
                    | WS_CAPTION
                    | WS_THICKFRAME
                    | WS_SYSMENU
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX))
                | WS_CHILD
                | WS_CLIPSIBLINGS;
            let old = SetParent(hwnd, parent as HWND);
            let err = windows_sys::Win32::Foundation::GetLastError();
            log(&format!(
                "pid {pid}: window {child:#x} -> child of {parent:#x}; SetParent returned {:#x}, error {err}",
                old as isize
            ));
            SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
        Some(child)
    }

    pub fn place(pid: u32, rect: egui::Rect, ppp: f32) {
        let parent = PARENT.load(Ordering::Relaxed);
        if parent == 0 {
            log("place: no main window handle");
            return;
        }
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let state = guard.get_or_insert_with(State::default);
        // SAFETY: `IsWindow` accepts any value.
        if let Some(&h) = state.windows.get(&pid)
            && unsafe { IsWindow(h as HWND) } == 0
        {
            state.windows.remove(&pid);
        }
        let Some(&hwnd) = state.windows.get(&pid) else {
            // The plugin may not have opened its window yet: try again later.
            let tries = state.tries.entry(pid).or_insert(0);
            *tries += 1;
            if let Some(h) = adopt(pid, parent) {
                state.windows.insert(pid, h);
            } else if *tries == 1 || *tries == 50 {
                log(&format!("pid {pid}: no top-level window yet (try {tries})"));
            }
            return;
        };
        state.placed.insert(pid);
        let x = (rect.min.x * ppp).round() as i32;
        let y = (rect.min.y * ppp).round() as i32;
        let w = ((rect.width() * ppp).round() as i32).max(1);
        let h = ((rect.height() * ppp).round() as i32).max(1);
        // SAFETY: a live child window of the main window.
        unsafe {
            // Position and size in pixels of the main window's client area.
            let ok = SetWindowPos(
                hwnd as HWND,
                std::ptr::null_mut(),
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            MoveWindow(hwnd as HWND, x, y, w, h, 1);
            let err = windows_sys::Win32::Foundation::GetLastError();
            // What the window really has now (client size is its own size).
            let mut r: RECT = std::mem::zeroed();
            GetClientRect(hwnd as HWND, &mut r);
            let (mut cw, mut pw): (RECT, RECT) = (std::mem::zeroed(), std::mem::zeroed());
            GetWindowRect(hwnd as HWND, &mut cw);
            GetWindowRect(parent as HWND, &mut pw);
            let want = (x, y, w, h, ppp.to_bits());
            if state.last.get(&pid) != Some(&want) || ok == 0 {
                state.last.insert(pid, want);
                log(&format!(
                    "pid {pid}: SetWindowPos({x},{y},{w},{h}) ppp {ppp} -> {ok} (error {err}); window client is {}x{}; ui rect {:?}; child screen rect {},{} {},{}; parent screen rect {},{} {},{}",
                    r.right - r.left,
                    r.bottom - r.top,
                    rect,
                    cw.left,
                    cw.top,
                    cw.right,
                    cw.bottom,
                    pw.left,
                    pw.top,
                    pw.right,
                    pw.bottom
                ));
            }
        }
    }

    /// End of a frame: hide every plugin window that was not placed.
    pub fn finish() {
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(state) = guard.as_mut() else {
            return;
        };
        for (pid, &h) in &state.windows {
            if !state.placed.contains(pid) {
                // SAFETY: `ShowWindow` on a handle that may be gone does nothing.
                unsafe {
                    ShowWindow(h as HWND, SW_HIDE);
                }
            }
        }
        state.placed.clear();
    }
}

/// Remembers the main window; embedding is off until this is called.
#[cfg(windows)]
pub fn set_parent(hwnd: isize) {
    imp::set_parent(hwnd);
}

/// Puts the window of process `pid` over `rect` (points of the main window).
#[cfg(windows)]
pub fn place(pid: u32, rect: egui::Rect, ppp: f32) {
    imp::place(pid, rect, ppp);
}

/// Call once per frame after the tab area was drawn.
#[cfg(windows)]
pub fn finish() {
    imp::finish();
}

/// Writes a line to `xtemir-embed.log` in the temp folder.
#[cfg(windows)]
pub fn note(text: &str) {
    imp::log(text);
}

/// Whether windows can be embedded on this system.
pub const AVAILABLE: bool = cfg!(windows);

#[cfg(not(windows))]
pub fn place(_pid: u32, _rect: egui::Rect, _ppp: f32) {}

#[cfg(not(windows))]
pub fn finish() {}
