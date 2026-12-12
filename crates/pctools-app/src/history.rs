//! The History page: everything PC Tools changed on this PC, with Undo
//! where a change can be put back; and what changed on the PC from any
//! cause, from snapshots of how it is set up.

use std::sync::Arc;

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::action::{ActionResult, Status};
use pctools_core::journal::{Entry, Read};
use pctools_core::log::Logger;

use crate::job::Job;
use crate::theme::{self, p};
use crate::ui::{self, Level};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Ours,
    Pc,
    Receipts,
}

#[derive(Default)]
pub struct HistoryPage {
    tab: Tab,
    changes: crate::changes::Changes,
    read: Option<Read>,
    /// The change waiting for "Undo it", by sequence number.
    confirm: Option<u64>,
    job: Job<(u64, ActionResult)>,
    show_undone: bool,
    receipts: crate::receipts_view::ReceiptsView,
}

impl HistoryPage {
    #[cfg(test)]
    pub fn show_receipts(&mut self) {
        self.tab = Tab::Receipts;
    }

    pub fn busy(&self) -> bool {
        self.job.is_running() || self.changes.busy()
    }

    fn reload(&mut self, logger: &Logger) {
        self.read = Some(logger.journal().map(|j| j.read()).unwrap_or_default());
    }
}

pub fn page(h: &mut HistoryPage, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    let pal = p();
    let was = h.job.is_running();
    h.job.poll();
    if h.read.is_none() || (was && !h.job.is_running()) {
        h.reload(logger);
    }
    ui::page_header(
        ui,
        "History",
        "What PC Tools changed, with undo, and what changed on this PC from any cause.",
    );
    ui::tabs(
        ui,
        &mut h.tab,
        &[
            (Tab::Ours, "PC Tools' changes"),
            (Tab::Receipts, "Did it help?"),
            (Tab::Pc, "What changed on this PC"),
        ],
    );
    if h.tab == Tab::Receipts {
        crate::receipts_view::view(&mut h.receipts, ui);
        return;
    }
    if h.tab == Tab::Pc {
        crate::changes::view(&mut h.changes, ui, logger);
        return;
    }
    let Some(read) = h.read.take() else { return };

    if let Some((seq, r)) = h.job.done() {
        let l = match r.status {
            Status::Success => Level::Good,
            Status::Warning => Level::Caution,
            Status::Failed => Level::Bad,
            Status::Skipped => Level::Neutral,
        };
        ui::info_bar(ui, l, &format!("Change #{seq}"), &r.detail);
        ui.add_space(12.0);
    }
    if read.damaged > 0 {
        ui::info_bar(
            ui,
            Level::Caution,
            "",
            &format!(
                "{} in the journal could not be read and are skipped.",
                pctools_core::format::count(read.damaged as u64, "line")
            ),
        );
        ui.add_space(8.0);
    }

    let changes: Vec<&Entry> = read.entries.iter().rev().filter(|e| e.undoes.is_none()).collect();
    if changes.is_empty() {
        ui::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::CLOCK_COUNTER_CLOCKWISE).size(24.0).color(pal.text3));
                ui.vertical(|ui| {
                    ui.label(RichText::new("Nothing changed yet").font(theme::semibold(15.0)).color(pal.text));
                    ui::caption(ui, "Cleanups, tweaks, repairs, updates and every other change show up here.");
                });
            });
        });
        h.read = Some(read);
        return;
    }

    ui.horizontal(|ui| {
        let undone = changes.iter().filter(|e| read.is_undone(e.seq)).count();
        let line = count_line(changes.len(), undone, read.undoable().len(), h.show_undone);
        ui.label(RichText::new(line).color(pal.text2));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui::check_label(ui, &mut h.show_undone, "Show undone");
        });
    });
    ui.add_space(8.0);

    let mut day = String::new();
    for e in changes {
        let undone = read.is_undone(e.seq);
        if undone && !h.show_undone {
            continue;
        }
        let this_day = e.time.format("%A, %-d %B %Y").to_string();
        if this_day != day {
            ui::section(ui, &this_day);
            day = this_day;
        }
        ui.push_id(e.seq, |ui| {
            let sub = if e.detail.is_empty() {
                e.time.format("%H:%M").to_string()
            } else {
                format!("{} · {}", e.time.format("%H:%M"), e.detail)
            };
            let glyph = if undone {
                icon::ARROW_COUNTER_CLOCKWISE
            } else if e.undo.is_some() {
                icon::SLIDERS_HORIZONTAL
            } else {
                icon::CHECK
            };
            ui::settings_row(ui, glyph, &e.title, &sub, |ui| {
                if undone {
                    ui::badge(ui, "Undone", pal.text3);
                } else if let Some(u) = &e.undo {
                    if h.confirm == Some(e.seq) {
                        if ui::primary_enabled(ui, crate::work::free(ui.ctx()), icon::ARROW_COUNTER_CLOCKWISE, "Undo it")
                            .on_hover_text(u.describe())
                            .clicked()
                        {
                            let entry = e.clone();
                            let logger = Arc::clone(logger);
                            h.confirm = None;
                            h.job = Job::spawn(ui.ctx(), move || {
                                let undoer = pctools_win::journal::Undoer {
                                    registry: crate::tweaks::registry(),
                                    service_lookup: &crate::tweaks::service_lookup,
                                    is_admin,
                                };
                                (entry.seq, undoer.undo(&entry, &logger))
                            });
                        }
                        if ui::button(ui, icon::X, "Cancel").clicked() {
                            h.confirm = None;
                        }
                    } else if ui::button_enabled(ui, !h.job.is_running(), icon::ARROW_COUNTER_CLOCKWISE, "Undo")
                        .on_hover_text(u.describe())
                        .clicked()
                    {
                        h.confirm = Some(e.seq);
                    }
                } else {
                    ui::badge(ui, "Permanent", pal.text3);
                }
            });
            if h.confirm == Some(e.seq)
                && let Some(u) = &e.undo
            {
                ui::caption(ui, &format!("      Undo will: {}.", u.describe()));
            }
        });
    }
    if let Some(j) = logger.journal() {
        ui.add_space(12.0);
        ui::caption(ui, &format!("Kept in {}", j.path().display()));
    }
    h.read = Some(read);
}

