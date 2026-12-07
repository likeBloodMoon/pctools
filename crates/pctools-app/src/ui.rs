//! Fluent components, drawn with egui: the pieces every page is built from.

use std::f32::consts::PI;

use eframe::egui::{self, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, Response, RichText, Sense, Stroke, Ui, Vec2};
use egui_phosphor::regular as icon;

use crate::theme::{self, CARD_RADIUS, CONTROL_RADIUS, p};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Good,
    Info,
    Caution,
    Bad,
    Neutral,
}

impl Level {
    pub fn color(self) -> Color32 {
        let pal = p();
        match self {
            Level::Good => pal.good,
            Level::Info => pal.accent_text,
            Level::Caution => pal.caution,
            Level::Bad => pal.bad,
            Level::Neutral => pal.text3,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Level::Good => icon::CHECK_CIRCLE,
            Level::Info => icon::INFO,
            Level::Caution => icon::WARNING,
            Level::Bad => icon::X_CIRCLE,
            Level::Neutral => icon::CIRCLE,
        }
    }
}

// ------------------------------------------------------------- layout ---

pub fn page_header(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).font(theme::semibold(28.0)).color(p().text));
    if !subtitle.is_empty() {
        ui.label(RichText::new(subtitle).color(p().text2));
    }
    ui.add_space(16.0);
}

/// A "Body Strong" heading above a group of cards.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(title).font(theme::semibold(14.0)).color(p().text));
    ui.add_space(2.0);
}

/// A rounded card on the base layer.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let pal = p();
    egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0, pal.card_stroke))
        .corner_radius(CARD_RADIUS)
        .inner_margin(egui::Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A row in the style of Windows 11 Settings: icon, title and description
/// on the left, controls on the right.
pub fn settings_row(ui: &mut Ui, glyph: &str, title: &str, description: &str, right: impl FnOnce(&mut Ui)) -> Response {
    settings_row_tinted(ui, glyph, p().text, title, description, right)
}

/// [`settings_row`] with the icon in a colour, e.g. a status colour.
pub fn settings_row_tinted(
    ui: &mut Ui,
    glyph: &str,
    glyph_color: Color32,
    title: &str,
    description: &str,
    right: impl FnOnce(&mut Ui),
) -> Response {
    let pal = p();
    let frame = egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0, pal.card_stroke))
        .corner_radius(CONTROL_RADIUS + 2)
        .inner_margin(egui::Margin::symmetric(16, 12));
    let response = frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(44.0);
            ui.horizontal(|ui| {
                if !glyph.is_empty() {
                    ui.add_sized([28.0, 28.0], egui::Label::new(RichText::new(glyph).size(20.0).color(glyph_color)));
                    ui.add_space(8.0);
                }
                let text_width = (ui.available_width() - 260.0).max(200.0);
                ui.vertical(|ui| {
                    ui.set_max_width(text_width);
                    ui.add_space(2.0);
                    ui.label(RichText::new(title).color(pal.text));
                    if !description.is_empty() {
                        ui.add(egui::Label::new(RichText::new(description).small().color(pal.text2)).wrap());
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), right);
            });
        })
        .response;
    ui.add_space(-5.0); // rows sit close together, as in Settings
    response
}

// ---------------------------------------------------------- controls ---

/// The accent-filled button for the one main action on a page.
pub fn primary_button(ui: &mut Ui, glyph: &str, text: &str) -> Response {
    let pal = p();
    let label = if glyph.is_empty() {
        text.to_string()
    } else {
        format!("{glyph}  {text}")
    };
    ui.add(
        egui::Button::new(RichText::new(label).color(pal.on_accent))
            .fill(pal.accent_fill)
            .stroke(Stroke::NONE)
            .corner_radius(CONTROL_RADIUS)
            .min_size(Vec2::new(120.0, 32.0)),
    )
}

pub fn button(ui: &mut Ui, glyph: &str, text: &str) -> Response {
    let label = if glyph.is_empty() {
        text.to_string()
    } else {
        format!("{glyph}  {text}")
    };
    ui.add(egui::Button::new(label).min_size(Vec2::new(0.0, 32.0)))
}

pub fn button_enabled(ui: &mut Ui, enabled: bool, glyph: &str, text: &str) -> Response {
    let label = if glyph.is_empty() {
        text.to_string()
    } else {
        format!("{glyph}  {text}")
    };
    ui.add_enabled(enabled, egui::Button::new(label).min_size(Vec2::new(0.0, 32.0)))
}

