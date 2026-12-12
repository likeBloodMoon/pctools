//! The detail view under a run: a small arrow that opens the run's steps as
//! a timeline, each with its state, how long it took, how far it is, what
//! it found and what the tool printed.

use eframe::egui::{self, Align, Align2, Color32, CornerRadius, FontId, Layout, RichText, Sense, Stroke, Ui, Vec2};
use egui_phosphor::regular as icon;

use pctools_core::steps::{Outcome, Step, Steps, clock};

use crate::motion;
use crate::theme::{self, p};

/// Output lines shown under a step before "show all".
const SHORT: usize = 6;

/// Draws the arrow, and the steps when it is open. Closed at first; a step
/// that fails opens it, so the reason is never hidden.
pub fn show(ui: &mut Ui, id_salt: &str, steps: &Steps) {
    let list = steps.snapshot();
    if list.is_empty() {
        return;
    }
    let pal = p();
    let id = ui.make_persistent_id(("steps", id_salt));
    let failed = list.iter().any(|s| s.outcome == Outcome::Failed);
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(failed);
    let now = steps.elapsed_ms();

    let summary = {
        let done = list.iter().filter(|s| s.outcome != Outcome::Running).count();
        let time = clock(list.iter().map(|s| s.ended_ms.unwrap_or(now)).max().unwrap_or(0));
        if done == list.len() {
            format!("{} · {time}", pctools_core::format::count(list.len() as u64, "step"))
        } else {
            format!("{} so far · {time}", pctools_core::format::count(list.len() as u64, "step"))
        }
    };
    let header = ui
        .horizontal(|ui| {
            let turn = motion::toggle(ui.ctx(), id.with("turn"), open, motion::FAST);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            // The arrow points right when closed and down when open.
            let angle = turn * std::f32::consts::FRAC_PI_2;
            let c = rect.center();
            let tip = |x: f32, y: f32| c + Vec2::new(x * angle.cos() - y * angle.sin(), x * angle.sin() + y * angle.cos());
            ui.painter().add(egui::Shape::line(
                vec![tip(-2.0, -4.5), tip(2.5, 0.0), tip(-2.0, 4.5)],
                Stroke::new(1.6, pal.text2),
            ));
            ui.label(RichText::new(if open { "Hide details" } else { "Show details" }).color(pal.text));
            ui.label(RichText::new(summary).small().color(crate::ui::faint(ui)));
        })
        .response;
    let header = crate::ui::click_over(ui, &header).on_hover_cursor(egui::CursorIcon::PointingHand);
    crate::ui::focus_ring(ui, &header, header.rect);
    if header.clicked() {
        open = !open;
    }
    ui.data_mut(|d| d.insert_temp(id, open));
    if !open {
        return;
    }

    ui.add_space(6.0);
    egui::Frame::new()
        .fill(pal.subtle)
        .corner_radius(theme::ROW_RADIUS)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (i, step) in list.iter().enumerate() {
                row(ui, id.with(i), step, now, i + 1 == list.len());
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .small_button(format!("{}  Copy all", icon::COPY))
                    .on_hover_text("Copies every step and its output, to paste into a message or a forum post.")
                    .clicked()
                {
                    ui.ctx().copy_text(steps.as_text());
                }
            });
        });
}

fn mark(outcome: Outcome) -> (&'static str, Color32) {
    let pal = p();
    match outcome {
        Outcome::Running => ("", pal.accent_text),
        Outcome::Done => (icon::CHECK_CIRCLE, pal.good),
        Outcome::Warning => (icon::WARNING, pal.caution),
        Outcome::Failed => (icon::X_CIRCLE, pal.bad),
        Outcome::Skipped => (icon::MINUS_CIRCLE, pal.text3),
    }
}

