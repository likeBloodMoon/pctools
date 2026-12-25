//! The Classic Windows tab on Software: older parts of Windows, which of
//! them are on this PC, and bringing each back or taking it away again.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, Ui};

use pctools_core::action::{ActionResult, Mode, Status};
use pctools_core::classic::{Entry, Group, How, Item, State};
use pctools_core::log::Logger;
use pctools_core::steps::Steps;

use crate::demo;
use crate::job::Job;
use crate::software::{Batch, batch_card};
use crate::theme::p;
use crate::ui::{self, Level};

/// What a row's button asked for.
#[derive(Clone)]
struct Ask {
    item: &'static Item,
    back: bool,
    source: Option<PathBuf>,
}

#[derive(Default)]
pub struct ClassicView {
    list: Job<Vec<Entry>>,
    /// Working out the plan: DISM takes a few seconds to answer.
    preview: Job<ActionResult>,
    ask: Option<Ask>,
    /// A plan that can't run, and why.
    refused: Option<ActionResult>,
    batch: Batch,
    /// An older Windows to copy from, when the usual places have none.
    source: String,
}

fn change(ask: &Ask, mode: Mode, is_admin: bool, steps: &Steps, logger: &Logger) -> ActionResult {
    let source = ask.source.as_deref();
    if demo::enabled() {
        demo::classic::change(ask.item, ask.back, source, mode, steps)
    } else {
        pctools_win::classic::change(ask.item, ask.back, source, mode, is_admin, steps, logger)
    }
}

impl ClassicView {
    pub fn busy(&self) -> bool {
        self.list.is_running() || self.preview.is_running() || self.batch.busy()
    }

    /// Whether it is changing Windows now, not only reading.
    pub fn changing(&self) -> bool {
        self.batch.busy()
    }

    fn read(&mut self, ctx: &egui::Context, is_admin: bool) {
        self.list = Job::spawn(ctx, move || {
            if demo::enabled() {
                demo::classic::list()
            } else {
                pctools_win::classic::list(is_admin)
            }
        });
    }

    fn propose(&mut self, ctx: &egui::Context, ask: Ask, is_admin: bool, logger: &Arc<Logger>) {
        self.batch.plan = None;
        self.batch.job = Job::Idle;
        self.refused = None;
        self.ask = Some(ask.clone());
        let logger = Arc::clone(logger);
        self.preview = Job::spawn(ctx, move || change(&ask, Mode::Preview, is_admin, &Steps::new(), &logger));
    }

    /// Opens the plan for one item, for pictures.
    #[cfg(test)]
    pub fn show_plan(&mut self, ctx: &egui::Context, id: &str) {
        let ask = Ask {
            item: pctools_core::classic::find(id).unwrap(),
            back: true,
            source: None,
        };
        let logger = Arc::new(Logger::at(None));
        self.propose(ctx, ask, true, &logger);
    }
}

