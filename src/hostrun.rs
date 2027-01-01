//! "Run on hosts": runs a snippet or a script on several SSH hosts at once,
//! each over a connection of its own, and shows what every host answered.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Layout, RichText};

use crate::app::{Action, App};
use crate::config::Session;
use crate::lang::{msg, tr};
use crate::offer::Offer;
use crate::options::widgets::helper;

/// How many hosts work at the same time; the others wait.
const AT_ONCE: usize = 8;
/// The most output kept of one host.
const KEEP: usize = 200_000;

/// What tells one saved host from another while the list may change.
type Key = (String, String, String);

fn key(s: &Session) -> Key {
    (s.folder.clone(), s.name.clone(), s.host.clone())
}

/// A host this window can run a script on.
fn fits(s: &Session) -> bool {
    s.is_ssh() && !s.sftp_only && !s.host.is_empty()
}

#[derive(Clone, Debug, PartialEq)]
enum State {
    Waiting,
    Running,
    /// Ended with this code; `None` when a signal ended it.
    Ended(Option<i32>),
    /// Could not be started.
    Failed,
    Stopped,
}

struct Output {
    state: State,
    text: String,
    cut: bool,
    took: Option<Duration>,
}

impl Output {
    fn add(&mut self, line: &str) {
        if self.text.len() + line.len() > KEEP {
            self.cut = true;
        } else if !self.cut {
            self.text.push_str(line);
        }
    }
}

type Shared = Arc<Mutex<Output>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// One host and its run; dropping it ends its connection.
struct Job {
    session: Session,
    script: String,
    out: Shared,
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    _offer: Option<Offer>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Job {
    fn new(session: Session, script: String) -> Self {
        Self {
            session,
            script,
            out: Arc::new(Mutex::new(Output {
                state: State::Waiting,
                text: String::new(),
                cut: false,
                took: None,
            })),
            stop: Arc::new(AtomicBool::new(false)),
            child: Arc::new(Mutex::new(None)),
            _offer: None,
        }
    }

    fn state(&self) -> State {
        lock(&self.out).state.clone()
    }

    fn busy(&self) -> bool {
        matches!(self.state(), State::Waiting | State::Running)
    }

    fn fail(&self, why: &str) {
        let mut o = lock(&self.out);
        o.state = State::Failed;
        o.add(why);
    }

    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        {
            let mut o = lock(&self.out);
            if matches!(o.state, State::Waiting | State::Running) {
                o.state = State::Stopped;
            }
        }
        if let Some(mut c) = lock(&self.child).take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    /// Runs `command` (an `ssh ... sh -s`) with the script on its input.
    fn start(&mut self, mut command: std::process::Command, ctx: &egui::Context) {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(c) => c,
            Err(e) => return self.fail(&format!("ssh: {e}")),
        };
        lock(&self.out).state = State::Running;
        let began = Instant::now();
        if let Some(mut stdin) = child.stdin.take() {
            let text = wrap(&self.script);
            // On a thread: a long script waits here until the host reads it.
            std::thread::spawn(move || {
                let _ = stdin.write_all(text.as_bytes());
            });
        }
        let stdout = child.stdout.take().map(|r| self.read(r, ctx));
        let stderr = child.stderr.take().map(|r| self.read(r, ctx));
        *lock(&self.child) = Some(child);
        let (out, stop, child) = (self.out.clone(), self.stop.clone(), self.child.clone());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for reader in [stdout, stderr].into_iter().flatten() {
                let _ = reader.join();
            }
            // The output is closed, so `ssh` is about to end. It is asked
            // again and again so that "Stop" never waits for the lock.
            let code = loop {
                if stop.load(Ordering::Relaxed) {
                    break None;
                }
                match lock(&child).as_mut().map(Child::try_wait) {
                    Some(Ok(Some(status))) => break status.code(),
                    Some(Ok(None)) => {}
                    _ => break None,
                }
                std::thread::sleep(Duration::from_millis(30));
            };
            let mut o = lock(&out);
            if o.state == State::Running {
                o.state = State::Ended(code);
            }
            o.took = Some(began.elapsed());
            drop(o);
            ctx.request_repaint();
        });
    }

    fn read(
        &self,
        from: impl std::io::Read + Send + 'static,
        ctx: &egui::Context,
    ) -> std::thread::JoinHandle<()> {
        let (out, ctx) = (self.out.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut from = BufReader::new(from);
            let mut line = Vec::new();
            while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                let text = String::from_utf8_lossy(&line).replace('\r', "");
                if !text.starts_with("Warning: Permanently added") {
                    lock(&out).add(&text);
                }
                line.clear();
                ctx.request_repaint();
            }
        })
    }
}

