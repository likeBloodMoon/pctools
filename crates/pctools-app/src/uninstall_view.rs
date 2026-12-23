//! Software's Uninstall tab: every installed program, removing one or many,
//! what each left behind, and the quarantine that goes into.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;

use eframe::egui::{self, Align, Color32, RichText, TextureHandle, Ui};
use egui_phosphor::regular as icon;

use pctools_core::action::{ActionResult, Mode, Status};
use pctools_core::format::{count, date, format_bytes};
use pctools_core::log::Logger;
use pctools_core::steps::{Outcome as Ended, Steps};
use pctools_core::uninstall::facts::Facts;
use pctools_core::uninstall::forced::{self, Forced};
use pctools_core::uninstall::leftovers::{Depth, Evidence, Leftover};
use pctools_core::uninstall::plan::Plan;
use pctools_core::uninstall::quarantine::Session;
use pctools_core::uninstall::{Program, Source};
use pctools_win::uninstall::{self, Icon};

use crate::demo;
use crate::job::Job;
use crate::theme::{self, p};
use crate::ui::{self, Level};

const LARGE: u64 = 1 << 30;
/// Not opened for this long counts as forgotten.
const FORGOTTEN_DAYS: i64 = 180;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Show {
    #[default]
    All,
    Large,
    Forgotten,
    Store,
    Broken,
}

