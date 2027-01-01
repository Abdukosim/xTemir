//! File transfer: the SFTP/FTP window, its queue and the protocol behind it.
//!
//! The parts and what each may know about the others:
//!
//! - `protocol`: the SFTP client (packets, files, folders, copies with
//!   progress and conflict answers). It knows nothing of windows or tabs.
//! - `ftp`: the same kinds of requests over FTP; uses `protocol`'s types.
//! - `session`: the worker that owns a connection (an `ssh` child for SFTP, or
//!   FTP). The window talks to it only through [`session::Connection`] with
//!   [`session::Request`]s and [`session::Reply`]s.
//! - `queue`: the bookkeeping of one transfer (rows, states, speed, counts),
//!   fed by file events. No drawing, no connection.
//! - `check`: the look at the other side after a transfer (names and sizes).
//! - `view`: the window. It draws the panes and the Transfers panel, and turns
//!   clicks into requests; the application sees it as [`SftpView`] and
//!   [`ViewEvent`] only.

pub mod check;
pub mod ftp;
pub mod protocol;
pub mod queue;
pub mod session;
pub mod view;

pub use view::{SftpView, ViewEvent};
