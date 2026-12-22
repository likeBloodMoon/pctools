//! The Tweaks page: Windows settings, startup apps and optional services,
//! each switched with a preview first and switched back the same way.

use std::collections::BTreeSet;
use std::sync::Arc;

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::action::{ActionResult, Mode, Status};
use pctools_core::journal;
use pctools_core::log::Logger;
use pctools_core::model::StartupItem;
use pctools_core::probe::SystemProbe;
use pctools_core::services::{self, ServiceBackups, StartType};
use pctools_core::tweaks::{self, Backups, Category, Hive, Registry, State, Value, catalogue::TWEAKS};
use pctools_win::servicectl::{self, Target};

use crate::demo;
use crate::job::Job;
use crate::theme::p;
use crate::ui::{self, Level};
use crate::widgets::{self, Answer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Tweaks,
    Startup,
    Services,
}

/// What the preview and run below a row are for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pending {
    Tweak(&'static str, bool),
    Service(&'static str, Target),
}

type ServiceStates = Vec<(&'static str, Vec<(&'static str, Option<(StartType, bool)>)>)>;

pub struct TweaksPage {
    tab: Tab,
    states: Job<Vec<(&'static str, Result<State, String>)>>,
    home_edition: bool,
    pending: Option<Pending>,
    job: Job<ActionResult>,
    startup: Job<Result<Vec<StartupItem>, String>>,
    startup_note: Option<String>,
    services: Job<ServiceStates>,
    /// A tweak that needs Explorer restarted was applied in this session.
    explorer_dirty: bool,
    /// The finished run in `job` has been reacted to.
    seen: bool,
    /// The run in `job` changes something, rather than previews it.
    applying: bool,
    /// Only this group is listed.
    group: Option<Category>,
    /// Only tweaks with these words are listed.
    filter: String,
    /// Tweaks whose rows are open to their details.
    pub(crate) open: BTreeSet<&'static str>,
    /// A tweak to scroll into view once its row is drawn.
    reveal: Option<&'static str>,
    /// PC Tools' journal and saved tweak values, read when a row first
    /// opens and again after each change.
    records: Option<(Vec<journal::Entry>, Backups)>,
}

pub(crate) fn registry() -> &'static dyn Registry {
    if demo::enabled() {
        &demo::reg::DEMO
    } else {
        &pctools_win::WinRegistry
    }
}

pub(crate) fn service_lookup(name: &str) -> Option<(StartType, bool)> {
    if demo::enabled() {
        demo::reg::service(name)
    } else {
        pctools_win::servicectl::state(name)
    }
}