impl Show {
    const ALL: [(Show, &'static str); 5] = [
        (Show::All, "All programs"),
        (Show::Large, "Larger than 1 GB"),
        (Show::Forgotten, "Not opened for 6 months"),
        (Show::Store, "From the Store"),
        (Show::Broken, "Already gone, only listed"),
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Sort {
    #[default]
    Name,
    Size,
    Installed,
    Opened,
}

impl Sort {
    const ALL: [(Sort, &'static str); 4] = [
        (Sort::Name, "By name"),
        (Sort::Size, "Largest first"),
        (Sort::Installed, "Newest first"),
        (Sort::Opened, "Longest unopened first"),
    ];
}

/// One removed program and what it left.
pub struct Removed {
    program: Program,
    result: ActionResult,
    leftovers: Vec<Leftover>,
    picked: Vec<bool>,
}

struct Proposed {
    programs: Vec<Program>,
    plans: Vec<Plan>,
}

pub struct UninstallView {
    list: Job<Result<Vec<Program>, String>>,
    facts: Job<Vec<Facts>>,
    sizes: Job<Vec<Option<u64>>>,
    icons: Option<Receiver<(usize, Icon)>>,
    textures: Vec<Option<TextureHandle>>,
    /// The entry's source and key: what is ticked and which rows are open.
    picked: BTreeSet<String>,
    open: BTreeSet<String>,
    heights: Vec<f32>,
    filter: String,
    show: Show,
    sort: Sort,
    quiet: bool,
    deep: bool,
    restore_point: bool,
    proposed: Option<Proposed>,
    scroll: bool,
    run: Job<Vec<Removed>>,
    steps: Arc<Steps>,
    /// Stop before the next program, and stop waiting for this one.
    stop: Arc<AtomicBool>,
    stop_waiting: Arc<AtomicBool>,
    done: Vec<Removed>,
    moving: Job<Vec<ActionResult>>,
    moved: Vec<ActionResult>,
    /// The folder typed for a program that isn't in the list.
    folder: String,
    refused: Option<String>,
    sessions: Option<Vec<(Session, u64)>>,
    /// The session whose "Delete for good" waits for a second press.
    confirm: Option<String>,
}

impl Default for UninstallView {
    fn default() -> Self {
        Self {
            list: Job::Idle,
            facts: Job::Idle,
            sizes: Job::Idle,
            icons: None,
            textures: Vec::new(),
            picked: BTreeSet::new(),
            open: BTreeSet::new(),
            heights: Vec::new(),
            filter: String::new(),
            show: Show::All,
            sort: Sort::Name,
            quiet: true,
            deep: true,
            restore_point: false,
            proposed: None,
            scroll: false,
            run: Job::Idle,
            steps: Arc::default(),
            stop: Arc::default(),
            stop_waiting: Arc::default(),
            done: Vec::new(),
            moving: Job::Idle,
            moved: Vec::new(),
            folder: String::new(),
            refused: None,
            sessions: None,
            confirm: None,
        }
    }
}

fn id(p: &Program) -> String {
    format!("{:?}|{}", p.source, p.key)
}

impl UninstallView {
    pub fn busy(&self) -> bool {
        self.run.is_running() || self.moving.is_running()
    }

    pub fn has_footer(&self) -> bool {
        matches!(self.list.done(), Some(Ok(l)) if !l.is_empty())
    }

    /// Opens on a removal's plan, or on what one left (for the pictures).
    #[cfg(test)]
    pub fn show_demo(&mut self, finished: bool) {
        let list = demo::uninstall::programs();
        self.proposed = None;
        if finished {
            self.done = demo::uninstall::removed(&list[1])
                .into_iter()
                .map(|(program, result, leftovers)| removed(program, result, leftovers))
                .collect();
        } else {
            self.propose(list.into_iter().take(2).collect());
        }
    }

    fn read(&mut self, ctx: &egui::Context) {
        self.facts = Job::Idle;
        self.sizes = Job::Idle;
        self.icons = None;
        self.textures.clear();
        self.sessions = None;
        self.list = Job::spawn(ctx, || {
            if demo::enabled() {
                return Ok(demo::uninstall::programs());
            }
            // Parts of Windows and of other programs, which Settings hides too.
            uninstall::programs().map(|l| l.into_iter().filter(|p| !p.hidden).collect())
        });
    }

    /// The list is there: ask for what takes longer.
    fn read_details(&mut self, ctx: &egui::Context) {
        let Some(Ok(list)) = self.list.done() else { return };
        if self.facts.is_idle() {
            let l = list.clone();
            self.facts = Job::spawn(ctx, move || {
                if demo::enabled() {
                    demo::uninstall::facts(l.len())
                } else {
                    uninstall::facts(&l)
                }
            });
            let l = list.clone();
            self.sizes = Job::spawn(ctx, move || {
                if demo::enabled() {
                    vec![None; l.len()]
                } else {
                    uninstall::sizes(&l)
                }
            });
            self.textures = vec![None; list.len()];
            if !demo::enabled() {
                let (tx, rx) = std::sync::mpsc::channel();
                let (l, ctx) = (list.clone(), ctx.clone());
                std::thread::spawn(move || {
                    uninstall::icons(&l, 32, |i, icon| {
                        if tx.send((i, icon)).is_ok() {
                            ctx.request_repaint();
                        }
                    });
                });
                self.icons = Some(rx);
            }
        }
        if let Some(rx) = &self.icons {
            // A few a frame, so opening the tab stays smooth.
            for (i, icon) in rx.try_iter().take(16) {
                let image = egui::ColorImage::from_rgba_premultiplied([icon.width, icon.height], &icon.rgba);
                if let Some(slot) = self.textures.get_mut(i) {
                    *slot = Some(ctx.load_texture(format!("program-{i}"), image, egui::TextureOptions::LINEAR));
                }
            }
        }
    }

    /// Measured on disk, or else what its installer registered.
    fn size(&self, i: usize, program: &Program) -> Option<u64> {
        self.sizes
            .done()
            .and_then(|s| s.get(i).copied().flatten())
            .or(program.estimated_size_kib.map(|k| u64::from(k) * 1024))
            .filter(|b| *b > 0)
    }

    fn opened(&self, i: usize) -> Option<i64> {
        self.facts.done()?.get(i)?.last_opened
    }

    /// The rows to show, as places in the list.
    fn rows(&self, list: &[Program]) -> Vec<usize> {
        let words: Vec<String> = self.filter.split_whitespace().map(str::to_lowercase).collect();
        let now = chrono::Local::now().timestamp();
        let mut rows: Vec<usize> = (0..list.len())
            .filter(|&i| {
                let q = &list[i];
                let text = format!("{} {}", q.name, q.publisher.as_deref().unwrap_or_default()).to_lowercase();
                words.iter().all(|w| text.contains(w))
                    && match self.show {
                        Show::All => true,
                        Show::Large => self.size(i, q).is_some_and(|b| b >= LARGE),
                        // Only what Windows did see opened: many programs
                        // start without a shortcut and would all be listed.
                        Show::Forgotten => self.opened(i).is_some_and(|t| now - t > FORGOTTEN_DAYS * 86_400),
                        Show::Store => q.source == Source::Store,
                        Show::Broken => q.broken,
                    }
            })
            .collect();
        match self.sort {
            Sort::Name => {}
            Sort::Size => rows.sort_by_key(|&i| std::cmp::Reverse(self.size(i, &list[i]))),
            Sort::Installed => rows.sort_by_key(|&i| std::cmp::Reverse(list[i].installed)),
            Sort::Opened => rows.sort_by_key(|&i| self.opened(i).unwrap_or(i64::MAX)),
        }
        rows
    }

    fn propose(&mut self, programs: Vec<Program>) {
        let quiet = self.quiet;
        self.proposed = Some(Proposed {
            plans: programs.iter().map(|q| uninstall::plan(q, quiet)).collect(),
            programs,
        });
        self.scroll = true;
        self.done.clear();
        self.moved.clear();
        self.refused = None;
    }

    fn start(&mut self, ctx: &egui::Context, is_admin: bool, logger: &Arc<Logger>) {
        let Some(Proposed { programs, plans }) = self.proposed.take() else {
            return;
        };
        let installed = match self.list.done() {
            Some(Ok(l)) => l.clone(),
            _ => Vec::new(),
        };
        self.steps = Arc::new(Steps::new());
        self.stop = Arc::default();
        self.stop_waiting = Arc::default();
        self.moved.clear();
        let work = Work {
            jobs: programs
                .into_iter()
                .zip(plans)
                .filter(|(_, p)| !matches!(p, Plan::Blocked(_)))
                .collect(),
            installed,
            depth: if self.deep { Depth::Deep } else { Depth::Standard },
            restore_point: self.restore_point && is_admin,
            is_admin,
            steps: Arc::clone(&self.steps),
            stop: Arc::clone(&self.stop),
            stop_waiting: Arc::clone(&self.stop_waiting),
            logger: Arc::clone(logger),
        };
        self.run = Job::spawn(ctx, move || work.run());
    }

    fn move_leftovers(&mut self, ctx: &egui::Context, logger: &Arc<Logger>) {
        let jobs: Vec<(String, Vec<Leftover>)> = self
            .done
            .iter()
            .map(|r| {
                let chosen = r.leftovers.iter().zip(&r.picked).filter(|(_, on)| **on).map(|(l, _)| l.clone());
                (r.program.name.clone(), chosen.collect::<Vec<_>>())
            })
            .filter(|(_, l)| !l.is_empty())
            .collect();
        let logger = Arc::clone(logger);
        self.steps = Arc::new(Steps::new());
        let steps = Arc::clone(&self.steps);
        self.moving = Job::spawn(ctx, move || {
            jobs.iter()
                .map(|(name, chosen)| {
                    steps.begin(format!("Move what is left of {name}"));
                    if demo::enabled() {
                        let text = format!(
                            "{} of {name} moved to quarantine (demo: nothing was).",
                            count(chosen.len() as u64, "leftover")
                        );
                        return ActionResult::simple("leftovers", Mode::Apply, Status::Success, text);
                    }
                    let (r, undo) = uninstall::clear(name, chosen, &steps);
                    logger.info(format!("leftovers of {name} {:?}: {}", r.status, r.detail));
                    logger.record(&r, &format!("Cleared up after: {name}"), undo);
                    steps.finish(r.status.into(), r.detail.clone());
                    r
                })
                .collect()
        });
    }
}

/// A removal's leftovers with the sure ones ticked.
fn removed(program: Program, result: ActionResult, leftovers: Vec<Leftover>) -> Removed {
    Removed {
        picked: leftovers.iter().map(Leftover::preselected).collect(),
        program,
        result,
        leftovers,
    }
}

/// Everything a run needs on its own thread.
struct Work {
    jobs: Vec<(Program, Plan)>,
    installed: Vec<Program>,
    depth: Depth,
    restore_point: bool,
    is_admin: bool,
    steps: Arc<Steps>,
    stop: Arc<AtomicBool>,
    stop_waiting: Arc<AtomicBool>,
    logger: Arc<Logger>,
}

impl Work {
    fn run(mut self) -> Vec<Removed> {
        if demo::enabled() {
            std::thread::sleep(std::time::Duration::from_millis(600));
            let jobs = std::mem::take(&mut self.jobs);
            return jobs
                .iter()
                .flat_map(|(q, _)| demo::uninstall::removed(q))
                .map(|(q, r, l)| removed(q, r, l))
                .collect();
        }
        if self.restore_point {
            self.steps.begin("Make a restore point");
            match pctools_win::repair::create_restore_point("PC Tools: before uninstalling") {
                Ok(_) => self.steps.finish(Ended::Done, "Made."),
                Err(why) => {
                    // Asked for and not there: stop rather than go on without.
                    self.steps.finish(Ended::Failed, why.clone());
                    let text = format!("Nothing was uninstalled: no restore point could be made. {why}");
                    let r = ActionResult::simple("uninstall", Mode::Apply, Status::Failed, text);
                    return self
                        .jobs
                        .into_iter()
                        .take(1)
                        .map(|(q, _)| removed(q, r.clone(), Vec::new()))
                        .collect();
                }
            }
        }
        let mut out = Vec::new();
        for (q, plan) in std::mem::take(&mut self.jobs) {
            if self.stop.load(Ordering::Relaxed) {
                let text = format!("{}: stopped before it started.", q.name);
                self.steps
                    .note(Ended::Skipped, format!("Uninstall {}", q.name), "Stopped before it started.");
                let r = ActionResult::simple(&q.key, Mode::Apply, Status::Skipped, text);
                out.push(removed(q, r, Vec::new()));
                continue;
            }
            self.stop_waiting.store(false, Ordering::Relaxed);
            self.steps.begin(format!("Uninstall {}", q.name));
            let outcome = uninstall::run(&q, &plan, self.is_admin, &self.stop_waiting, &self.steps);
            let r = uninstall::result(&q, &outcome);
            self.logger.info(format!("uninstall {} {:?}: {}", q.name, r.status, r.detail));
            if outcome.removed() && plan != Plan::EntryOnly {
                let (title, undo) = uninstall::journal(&q, &outcome);
                self.logger.record(&r, &title, undo);
            }
            self.steps.finish(r.status.into(), r.detail.clone());
            let mut left = Vec::new();
            if outcome.removed() {
                self.installed = uninstall::without(&self.installed, &q);
                self.steps.begin(format!("Look for what {} left behind", q.name));
                left = uninstall::leftovers(&q, &self.installed, self.depth);
                self.steps
                    .finish(Ended::Done, format!("{} found.", count(left.len() as u64, "item")));
            }
            out.push(removed(q, r, left));
        }
        out
    }
}

pub fn footer(v: &mut UninstallView, ui: &mut Ui) {
    let Some(Ok(list)) = v.list.done() else { return };
    let chosen: Vec<Program> = list.iter().filter(|q| v.picked.contains(&id(q))).cloned().collect();
    let bytes: u64 = list
        .iter()
        .enumerate()
        .filter(|(_, q)| v.picked.contains(&id(q)))
        .filter_map(|(i, q)| v.size(i, q))
        .sum();
    ui.horizontal(|ui| {
        let ok = !chosen.is_empty() && !v.busy();
        if ui::primary_enabled(ui, ok, icon::MAGNIFYING_GLASS, "Preview uninstall").clicked() {
            v.propose(chosen.clone());
        }
        let size = if bytes > 0 {
            format!(", {}", format_bytes(bytes))
        } else {
            String::new()
        };
        ui::caption(ui, &format!("{} selected{size}", chosen.len()));
    });
}

pub fn view(v: &mut UninstallView, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    v.list.poll();
    v.facts.poll();
    v.sizes.poll();
    v.moving.poll();
    let was = v.run.is_running();
    v.run.poll();
    if was && !v.run.is_running() {
        if let Job::Done(done) = std::mem::take(&mut v.run) {
            v.done = done;
        }
        v.picked.clear();
        v.scroll = true;
        v.read(ui.ctx());
    }
    if let Job::Done(moved) = &v.moving {
        v.moved = moved.clone();
        v.moving = Job::Idle;
        // What went is off the list; what stayed can be tried again.
        for r in &mut v.done {
            let mut keep = r.picked.iter().map(|on| !on);
            r.leftovers.retain(|_| keep.next().unwrap_or(true));
            r.picked = vec![false; r.leftovers.len()];
        }
        v.sessions = None;
    }
    if v.list.is_idle() {
        v.read(ui.ctx());
    }
    v.read_details(ui.ctx());

    ui::info_bar(
        ui,
        Level::Info,
        "",
        "Runs each program's own uninstaller, waits until it is really done, then lists what was left behind. Leftovers are moved to quarantine, where they can be put back until you delete them.",
    );
    ui.add_space(12.0);

    if std::mem::take(&mut v.scroll) {
        ui.scroll_to_cursor(Some(Align::TOP));
    }
    if v.busy() {
        running_card(v, ui);
    } else if v.proposed.is_some() {
        plan_card(v, ui, is_admin, logger);
    } else {
        done_cards(v, ui, logger);
    }
    list_rows(v, ui);
    not_listed(v, ui);
    quarantine(v, ui, is_admin, logger);
}

fn running_card(v: &mut UninstallView, ui: &mut Ui) {
    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
            let step = v.steps.current().unwrap_or_else(|| "Starting".into());
            ui::working(ui, &step);
            if v.run.is_running() {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let stopping = v.stop.load(Ordering::Relaxed);
                    if ui::button_enabled(
                        ui,
                        !stopping,
                        icon::STOP,
                        if stopping { "Stopping…" } else { "Stop after this one" },
                    )
                    .clicked()
                    {
                        v.stop.store(true, Ordering::Relaxed);
                    }
                    if ui::button(ui, icon::SKIP_FORWARD, "Stop waiting")
                        .on_hover_text("Moves on from an uninstaller that hangs. Nothing is closed.")
                        .clicked()
                    {
                        v.stop_waiting.store(true, Ordering::Relaxed);
                    }
                });
            }
        });
        ui.add_space(6.0);
        crate::steps_view::show(ui, "uninstall", &v.steps);
    });
    ui.add_space(12.0);
}