pub fn primary_enabled(ui: &mut Ui, enabled: bool, glyph: &str, text: &str) -> Response {
    if enabled {
        primary_button(ui, glyph, text)
    } else {
        button_enabled(ui, false, glyph, text)
    }
}

/// One item of the navigation pane: icon and label, with the accent "pill"
/// on the left of the selected item.
pub fn nav_item(ui: &mut Ui, glyph: &str, label: &str, selected: bool, note: Option<&str>) -> Response {
    let pal = p();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
    let painter = ui.painter_at(rect.expand(2.0));
    let fill = if selected {
        pal.subtle_strong
    } else if response.hovered() {
        pal.subtle
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, CornerRadius::same(CONTROL_RADIUS), fill);
    if selected {
        let pill = Rect::from_center_size(egui::pos2(rect.left() + 1.5, rect.center().y), Vec2::new(3.0, 16.0));
        painter.rect_filled(pill, CornerRadius::same(2), pal.accent_text);
    }
    let text_color = if note.is_some() { pal.text3 } else { pal.text };
    let icon_font = if selected {
        theme::icon_fill(17.0)
    } else {
        FontId::proportional(17.0)
    };
    painter.text(
        egui::pos2(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        glyph,
        icon_font,
        text_color,
    );
    painter.text(
        egui::pos2(rect.left() + 46.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        text_color,
    );
    if let Some(note) = note {
        painter.text(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            note,
            FontId::proportional(11.0),
            pal.text3,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A small rounded label: "needs admin", "by name only", "v0.4".
pub fn badge(ui: &mut Ui, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(11.0), color);
    let size = galley.size() + Vec2::new(12.0, 4.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(8), color.gamma_multiply(0.16));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// Windows 11's InfoBar: a tinted strip with an icon, a bold title and text.
pub fn info_bar(ui: &mut Ui, level: Level, title: &str, message: &str) {
    let pal = p();
    let color = level.color();
    egui::Frame::new()
        .fill(if pal.dark {
            color.gamma_multiply(0.12)
        } else {
            color.gamma_multiply(0.10)
        })
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.35)))
        .corner_radius(CONTROL_RADIUS + 2)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(level.icon()).size(16.0).color(color));
                if !title.is_empty() {
                    ui.label(RichText::new(title).font(theme::semibold(14.0)).color(pal.text));
                }
                ui.label(RichText::new(message).color(pal.text2));
            });
        });
}

/// A thin rounded bar, as WinUI's ProgressBar and storage meters draw it.
pub fn meter(ui: &mut Ui, fraction: f32, width: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
    let painter = ui.painter_at(rect.expand(1.0));
    painter.rect_filled(rect, CornerRadius::same(3), p().subtle_strong);
    let filled = Rect::from_min_size(rect.min, Vec2::new(rect.width() * fraction.clamp(0.0, 1.0), rect.height()));
    painter.rect_filled(filled, CornerRadius::same(3), color);
}

/// A tile for the dashboard grid: icon, label, big value, detail.
pub fn stat_tile(ui: &mut Ui, glyph: &str, label: &str, value: &str, detail: &str, level: Level) -> Response {
    let pal = p();
    let response = egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0, pal.card_stroke))
        .corner_radius(CARD_RADIUS)
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(92.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(glyph).size(18.0).color(pal.text2));
                ui.label(RichText::new(label).color(pal.text2));
            });
            ui.label(
                RichText::new(value).font(theme::semibold(22.0)).color(
                    level
                        .color()
                        .lerp_to_gamma(pal.text, if level == Level::Neutral { 1.0 } else { 0.0 }),
                ),
            );
            ui.label(RichText::new(detail).small().color(pal.text3));
        })
        .response
        .interact(Sense::click());
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The dashboard's ring, filled to `score` out of 100.
pub fn score_ring(ui: &mut Ui, score: u8, grade: &str, color: Color32) {
    let pal = p();
    let size = 148.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let radius = size / 2.0 - 10.0;
    painter.circle_stroke(center, radius, Stroke::new(9.0, pal.subtle_strong));
    let fraction = f32::from(score) / 100.0;
    if score > 0 {
        let steps = (fraction * 96.0).ceil().max(2.0) as usize;
        let points: Vec<egui::Pos2> = (0..=steps)
            .map(|i| {
                let a = -PI / 2.0 + 2.0 * PI * fraction * (i as f32 / steps as f32);
                center + radius * Vec2::new(a.cos(), a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(points, Stroke::new(9.0, color)));
    }
    painter.text(
        center - Vec2::new(0.0, 8.0),
        Align2::CENTER_CENTER,
        score.to_string(),
        theme::semibold(40.0),
        pal.text,
    );
    painter.text(
        center + Vec2::new(0.0, 24.0),
        Align2::CENTER_CENTER,
        grade,
        FontId::proportional(13.0),
        pal.text2,
    );
}

/// A spinner with a line of text, for anything running in the background.
pub fn working(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(16.0).color(p().accent_text));
        ui.label(RichText::new(text).color(p().text2));
    });
}