impl TweaksPage {
    pub fn new() -> Self {
        let home_edition = matches!(
            registry().get(Hive::Machine, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "EditionID"),
            Ok(Some(Value::Str(e))) if e.starts_with("Core")
        );
        Self {
            tab: Tab::Tweaks,
            states: Job::Idle,
            home_edition,
            pending: None,
            job: Job::Idle,
            startup: Job::Idle,
            startup_note: None,
            services: Job::Idle,
            explorer_dirty: false,
            seen: true,
            applying: false,
            group: None,
            filter: String::new(),
            open: BTreeSet::new(),
            reveal: None,
            records: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.states.is_running() || self.job.is_running() || self.startup.is_running() || self.services.is_running()
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        self.states = Job::spawn(ctx, || TWEAKS.iter().map(|t| (t.id, tweaks::state(registry(), t))).collect());
        self.startup = Job::spawn(ctx, || {
            if demo::enabled() {
                demo::DemoProbe.startup_items()
            } else {
                pctools_win::WindowsProbe.startup_items()
            }
            .map_err(|e| format!("{e:#}"))
        });
        self.services = Job::spawn(ctx, || {
            services::OPTIONAL
                .iter()
                .map(|s| (s.id, s.names.iter().map(|n| (*n, service_lookup(n))).collect()))
                .collect()
        });
    }

    /// A tweak, startup app or service is being changed now.
    pub fn applying(&self) -> bool {
        self.applying && self.job.is_running()
    }

    fn start(&mut self, ctx: &egui::Context, pending: Pending, mode: Mode, is_admin: bool, logger: &Arc<Logger>) {
        if mode == Mode::Apply && !crate::work::free(ctx) {
            return;
        }
        self.applying = mode == Mode::Apply;
        self.pending = Some(pending);
        self.seen = false;
        let logger = Arc::clone(logger);
        self.job = Job::spawn(ctx, move || {
            let r = match pending {
                Pending::Tweak(id, on) => {
                    let path = Backups::default_path();
                    let mut b = Backups::load(&path);
                    let t = tweaks::catalogue::find(id).expect("known tweak");
                    let r = tweaks::set(registry(), t, on, mode, is_admin, &mut b);
                    if mode == Mode::Apply && !demo::enabled() {
                        let _ = b.save(&path);
                    }
                    let (title, undo) = journal::tweak(t, on);
                    logger.record(&r, &title, undo);
                    r
                }
                Pending::Service(id, target) => {
                    let path = ServiceBackups::default_path();
                    let mut b = ServiceBackups::load(&path);
                    let svc = services::find(id).expect("known service");
                    let r = servicectl::change_with(svc, target, mode, is_admin, &mut b, &service_lookup);
                    if mode == Mode::Apply && !demo::enabled() {
                        let _ = b.save(&path);
                    }
                    let set = match target {
                        Target::Disabled => Some(StartType::Disabled),
                        Target::Manual => Some(StartType::Manual),
                        Target::Restore => None,
                    };
                    let (title, undo) = journal::service(svc, set);
                    logger.record(&r, &title, undo);
                    if mode == Mode::Apply && set.is_some() && r.status == Status::Success && !demo::enabled() {
                        pctools_win::receipts::open_start_time(title.clone());
                    }
                    r
                }
            };
            if mode == Mode::Apply {
                logger.info(format!("{}: {:?}, {}", r.action, r.status, r.detail));
            }
            r
        });
    }
}

impl TweaksPage {
    pub fn show_startup(&mut self) {
        self.tab = Tab::Startup;
    }

    pub fn show_services(&mut self) {
        self.tab = Tab::Services;
    }