fn plan_card(v: &mut UninstallView, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    let pal = p();
    let (mut start, mut cancel, mut replan) = (false, false, false);
    let Some(proposed) = &v.proposed else { return };
    ui::card(ui, |ui| {
        ui.label(RichText::new("This will").font(theme::semibold(16.0)).color(pal.text));
        ui.add_space(4.0);
        for (q, plan) in proposed.programs.iter().zip(&proposed.plans) {
            let r = uninstall::preview(q, plan);
            let color = if r.status == Status::Skipped { pal.caution } else { pal.text };
            ui.label(RichText::new(&r.detail).color(color));
            for c in &r.changes {
                ui.label(RichText::new(format!("      {}", c.what)).small().color(pal.text2));
            }
        }
        let forced = proposed.plans.iter().all(|p| *p == Plan::EntryOnly);
        ui.add_space(8.0);
        if !forced {
            replan |= ui::check_label(
                ui,
                &mut v.quiet,
                "Without a window, where the installer has a documented switch for it",
            )
            .changed();
        }
        ui::check_label(
            ui,
            &mut v.deep,
            "Look for leftovers in startup, services, tasks, firewall rules and right-click menus too",
        );
        if is_admin {
            ui::check_label(ui, &mut v.restore_point, "Make a restore point first");
        } else if proposed.plans.iter().any(needs_admin) {
            ui.add_space(4.0);
            ui::caption(
                ui,
                "Windows asks for permission for each program installed for everyone. To also move its leftovers out of Program Files in one go, restart PC Tools as administrator first (at the bottom left).",
            );
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let runs = proposed.plans.iter().filter(|p| !matches!(p, Plan::Blocked(_))).count();
            let label = if forced {
                "Look for leftovers".to_string()
            } else {
                format!("Uninstall {runs}")
            };
            let ok = runs > 0 && crate::work::free(ui.ctx());
            start = ui::primary_enabled(ui, ok, if forced { icon::MAGNIFYING_GLASS } else { icon::TRASH }, &label).clicked();
            cancel = ui::button(ui, icon::X, "Cancel").clicked();
        });
        if !forced {
            ui::caption(
                ui,
                "An uninstalled program can't be put back from here; you would install it again.",
            );
        }
        crate::work::note(ui);
    });
    ui.add_space(12.0);
    if replan && let Some(proposed) = &mut v.proposed {
        proposed.plans = proposed.programs.iter().map(|q| uninstall::plan(q, v.quiet)).collect();
    }
    if cancel {
        v.proposed = None;
    } else if start {
        v.start(ui.ctx(), is_admin, logger);
    }
}