/// The script as `sh -s` gets it. The braces make `sh` read all of it before
/// the first command runs, and no command can eat the rest as its input.
fn wrap(script: &str) -> String {
    format!("{{ :\n{}\n}} </dev/null\n", script.replace("\r\n", "\n"))
}

/// The names in `{braces}` that not every one of these hosts has a value for.
fn missing(script: &str, hosts: &[Session]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in hosts {
        for m in crate::snippets::expand(script, &crate::snippets::known_vars(s)).1 {
            if !out.contains(&m) {
                out.push(m);
            }
        }
    }
    out
}

/// The script for one host: its own values first, then the typed ones. A name
/// without a value stays as written (it may belong to the script, as in awk).
fn fill(script: &str, session: &Session, typed: &BTreeMap<String, String>) -> String {
    let mut vars: BTreeMap<String, String> = typed
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    vars.extend(crate::snippets::known_vars(session));
    crate::snippets::expand(script, &vars).0
}

/// The window and its runs.
#[derive(Default)]
pub struct HostRun {
    open: bool,
    script: String,
    /// The name of the snippet the script came from.
    picked: String,
    /// That snippet asks before it is sent.
    confirm: bool,
    search: String,
    ticked: BTreeSet<Key>,
    typed: BTreeMap<String, String>,
    /// "Really run?" is on the screen.
    asking: bool,
    jobs: Vec<Job>,
    shown: usize,
}

impl HostRun {
    fn busy(&self) -> bool {
        self.jobs.iter().any(Job::busy)
    }
}

impl App {
    /// Shows the window with these hosts ticked. One that is at work is shown
    /// as it is.
    pub fn open_host_run(&mut self, sessions: &[Session]) {
        let run = self.host_run.get_or_insert_with(HostRun::default);
        run.open = true;
        if !run.busy() && !sessions.is_empty() {
            run.ticked = sessions.iter().filter(|s| fits(s)).map(key).collect();
            run.asking = false;
        }
    }

    /// Puts the script of the window in line for these hosts.
    pub fn start_host_run(&mut self, sessions: Vec<Session>) {
        let Some(run) = self.host_run.as_mut().filter(|r| !r.busy()) else {
            return;
        };
        let what = if run.picked.is_empty() {
            "script"
        } else {
            run.picked.as_str()
        };
        for s in &sessions {
            crate::audit::log("script", &format!("{what}: {} ({})", s.name, s.host));
        }
        run.shown = 0;
        run.jobs = sessions
            .into_iter()
            .map(|s| {
                let script = fill(&run.script, &s, &run.typed);
                Job::new(s, script)
            })
            .collect();
    }

    /// Starts the hosts that wait, a few at a time. Called every frame.
    pub fn host_run_tick(&mut self, ctx: &egui::Context) {
        let Some(mut run) = self.host_run.take() else {
            return;
        };
        let working = run
            .jobs
            .iter()
            .filter(|j| j.state() == State::Running)
            .count();
        let free = AT_ONCE.saturating_sub(working);
        for job in run
            .jobs
            .iter_mut()
            .filter(|j| j.state() == State::Waiting)
            .take(free)
        {
            match self.script_command(&job.session) {
                Ok((command, offer)) => {
                    job._offer = offer;
                    job.start(command, ctx);
                }
                Err(why) => job.fail(&why),
            }
        }
        if run.open || run.busy() {
            self.host_run = Some(run);
        }
    }

    /// `ssh` with a plain `sh` at the other end, with the saved login.
    fn script_command(
        &mut self,
        session: &Session,
    ) -> Result<(std::process::Command, Option<Offer>), String> {
        // These two would end up on the machine in between, not on the host.
        if !session.login_script.is_empty() {
            return Err(tr(
                "This host is reached through a login script; a script cannot be run on it from here.",
            ));
        }
        let mut routed = self.routed(session);
        if !session.gateway.is_empty() {
            let Some((gateway, _)) = self.gateway_of(session) else {
                return Err(tr("The gateway of this host cannot be used."));
            };
            if gateway.sftp_user.trim().is_empty() {
                return Err(tr(
                    "Through a gateway this needs the login of the gateway's Files settings (Options > Servers), so that it reaches this server and not the gateway itself.",
                ));
            }
            routed = self.routed_files(session);
        }
        let effective = self.effective(&routed)?;
        let offer = self.offer(&effective);
        let envs = offer.as_ref().map_or(Vec::new(), |o| o.envs().to_vec());
        let command = crate::ssh::sh_command(&effective, envs).map_err(|e| format!("{e:#}"))?;
        Ok((command, offer))
    }