/// Two-column facts, label left in secondary text.
pub fn facts(ui: &mut Ui, id: &str, rows: &[(&str, String)]) {
    egui::Grid::new(id).num_columns(2).spacing([28.0, 8.0]).show(ui, |ui| {
        for (key, value) in rows {
            ui.label(RichText::new(*key).color(p().text2));
            ui.label(RichText::new(if value.is_empty() { "–".to_string() } else { value.clone() }).color(p().text));
            ui.end_row();
        }
    });
}

pub fn caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(p().text3));
}

pub fn secondary(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(p().text2));
}

/// A Windows 11 checkbox: an accent-filled square with a tick when checked.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, enabled: bool) -> Response {
    let pal = p();
    let (rect, mut response) = ui.allocate_exact_size(Vec2::splat(20.0), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    let painter = ui.painter_at(rect.expand(1.0));
    let hovered = enabled && response.hovered();
    if *checked {
        let fill = if enabled { pal.accent_fill } else { pal.text3 };
        painter.rect_filled(
            rect,
            CornerRadius::same(CONTROL_RADIUS),
            if hovered { fill.gamma_multiply(0.9) } else { fill },
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            icon::CHECK,
            FontId::proportional(14.0),
            pal.on_accent,
        );
    } else {
        let fill = if hovered { pal.subtle_strong } else { pal.subtle };
        painter.rect_filled(rect, CornerRadius::same(CONTROL_RADIUS), fill);
        painter.rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(CONTROL_RADIUS),
            Stroke::new(1.0, if enabled { pal.text2 } else { pal.text3 }),
            egui::StrokeKind::Inside,
        );
    }
    response.on_hover_cursor(if enabled {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::Default
    })
}

/// The Windows 11 toggle switch. `partly` draws the knob in the middle, for
/// a setting that is half applied. Returns the response; the caller decides
/// what a click does.
pub fn switch(ui: &mut Ui, on: bool, partly: bool, enabled: bool) -> Response {
    let pal = p();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(40.0, 20.0), if enabled { Sense::click() } else { Sense::hover() });
    let painter = ui.painter_at(rect.expand(1.0));
    let radius = CornerRadius::same(10);
    let filled = on || partly;
    let hovered = enabled && response.hovered();
    if filled {
        let fill = if enabled { pal.accent_fill } else { pal.text3 };
        painter.rect_filled(rect, radius, if hovered { fill.gamma_multiply(0.9) } else { fill });
    } else {
        painter.rect_stroke(
            rect.shrink(0.5),
            radius,
            Stroke::new(1.0, if enabled { pal.text2 } else { pal.text3 }),
            egui::StrokeKind::Inside,
        );
    }
    let x = if partly {
        rect.center().x
    } else if on {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    let knob = if filled {
        pal.on_accent
    } else if enabled {
        pal.text2
    } else {
        pal.text3
    };
    painter.circle_filled(egui::pos2(x, rect.center().y), if hovered { 6.0 } else { 5.0 }, knob);
    response.on_hover_cursor(if enabled {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::Default
    })
}

/// A row of tabs with the accent underline under the selected one.
pub fn tabs<T: PartialEq + Copy>(ui: &mut Ui, current: &mut T, items: &[(T, &str)]) {
    let pal = p();
    ui.horizontal(|ui| {
        for (value, label) in items {
            let selected = *current == *value;
            let text = RichText::new(*label).size(15.0).color(if selected { pal.text } else { pal.text2 });
            let r = ui.add(egui::Label::new(if selected { text.font(theme::semibold(15.0)) } else { text }).sense(Sense::click()));
            if selected {
                let y = r.rect.bottom() + 4.0;
                ui.painter().line_segment(
                    [egui::pos2(r.rect.center().x - 8.0, y), egui::pos2(r.rect.center().x + 8.0, y)],
                    Stroke::new(3.0, pal.accent),
                );
            }
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *current = *value;
            }
            ui.add_space(20.0);
        }
    });
    ui.add_space(14.0);
}
