# xTemir

Terminal and sessions in one place: a tabbed SSH/SFTP session manager for Windows and Linux, written in Rust.
No telemetry. Passwords stay strictly in your KeePass database.
Sessions are kept in a folder tree on the left, connections open in tabs.

![xTemir: session manager on the left, htop in a tab](docs/screenshot.png)

**Status: early version (0.6.x).**

## About

PuTTY has no tabs, and the author wanted a tabbed session manager with a
SecureCRT-like look for his own daily work. He built xTemir for himself, in
the hope that it is useful to others too. The code was written by Claude
(Anthropic's AI assistant) under his direction and testing. Contributions and
bug reports are welcome.

## Features

- Session Manager with nested groups, a choice of group icons and a filter
- Ctrl/Shift+click to select several sessions, drag them onto a group, or
  right-click for "Group Selected"
- The Sessions panel as a tree, a compact list or a table, each in four styles
  (classic, cards, explorer, colored groups); its top area (title, search,
  buttons) can be hidden
- *Snippets > Run on Hosts*: runs a snippet or a script on several SSH hosts at
  once and shows the output of each
- Two pane SFTP window
- Passwords saved in a KeePass database, entered automatically
- Session Manager can be pinned (default) or folded to the left edge
- *Options > Global Options*: one window with a category tree on the left (like
  PuTTY) for paths, master password, KeePass, export/import, appearance,
  SSH options, proxies and updates
- Proxies: HTTP (CONNECT), SOCKS 5 and SOCKS 4/4a, chosen per session
- Hosts in KeePass can be tagged; type an IP or name in "Enter host" and the
  tagged hosts are suggested in a drop-down list
- The master password can also open the KeePass database
- Export and import of sessions, groups, proxies and settings (optionally
  encrypted)
- A notice in the window when a new version has been released
- *Options > SSH > Options*: connect to old SSH servers (old key exchange,
  CBC/3DES ciphers, ssh-rsa/ssh-dss) for all sessions, or per session
- Monospace font and size, colour schemes (Desert, Dark, Solarized, five light ones,
  Dracula, Nord, Green on Black)
- Optional master password that encrypts the sessions file
- Tabs with connection status, reconnect, Quick Connect
- Uses the system OpenSSH client, so `~/.ssh/config`, agents, jump hosts and
  host key checking work as usual
- Imports saved PuTTY sessions (host, port, user, OpenSSH key path)
- Select to copy; right-click opens a menu (Copy, Paste, split, Rename Tab,
  Session Settings, Reconnect, Connection Log); middle click and Shift+Insert
  paste; confirmation for multi-line pastes (Options > Scrolling: right click
  can paste instead)
- Optional legacy algorithms per session for old network devices, and an
  "Extra SSH options" box (`Name=Value` lines) for odd servers
- Two-factor codes (TOTP) from the KeePass entry, for gateways and for SSH
  servers that ask for a verification code
- Anti-idle (optional, per session): sends a character when the line is quiet
- Keep-alive probes (default every 30 s) and automatic reconnect of SSH tabs
  whose connection was lost (Options > Connection > SSH2 Options)
- No telemetry. The only network request of xTemir itself is the optional
  check for a new version (see below). Passwords are kept only in your KeePass
  database.

## Requirements

- The OpenSSH client (`ssh`) in `PATH`. On Windows it is the optional feature
  "OpenSSH Client".

## Build

Rust 1.95 or newer.

    cargo build --release

### Windows installer with RDP and VNC (one Setup.exe)

Needs Rust, [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`)
and the plugin repositories next to this one:

    git clone https://github.com/Abdukosim/xTemir-rdp ..\xTemir-rdp
    git clone https://github.com/Abdukosim/xTemir-vnc ..\xTemir-vnc
    powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1

The result is `dist\xtemir-<version>-windows-x64-setup.exe`. Send that one file to
your friends. It installs xTemir and, as options, the RDP and VNC plugins into
`%APPDATA%\xtemir\config\plugins`; both are switched on at the first start
(a plugin you switch off later stays off after an upgrade). Use `-RdpDir`,
`-VncDir`, or `-RdpExe` / `-VncExe` (ready exe files) for other places.
The exe is not signed, so Windows SmartScreen shows a warning: "More info" > "Run anyway".

**O'zbekcha (Windows'da setup.exe yig'ish).** Rust va Inno Setup 6 o'rnating
(`winget install Rustlang.Rustup JRSoftware.InnoSetup`), keyin shu papkada
`build-setup.bat` ni ikki marta bosing (yoki `build-setup.bat -NoPlugins`: RDP/VNC'siz).
Skript RDP va VNC plugin'larini o'zi `..\xTemir-rdp` va `..\xTemir-vnc` ga yuklab,
yig'adi. Natija: `dist\xtemir-<versiya>-windows-x64-setup.exe`. O'rnatuvchi Start
menyu yorlig'i, ixtiyoriy desktop yorlig'i va o'chirish (Uninstall) bilan keladi.
GitHub Actions kerak emas.

On Debian or Ubuntu the window system libraries are needed at run time
(`libxkbcommon-x11-0` for X11) as well as a Vulkan or OpenGL driver.

## Keys

| Keys | Action |
|---|---|
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab |
| Ctrl+Shift+W | Close tab (not a pinned one) |
| Ctrl+Shift+R | Reopen closed tab |
| Ctrl+1 … Ctrl+9 | Go to tab 1 … 9 |
| Ctrl+Shift+C / Ctrl+Shift+V | Copy / paste |
| Shift+Insert | Paste |
| Shift+PageUp / PageDown | Scroll back |

Right-click a tab for Close Tab, Close Other Tabs, Close Tabs to the Right,
Close All Tabs, New Tab (same session) and Reconnect. Several tabs of one
session are numbered: `server 1`, `server 2`, `server 3`. When the tabs do not
fit, use the mouse wheel, the `<` `>` buttons or the list button on the left.

A dot marks a background tab with new output or a bell. The open tabs (saved
sessions and local terminals) are back at the next start and connect when you
open them. Both can be switched off in Options > Window > Tab bar.


## SFTP

Menus (Local, Mark, Files, Commands, Remote), sortable Name / Size / Changed /
Rights columns, right-click menu, and drag and drop between the panes or from
the desktop.

| Keys | Action |
|---|---|
| Tab | Other pane |
| Up / Down, Shift to extend | Move the selection |
| Enter / Backspace | Open folder / parent folder |
| F5 | Upload or download |
| F2 / F7 | Rename / new folder |
| F8 or Delete | Delete |
| F3 / F4 | View (read-only) / edit a text file |
| F9 | Permissions (server) |
| Ctrl+A / Ctrl+R / Ctrl+T | Select all / refresh / terminal |

Double-click on a file (or F4) opens it in the built-in editor: UTF-8 text up to
2 MB, on the server or on this computer. Ctrl+S saves it back, with its line
ends and rights kept. F3 opens it read-only.

Deleting on the server removes folders with their contents and cannot be
undone. Deleting on this computer moves to the recycle bin. There is no folder
synchronisation yet.

### Transfers and resuming

While files are copied, the **Transfers** panel at the bottom shows the file
being moved with a large bar, the percentage, its size, the speed, the time
left and where it goes (*This computer /home/demo → demo-server /home/admin*),
and under it every file with its state: done, moving, queued, skipped,
interrupted or failed. A file that fails does not stop the others. **Pause**
holds the transfer and goes on from the same byte; **Skip** (on the file being
moved) leaves that file for later and goes on with the next; **Cancel** stops it
and keeps what is not through yet. The SFTP tab shows a small ring with the
percentage, and the status bar of the window shows the transfer from any tab.
When it is over a card sums it up: how many files, size, time, average speed
and errors, with **History** for the log.

A file that is already there is shown on both sides with its size and date
(the newer one marked): **Overwrite**, **Skip** or **Cancel**, and "the same
answer for the other files".

Transfers resume: a download is written to `name.part` and an upload to
`name.part` on the server, and the part takes the place of the file only when
it is complete. When a file is copied again and its part is there, xTemir
reads the last 64 KB of the part again from the other side; if they are the
same it goes on from there, otherwise it starts again from the beginning.
Files that were cut off (cancel, skip, lost connection, xTemir closed) are
listed under **Interrupted** in the SFTP window of that server, also after a
restart, each with **Continue**; the list is kept in `interrupted.json` beside
the sessions file. An uploaded file keeps the rights of the file it replaces.

SFTP runs over the same `ssh` client. When it needs a password, passphrase or
host key confirmation, xTemir shows a small window (`SSH_ASKPASS`, which needs
OpenSSH 8.4 or newer).

## Passwords and KeePass

1. *Options > Global Options > Credentials (KeePass)*: unlock an existing `.kdbx`, or create one.
2. In *Session Properties*, type a password to save it, or pick an entry that
   is already in the database.
3. When connecting, xTemir asks for the database password once and then logs
   in by itself, for shells and SFTP.

New entries go into the group `xTemir`. The password reaches `ssh` through a
one time local connection, and only for the password prompt of that session's
own user and host. Jump hosts, key passphrases and one time codes are asked as
usual. If a saved password is wrong, you are asked for it.

Before writing, xTemir re-reads the file, checks the new version, and keeps
the previous one as `<name>.kdbx.bak` (it contains the old passwords). Only
KDBX 4 can be written; KDBX 3 is read only. Writing uses the
[`keepass`](https://crates.io/crates/keepass) library, whose authors call it
experimental, so **keep your own backup** of an important database. Close
unsaved edits in KeePassXC before saving a password from xTemir.

### Tags and "Enter host"

New entries saved by xTemir get the tag `xTemir` (changeable). In the
Credentials page you can tick the tag for any entry of the database. When you
type part of an IP address, host name or entry title in the "Enter host" box
of the toolbar, the tagged entries that fit are listed; pick one with the
mouse or the arrow keys and Enter, and xTemir connects with that entry's
host, port, user and password. The host comes from the entry's URL (for
example `ssh://10.0.0.5:2222`), or from its title if the URL is empty.

### One login for many sessions

Create one KeePass entry (for example your PAM or domain account) and pick it in
the sessions, leaving *User* empty: its user name is used. To set it on many
sessions at once, right click a group > *Login for All Sessions...*. Change the
password once in that entry and every session follows.

## Master password

*Global Options > Master Password* encrypts `sessions.json` with Argon2id and
XChaCha20-Poly1305. **There is no recovery** if you forget it. Appearance
settings (`settings.json`) are not encrypted.

If the KeePass database has the same password, xTemir opens it right after
the master password is entered (this can be switched off in the Credentials
page). Using one password for both means that anyone who learns it gets both,
so use a long one.

## Proxies

*Options > SSH > Proxies* holds named proxy servers (HTTP CONNECT,
SOCKS 5, SOCKS 4/4a). Choose one in the *Session Properties*. xTemir starts
itself as the `ProxyCommand` of `ssh`, so shells and SFTP both go through it.
A proxy with a user name can take its password from a KeePass entry. A
session cannot use a jump host and a proxy together. Free-form
`ProxyCommand`s are deliberately not offered, so an imported file cannot make
xTemir run a command.

## Export and import

*Global Options > Export / Import* writes sessions, groups, proxies and
settings and/or the KeePass database (the passwords) to one JSON file. Both
boxes are ticked by default. A file that contains the database always needs an
export password and is encrypted with it; the KeePass key file is not included.
On import the database is restored into a `keepass` folder next to the sessions
file and never overwrites an existing file. Import only adds what is missing and
skips entries with unsafe host names.

## Split panes (like tmux)

One tab can hold several terminals. Press the prefix key (default Ctrl+B), release it, then:

| Key | Does |
|---|---|
| `%` | split side by side |
| `"` | split one above the other |
| arrow keys, `o` | move to another pane |
| `x` | close the pane |
| `z` | zoom the pane / go back |
| `c` | new local terminal tab |
| `n` / `p`, `1`-`9` | next / previous tab, go to tab |
| prefix again | send the prefix key itself to the program |

The same commands are in the View menu, and the dividers can be dragged. A new pane starts the same session again (for SSH: a new connection). If you use real tmux on the servers, change the prefix to Ctrl+A or Ctrl+Space (or switch it off) in Options > Terminal > Keyboard.

## Memory and graphics

The window is drawn with OpenGL, which needs much less memory than DirectX 12 or Vulkan. If OpenGL cannot start (for example in a remote desktop session) xTemir starts itself again with the DirectX 12/Vulkan renderer. To choose by hand set the environment variable `XTEMIR_RENDERER` to `glow` (OpenGL) or `wgpu`.

## Local terminal

File > New Local Terminal (or Ctrl+Shift+T, or the first toolbar button) opens a shell of this computer in a tab: `$SHELL` on Linux, `cmd.exe` on Windows. Options > Profiles > Command sets another program (PowerShell, WSL, zsh...). A saved session with the Protocol "Local shell" can have its own command.

## Serial ports

A session can use the Protocol "Serial" instead of SSH: choose the port (COM3, `/dev/ttyUSB0`; the "Found" list shows what exists), speed, data bits, parity, stop bits and flow control. It opens in a tab like any other session and can be logged. On Linux your user must be allowed to use the port (group `dialout` or `uucp`).

## Plugins

Plugins add protocols such as Telnet or your own tool by starting a program in a tab. They are switched on in Options > Plugins. How to write and install one: [docs/PLUGINS.md](docs/PLUGINS.md).

## Icons and font size

Groups in the Session Manager have a coloured icon: choose the symbol and the colour in the group's "Name and Icon" dialog. You can also use your own pictures: Options > Global > Icons imports PNG or SVG files (up to 1 MB each), one file or a whole folder, by path or by dropping them on the window. Imported icons are copied to an `icons` folder beside the sessions file.

Options > Terminal > Appearance has two sliders: "Interface text" (menus, toolbar, dialogs) and "Session list text".

## Tab colors

So that two servers are never mistaken for each other, each session can have its own colors. Right-click a tab (or the terminal, or a session or group in the Session Manager) and choose **Set Color…**:

- **Theme**: the terminal color scheme for this session.
- **Background**: a background color of its own, over the theme's.
- **Tab color**: the color of the tab. Without one, the tab takes the background color, or the background of the chosen theme.

Colors are saved with the session, so its tabs open in them every time. They can also be set in Session Properties > Colors. A group (Session Manager) can have colors too: its sessions take them unless they have their own, and subgroups take them from their parent.

Drag a tab to move it to another place in the tab bar. The right-click menu of a tab can duplicate or pin it: pinned tabs stay in front, have no close button and are left open by the Close Other, Right and All commands. Options > Window > Tab bar has three looks (Classic, Compact, Minimal).

### Where the tabs and the Session Manager are

The tab bar can be at the **top** (the default), the **bottom**, or at the **left** or **right** side, where the tabs are shown as a list (drag its edge to make it wider). The Session Manager can be on the left or the right side. Choose them in View > Tab Bar Position and View > Session Manager Side, in the tab menu, or in Options > Window > Tab bar. The choice is saved.

## Lock

The idle time is set with a slider in *Options > Lock*. Shortcuts can be changed in *Options > Keyboard*.

The padlock in the toolbar (or Ctrl+Shift+L, or Options > Lock xTemir) hides
every tab behind the master password. The connections keep running. Options >
Session > Lock sets a time after which xTemir locks itself when you do not
touch the keyboard or the mouse. Locking needs a master password.

## SSH keys

The key file must be in **OpenSSH format** (the file starts with
`-----BEGIN OPENSSH PRIVATE KEY-----` or `-----BEGIN RSA PRIVATE KEY-----`).
PuTTY `.ppk` keys do not work: open the key in PuTTYgen and choose
Conversions > Export OpenSSH key. Use **Browse...** in the session window to
pick the file.

## Import from ~/.ssh/config

File > "Import from ~/.ssh/config" adds the plain `Host` entries (HostName, User, Port, IdentityFile, ProxyJump, ForwardX11) to the group "ssh config". Patterns such as `Host *` are skipped, and hosts already present are not added twice.

## Snippets

Settings > Terminal > Snippets keeps commands you type often. The "Snippets" menu types the chosen one into the active terminal (with Enter, if you set so). A name like `Linux/Disk usage` puts the snippet in a submenu. Snippets are saved as plain text and are part of the exported settings, so do not put passwords in them.

## X11 forwarding

Tick "Forward X11" in the session settings to run graphical programs of the
server on this screen (`ssh -X`; "Trusted forwarding" is `ssh -Y`). Linux needs
nothing more. On Windows start an X server first (VcXsrv or X410); xTemir uses
`localhost:0.0` as the display when `DISPLAY` is not set. SFTP never forwards.

## Session logs

Every session writes a plain-text log (no colours, one timestamp per line) to a `logs` folder beside the sessions file. A file is limited to 5 MB and continues in a new part; files older than 7 days are deleted. Folder, size, days and scrollback can be changed under Options > Terminal > Logging. Logs contain what the server printed, so keep the folder private (files are created readable by you only).

## Updates

At start (switchable) xTemir asks the GitHub releases API for the latest
version, using the system `curl` (on Windows PowerShell is tried next, which
follows the company proxy), and shows a notice if there is a newer one. It looks
again every 6 hours and *Check for Updates* shows why a check failed.
It never downloads or installs anything by itself. *Global Options > Check for
Updates* has a "Check now" button and the switch.

## Files

Sessions are stored as JSON:

- Linux: `~/.config/xtemir/sessions.json`
- Windows: `%APPDATA%\xtemir\config\sessions.json`

Set `XTEMIR_CONFIG` to use another file.

## Not yet

Mouse reporting to remote programs, sending a command to all
tabs, button bar, serial and Telnet, `.ppk` keys (convert them with
PuTTYgen).

## License

[PolyForm Noncommercial License 1.0.0](LICENSE). You may use xTemir for
any noncommercial purpose (personal use, study, hobby, research, charities).
Commercial use and selling it are not allowed. Versions released before this
change stay under the license they were published with (MIT or Apache-2.0).

Third-party material keeps its own license: Tango icons (public domain, see
`assets/tango/README.txt`), Oxygen icons and the Rust crates listed in
`Cargo.lock` (each under its own license).

## Building on Windows

Install [Rust](https://rustup.rs) (the MSVC toolchain, it asks for the Visual
Studio Build Tools) and run `cargo build --release` in the project folder; the
program is `target\release\xtemir.exe`. An exe built on the same computer is
usually accepted by Windows Smart App Control, unlike a downloaded unsigned
one. The GitHub workflow in `.github/workflows/build.yml` builds with MSVC on
every push and attaches the zip to releases for tags like `v0.4.0`.

## Code signing policy

Windows releases are signed with a certificate provided by the
[SignPath Foundation](https://signpath.org) once the project is approved; see
`docs/SIGNING.md`. Only builds made by the GitHub Actions workflow of this
repository from a `v*` tag are signed. xTemir does not send data anywhere except
the connections you start and an optional check of the GitHub releases page for
a newer version.