/// The line over the list, counting what the list shows: undone changes
/// are hidden unless asked for.
fn count_line(changes: usize, undone: usize, undoable: usize, show_undone: bool) -> String {
    let count = |n: usize| pctools_core::format::count(n as u64, "change");
    match (undone, show_undone) {
        (n, false) if n == changes => format!(
            "{} undone, hidden · tick Show undone to see {}",
            count(n),
            if n == 1 { "it" } else { "them" }
        ),
        (0, _) => format!("{} · {undoable} can be undone", count(changes)),
        (_, true) => format!("{} · {undoable} can be undone · {undone} undone", count(changes)),
        (_, false) => format!(
            "{} shown · {undoable} can be undone · {undone} undone, hidden",
            count(changes - undone)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_matches_the_rows_shown() {
        assert_eq!(count_line(8, 2, 4, false), "6 changes shown · 4 can be undone · 2 undone, hidden");
        assert_eq!(count_line(8, 2, 4, true), "8 changes · 4 can be undone · 2 undone");
        assert_eq!(count_line(3, 0, 1, false), "3 changes · 1 can be undone");
        assert_eq!(count_line(1, 1, 0, false), "1 change undone, hidden · tick Show undone to see it");
        assert_eq!(
            count_line(3, 3, 0, false),
            "3 changes undone, hidden · tick Show undone to see them"
        );
        assert_eq!(count_line(3, 3, 0, true), "3 changes · 0 can be undone · 3 undone");
    }
}