    /// Opens a tweak's row and scrolls to it.
    pub fn show_tweak(&mut self, id: &'static str) {
        self.tab = Tab::Tweaks;
        self.group = None;
        self.filter.clear();
        self.open.insert(id);
        self.reveal = Some(id);
    }
}

#[cfg(test)]
impl TweaksPage {
    pub fn show_group(&mut self, group: Option<Category>, filter: &str) {
        self.tab = Tab::Tweaks;
        self.pending = None;
        self.open.clear();
        self.group = group;
        self.filter = filter.into();
    }
}

/// Whether every word is somewhere in the tweak's title, description or id.
fn has_words(tw: &tweaks::Tweak, words: &str) -> bool {
    let text = format!("{} {} {}", tw.title, tw.description, tw.id).to_lowercase();
    words.to_lowercase().split_whitespace().all(|w| text.contains(w))
}

pub fn page(t: &mut TweaksPage, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    t.job.poll();
    t.states.poll();
    t.startup.poll();
    t.services.poll();
    if matches!(t.states, Job::Idle) {
        t.refresh(ui.ctx());
        if demo::enabled() {
            // Screenshots: show a preview without clicking.
            t.start(ui.ctx(), Pending::Tweak("start-suggestions", true), Mode::Preview, is_admin, logger);
        }
    }
    // A finished run changes what the switches show; react to it once.
    if !t.seen
        && let Some(r) = t.job.done()
        && r.mode == Mode::Apply
    {
        t.seen = true;
        t.records = None;
        if r.status == Status::Success
            && let Some(Pending::Tweak(id, true)) = t.pending
            && tweaks::catalogue::find(id).is_some_and(|tw| tw.after == tweaks::After::Explorer)
        {
            t.explorer_dirty = true;
        }
        let ctx = ui.ctx().clone();
        t.refresh(&ctx);
    }

    ui::page_header(
        ui,
        "Tweaks",
        "Windows settings, startup apps and services. Every change shows what it does first, and switches back the same way.",
    );
    ui::tabs(
        ui,
        &mut t.tab,
        &[
            (Tab::Tweaks, "Settings"),
            (Tab::Startup, "Startup apps"),
            (Tab::Services, "Services"),
        ],
    );
    match t.tab {
        Tab::Tweaks => tweaks_tab(t, ui, is_admin, logger),
        Tab::Startup => startup_tab(t, ui, is_admin, logger),
        Tab::Services => services_tab(t, ui, is_admin, logger),
    }
}

/// The preview or result under a row, with Apply when it is a preview.
fn result_panel(t: &mut TweaksPage, ui: &mut Ui, this: Pending, is_admin: bool, needs_admin: bool, logger: &Arc<Logger>) {
    if t.pending != Some(this) {
        return;
    }
    // Tweak rows have no icon; service rows do.
    let left = if matches!(this, Pending::Tweak(..)) { 18 } else { 54 };
    if t.job.is_running() {
        ui::row_details_from(ui, left, |ui| ui::working(ui, "Working…"));
        return;
    }
    let Some(r) = t.job.done() else { return };
    let waiting = crate::work::running(ui.ctx()).map(|what| format!("Waits for {what} to finish."));
    let blocked = if needs_admin && !is_admin {
        Some(ui::NEEDS_ADMIN)
    } else {
        waiting.as_deref()
    };
    let answer = widgets::change_details(ui, left, r, blocked, |_| {});
    let (apply, cancel) = (answer == Answer::Apply, answer == Answer::Cancel);
    if apply {
        t.start(ui.ctx(), this, Mode::Apply, is_admin, logger);
    }
    if cancel {
        t.pending = None;
    }
}

fn tweaks_tab(t: &mut TweaksPage, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    let pal = p();
    if t.explorer_dirty {
        ui::info_bar(
            ui,
            Level::Info,
            "",
            "Some changes show up after Explorer restarts. Sign out and back in, or restart Explorer from Task Manager.",
        );
        ui.add_space(8.0);
    }
    let Some(states) = t.states.done().cloned() else {
        ui::loading_card(ui, "Reading the current settings…");
        return;
    };
    let applied = states.iter().filter(|(_, s)| matches!(s, Ok(State::On))).count();
    // On a wide window a switch far from its title is hard to pair with
    // it: the list keeps to a narrower column of its own.
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(1000.0));
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("tweak-group")
                .icon(ui::combo_caret)
                .selected_text(t.group.map_or("All groups", Category::label))
                .width(200.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut t.group, None, "All groups");
                    for c in Category::ALL {
                        ui.selectable_value(&mut t.group, Some(c), c.label());
                    }
                });
            let edit = ui.add(
                egui::TextEdit::singleline(&mut t.filter)
                    .hint_text("Filter, such as \"bluetooth\"")
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width(240.0)
                    .margin(egui::vec2(8.0, 6.0)),
            );
            edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Filter the settings"));
            ui.label(RichText::new(format!("{applied} of {} applied", TWEAKS.len())).color(pal.text2));
        });
        let listed = |tw: &tweaks::Tweak| t.group.is_none_or(|g| g == tw.category) && has_words(tw, &t.filter);
        let shown: Vec<_> = TWEAKS.iter().filter(|tw| listed(tw)).collect();
        if shown.is_empty() {
            ui.add_space(12.0);
            ui::secondary(ui, "No setting matches.");
        }
        for category in Category::ALL {
            if !shown.iter().any(|tw| tw.category == category) {
                continue;
            }
            ui::section(ui, category.label());
            for &tw in shown.iter().filter(|tw| tw.category == category) {
                let state = states
                    .iter()
                    .find(|(id, _)| *id == tw.id)
                    .map(|(_, s)| s.clone())
                    .unwrap_or(Err("not read".into()));
                let blocked = tw.pro_only && t.home_edition;
                let mut clicked = false;
                let mut description = tw.description.to_string();
                if tw.after != tweaks::After::Now {
                    description.push_str(&format!(" {}.", tw.after.label()));
                }
                let open = t.open.contains(tw.id);
                let row = ui::settings_row(ui, "", tw.title, &description, |ui| {
                    if tw.pro_only {
                        ui::badge(ui, "Pro and up", if blocked { pal.caution } else { pal.text3 });
                    }
                    let no_admin = tw.needs_admin() && !is_admin;
                    if no_admin {
                        ui::admin_badge(ui);
                    }
                    match &state {
                        Ok(s) => {
                            // The title is the change; this says whether it is made.
                            let label = match s {
                                State::On => "Applied",
                                State::Off => "Not applied",
                                State::Partly => "Partly applied",
                            };
                            ui::fixed(ui, 104.0, egui::Align::Max, |ui| ui.label(RichText::new(label).color(pal.text2)));
                            // Without admin the switch still previews; Apply,
                            // under it, says why it can't run.
                            let why = if blocked {
                                "Windows Home ignores this policy."
                            } else {
                                "Waits for the change that is running to finish."
                            };
                            clicked = ui::switch(ui, *s == State::On, *s == State::Partly, !blocked && !t.job.is_running())
                                .on_disabled_hover_text(why)
                                .clicked();
                        }
                        Err(e) => {
                            ui.label(RichText::new(format!("Could not read: {e}")).small().color(pal.caution));
                        }
                    }
                    if ui::caret(ui, open, "What it writes, how it switches back, and when PC Tools changed it").clicked() {
                        if open {
                            t.open.remove(tw.id);
                        } else {
                            t.open.insert(tw.id);
                        }
                    }
                });
                if t.reveal == Some(tw.id) {
                    row.scroll_to_me(Some(egui::Align::Min));
                    t.reveal = None;
                }
                ui.add_space(4.0);
                if clicked && let Ok(s) = &state {
                    let p = Pending::Tweak(tw.id, *s != State::On);
                    t.start(ui.ctx(), p, Mode::Preview, is_admin, logger);
                }
                if open {
                    tweak_details(t, ui, tw, logger);
                }
                if let Ok(s) = &state {
                    result_panel(t, ui, Pending::Tweak(tw.id, *s != State::On), is_admin, tw.needs_admin(), logger);
                }
            }
        }
    });
}