fn needs_admin(plan: &Plan) -> bool {
    match plan {
        Plan::Run(c) => c.needs_admin,
        Plan::Recipe(_) => true,
        _ => false,
    }
}

fn level(status: Status) -> Level {
    match status {
        Status::Success => Level::Good,
        Status::Warning => Level::Caution,
        Status::Failed => Level::Bad,
        Status::Skipped => Level::Neutral,
    }
}

fn result_line(ui: &mut Ui, r: &ActionResult) {
    let l = level(r.status);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(l.icon()).color(l.color()));
        ui.label(RichText::new(&r.detail).color(p().text));
    });
}

fn done_cards(v: &mut UninstallView, ui: &mut Ui, logger: &Arc<Logger>) {
    if v.done.is_empty() && v.moved.is_empty() {
        return;
    }
    let pal = p();
    let (mut go, mut close) = (false, false);
    ui::card(ui, |ui| {
        for r in &v.done {
            result_line(ui, &r.result);
        }
        for r in &v.moved {
            result_line(ui, r);
        }
        if v.done.iter().any(|r| r.result.restart_required) {
            ui.add_space(4.0);
            ui::info_bar(ui, Level::Info, "", "Restart Windows to finish.");
        }
        for (n, r) in v.done.iter_mut().enumerate().filter(|(_, r)| !r.leftovers.is_empty()) {
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!("Left behind by {}", r.program.name))
                    .font(theme::semibold(14.0))
                    .color(pal.text),
            );
            for (i, l) in r.leftovers.iter().enumerate() {
                ui.push_id((n, i), |ui| leftover_row(ui, l, &mut r.picked[i]));
            }
        }
        let picked: usize = v.done.iter().map(|r| r.picked.iter().filter(|on| **on).count()).sum();
        let any = v.done.iter().any(|r| r.leftovers.iter().any(Leftover::movable));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if any {
                let ok = picked > 0 && crate::work::free(ui.ctx());
                go = ui::primary_enabled(ui, ok, icon::ARCHIVE, &format!("Move {picked} to quarantine")).clicked();
            }
            close = ui::button(ui, icon::CHECK, if any { "Leave the rest" } else { "Done" }).clicked();
        });
        if any {
            ui::caption(
                ui,
                "Only what is certainly the program's own starts out ticked. The rest matched by its name: look before you tick it.",
            );
        }
        ui.add_space(6.0);
        crate::steps_view::show(ui, "uninstall-done", &v.steps);
    });
    ui.add_space(12.0);
    if go {
        v.move_leftovers(ui.ctx(), logger);
    }
    if close {
        v.done.clear();
        v.moved.clear();
    }
}