    pub fn host_run_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.host_run.as_ref().is_some_and(|r| r.open) {
            return;
        }
        let Some(mut run) = self.host_run.take() else {
            return;
        };
        let mut open = true;
        let room = ctx.content_rect();
        let size = egui::vec2(
            (room.width() - 60.0).clamp(420.0, 900.0),
            (room.height() - 90.0).clamp(320.0, 600.0),
        );
        egui::Window::new(tr("Run on hosts"))
            .id(egui::Id::unique("run on hosts"))
            .open(&mut open)
            .default_size(size)
            .default_pos(room.center() - size / 2.0)
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| self.host_run_ui(ui, &mut run, actions));
        run.open = open;
        // Closed while hosts still work: they go on, and the menu brings the
        // window back.
        if open || run.busy() {
            self.host_run = Some(run);
        }
    }

    fn host_run_ui(&self, ui: &mut egui::Ui, run: &mut HostRun, actions: &mut Vec<Action>) {
        let busy = run.busy();
        let top = if run.jobs.is_empty() {
            ui.available_height()
        } else {
            (ui.available_height() * 0.52).max(190.0)
        };
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), top),
            Layout::left_to_right(Align::Min),
            |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2((ui.available_width() * 0.36).max(170.0), top),
                    Layout::top_down(Align::Min),
                    |ui| ui.add_enabled_ui(!busy, |ui| self.pick_hosts(ui, run)),
                );
                ui.separator();
                ui.vertical(|ui| self.pick_script(ui, run, busy, actions));
            },
        );
        if !run.jobs.is_empty() {
            ui.separator();
            results(ui, run);
        }
    }

    fn pick_hosts(&self, ui: &mut egui::Ui, run: &mut HostRun) {
        let needle = run.search.trim().to_lowercase();
        let mut hosts: Vec<&Session> = self
            .store
            .sessions
            .iter()
            .filter(|s| fits(s))
            .filter(|s| {
                needle.is_empty()
                    || [&s.name, &s.host, &s.folder, &s.tags]
                        .iter()
                        .any(|v| v.to_lowercase().contains(&needle))
            })
            .collect();
        hosts.sort_by_key(|s| (s.folder.to_lowercase(), s.name.to_lowercase()));
        let before = run.ticked.clone();
        ui.add(
            egui::TextEdit::singleline(&mut run.search)
                .hint_text(tr("Search…"))
                .desired_width(f32::INFINITY),
        );
        ui.horizontal(|ui| {
            // Both work on what the search shows.
            if crate::ui::secondary(ui, tr("All")).clicked() {
                run.ticked.extend(hosts.iter().map(|s| key(s)));
            }
            if crate::ui::secondary(ui, tr("Clear")).clicked() {
                for s in &hosts {
                    run.ticked.remove(&key(s));
                }
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("run hosts")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if hosts.is_empty() {
                    ui.weak(tr("No SSH hosts found."));
                }
                let mut folder = "";
                for s in hosts {
                    if s.folder != folder {
                        folder = &s.folder;
                        ui.label(RichText::new(folder).weak().strong());
                    }
                    let k = key(s);
                    let mut on = run.ticked.contains(&k);
                    let mut name = s.name.clone();
                    if s.has_prod_tag() {
                        name.push_str("  · PROD");
                    }
                    if crate::menu::check(ui, &mut on, name)
                        .on_hover_text(&s.host)
                        .changed()
                    {
                        if on {
                            run.ticked.insert(k);
                        } else {
                            run.ticked.remove(&k);
                        }
                    }
                }
            });
        if run.ticked != before {
            run.asking = false;
        }
    }

    fn pick_script(
        &self,
        ui: &mut egui::Ui,
        run: &mut HostRun,
        busy: bool,
        actions: &mut Vec<Action>,
    ) {
        let chosen: Vec<Session> = self
            .store
            .sessions
            .iter()
            .filter(|s| fits(s) && run.ticked.contains(&key(s)))
            .cloned()
            .collect();
        egui::ScrollArea::vertical()
            .id_salt("run script")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    let own = self.store.sessions.iter().flat_map(|s| {
                        s.snippets
                            .iter()
                            .map(move |x| (format!("{} ({})", x.name, s.name), x))
                    });
                    let all = self.settings.snippets.iter().map(|x| (x.name.clone(), x));
                    egui::ComboBox::from_id_salt("run snippet")
                        .width(ui.available_width().min(320.0))
                        .selected_text(if run.picked.is_empty() {
                            tr("Choose a snippet…")
                        } else {
                            run.picked.clone()
                        })
                        .show_ui(ui, |ui| {
                            for (name, snippet) in all.chain(own) {
                                if ui.selectable_label(run.picked == name, &name).clicked() {
                                    run.script = snippet.text.clone();
                                    run.confirm = snippet.confirm;
                                    run.picked = name;
                                    run.asking = false;
                                }
                            }
                        });
                    let edit = ui.add(
                        egui::TextEdit::multiline(&mut run.script)
                            .code_editor()
                            .hint_text(tr("or write a script here"))
                            .desired_rows(7)
                            .desired_width(f32::INFINITY),
                    );
                    if edit.changed() {
                        run.asking = false;
                    }
                    for name in missing(&run.script, &chosen) {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{{{name}}}")).monospace());
                            let value = run.typed.entry(name).or_default();
                            let r = ui.add(
                                egui::TextEdit::singleline(value)
                                    .hint_text(tr("empty: stays as written"))
                                    .desired_width(f32::INFINITY),
                            );
                            if r.changed() {
                                run.asking = false;
                            }
                        });
                    }
                });
                let ready = !chosen.is_empty() && !run.script.trim().is_empty();
                let prod: Vec<String> = chosen
                    .iter()
                    .filter(|s| s.has_prod_tag())
                    .map(|s| s.name.clone())
                    .collect();
                if run.asking && !busy {
                    let warn = crate::theme::warn();
                    if prod.is_empty() {
                        ui.colored_label(warn, tr("This snippet asks before it runs."));
                    } else {
                        ui.colored_label(
                            warn,
                            format!("{} {}", tr("These are PROD hosts:"), prod.join(", ")),
                        );
                    }
                }
                ui.horizontal(|ui| {
                    if busy {
                        if crate::ui::danger(ui, tr("Stop")).clicked() {
                            run.jobs.iter().for_each(Job::stop);
                        }
                        return;
                    }
                    let label = if run.asking {
                        tr("Run anyway")
                    } else {
                        msg(&format!("Run on {} hosts", chosen.len()))
                    };
                    let go = ui
                        .add_enabled_ui(ready, |ui| crate::ui::primary(ui, label))
                        .inner
                        .clicked();
                    if run.asking && crate::ui::secondary(ui, tr("Cancel")).clicked() {
                        run.asking = false;
                    } else if go {
                        if !run.asking && (run.confirm || !prod.is_empty()) {
                            run.asking = true;
                        } else {
                            run.asking = false;
                            actions.push(Action::RunOnHosts(chosen));
                        }
                    }
                });
                helper(
                    ui,
                    tr(
                        "Runs in sh over a connection of its own, without a terminal: a command that asks something (a sudo password, an editor) fails or gets no answer. Stop closes the connection; the server may still finish the command.",
                    ),
                );
            });
    }
}