/// What a tweak writes, what switching it off puts back, and when PC Tools
/// changed it on this PC, as the lower part of the tweak's row.
fn tweak_details(t: &mut TweaksPage, ui: &mut Ui, tw: &tweaks::Tweak, logger: &Logger) {
    let pal = p();
    let (entries, saved) = t.records.get_or_insert_with(|| {
        let entries = logger.journal().map(|j| j.read().entries).unwrap_or_default();
        (entries, Backups::load(&Backups::default_path()))
    });
    let has_backup = saved.0.contains_key(tw.id);
    // Tweak rows have no icon, so their text starts at the row's edge.
    ui::row_details_from(ui, 18, |ui| {
        ui::fact_tiles(
            ui,
            &[
                (icon::CLOCK, "Takes effect", tw.after.short().to_string()),
                (
                    icon::SHIELD,
                    "Rights",
                    if tw.needs_admin() { "Administrator" } else { "Your account" }.to_string(),
                ),
                (
                    icon::WINDOWS_LOGO,
                    "Windows",
                    if tw.pro_only { "Pro and up" } else { "Every edition" }.to_string(),
                ),
                (
                    icon::ARROW_COUNTER_CLOCKWISE,
                    "Switching back",
                    if has_backup {
                        "Puts back what was there"
                    } else {
                        "Writes Windows' default"
                    }
                    .to_string(),
                ),
            ],
        );

        ui.add_space(14.0);
        ui.label(RichText::new("What it writes").font(crate::theme::semibold(14.0)).color(pal.text));
        ui.add_space(4.0);
        // A long registry path wraps rather than widening the details past
        // the row; the other two columns hold short values.
        egui::Grid::new(("writes", tw.id))
            .num_columns(3)
            .spacing([24.0, 6.0])
            .max_col_width((ui.available_width() - 260.0).max(160.0))
            .show(ui, |ui| {
                ui.label(RichText::new("Registry value").small().color(pal.text3));
                ui.label(RichText::new("Applied").small().color(pal.text3));
                ui.label(RichText::new("Windows' default").small().color(pal.text3));
                ui.end_row();
                for s in tw.settings {
                    ui.add(egui::Label::new(RichText::new(s.path()).monospace().size(12.0).color(pal.text2)).wrap());
                    ui.label(RichText::new(s.on.label()).color(pal.text));
                    ui.label(RichText::new(s.off.label()).color(pal.text2));
                    ui.end_row();
                }
            });

        ui.add_space(14.0);
        ui.label(
            RichText::new("Changed by PC Tools")
                .font(crate::theme::semibold(14.0))
                .color(pal.text),
        );
        ui.add_space(4.0);
        let mine: Vec<_> = entries.iter().rev().filter(|e| e.action == tw.id).collect();
        if mine.is_empty() {
            ui::caption(ui, "PC Tools hasn't changed it on this PC.");
            return;
        }
        let undone: Vec<u64> = entries.iter().filter_map(|e| e.undoes).collect();
        let titles: Vec<String> = mine.iter().take(6).map(|e| journal::shown_title(&e.title)).collect();
        let events: Vec<_> = mine
            .iter()
            .zip(&titles)
            .map(|(e, title)| ui::Event {
                color: if e.undoes.is_some() || undone.contains(&e.seq) {
                    pal.text3
                } else {
                    pal.accent_text
                },
                when: pctools_core::format::date_time(&e.time),
                title,
                detail: if undone.contains(&e.seq) {
                    "Undone later".into()
                } else {
                    e.detail.clone()
                },
            })
            .collect();
        ui::timeline(ui, &events);
    });
}