fn leftover_row(ui: &mut Ui, l: &Leftover, on: &mut bool) {
    let pal = p();
    let (label, color) = match l.evidence {
        Evidence::Certain => ("Certain", pal.accent_text),
        Evidence::Likely => ("Likely", pal.caution),
        Evidence::Shared => ("Shared", pal.text3),
    };
    ui.add_space(6.0);
    ui.horizontal_top(|ui| {
        let mut never = false;
        let r = ui::checkbox(ui, if l.movable() { on } else { &mut never }, l.movable());
        if !l.movable() {
            r.on_hover_text(if l.evidence == Evidence::Shared {
                "Another installed program uses this, so it stays."
            } else {
                "Listed so you know about it. PC Tools doesn't move this kind."
            });
        }
        ui::fixed(ui, 64.0, Align::Min, |ui| ui::badge(ui, label, color));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(egui::Label::new(RichText::new(&l.path).monospace().size(12.5).color(pal.text)).wrap());
            let mut note = l.reason.clone();
            if l.bytes > 0 {
                note.push_str(&format!(" · {}", format_bytes(l.bytes)));
            }
            if l.has_documents {
                note.push_str(" · holds documents, look inside first");
            }
            ui.add(egui::Label::new(RichText::new(note).small().color(pal.text2)).wrap());
        });
    });
}