/// The hosts with their states on the left, the output of one on the right.
fn results(ui: &mut egui::Ui, run: &mut HostRun) {
    let height = ui.available_height().max(90.0);
    run.shown = run.shown.min(run.jobs.len().saturating_sub(1));
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        Layout::left_to_right(Align::Min),
        |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2((ui.available_width() * 0.36).max(170.0), height),
                Layout::top_down(Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("run states")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (i, job) in run.jobs.iter().enumerate() {
                                let (text, color) = state_text(ui, &job.state());
                                ui.horizontal(|ui| {
                                    let (dot, _) = ui.allocate_exact_size(
                                        egui::vec2(10.0, 14.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(dot.center(), 4.0, color);
                                    if ui
                                        .selectable_label(run.shown == i, &job.session.name)
                                        .clicked()
                                    {
                                        run.shown = i;
                                    }
                                    ui.label(RichText::new(text).small().color(color));
                                });
                            }
                        });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                let Some(job) = run.jobs.get(run.shown) else {
                    return;
                };
                let (mut text, cut, took) = {
                    let o = lock(&job.out);
                    (o.text.clone(), o.cut, o.took)
                };
                ui.horizontal(|ui| {
                    ui.strong(&job.session.name);
                    if let Some(t) = took {
                        ui.weak(format!("{:.1} s", t.as_secs_f32()));
                    }
                    if crate::ui::secondary(ui, tr("Copy")).clicked() {
                        ui.ctx().copy_text(text.clone());
                    }
                    if run.jobs.len() > 1 && crate::ui::secondary(ui, tr("Copy all")).clicked() {
                        ui.ctx().copy_text(report(&run.jobs));
                    }
                });
                if cut {
                    ui.colored_label(
                        crate::theme::warn(),
                        tr("The output is long; only its beginning is shown."),
                    );
                }
                egui::ScrollArea::both()
                    .id_salt(("run output", run.shown))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if text.is_empty() && !job.busy() {
                            ui.weak(tr("No output."));
                        } else {
                            let view = egui::TextEdit::multiline(&mut text)
                                .code_editor()
                                .frame(egui::Frame::NONE)
                                .desired_width(f32::INFINITY);
                            ui.add(view);
                        }
                    });
            });
        },
    );
}