pub fn view(v: &mut ClassicView, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    let was_busy = v.batch.busy();
    v.list.poll();
    v.preview.poll();
    v.batch.job.poll();
    if v.list.is_idle() || (was_busy && !v.batch.busy()) {
        v.read(ui.ctx(), is_admin);
    }
    if matches!(v.preview, Job::Done(_))
        && let Job::Done(r) = std::mem::take(&mut v.preview)
    {
        match r.status {
            Status::Success | Status::Warning => v.batch.propose(vec![r]),
            _ => v.refused = Some(r),
        }
    }

    ui::secondary(
        ui,
        "Bring back parts of older Windows. They come from Windows itself, from Microsoft, or from a Windows of your own.",
    );
    ui.add_space(8.0);
    if v.preview.is_running() {
        ui::loading_card(ui, "Asking Windows what this would change…");
        ui.add_space(12.0);
    }
    if let Some(r) = &v.refused {
        let level = if r.status == Status::Failed { Level::Caution } else { Level::Info };
        ui::info_bar(ui, level, "", &r.detail);
        ui.add_space(12.0);
    }
    let ask = v.ask.clone();
    let (label, allowed) = match &ask {
        Some(a) => (if a.back { a.item.verb() } else { "Take away" }, is_admin || !a.item.needs_admin()),
        None => ("Bring back", false),
    };
    if batch_card(ui, &mut v.batch, label, allowed)
        && let Some(ask) = ask
    {
        let logger = Arc::clone(logger);
        v.batch
            .start(ui.ctx(), move |steps, _| vec![change(&ask, Mode::Apply, is_admin, steps, &logger)]);
    }

    let Some(list) = v.list.done() else {
        ui::loading_card(ui, "Asking Windows which parts it has…");
        return;
    };
    let list = list.clone();
    let free = !v.busy();
    let mut wanted = None;
    for group in Group::ALL {
        let rows: Vec<&Entry> = list.iter().filter(|e| e.group == group).collect();
        if rows.is_empty() {
            continue;
        }
        ui::section(ui, group.title());
        if !group.note().is_empty() {
            ui::secondary(ui, group.note());
            ui.add_space(4.0);
        }
        let source = v.source.trim().trim_matches('"').trim().to_string();
        for e in rows {
            if let Some(back) = row(ui, e, free, group == Group::OwnCopy && !source.is_empty()) {
                wanted = Some(Ask {
                    item: e.item(),
                    back,
                    source: (group == Group::OwnCopy && !source.is_empty()).then(|| PathBuf::from(&source)),
                });
            }
        }
        if group == Group::OwnCopy {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui::secondary(ui, "Look somewhere else:");
                ui.add(
                    egui::TextEdit::singleline(&mut v.source)
                        .hint_text(r"D:\ or E:\Backup\Windows")
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width(360.0),
                );
            });
        }
        ui.add_space(8.0);
    }
    if let Some(ask) = wanted {
        v.propose(ui.ctx(), ask, is_admin, logger);
    }
}

/// One item. Returns whether to bring it back (true) or take it away.
/// `given` is that the user named a folder to copy from.
fn row(ui: &mut Ui, e: &Entry, free: bool, given: bool) -> Option<bool> {
    let pal = p();
    let item = e.item();
    let mut asked = None;
    let mut text = e.what.to_string();
    if let Some(why) = e.state.why() {
        text = format!("{text} {why}");
    }
    let next = match item.how {
        How::Tweak { settings, next, .. } if e.state == State::Here && !settings.is_empty() => Some((settings, next)),
        How::Gone(instead) => {
            text = format!("{text} {instead}");
            None
        }
        _ => None,
    };
    if let Some((_, next)) = next {
        text = format!("{text} {next}");
    }
    ui.push_id(e.id, |ui| {
        ui::settings_row(ui, e.title, &text, |ui| {
            if let How::Store(query) = item.how {
                if ui::button(ui, "Open in the Store").clicked() && !demo::enabled() {
                    crate::widgets::open_settings(&pctools_win::classic::store_search(query));
                }
                return;
            }
            let color = match e.state {
                State::Here => pal.good,
                State::Restart | State::Unknown(_) => pal.caution,
                _ => pal.text3,
            };
            // "Can come back" is said by the button.
            if e.state != State::Off {
                ui::badge(ui, e.state.label(), color);
            }
            if e.id == "dotnet35"
                && matches!(e.state, State::Unavailable(_))
                && ui::button(ui, "Get it from Microsoft").clicked()
                && !demo::enabled()
            {
                pctools_win::updates::open_article(pctools_core::classic::NET35_PAGE);
            }
            if let Some((settings, _)) = next
                && ui::button(ui, "Open Settings").clicked()
                && !demo::enabled()
            {
                crate::widgets::open_settings(settings);
            }
            if let Some(exe) = &e.open
                && ui::button(ui, "Open").clicked()
                && !demo::enabled()
            {
                let _ = pctools_win::classic::open(exe);
            }
            if e.can_undo && ui::button_enabled(ui, free, "Undo").clicked() {
                asked = Some(false);
            }
            let can = matches!(e.state, State::Off | State::NeedsAdmin) || (given && e.state != State::Here);
            if can && ui::button_enabled(ui, free, item.verb()).clicked() {
                asked = Some(true);
            }
        });
    });
    asked
}