fn choice<T: PartialEq + Copy>(ui: &mut Ui, salt: &str, now: &mut T, all: &[(T, &str)]) {
    let text = all.iter().find(|(v, _)| v == now).map_or("", |(_, t)| *t);
    egui::ComboBox::from_id_salt(salt)
        .icon(ui::combo_caret)
        .selected_text(text)
        .width(190.0)
        .show_ui(ui, |ui| {
            for (v, t) in all {
                ui.selectable_value(now, *v, *t);
            }
        });
}

/// The programs, laying out only the rows in view: a PC can have hundreds.
fn list_rows(v: &mut UninstallView, ui: &mut Ui) {
    let list = match v.list.done() {
        Some(Ok(l)) => l.clone(),
        Some(Err(e)) => {
            ui::info_bar(ui, Level::Caution, "", e);
            return;
        }
        None => {
            ui::loading_card(ui, "Reading installed programs…");
            return;
        }
    };
    let busy = v.busy();
    let mut again = false;
    ui.horizontal(|ui| {
        choice(ui, "uninstall-show", &mut v.show, &Show::ALL);
        choice(ui, "uninstall-sort", &mut v.sort, &Sort::ALL);
        ui.add(
            egui::TextEdit::singleline(&mut v.filter)
                .hint_text("Find a program or its maker")
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(220.0),
        );
        again = ui::button_enabled(ui, !busy, icon::ARROWS_CLOCKWISE, "Check again").clicked();
    });
    ui.add_space(8.0);
    let rows = v.rows(&list);
    ui::caption(ui, &format!("{} of {}", rows.len(), count(list.len() as u64, "program")));
    if v.show == Show::Forgotten {
        ui::caption(
            ui,
            "Only programs Windows saw you open from Start, the taskbar or Explorer. One that never shows up there isn't listed here.",
        );
    }
    if v.heights.len() != list.len() {
        v.heights = vec![65.0; list.len()];
    }
    let clip = ui.clip_rect();
    let focus = ui.memory(|m| m.focused().is_some());
    let mut skipped = 0.0;
    for (n, &i) in rows.iter().enumerate() {
        let top = ui.cursor().top() + skipped;
        // With the keyboard in use, a row on either side stays reachable.
        let reach = if focus { 140.0 } else { 0.0 };
        if n != 0 && (top + v.heights[i] < clip.top() - reach || top > clip.bottom() + reach) {
            skipped += v.heights[i];
            continue;
        }
        if skipped > 0.0 {
            ui.add_space(std::mem::take(&mut skipped));
        }
        let top = ui.cursor().top();
        let scope = ui.scope_id().with(("program", i));
        ui.scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| program_row(v, ui, i, &list[i], busy));
        v.heights[i] = ui.cursor().top() - top;
    }
    ui.add_space(skipped);
    if again {
        v.read(ui.ctx());
    }
}