fn state_text(ui: &egui::Ui, state: &State) -> (String, egui::Color32) {
    let weak = ui.visuals().weak_text_color();
    match state {
        State::Waiting => (tr("Waiting"), weak),
        State::Running => (tr("Running…"), crate::menu::accent()),
        State::Ended(Some(0)) => (tr("Done"), crate::theme::ok()),
        State::Ended(Some(code)) => (msg(&format!("Exit code {code}")), crate::theme::error()),
        State::Ended(None) | State::Failed => (tr("Failed"), crate::theme::error()),
        State::Stopped => (tr("Stopped"), crate::theme::warn()),
    }
}

/// Every host and its output as one text.
fn report(jobs: &[Job]) -> String {
    jobs.iter()
        .map(|j| {
            format!(
                "=== {} ({}) ===\n{}\n",
                j.session.name,
                j.session.host,
                lock(&j.out).text.trim_end()
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(name: &str) -> Session {
        Session {
            name: name.into(),
            host: format!("{name}.example"),
            ..Default::default()
        }
    }

    /// Runs the script in a local `sh`, the way `ssh` would at the other end.
    #[cfg(unix)]
    fn run(script: &str) -> Job {
        let mut job = Job::new(host("a"), script.into());
        let mut command = std::process::Command::new("sh");
        command.arg("-s");
        job.start(command, &egui::Context::default());
        job
    }

    #[cfg(unix)]
    fn wait(job: &Job) -> (State, String) {
        let began = Instant::now();
        while job.busy() && began.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let o = lock(&job.out);
        (o.state.clone(), o.text.clone())
    }

    #[cfg(unix)]
    #[test]
    fn a_script_gives_its_output_and_exit_code() {
        // `cat` must not eat the lines after it; errors are shown too.
        let job = run("echo one\r\ncat\necho two\necho bad >&2\nexit 3 # end");
        let (state, text) = wait(&job);
        assert_eq!(state, State::Ended(Some(3)));
        assert!(text.contains("one\n") && text.contains("two\n") && text.contains("bad\n"));
        assert_eq!(wait(&run("# only a comment")).0, State::Ended(Some(0)));
        let heredoc = run("cat <<X\nin } here\nX\necho after");
        assert_eq!(wait(&heredoc).1, "in } here\nafter\n");
    }

    #[cfg(unix)]
    #[test]
    fn stop_ends_a_running_script_at_once() {
        let job = run("exec sleep 30");
        let began = Instant::now();
        job.stop();
        assert_eq!(wait(&job).0, State::Stopped);
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn long_output_is_cut() {
        let job = Job::new(host("a"), String::new());
        let mut o = lock(&job.out);
        for _ in 0..KEEP {
            o.add("xyz\n");
        }
        assert!(o.cut && o.text.len() <= KEEP);
    }

    #[test]
    fn values_come_from_the_host_then_from_what_was_typed() {
        let mut a = host("a");
        a.vars.insert("dir".into(), "/srv".into());
        let b = host("b");
        let script = "ls {dir} on {host}; awk '{print}' ${HOME}";
        let asked = missing(script, &[a.clone(), b.clone()]);
        assert!(asked.contains(&"dir".to_string()) && !asked.contains(&"host".to_string()));
        let typed = BTreeMap::from([("dir".to_string(), "/tmp".to_string())]);
        assert_eq!(
            fill(script, &a, &typed),
            "ls /srv on a.example; awk '{print}' ${HOME}"
        );
        assert!(fill(script, &b, &typed).starts_with("ls /tmp on b.example"));
    }
}
