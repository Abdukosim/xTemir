//! A "show password" switch for one field. It hides again by itself after a
//! few seconds, so a revealed secret never stays on screen. Every field owns
//! its own `Reveal`; nothing is shared between fields or kept across dialogs.

use std::time::{Duration, Instant};

/// How long a password stays visible after the eye is pressed.
pub const AUTO_HIDE: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Default, Debug)]
pub struct Reveal(Option<Instant>);

impl Reveal {
    /// True while the secret may be shown. Hides it once the time is up.
    pub fn on(&mut self, ctx: &egui::Context) -> bool {
        let Some(since) = self.0 else {
            return false;
        };
        match AUTO_HIDE.checked_sub(since.elapsed()) {
            Some(left) => {
                ctx.request_repaint_after(left);
                true
            }
            None => {
                self.0 = None;
                false
            }
        }
    }

    pub fn toggle(&mut self) {
        self.0 = if self.0.is_some() {
            None
        } else {
            Some(Instant::now())
        };
    }

    pub fn hide(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_by_default_and_toggles() {
        let ctx = egui::Context::default();
        let mut r = Reveal::default();
        assert!(!r.on(&ctx));
        r.toggle();
        assert!(r.on(&ctx));
        r.toggle();
        assert!(!r.on(&ctx));
    }

    #[test]
    fn expires() {
        let ctx = egui::Context::default();
        let mut r = Reveal(Some(Instant::now() - AUTO_HIDE - Duration::from_secs(1)));
        assert!(!r.on(&ctx));
        assert!(r.0.is_none());
    }
}
