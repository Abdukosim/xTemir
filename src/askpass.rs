//! The window `ssh` opens (through `SSH_ASKPASS`) when it needs a password,
//! a key passphrase or a host key confirmation and has no terminal.

use std::io::Write;
use std::sync::{Arc, Mutex};

use eframe::egui;
use zeroize::Zeroizing;

type Answer = Arc<Mutex<Option<Zeroizing<String>>>>;

struct Prompt {
    text: String,
    input: Zeroizing<String>,
    secret: bool,
    /// Whether the window offers to save the password.
    can_save: bool,
    save: bool,
    /// A host key question: buttons instead of typing "yes".
    confirm: bool,
    answer: Answer,
}

impl Prompt {
    fn answer_with(&self, ui: &egui::Ui, text: &str) {
        *self.answer.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Zeroizing::new(text.to_string()));
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn host_key(&self, ui: &mut egui::Ui) {
        ui.heading(crate::lang::tr("A new server: do you trust it?"));
        egui::ScrollArea::vertical()
            .max_height(110.0)
            .show(ui, |ui| ui.label(crate::lang::msg(&self.text)));
        ui.weak(crate::lang::msg(&format!(
            "\"Yes\" saves its key in {}",
            crate::ssh::known_hosts_path()
        )));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if crate::ui::primary(ui, crate::lang::tr("Yes, trust and save")).clicked() {
                self.answer_with(ui, "yes");
            }
            if crate::ui::danger(ui, crate::lang::tr("No")).clicked() {
                self.answer_with(ui, "no");
            }
            if crate::ui::secondary(ui, crate::lang::tr("Cancel")).clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }
}

impl Prompt {
    /// The window is one dialog card in the colours of the theme.
    fn frame(ui: &egui::Ui) -> egui::Frame {
        egui::Frame::new()
            .fill(ui.visuals().window_fill)
            .inner_margin(egui::Margin::same(18))
    }
}

impl eframe::App for Prompt {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.confirm {
            egui::CentralPanel::default()
                .frame(Self::frame(ui))
                .show(ui, |ui| self.host_key(ui));
            return;
        }
        egui::CentralPanel::default()
            .frame(Self::frame(ui))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(110.0)
                    .show(ui, |ui| ui.label(crate::lang::msg(&self.text)));
                let field = ui.add(
                    egui::TextEdit::singleline(&mut *self.input)
                        .password(self.secret)
                        .desired_width(f32::INFINITY),
                );
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.memory(|m| m.focused().is_none()) && !enter {
                    field.request_focus();
                }
                if self.can_save {
                    ui.checkbox(&mut self.save, crate::lang::tr("Save password"));
                }
                ui.horizontal(|ui| {
                    let ok = crate::ui::primary(ui, crate::lang::tr("OK")).clicked() || enter;
                    let cancel = crate::ui::secondary(ui, crate::lang::tr("Cancel")).clicked();
                    if ok {
                        if self.can_save && self.save && !self.input.is_empty() {
                            crate::offer::save(&self.text, &self.input);
                        }
                        *self.answer.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(self.input.clone());
                    }
                    if ok || cancel {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
    }
}

/// In a shell tab stderr is the terminal itself: warnings from the graphics
/// libraries must not appear in the middle of the session.
fn silence_stderr() {
    #[cfg(unix)]
    if let Ok(null) = std::fs::OpenOptions::new().write(true).open("/dev/null") {
        use std::os::fd::AsRawFd;
        // SAFETY: both descriptors are open; `dup2` only repoints stderr.
        unsafe { libc::dup2(null.as_raw_fd(), libc::STDERR_FILENO) };
    }
}

/// Returns the process exit code: 0 with the answer on stdout, 1 if cancelled.
pub fn run(text: String) -> i32 {
    silence_stderr();
    let answer: Answer = Arc::default();
    let result = answer.clone();
    // Host key questions expect a visible "yes" or a fingerprint.
    let confirm = text.contains("(yes/no");
    let secret = !confirm;
    let can_save = !confirm && crate::offer::can_save(&text);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("xTemir: SSH")
            .with_inner_size([
                520.0,
                if confirm {
                    240.0
                } else if can_save {
                    235.0
                } else {
                    220.0
                },
            ])
            .with_always_on_top(),
        ..Default::default()
    };
    let shown = eframe::run_native(
        "xtemir-askpass",
        options,
        Box::new(move |cc| {
            // The look of the main window: the same theme, font size and skin.
            let sessions = crate::config::Store::default_path();
            let settings =
                crate::settings::Settings::load(&crate::settings::Settings::path_for(&sessions));
            let _ = crate::theme::load_custom(&crate::theme::dir_of(&sessions));
            let _ = crate::lang::select(&settings.language, &crate::lang::dir_of(&sessions));
            crate::theme::apply(&cc.egui_ctx, &settings);
            Ok(Box::new(Prompt {
                text,
                input: Zeroizing::default(),
                secret,
                can_save,
                save: true,
                confirm,
                answer,
            }))
        }),
    );
    let answer = result.lock().unwrap_or_else(|e| e.into_inner()).take();
    match (shown, answer) {
        (Ok(()), Some(answer)) => {
            let mut out = std::io::stdout();
            let written = writeln!(out, "{}", answer.as_str()).and_then(|_| out.flush());
            i32::from(written.is_err())
        }
        _ => {
            // Cancelled: stop `ssh` itself, or it asks again (3 tries).
            stop_parent();
            1
        }
    }
}

/// Ends the `ssh` that started this helper.
fn stop_parent() {
    use sysinfo::{Pid, ProcessesToUpdate, System};
    let Ok(mut system) = System::new() else {
        return;
    };
    let me = Pid::from_u32(std::process::id());
    system.refresh_processes(ProcessesToUpdate::Some(&[me]), true);
    let Some(parent) = system.process(me).and_then(|p| p.parent()) else {
        return;
    };
    system.refresh_processes(ProcessesToUpdate::Some(&[parent]), true);
    if let Some(p) = system.process(parent) {
        p.kill();
    }
}