fn program_row(v: &mut UninstallView, ui: &mut Ui, i: usize, q: &Program, busy: bool) {
    let pal = p();
    let key = id(q);
    let mut parts: Vec<String> = Vec::new();
    parts.extend(q.publisher.clone());
    parts.extend(q.version.clone());
    parts.extend(v.size(i, q).map(format_bytes));
    if let Some(d) = &q.installed {
        parts.push(format!("installed {}", date(d)));
    }
    if let Some(t) = v.opened(i).and_then(|t| chrono::DateTime::from_timestamp(t, 0)) {
        parts.push(format!("opened {}", date(&t.with_timezone(&chrono::Local))));
    }
    let facts = v.facts.done().and_then(|f| f.get(i)).cloned().unwrap_or_default();
    let blocked = match uninstall_blocked(q) {
        Some(why) => Some(why),
        None if q.broken => Some("Already gone"),
        None => None,
    };
    let texture = v.textures.get(i).and_then(Option::as_ref).map(TextureHandle::id);
    let glyph = if texture.is_some() { " " } else { icon::APP_WINDOW };
    let mut on = v.picked.contains(&key);
    let open = v.open.contains(&key);
    let row = ui::settings_row(ui, glyph, &q.name, &parts.join(" · "), |ui| {
        if !facts.running.is_empty() {
            ui::badge(ui, "Running", pal.accent_text);
        }
        if let Some(why) = blocked {
            ui::badge(ui, why, if q.broken { pal.caution } else { pal.text3 });
        }
        if uninstall_blocked(q).is_none() {
            if ui::checkbox(ui, &mut on, !busy).changed() {
                if on {
                    v.picked.insert(key.clone());
                } else {
                    v.picked.remove(&key);
                }
                v.proposed = None;
            }
        } else {
            ui::icon_space(ui);
        }
        if ui::caret(ui, open, "Where it is and how it is uninstalled").clicked() {
            if open {
                v.open.remove(&key);
            } else {
                v.open.insert(key.clone());
            }
        }
    });
    if let Some(texture) = texture {
        let at = egui::pos2(row.rect.left() + 18.0 + 14.0, row.rect.center().y);
        let rect = egui::Rect::from_center_size(at, egui::Vec2::splat(26.0));
        let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        ui.painter().image(texture, rect, uv, Color32::WHITE);
    }
    if open {
        ui::row_details(ui, |ui| {
            let mut rows: Vec<(&str, String)> = vec![("Installed for", uninstall::installed_for(q))];
            let mut add = |label, text: Option<String>| rows.extend(text.map(|t| (label, t)));
            add("Folder", q.install_location.clone());
            add("Uninstaller", q.uninstall_string.clone());
            add("Running now", (!facts.running.is_empty()).then(|| facts.running.join(", ")));
            add(
                "Opened",
                (facts.launches > 0).then(|| pctools_core::format::times(u64::from(facts.launches)) + " that Windows counted"),
            );
            add(
                "Size",
                v.size(i, q).map(|b| {
                    let measured = v.sizes.done().and_then(|s| s.get(i).copied().flatten()).is_some();
                    format!(
                        "{} {}",
                        format_bytes(b),
                        if measured { "measured on disk" } else { "by its installer's word" }
                    )
                }),
            );
            ui::facts(ui, &format!("{key}-facts"), &rows);
            if let Some(dir) = q.install_location.as_ref().filter(|d| std::path::Path::new(d).is_dir()) {
                ui.add_space(8.0);
                if ui::button(ui, icon::FOLDER_OPEN, "Open its folder").clicked() {
                    crate::widgets::open_folder(std::path::Path::new(dir));
                }
            }
        });
    }
}

/// Why a program can't be picked at all, in two or three words.
fn uninstall_blocked(q: &Program) -> Option<&'static str> {
    match &q.source {
        Source::User { current: false, .. } => Some("Another account's"),
        // Reads no file: the full plan does, and this runs every frame.
        _ => match pctools_core::uninstall::plan::plan(q, false, false) {
            Plan::Blocked("No uninstaller is registered") => Some("No uninstaller"),
            Plan::Blocked(_) => Some("Stays"),
            _ => None,
        },
    }
}