fn startup_tab(t: &mut TweaksPage, ui: &mut Ui, is_admin: bool, logger: &Logger) {
    let pal = p();
    ui::secondary(
        ui,
        "Switching an app off here is the same switch as in Task Manager: the app stays installed and its entry stays in place, so you can switch it back on at any time.",
    );
    ui.add_space(8.0);
    if let Some(note) = &t.startup_note {
        ui::info_bar(ui, Level::Caution, "", note);
        ui.add_space(6.0);
    }
    let mut toggle: Option<(usize, bool)> = None;
    match t.startup.done() {
        None => ui::loading_card(ui, "Reading startup apps…"),
        Some(Err(e)) => ui::info_bar(ui, Level::Caution, "Startup apps could not be read", e),
        Some(Ok(items)) => {
            ui::caption(
                ui,
                &format!(
                    "{} of {} start with Windows",
                    items.iter().filter(|i| i.enabled).count(),
                    items.len()
                ),
            );
            ui.add_space(4.0);
            for (i, item) in items.iter().enumerate() {
                let needs_admin = item.toggle.as_ref().is_some_and(|tg| tg.hive == Hive::Machine);
                let can = item.toggle.is_some() && (is_admin || !needs_admin);
                let desc = format!("{} · {}", item.origin(), item.command);
                ui::settings_row(ui, icon::ROCKET_LAUNCH, &item.name, &desc, |ui| {
                    ui.label(RichText::new(if item.enabled { "On" } else { "Off" }).color(pal.text2));
                    let r = ui::switch(ui, item.enabled, false, can).on_disabled_hover_text(if item.toggle.is_none() {
                        "A RunOnce entry runs once and removes itself; it cannot be switched off."
                    } else {
                        "Starts for every user, so switching it needs administrator rights."
                    });
                    if r.clicked() {
                        toggle = Some((i, !item.enabled));
                    }
                });
                ui.add_space(4.0);
            }
        }
    }
    if let (Some((i, on)), Some(Ok(items))) = (toggle, t.startup.done_mut()) {
        let item = &mut items[i];
        let result = if demo::enabled() {
            Ok(())
        } else {
            pctools_win::set_startup_enabled(item.toggle.as_ref().expect("switchable"), on).map_err(|e| format!("{e:#}"))
        };
        match result {
            Ok(()) => {
                item.enabled = on;
                t.startup_note = None;
                let (title, undo) = journal::startup(item.toggle.as_ref().expect("switchable"), &item.name, on);
                logger.note("startup", &title, "", undo);
                if !on && !demo::enabled() {
                    pctools_win::receipts::open_start_time(format!("Turned off {} at startup", item.name));
                }
            }
            Err(e) => t.startup_note = Some(format!("Could not switch {}: {e}", item.name)),
        }
    }
}