/// One step: a dot on the timeline, the text and time, then what it said.
fn row(ui: &mut Ui, id: egui::Id, step: &Step, now: u64, last: bool) {
    let pal = p();
    let (glyph, color) = mark(step.outcome);
    let top = ui.cursor().min;
    let gutter = 26.0;
    let inner = ui
        .horizontal(|ui| {
            ui.add_space(gutter);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let text = RichText::new(&step.text).color(pal.text);
                    ui.label(if step.outcome == Outcome::Running { text.strong() } else { text });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(clock(step.duration_ms(now)))
                                .small()
                                .monospace()
                                .color(crate::ui::faint(ui)),
                        );
                    });
                });
                if let Some(fraction) = step.progress {
                    ui.horizontal(|ui| {
                        crate::ui::meter(ui, fraction, (ui.available_width() - 48.0).max(60.0), pal.accent_fill);
                        ui.label(RichText::new(format!("{:.0}%", fraction * 100.0)).small().color(pal.text2));
                    });
                } else if step.outcome == Outcome::Running {
                    working_bar(ui, (ui.available_width() - 48.0).max(60.0));
                }
                if !step.detail.is_empty() {
                    let detail_color = match step.outcome {
                        Outcome::Failed => pal.bad,
                        Outcome::Warning => pal.caution,
                        _ => pal.text2,
                    };
                    ui.add(egui::Label::new(RichText::new(&step.detail).small().color(detail_color)).wrap());
                }
                output(ui, id, step);
            });
        })
        .response;
    // The timeline: a line down to the next step, and this step's mark.
    let center = egui::pos2(top.x + 9.0, top.y + 11.0);
    if !last {
        ui.painter().vline(
            center.x,
            (center.y + 10.0)..=(inner.rect.bottom() + 8.0),
            Stroke::new(1.5, pal.text3.gamma_multiply(0.45)),
        );
    }
    if step.outcome == Outcome::Running {
        spinner(ui, center, color);
    } else {
        ui.painter()
            .text(center, Align2::CENTER_CENTER, glyph, FontId::proportional(16.0), color);
    }
    ui.add_space(8.0);
}

/// What the tool printed: the last few lines, or all of them on request.
fn output(ui: &mut Ui, id: egui::Id, step: &Step) {
    if step.lines.is_empty() {
        return;
    }
    let pal = p();
    let all_id = id.with("all");
    let all = ui.data(|d| d.get_temp::<bool>(all_id)).unwrap_or(false);
    let shown = if all {
        &step.lines[..]
    } else {
        &step.lines[step.lines.len().saturating_sub(SHORT)..]
    };
    ui.add_space(2.0);
    egui::Frame::new()
        .fill(pal.base)
        .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for line in shown {
                ui.add(egui::Label::new(RichText::new(line).monospace().size(11.5).color(pal.text2)).truncate());
            }
        });
    if step.lines.len() > SHORT {
        let label = if all {
            "Show the last lines only".to_string()
        } else {
            format!("Show all {} lines", step.lines.len())
        };
        if ui.small_button(label).clicked() {
            ui.data_mut(|d| d.insert_temp(all_id, !all));
        }
    }
}

/// A bar with a segment sweeping across it, for a step that is working but
/// can't say how far along it is (WinUI's indeterminate ProgressBar).
fn working_bar(ui: &mut Ui, width: f32) {
    let pal = p();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
    let painter = ui.painter_at(rect.expand(1.0));
    painter.rect_filled(rect, CornerRadius::same(3), pal.subtle_strong);
    if !motion::enabled() {
        return;
    }
    let t = (ui.input(|i| i.time) as f32 / 1.6).fract();
    let segment = rect.width() * 0.3;
    let x = rect.left() - segment + t * (rect.width() + segment);
    let bar = egui::Rect::from_min_max(
        egui::pos2(x.max(rect.left()), rect.top()),
        egui::pos2((x + segment).min(rect.right()), rect.bottom()),
    );
    if bar.width() > 0.0 {
        painter.rect_filled(bar, CornerRadius::same(3), pal.accent_fill);
    }
    ui.ctx().request_repaint_after(motion::TICK);
}

/// A small turning arc for the step that is running.
fn spinner(ui: &Ui, center: egui::Pos2, color: Color32) {
    let t = if motion::enabled() {
        ui.input(|i| i.time) as f32 * 5.0
    } else {
        0.0
    };
    let points: Vec<egui::Pos2> = (0..=16)
        .map(|i| {
            let a = t + i as f32 / 16.0 * std::f32::consts::PI * 1.4;
            center + Vec2::new(a.cos(), a.sin()) * 6.0
        })
        .collect();
    ui.painter().add(egui::Shape::line(points, Stroke::new(2.0, color)));
    ui.painter()
        .circle_stroke(center, 6.0, Stroke::new(2.0, color.gamma_multiply(0.18)));
    if motion::enabled() {
        ui.ctx().request_repaint_after(motion::TICK);
    }
}