/// A program that isn't in the list, by its folder.
fn not_listed(v: &mut UninstallView, ui: &mut Ui) {
    let Some(Ok(list)) = v.list.done() else { return };
    let list = list.clone();
    ui.add_space(16.0);
    ui::section(ui, "Not in the list?");
    ui::secondary(
        ui,
        "Give its folder or its .exe. Nothing is run: PC Tools lists what belongs to that folder, and you choose what goes to quarantine.",
    );
    let mut look = false;
    ui.horizontal(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(&mut v.folder)
                .hint_text(r"C:\Program Files\Old Program")
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(420.0),
        );
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        look = ui::button_enabled(ui, !v.folder.trim().is_empty() && !v.busy(), icon::MAGNIFYING_GLASS, "Look").clicked() || enter;
    });
    if look && !v.folder.trim().is_empty() && !v.busy() {
        match forced::prepare(&v.folder, &list, &uninstall::roots()) {
            Forced::Ready(q) => v.propose(vec![*q]),
            Forced::Installed(i) => {
                v.refused = Some(format!(
                    "{} is installed there. Tick it in the list above, so its own uninstaller runs.",
                    list[i].name
                ));
                v.filter = list[i].name.clone();
                v.show = Show::All;
            }
            Forced::Refused(why) => v.refused = Some(why),
        }
    }
    if let Some(why) = &v.refused {
        ui.add_space(6.0);
        ui::info_bar(ui, Level::Caution, "", why);
    }
}

/// What a button does to one quarantine session.
type OnSession = fn(&str) -> ActionResult;

fn quarantine(v: &mut UninstallView, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    let sessions = v.sessions.get_or_insert_with(|| {
        let all = if demo::enabled() {
            demo::uninstall::sessions()
        } else {
            uninstall::sessions()
        };
        all.into_iter()
            .map(|s| {
                let bytes = s.bytes();
                (s, bytes)
            })
            .collect()
    });
    if sessions.is_empty() {
        return;
    }
    ui.add_space(16.0);
    ui::section(ui, "In quarantine");
    let mut act: Option<(String, OnSession, &'static str)> = None;
    for (s, bytes) in sessions.iter() {
        let Some(sid) = s.dir.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let mut text = vec![session_date(&sid), count(s.held() as u64, "item")];
        if *bytes > 0 {
            text.push(format_bytes(*bytes));
        }
        let denied = s.denied();
        if denied > 0 {
            text.push(format!("{denied} more need administrator rights"));
        }
        let free = !v.run.is_running() && !v.moving.is_running() && crate::work::free(ui.ctx());
        ui.push_id(&sid, |ui| {
            ui::settings_row(ui, icon::ARCHIVE, &s.app, &text.join(" · "), |ui| {
                if denied > 0 && ui::button_enabled(ui, free && is_admin, icon::SHIELD_STAR, "Move the rest").clicked() {
                    act = Some((sid.clone(), uninstall::finish, "Cleared up after"));
                }
                if ui::button_enabled(ui, free, icon::ARROW_COUNTER_CLOCKWISE, "Put back").clicked() {
                    act = Some((sid.clone(), uninstall::put_back, "Put back"));
                }
                if ui::button_enabled(ui, free, icon::TRASH, "Delete…").clicked() {
                    v.confirm = Some(sid.clone());
                }
            });
            if v.confirm.as_ref() == Some(&sid) {
                ui::row_details(ui, |ui| {
                    ui.label(RichText::new("Its files and settings are deleted for good and can't be put back.").color(p().text));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui::primary_enabled(ui, free, icon::TRASH, "Delete for good").clicked() {
                            act = Some((sid.clone(), uninstall::delete, "Deleted for good"));
                            v.confirm = None;
                        }
                        if ui::button(ui, icon::X, "Cancel").clicked() {
                            v.confirm = None;
                        }
                    });
                });
            }
        });
    }
    if let Some((sid, f, what)) = act {
        let app = sessions
            .iter()
            .find(|(s, _)| s.dir.ends_with(&sid))
            .map(|(s, _)| s.app.clone())
            .unwrap_or_default();
        let logger = Arc::clone(logger);
        v.done.clear();
        v.steps = Arc::new(Steps::new());
        v.scroll = true;
        let steps = Arc::clone(&v.steps);
        v.moving = Job::spawn(ui.ctx(), move || {
            steps.begin(format!("{what}: {app}"));
            let r = if demo::enabled() {
                ActionResult::simple("leftovers", Mode::Apply, Status::Success, "Demo data: nothing was changed.")
            } else {
                f(&sid)
            };
            logger.info(format!("quarantine {sid} {:?}: {}", r.status, r.detail));
            if !demo::enabled() {
                logger.record(&r, &format!("{what}: {app}"), None);
            }
            steps.finish(r.status.into(), r.detail.clone());
            vec![r]
        });
    }
}

/// "20261223-091500" as "23 Dec 2026, 09:15".
fn session_date(id: &str) -> String {
    chrono::NaiveDateTime::parse_from_str(id.get(..15).unwrap_or(id), "%Y%m%d-%H%M%S")
        .map(|t| pctools_core::format::date_time(&t))
        .unwrap_or_else(|_| id.to_string())
}