fn services_tab(t: &mut TweaksPage, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    ui::secondary(
        ui,
        "Only services on this list can be changed here, each with what stops working without it. Security, update, network and sign-in services are never touched. The first change saves the original setting, and Restore puts it back.",
    );
    ui.add_space(8.0);
    let Some(rows) = t.services.done().cloned() else {
        ui::loading_card(ui, "Reading services…");
        return;
    };
    let saved = ServiceBackups::load(&ServiceBackups::default_path());
    for (id, states) in rows {
        let svc = services::find(id).expect("known service");
        let installed: Vec<_> = states.iter().filter_map(|(n, s)| s.map(|s| (*n, s))).collect();
        let summary = if installed.is_empty() {
            "Not installed".to_string()
        } else {
            let (start, running) = installed[0].1;
            // The same words as the button; Windows says Manual.
            let label = if start == StartType::Manual {
                "Starts when needed"
            } else {
                start.label()
            };
            format!("{label}{}", if running { " · running" } else { "" })
        };
        let mut action: Option<Target> = None;
        let description = format!("{} Without it: {}\nNow: {summary}.", svc.what, svc.cost);
        ui::settings_row(ui, icon::GEAR_SIX, svc.title, &description, |ui| {
            if installed.is_empty() {
                return;
            }
            // Two buttons at most, so the text beside them keeps its room.
            let all = |st: StartType| installed.iter().all(|(_, s)| s.0 == st);
            if svc.names.iter().any(|n| saved.0.contains_key(*n)) {
                if ui::button(ui, icon::ARROW_COUNTER_CLOCKWISE, "Restore").clicked() {
                    action = Some(Target::Restore);
                }
            } else if !all(StartType::Manual)
                && !all(StartType::Disabled)
                && ui::button(ui, icon::HAND_TAP, "Start when needed")
                    .on_hover_text("Windows calls this Manual: it starts when something asks for it.")
                    .clicked()
            {
                action = Some(Target::Manual);
            }
            if !all(StartType::Disabled) && ui::button(ui, icon::PROHIBIT, "Disable").clicked() {
                action = Some(Target::Disabled);
            }
        });
        ui.add_space(4.0);
        if let Some(target) = action {
            t.start(ui.ctx(), Pending::Service(id, target), Mode::Preview, is_admin, logger);
        }
        for target in [Target::Disabled, Target::Manual, Target::Restore] {
            result_panel(t, ui, Pending::Service(id, target), is_admin, true, logger);
        }
    }
}
