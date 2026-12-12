//! Fluent components, drawn with egui: the pieces every page is built from.

use std::f32::consts::PI;

use eframe::egui::{self, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, Response, RichText, Sense, Stroke, Ui, Vec2};
use egui_phosphor::regular as icon;

use crate::motion;
use crate::theme::{self, CARD_RADIUS, CONTROL_RADIUS, HERO_RADIUS, ROW_RADIUS, SMALL_RADIUS, p};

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

/// The page's icon, set by the window before it draws a page.
pub fn set_page_glyph(ctx: &egui::Context, glyph: &'static str) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("page-glyph"), glyph));
}

pub fn page_header(ui: &mut Ui, title: &str, subtitle: &str) {
    let pal = p();
    let glyph: Option<&'static str> = ui.ctx().data(|d| d.get_temp(egui::Id::unique("page-glyph")));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if let Some(glyph) = glyph {
            // The page's icon on a soft accent tile.
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(ROW_RADIUS), pal.accent_wash());
            ui.painter()
                .text(rect.center(), Align2::CENTER_CENTER, glyph, theme::icon_fill(24.0), pal.accent_text);
            ui.add_space(10.0);
        }
        ui.vertical(|ui| {
            ui.label(RichText::new(title).font(theme::semibold(28.0)).color(pal.text));
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).color(pal.text2));
            }
        });
    });
    ui.add_space(18.0);
}

/// A "Body Strong" heading above a group of cards.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(14.0);
    ui.label(RichText::new(title).font(theme::semibold(15.0)).color(p().text));
    ui.add_space(4.0);
}

/// The soft shadow under cards, as Fluent's "card" elevation.
fn shadow() -> egui::Shadow {
    egui::Shadow {
        offset: [0, 2],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(if p().dark { 60 } else { 14 }),
    }
}

/// A page's main card: a wash of `tint` fades in from the left edge.
pub fn hero_card<R>(ui: &mut Ui, tint: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let pal = p();
    let background = ui.painter().add(egui::Shape::Noop);
    let inner = egui::Frame::new()
        .corner_radius(HERO_RADIUS)
        .inner_margin(egui::Margin::symmetric(24, 22))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Captions on the glow are drawn in text2: text3 is too faint
            // on a tint.
            ui.ctx().data_mut(|d| d.insert_temp(on_tint_slot(), true));
            let r = add(ui);
            ui.ctx().data_mut(|d| d.remove::<bool>(on_tint_slot()));
            r
        });
    let rect = inner.response.rect;
    let wash = pal.hero_wash(tint);
    let full = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let r = CornerRadius::same(HERO_RADIUS);
    let shadow = shadow().as_shape(rect, r);
    ui.painter().set(
        background,
        egui::Shape::Vec(vec![
            shadow.into(),
            egui::epaint::RectShape::filled(rect, r, pal.card).into(),
            egui::epaint::RectShape::filled(rect, r, wash)
                .with_texture(fade_texture(ui.ctx()), full)
                .into(),
            egui::epaint::RectShape::stroke(rect, r, Stroke::new(1.0, pal.card_stroke), egui::StrokeKind::Inside).into(),
        ]),
    );
    inner.inner
}

fn on_tint_slot() -> egui::Id {
    egui::Id::unique("pctools-on-tint")
}

/// A soft white glow centred near the left edge, made once: the hero
/// card's status colour lights the corner its icon or score sits in and
/// fades out well before the right edge.
fn fade_texture(ctx: &egui::Context) -> egui::TextureId {
    let id = egui::Id::unique("glow-texture");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t.id();
    }
    let (w, h) = (192usize, 64usize);
    let pixels: Vec<Color32> = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32 / (w - 1) as f32, (i / w) as f32 / (h - 1) as f32);
            let d = (((x - 0.08) / 0.7).powi(2) + ((y - 0.5) / 1.2).powi(2)).sqrt();
            let t = (1.0 - d).clamp(0.0, 1.0);
            Color32::from_white_alpha((t * t * 255.0) as u8)
        })
        .collect();
    let image = egui::ColorImage::new([w, h], pixels);
    let handle = ctx.load_texture("glow", image, egui::TextureOptions::LINEAR);
    let tex = handle.id();
    ctx.data_mut(|d| d.insert_temp(id, handle));
    tex
}

/// A rounded card on the base layer.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let pal = p();
    egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0, pal.card_stroke))
        .corner_radius(CARD_RADIUS)
        .shadow(shadow())
        .inner_margin(egui::Margin::symmetric(20, 18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A row in the style of Windows 11 Settings: icon, title and description
/// on the left, controls on the right (added left to right).
pub fn settings_row(ui: &mut Ui, glyph: &str, title: &str, description: &str, right: impl FnOnce(&mut Ui)) -> Response {
    settings_row_tinted(ui, glyph, p().text, title, description, right)
}

/// [`settings_row`] with the icon in a colour, e.g. a status colour.
///
/// Rows that follow each other directly join into one card with a hairline
/// between them, as Windows 11 Settings groups them. Anything else drawn
/// between two rows starts a new card; [`row_details`] joins in instead.
pub fn settings_row_tinted(
    ui: &mut Ui,
    glyph: &str,
    glyph_color: Color32,
    title: &str,
    description: &str,
    right: impl FnOnce(&mut Ui),
) -> Response {
    let pal = p();
    joined(ui, egui::Margin::symmetric(18, 10), None, |ui| {
        ui.set_min_height(44.0);
        ui.horizontal(|ui| {
            if !glyph.is_empty() {
                ui.add_sized([28.0, 28.0], egui::Label::new(RichText::new(glyph).size(20.0).color(glyph_color)));
                ui.add_space(8.0);
            }
            beside_controls(
                ui,
                |ui| {
                    ui.add_space(2.0);
                    ui.label(RichText::new(title).color(pal.text));
                    if !description.is_empty() {
                        ui.add(egui::Label::new(RichText::new(description).small().color(pal.text2)).wrap());
                    }
                },
                right,
            );
        });
    })
    .0
}

/// Text on the left of a horizontal row and controls on its right, added in
/// the order they are seen: the text gets the width the controls leave and
/// wraps in it.
pub fn beside_controls<R>(ui: &mut Ui, text: impl FnOnce(&mut Ui) -> R, controls: impl FnOnce(&mut Ui)) -> R {
    // The controls' width is known only once they are drawn, so it is kept
    // from the frame before (by position, as egui keeps a widget's hover and
    // focus), and a change redraws the frame before anything is shown.
    let slot = ui
        .ctx()
        .data(|d| d.get_temp::<egui::Id>(shared_controls_slot()))
        .unwrap_or_else(|| ui.auto_id_with("controls"));
    let reserved = ui.data(|d| d.get_temp::<f32>(slot)).unwrap_or(0.0);
    let width = ui.available_width() - reserved - 16.0;
    // Controls too wide to leave the text a readable width go under it.
    let below = width < 200.0;
    // On the right, in the room they took the frame before, but laid out
    // left to right: Tab visits them in the order they are seen.
    let place_controls = |ui: &mut Ui, height: Option<f32>| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let height = height.unwrap_or_else(|| ui.available_height());
            ui.allocate_ui_with_layout(Vec2::new(reserved, height), Layout::left_to_right(Align::Center), |ui| {
                // Text among the controls keeps its width rather than filling
                // what is left, or the measure would never settle.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                controls(ui)
            })
            .response
            .rect
            .width()
        })
        .inner
    };
    let (inner, used) = if below {
        ui.vertical(|ui| {
            let inner = text(ui);
            let text_rect = ui.min_rect();
            ui.ctx().data_mut(|d| d.insert_temp(row_text_slot(), text_rect));
            ui.add_space(2.0);
            (inner, place_controls(ui, Some(ui.spacing().interact_size.y)))
        })
        .inner
    } else {
        let inner = ui
            .vertical(|ui| {
                ui.set_max_width(width);
                text(ui)
            })
            .inner;
        // A caret among the controls also opens the row from its text.
        let text_rect = ui.min_rect();
        ui.ctx().data_mut(|d| d.insert_temp(row_text_slot(), text_rect));
        (inner, place_controls(ui, None))
    };
    ui.ctx().data_mut(|d| d.remove::<Rect>(row_text_slot()));
    if (used - reserved).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(slot, used));
        ui.ctx().request_discard("controls beside text");
    }
    inner
}

fn shared_controls_slot() -> egui::Id {
    egui::Id::unique("pctools-shared-controls")
}

/// Draws `add` with every [`beside_controls`] in it keeping its controls'
/// width under `key`: for rows of a long list that come into view as it
/// scrolls and have the same controls, so a new row doesn't need its own
/// first measure.
pub fn same_controls<R>(ui: &mut Ui, key: egui::Id, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.ctx().data_mut(|d| d.insert_temp(shared_controls_slot(), key));
    let r = add(ui);
    ui.ctx().data_mut(|d| d.remove::<egui::Id>(shared_controls_slot()));
    r
}

fn row_text_slot() -> egui::Id {
    egui::Id::unique("pctools-row-text")
}

/// A card for picking one of a few choices, laid out like a settings row:
/// the chosen one takes the accent wash and an accent outline. It is at
/// least `min_height` tall, to line up with the cards beside it; returns
/// the response and the height its own content needs.
pub fn choice_card(ui: &mut Ui, glyph: &str, title: &str, description: &str, chosen: bool, min_height: f32) -> (Response, f32) {
    let pal = p();
    let margin = egui::Margin::symmetric(18, 12);
    let mut prepared = egui::Frame::new().corner_radius(ROW_RADIUS).inner_margin(margin).begin(ui);
    let natural = {
        let ui = &mut prepared.content_ui;
        // Selectable text would take clicks meant for the card.
        ui.style_mut().interaction.selectable_labels = false;
        ui.set_width(ui.available_width());
        ui.set_min_height((min_height - margin.sum().y).max(0.0));
        let content = ui.horizontal(|ui| {
            let tint = if chosen { pal.accent_text } else { pal.text2 };
            ui.add_sized([28.0, 28.0], egui::Label::new(RichText::new(glyph).size(20.0).color(tint)));
            ui.add_space(8.0);
            // The mark on the right is small and always there, so the text
            // simply leaves room for it.
            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width() - 34.0);
                ui.add_space(2.0);
                ui.label(RichText::new(title).color(pal.text));
                ui.add(egui::Label::new(RichText::new(description).small().color(pal.text2)).wrap());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (mark, color) = if chosen {
                    (icon::CHECK_CIRCLE, pal.accent_text)
                } else {
                    (icon::CARET_RIGHT, pal.text2)
                };
                ui.label(RichText::new(mark).size(18.0).color(color));
            });
        });
        content.response.rect.height() + margin.sum().y
    };
    let area = prepared.allocate_space(ui);
    let response = click_over(ui, &area);
    let base = if chosen {
        theme::over(pal.accent_wash(), pal.card)
    } else {
        pal.card
    };
    prepared.frame.fill = if response.hovered() {
        base.lerp_to_gamma(pal.control_hover, 0.5)
    } else {
        base
    };
    prepared.frame.stroke = Stroke::new(1.0, if chosen { pal.accent_text } else { pal.card_stroke });
    prepared.paint(ui);
    focus_ring(ui, &response, response.rect);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, title));
    (response.on_hover_cursor(egui::CursorIcon::PointingHand), natural)
}

/// What a settings row opens into: drawn as the lower part of the row's own
/// card, on a slightly recessed fill, and indented to the row's text.
pub fn row_details<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    row_details_from(ui, 54, add)
}

/// [`row_details`] under a row without an icon, or wherever the text starts
/// `left` points in.
pub fn row_details_from<R>(ui: &mut Ui, left: i8, add: impl FnOnce(&mut Ui) -> R) -> R {
    let pal = p();
    let fill = pal.recessed();
    let margin = egui::Margin {
        left,
        right: 18,
        top: 14,
        bottom: 16,
    };
    joined(ui, margin, Some(fill), add).1
}

/// A part of a joined card: `fill` fixed, or the card colour that lightens
/// on hover when None.
fn joined<R>(ui: &mut Ui, margin: egui::Margin, fill: Option<Color32>, add: impl FnOnce(&mut Ui) -> R) -> (Response, R) {
    let pal = p();
    let id = ui.next_auto_id();
    let hover = hover_amount(ui, id);
    let background = ui.painter().add(egui::Shape::Noop);
    let inner = egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    let response = inner.response;
    let fill = fill.unwrap_or_else(|| pal.card.lerp_to_gamma(pal.control_hover, hover * 0.5));
    let mut rect = response.rect;
    let mut corners = CornerRadius::same(ROW_RADIUS);
    // The part just above, if only a little spacing separates them.
    let pass = ui.ctx().cumulative_pass_nr();
    let chain_id = egui::Id::unique("settings-row-chain").with(ui.layer_id());
    let above = ui.ctx().data(|d| d.get_temp::<RowLink>(chain_id)).filter(|a| {
        a.pass == pass
            && (a.rect.left() - rect.left()).abs() < 0.5
            && (a.rect.width() - rect.width()).abs() < 0.5
            && (0.0..=ui.spacing().item_spacing.y + 4.5).contains(&(rect.top() - a.rect.bottom()))
    });
    let mut group_top = rect.top();
    if let Some(a) = above {
        // They meet half way across the spacing, so each part's content
        // stays centred. The group's outline moves here, drawn once around
        // all of them.
        let seam = (a.rect.bottom() + rect.top()) / 2.0;
        rect.min.y = seam;
        group_top = a.group_top;
        corners.nw = 0;
        corners.ne = 0;
        let mut theirs = a.corners;
        theirs.sw = 0;
        theirs.se = 0;
        let mut their_rect = a.rect;
        their_rect.max.y = seam;
        ui.painter()
            .set(a.background, egui::epaint::RectShape::filled(their_rect, theirs, a.fill));
        ui.painter().set(a.outline, egui::Shape::Noop);
    }
    ui.painter().set(background, egui::epaint::RectShape::filled(rect, corners, fill));
    if above.is_some() {
        ui.painter().hline(
            (rect.left() + 1.0)..=(rect.right() - 1.0),
            rect.top(),
            Stroke::new(1.0, pal.divider),
        );
    }
    let group = Rect::from_min_max(egui::pos2(rect.left(), group_top), rect.max);
    let outline = ui.painter().add(egui::epaint::RectShape::stroke(
        group,
        CornerRadius::same(ROW_RADIUS),
        Stroke::new(1.0, pal.card_stroke),
        egui::StrokeKind::Inside,
    ));
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            chain_id,
            RowLink {
                pass,
                rect,
                corners,
                fill,
                background,
                outline,
                group_top,
            },
        )
    });
    remember_hover(ui, id, &response);
    (response, inner.inner)
}

/// Where the last settings row was drawn, so the next one can join it.
#[derive(Clone, Copy)]
struct RowLink {
    pass: u64,
    rect: Rect,
    corners: CornerRadius,
    fill: Color32,
    background: egui::layers::ShapeIdx,
    /// The outline around the whole group so far.
    outline: egui::layers::ShapeIdx,
    group_top: f32,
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
    let id = ui.next_auto_id();
    let hover = hover_amount(ui, id);
    let r = ui.add(
        egui::Button::new(RichText::new(label).color(pal.on_accent))
            .fill(pal.accent_fill.lerp_to_gamma(pal.primary_hover(), hover))
            .stroke(Stroke::NONE)
            .corner_radius(CONTROL_RADIUS)
            .min_size(Vec2::new(120.0, 32.0)),
    );
    remember_hover(ui, id, &r);
    focus_ring(ui, &r, r.rect);
    r
}

pub fn button(ui: &mut Ui, glyph: &str, text: &str) -> Response {
    let label = if glyph.is_empty() {
        text.to_string()
    } else {
        format!("{glyph}  {text}")
    };
    let r = ui.add(egui::Button::new(label).min_size(Vec2::new(0.0, 32.0)));
    focus_ring(ui, &r, r.rect);
    r
}

/// A quiet action in accent text, without a frame: "Clear selection".
pub fn link(ui: &mut Ui, text: &str) -> Response {
    let r = ui.add(egui::Button::new(RichText::new(text).color(p().accent_text)).frame(false));
    focus_ring(ui, &r, r.rect);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn button_enabled(ui: &mut Ui, enabled: bool, glyph: &str, text: &str) -> Response {
    let label = if glyph.is_empty() {
        text.to_string()
    } else {
        format!("{glyph}  {text}")
    };
    let r = ui.add_enabled(enabled, egui::Button::new(label).min_size(Vec2::new(0.0, 32.0)));
    focus_ring(ui, &r, r.rect);
    r
}

pub fn primary_enabled(ui: &mut Ui, enabled: bool, glyph: &str, text: &str) -> Response {
    if enabled {
        primary_button(ui, glyph, text)
    } else {
        button_enabled(ui, false, glyph, text)
    }
}

/// What a navigation item shows on its right: nothing, work in progress,
/// or a count to look at.
#[derive(Clone, Copy, PartialEq)]
pub enum NavMark {
    None,
    Busy,
    Count(usize, Level),
}

/// One item of the navigation pane: icon and label, with the accent "pill"
/// on the left of the selected item.
pub fn nav_item(ui: &mut Ui, glyph: &str, label: &str, selected: bool, mark: NavMark) -> Response {
    let pal = p();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
    let painter = ui.painter_at(rect.expand(2.0));
    let hover = motion::toggle(ui.ctx(), response.id.with("hover"), response.hovered() || selected, motion::FAST);
    let strong = motion::toggle(ui.ctx(), response.id.with("selected"), selected, motion::NORMAL);
    // The selected item takes a faint wash of the accent.
    let chosen = pal.accent_wash();
    let fill = pal.subtle.gamma_multiply(hover).lerp_to_gamma(chosen, strong);
    painter.rect_filled(
        rect,
        CornerRadius::same(CONTROL_RADIUS),
        if hover > 0.0 { fill } else { Color32::TRANSPARENT },
    );
    // The icon nudges right a little while hovered, as WinUI's does.
    let nudge = 2.0 * hover * (1.0 - strong);
    let icon_font = if selected {
        theme::icon_fill(17.0)
    } else {
        FontId::proportional(17.0)
    };
    painter.text(
        egui::pos2(rect.left() + 16.0 + nudge, rect.center().y),
        Align2::LEFT_CENTER,
        glyph,
        icon_font,
        if selected { pal.accent_text } else { pal.text },
    );
    painter.text(
        egui::pos2(rect.left() + 46.0 + nudge, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        if selected {
            theme::semibold(14.0)
        } else {
            FontId::proportional(14.0)
        },
        pal.text,
    );
    let right = egui::pos2(rect.right() - 14.0, rect.center().y);
    match mark {
        NavMark::None => {}
        NavMark::Busy => {
            // A small arc turning, like Windows' ProgressRing.
            let t = ui.input(|i| i.time) as f32;
            let start = if motion::enabled() { t * 5.0 } else { 0.0 };
            let points: Vec<egui::Pos2> = (0..=16)
                .map(|i| {
                    let a = start + i as f32 / 16.0 * PI * 1.3;
                    right + Vec2::new(a.cos(), a.sin()) * 5.5
                })
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(2.0, pal.accent_text)));
            if motion::enabled() {
                ui.ctx().request_repaint_after(motion::TICK);
            }
        }
        NavMark::Count(n, level) => {
            let color = level.color();
            let galley = painter.layout_no_wrap(n.to_string(), theme::semibold(11.0), color);
            let size = Vec2::new((galley.size().x + 12.0).max(20.0), 18.0);
            let pill = Rect::from_min_size(egui::pos2(right.x + 6.0 - size.x, right.y - size.y / 2.0), size);
            // On the card colour first, so the selected item's wash doesn't
            // dim the number.
            painter.rect_filled(pill, CornerRadius::same(u8::MAX), pal.card);
            painter.rect_filled(pill, CornerRadius::same(u8::MAX), pal.tag_fill(color));
            painter.galley(pill.center() - galley.size() / 2.0, galley, color);
        }
    }
    focus_ring(ui, &response, rect);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, label));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A row of options, one of them chosen, drawn as a single pill with the
/// chosen part raised: for two to four short choices.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str, &str)]) -> bool {
    let pal = p();
    let height = 32.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(CONTROL_RADIUS), pal.subtle);
    let width = rect.width() / options.len() as f32;
    let chosen = options.iter().position(|o| o.0 == *value).unwrap_or(0);
    let id = ui.make_persistent_id("segmented");
    let x = motion::follow(ui.ctx(), id, chosen as f32, motion::NORMAL);
    let thumb = Rect::from_min_size(egui::pos2(rect.left() + x * width, rect.top()), Vec2::new(width, height)).shrink(3.0);
    ui.painter().rect_filled(thumb, CornerRadius::same(CONTROL_RADIUS - 2), pal.control);
    ui.painter().rect_stroke(
        thumb,
        CornerRadius::same(CONTROL_RADIUS - 2),
        Stroke::new(1.0, pal.control_stroke),
        egui::StrokeKind::Inside,
    );
    let mut changed = false;
    for (i, (option, glyph, tip)) in options.iter().enumerate() {
        let part = Rect::from_min_size(egui::pos2(rect.left() + i as f32 * width, rect.top()), Vec2::new(width, height));
        let r = ui.interact(part, id.with(i), Sense::click()).on_hover_text(*tip);
        if r.clicked() && *option != *value {
            *value = *option;
            changed = true;
        }
        let color = if i == chosen || r.hovered() { pal.text } else { pal.text2 };
        ui.painter()
            .text(part.center(), Align2::CENTER_CENTER, *glyph, FontId::proportional(16.0), color);
        focus_ring(ui, &r, part.shrink(3.0));
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, i == chosen, *tip));
    }
    changed
}

/// A visible outline on the control that has keyboard focus.
pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(CONTROL_RADIUS + 2),
            Stroke::new(2.0, p().accent_text),
            egui::StrokeKind::Outside,
        );
    }
}

/// What [`note_input`] keeps from frame to frame.
#[derive(Clone, Copy, Default)]
struct FocusWatch {
    /// A key was pressed more recently than a pointer button.
    keyboard: bool,
    focused: Option<egui::Id>,
    /// The control the keyboard moved focus to, and the frame it did.
    reveal: Option<(egui::Id, u64)>,
}

fn focus_watch() -> egui::Id {
    egui::Id::unique("pctools-focus-watch")
}

/// Notes where keyboard focus moved, for [`reveal_focus`]. Call once a
/// frame, before anything is drawn.
pub fn note_input(ctx: &egui::Context) {
    let (key, pointer) = ctx.input(|i| {
        (
            i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. })),
            i.pointer.any_pressed(),
        )
    });
    let focused = ctx.memory(|m| m.focused());
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| {
        let w = d.get_temp_mut_or_default::<FocusWatch>(focus_watch());
        if key || pointer {
            w.keyboard = key && !pointer;
        }
        if focused != w.focused {
            w.focused = focused;
            // Only focus the keyboard moved: a click never makes the page jump.
            w.reveal = focused.filter(|_| w.keyboard).map(|id| (id, frame));
        }
    });
}

/// Scrolls the control the keyboard just moved focus to into view, with a
/// little room around it, if it is in this scroll area. Call at the end of
/// a scroll area's contents.
pub fn reveal_focus(ui: &Ui) {
    let Some((id, at)) = ui.ctx().data(|d| d.get_temp::<FocusWatch>(focus_watch())).and_then(|w| w.reveal) else {
        return;
    };
    // Asked again on the next frame too: a frame redrawn before it is
    // shown drops the first request.
    if ui.ctx().cumulative_frame_nr() > at + 1 {
        return;
    }
    if let Some(r) = ui.ctx().read_response(id)
        && ui.min_rect().intersects(r.rect)
    {
        ui.scroll_to_rect(r.rect.expand(24.0), None);
    }
}

/// What a link asked the next page to show, and when.
#[derive(Clone)]
struct Reveal {
    key: String,
    at: f64,
}

fn reveal_slot() -> egui::Id {
    egui::Id::unique("pctools-reveal")
}

/// Asks the page about to be shown to scroll to the place called `key` and
/// light it up for a moment: a section, a row, a scan. See [`revealed`].
pub fn reveal(ctx: &egui::Context, key: &str) {
    let at = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(reveal_slot(), Reveal { key: key.into(), at }));
}

/// Draws `add` as the place called by any of `keys`. Just after a link
/// asked for it, the page keeps it at the top of the view for a moment
/// (what is above it may still be loading and growing) and an accent
/// outline fades out around it.
pub fn revealed<R>(ui: &mut Ui, keys: &[&str], add: impl FnOnce(&mut Ui) -> R) -> R {
    let inner = ui.scope(add);
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<String>>(egui::Id::unique("drawn-places"))
            .extend(keys.iter().map(|k| k.to_string()))
    });
    let asked = ui.ctx().data(|d| d.get_temp::<Reveal>(reveal_slot()));
    let Some(asked) = asked.filter(|r| keys.contains(&r.key.as_str())) else {
        return inner.inner;
    };
    let since = (ui.input(|i| i.time) - asked.at) as f32;
    let rect = inner.response.rect;
    if since < 1.5 {
        let top = Rect::from_min_size(rect.min - Vec2::new(0.0, 16.0), Vec2::new(rect.width(), 1.0));
        ui.scroll_to_rect(top, Some(Align::Min));
    }
    let fade = (2.5 - since).clamp(0.0, 1.0);
    if fade > 0.0 {
        ui.painter().rect_stroke(
            rect.expand(3.0),
            CornerRadius::same(ROW_RADIUS + 3),
            Stroke::new(2.0, p().accent_text.gamma_multiply(fade)),
            egui::StrokeKind::Outside,
        );
        ui.ctx().request_repaint();
    } else {
        ui.ctx().data_mut(|d| d.remove::<Reveal>(reveal_slot()));
    }
    inner.inner
}

/// A click target over a frame or row that was just drawn. Its own id was
/// registered as not focusable, which drops keyboard focus every frame,
/// so the target takes an id of its own.
pub fn click_over(ui: &Ui, frame: &Response) -> Response {
    ui.interact(frame.rect, frame.id.with("click"), Sense::click())
}

/// A slot of fixed width in a row, so what sits beside it lines up from
/// row to row whatever is inside: a badge, a size, a percentage.
pub fn fixed<R>(ui: &mut Ui, width: f32, align: Align, add: impl FnOnce(&mut Ui) -> R) -> R {
    let height = ui.spacing().interact_size.y;
    // A horizontal layout's main_align only places text inside a button, so
    // the direction itself has to do the aligning.
    let layout = match align {
        Align::Min => Layout::left_to_right(Align::Center),
        Align::Center => Layout::centered_and_justified(egui::Direction::LeftToRight),
        Align::Max => Layout::right_to_left(Align::Center),
    };
    ui.allocate_ui_with_layout(Vec2::new(width, height), layout, |ui| {
        ui.set_min_size(Vec2::new(width, height));
        add(ui)
    })
    .inner
}

/// A small rounded label: "Needs admin", "By name only", "v0.4".
pub fn badge(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let pal = p();
    let dark = pal.dark;
    // A grey badge writes in the secondary text colour: the tertiary one
    // is too faint for 11 px text on its own tint.
    let ink = if color == pal.text3 { pal.text2 } else { color };
    let galley = ui.painter().layout_no_wrap(text.to_string(), theme::semibold(11.0), ink);
    let size = galley.size() + Vec2::new(16.0, 6.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    // A full pill, whatever the height.
    let pill = CornerRadius::same(u8::MAX);
    ui.painter().rect_filled(rect, pill, pal.tag_fill(color));
    ui.painter().rect_stroke(
        rect,
        pill,
        Stroke::new(1.0, color.gamma_multiply(if dark { 0.30 } else { 0.25 })),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
    response
}

/// Why a control is off without administrator rights.
pub const NEEDS_ADMIN: &str = "Needs administrator rights: use Restart as admin in the sidebar.";

/// The one way a row says it needs administrator rights, beside its control,
/// which is disabled: the badge, with the reason on hover and for screen
/// readers.
pub fn admin_badge(ui: &mut Ui) {
    let r = badge(ui, "Needs admin", p().caution).on_hover_text(NEEDS_ADMIN);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, NEEDS_ADMIN));
}

/// Windows 11's InfoBar: a tinted strip with an icon, a bold title and text.
pub fn info_bar(ui: &mut Ui, level: Level, title: &str, message: &str) {
    bar(ui, level, title, message, None);
}

/// An [`info_bar`] that ends with a ? for its help page.
pub fn info_bar_help(ui: &mut Ui, level: Level, message: &str, topic: &'static str) {
    bar(ui, level, "", message, Some(topic));
}

fn bar(ui: &mut Ui, level: Level, title: &str, message: &str, topic: Option<&'static str>) {
    let pal = p();
    let color = level.color();
    egui::Frame::new()
        .fill(pal.bar_fill(color))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.35)))
        .corner_radius(ROW_RADIUS)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(level.icon()).size(16.0).color(color));
                if !title.is_empty() {
                    ui.label(RichText::new(title).font(theme::semibold(14.0)).color(pal.text));
                }
                ui.label(RichText::new(message).color(pal.text2));
                if let Some(topic) = topic {
                    help_button(ui, topic);
                }
            });
        });
}

/// A thin rounded bar, as WinUI's ProgressBar and storage meters draw it.
/// It fills up when it first appears and glides to each new value.
pub fn meter(ui: &mut Ui, fraction: f32, width: f32, color: Color32) {
    let id = ui.next_auto_id();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
    let painter = ui.painter_at(rect.expand(1.0));
    painter.rect_filled(rect, CornerRadius::same(3), p().subtle_strong);
    let shown =
        motion::follow(ui.ctx(), id, fraction.clamp(0.0, 1.0), motion::NORMAL) * motion::intro(ui.ctx(), id.with("in"), motion::SLOW);
    let filled = Rect::from_min_size(rect.min, Vec2::new(rect.width() * shown, rect.height()));
    painter.rect_filled(filled, CornerRadius::same(3), color);
}

/// A tile for a grid of figures: icon, label, big value, detail.
pub fn stat_tile(ui: &mut Ui, glyph: &str, label: &str, value: &str, detail: &str, level: Level) {
    tile(ui, glyph, label, value, detail, level, false);
}

/// A [`stat_tile`] that opens where its figure is acted on.
pub fn stat_link(ui: &mut Ui, glyph: &str, label: &str, value: &str, detail: &str, level: Level) -> Response {
    tile(ui, glyph, label, value, detail, level, true)
}

fn tile(ui: &mut Ui, glyph: &str, label: &str, value: &str, detail: &str, level: Level, link: bool) -> Response {
    let pal = p();
    let id = ui.next_auto_id();
    let hover = hover_amount(ui, id);
    // A whole number counts up the first time the tile appears.
    let value = match value.parse::<u64>() {
        Ok(n) => ((n as f32 * motion::intro(ui.ctx(), id.with("count"), motion::SLOW)).round() as u64).to_string(),
        Err(_) => value.to_string(),
    };
    let response = egui::Frame::new()
        .fill(pal.card.lerp_to_gamma(pal.control_hover, hover * 0.6))
        .stroke(Stroke::new(1.0, pal.card_stroke.lerp_to_gamma(pal.text3, hover * 0.5)))
        .shadow(shadow())
        .corner_radius(CARD_RADIUS)
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            // Selectable text would take clicks meant for the tile.
            ui.style_mut().interaction.selectable_labels = false;
            ui.set_width(ui.available_width());
            ui.set_min_height(92.0);
            ui.horizontal(|ui| {
                // The icon sits on a small disc in the tile's status colour.
                let (disc, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                let tone = if level == Level::Neutral { pal.text2 } else { level.color() };
                ui.painter()
                    .circle_filled(disc.center(), 14.0, tone.gamma_multiply(if pal.dark { 0.18 } else { 0.12 }));
                ui.painter()
                    .text(disc.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(16.0), tone);
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(label).color(pal.text2)).truncate());
            });
            ui.add_space(2.0);
            // One line each, so the tiles in a row stay the same height.
            ui.add(
                egui::Label::new(
                    RichText::new(value).font(theme::semibold(24.0)).color(
                        level
                            .color()
                            .lerp_to_gamma(pal.text, if level == Level::Neutral { 1.0 } else { 0.0 }),
                    ),
                )
                .truncate(),
            );
            ui.add(egui::Label::new(RichText::new(detail).small().color(pal.text3)).truncate());
        })
        .response;
    // A tile that goes nowhere is no stop for the keyboard and doesn't
    // light up under the pointer.
    if !link {
        return response;
    }
    let response = click_over(ui, &response);
    remember_hover(ui, id, &response);
    focus_ring(ui, &response, response.rect);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// How hovered a widget drawn last frame was, eased: 0 to 1. Frames are
/// drawn before their response exists, so the state is carried over.
fn hover_amount(ui: &Ui, id: egui::Id) -> f32 {
    let was = ui.ctx().data(|d| d.get_temp::<bool>(id.with("hovered"))).unwrap_or(false);
    motion::toggle(ui.ctx(), id.with("hover"), was, motion::FAST)
}

fn remember_hover(ui: &Ui, id: egui::Id, response: &Response) {
    let now = response.hovered();
    ui.ctx().data_mut(|d| d.insert_temp(id.with("hovered"), now));
}

/// The dashboard's ring, filled to `score` out of 100.
pub fn score_ring(ui: &mut Ui, score: u8, grade: &str, color: Color32) {
    let pal = p();
    let size = 148.0;
    let id = ui.next_auto_id();
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let radius = size / 2.0 - 10.0;
    painter.circle_stroke(center, radius, Stroke::new(9.0, pal.subtle_strong));
    // The ring fills and the number counts up together.
    let t = motion::intro(ui.ctx(), id, motion::SLOW * 1.4);
    let fraction = f32::from(score) / 100.0 * t;
    let score = (f32::from(score) * t).round() as u8;
    if score > 0 {
        let steps = (fraction * 96.0).ceil().max(2.0) as usize;
        let points: Vec<egui::Pos2> = (0..=steps)
            .map(|i| {
                let a = -PI / 2.0 + 2.0 * PI * fraction * (i as f32 / steps as f32);
                center + radius * Vec2::new(a.cos(), a.sin())
            })
            .collect();
        // Round ends, as Fluent's progress ring draws them.
        if let (Some(a), Some(b)) = (points.first().copied(), points.last().copied()) {
            painter.circle_filled(a, 4.5, color);
            painter.circle_filled(b, 4.5, color);
        }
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
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([28.0, 9.0])
        .min_row_height(18.0)
        .show(ui, |ui| {
            for (key, value) in rows {
                ui.label(RichText::new(*key).color(p().text2));
                ui.label(RichText::new(if value.is_empty() { "–".to_string() } else { value.clone() }).color(p().text));
                ui.end_row();
            }
        });
}

/// The arrow that opens a row's details, for the right side of a row.
/// Inside a settings row, a click on the row's text opens it too.
pub fn caret(ui: &mut Ui, open: bool, hint: &str) -> Response {
    let tip = if open { "Hide details" } else { hint };
    let glyph = if open { icon::CARET_UP } else { icon::CARET_DOWN };
    let r = icon_button(ui, glyph, 16.0, tip);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if open { "Hide details" } else { "Show details" }));
    match ui.ctx().data(|d| d.get_temp::<Rect>(row_text_slot())) {
        Some(text) => {
            let row = ui
                .interact(text, r.id.with("row-text"), Sense::CLICK)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            r | row
        }
        None => r,
    }
}

/// The room a [`caret`] or [`help_button`] takes, for rows without one in a
/// list where others have one, so what sits beside it lines up.
pub fn icon_space(ui: &mut Ui) {
    ui.allocate_exact_size(Vec2::splat(ICON_BUTTON), Sense::hover());
}

/// How much room a frameless icon button takes in a row.
const ICON_BUTTON: f32 = 28.0;

/// A frameless icon that works as a button: it takes little room in a row,
/// but answers to the pointer over a full 32 px square.
pub fn icon_button(ui: &mut Ui, glyph: &str, size: f32, tip: &str) -> Response {
    let pal = p();
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(ICON_BUTTON), Sense::hover());
    let target = Rect::from_center_size(rect.center(), Vec2::splat(ui.spacing().interact_size.y));
    let r = ui.interact(target, ui.auto_id_with("icon-button"), Sense::click());
    if r.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(CONTROL_RADIUS), pal.subtle_strong);
    }
    let color = if r.hovered() { pal.text } else { pal.text2 };
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(size), color);
    focus_ring(ui, &r, rect);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

/// A combo box's arrow: the thin caret every other list uses, in place of
/// egui's filled triangle. For `ComboBox::icon`.
pub fn combo_caret(ui: &Ui, rect: Rect, _visuals: &egui::style::WidgetVisuals, open: bool) {
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        if open { icon::CARET_UP } else { icon::CARET_DOWN },
        FontId::proportional(14.0),
        p().text2,
    );
}

/// Facts as small tiles in a row: an icon, a label above, the value below.
/// For a handful of short facts that read better at a glance than a table.
pub fn fact_tiles(ui: &mut Ui, tiles: &[(&str, &str, String)]) {
    let pal = p();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
        for (glyph, label, value) in tiles {
            egui::Frame::new()
                .fill(pal.subtle)
                .stroke(Stroke::new(1.0, pal.divider))
                .corner_radius(CONTROL_RADIUS)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_min_width(150.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(*glyph).size(18.0).color(pal.text2));
                        ui.add_space(2.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(RichText::new(*label).small().color(pal.text3));
                            ui.label(RichText::new(value).color(pal.text));
                        });
                    });
                });
        }
    });
}

/// One event on a [`timeline`]: its colour, a headline and lines under it.
pub struct Event<'a> {
    pub color: Color32,
    pub when: String,
    pub title: &'a str,
    pub detail: String,
}

/// Events down a thin line, each on a dot in its colour, newest first.
pub fn timeline(ui: &mut Ui, events: &[Event]) {
    let pal = p();
    let mut previous: Option<egui::Pos2> = None;
    for e in events {
        ui.horizontal(|ui| {
            let (lane, _) = ui.allocate_exact_size(Vec2::new(16.0, 20.0), Sense::hover());
            let dot = lane.center();
            if let Some(above) = previous {
                ui.painter().line_segment(
                    [above + Vec2::new(0.0, 6.0), dot - Vec2::new(0.0, 6.0)],
                    Stroke::new(1.5, pal.divider),
                );
            }
            ui.painter().circle_filled(dot, 4.5, e.color);
            ui.painter().circle_stroke(dot, 7.0, Stroke::new(1.0, e.color.gamma_multiply(0.35)));
            previous = Some(dot);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(e.title).font(theme::semibold(13.0)).color(e.color));
                    ui.label(RichText::new(&e.when).small().color(pal.text3));
                });
                if !e.detail.is_empty() {
                    ui.label(RichText::new(&e.detail).small().color(pal.text2));
                }
            });
        });
        ui.add_space(2.0);
    }
}

pub fn caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(faint(ui)));
}

/// The colour for the faintest small text here: a page's main card asks
/// for more than the plain card does.
pub fn faint(ui: &Ui) -> Color32 {
    p().faint(ui.ctx().data(|d| d.get_temp::<bool>(on_tint_slot())).unwrap_or(false))
}

pub fn secondary(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(p().text2));
}

/// A Windows 11 checkbox: an accent-filled square with a tick when checked.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, enabled: bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::splat(20.0), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    paint_checkbox(ui, &response, rect, *checked, enabled);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *checked, ""));
    response.on_hover_cursor(if enabled {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::Default
    })
}

/// A checkbox with its label after it, as one control: a click on either
/// ticks it.
pub fn check_label(ui: &mut Ui, checked: &mut bool, text: &str) -> Response {
    let pal = p();
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(14.0), pal.text2);
    let size = Vec2::new(28.0 + galley.size().x, galley.size().y.max(20.0));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    let boxed = Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - 10.0), Vec2::splat(20.0));
    paint_checkbox(ui, &response, boxed, *checked, true);
    let ink = if response.hovered() { pal.text } else { pal.text2 };
    ui.painter().galley(
        egui::pos2(boxed.right() + 8.0, rect.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *checked, text));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn paint_checkbox(ui: &Ui, response: &Response, rect: Rect, checked: bool, enabled: bool) {
    let pal = p();
    let painter = ui.painter_at(rect.expand(1.0));
    let hovered = enabled && response.hovered();
    let t = motion::toggle(ui.ctx(), response.id.with("check"), checked, motion::FAST);
    if t > 0.0 && t < 1.0 {
        // Mid-change: the fill grows from the centre.
        let fill = if enabled { pal.accent_fill } else { pal.text3 };
        painter.rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(SMALL_RADIUS),
            Stroke::new(1.0, pal.text2),
            egui::StrokeKind::Inside,
        );
        painter.rect_filled(
            Rect::from_center_size(rect.center(), rect.size() * t),
            CornerRadius::same(SMALL_RADIUS),
            fill,
        );
    } else if checked {
        let fill = if enabled { pal.accent_fill } else { pal.text3 };
        painter.rect_filled(
            rect,
            CornerRadius::same(SMALL_RADIUS),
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
        painter.rect_filled(rect, CornerRadius::same(SMALL_RADIUS), fill);
        painter.rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(SMALL_RADIUS),
            Stroke::new(1.0, if enabled { pal.text2 } else { pal.text3 }),
            egui::StrokeKind::Inside,
        );
    }
    focus_ring(ui, response, rect);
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
    // The knob slides and the track fills in step with it.
    let fill_t = motion::toggle(ui.ctx(), response.id.with("fill"), filled, motion::NORMAL);
    let target = if partly {
        0.5
    } else if on {
        1.0
    } else {
        0.0
    };
    let pos = motion::follow(ui.ctx(), response.id.with("knob"), target, motion::NORMAL);
    let grow = motion::toggle(ui.ctx(), response.id.with("grow"), hovered, motion::FAST);
    let outline = Stroke::new(1.0, if enabled { pal.text2 } else { pal.text3 });
    painter.rect_stroke(
        rect.shrink(0.5),
        radius,
        Stroke::new(1.0, outline.color.gamma_multiply(1.0 - fill_t)),
        egui::StrokeKind::Inside,
    );
    if fill_t > 0.0 {
        let fill = if enabled { pal.accent_fill } else { pal.text3 };
        let fill = if hovered { fill.gamma_multiply(0.9) } else { fill };
        painter.rect_filled(rect, radius, fill.gamma_multiply(fill_t));
    }
    let x = rect.left() + 10.0 + pos * (rect.width() - 20.0);
    let knob = (if enabled { pal.text2 } else { pal.text3 }).lerp_to_gamma(pal.on_accent, fill_t);
    painter.circle_filled(egui::pos2(x, rect.center().y), 5.0 + grow, knob);
    focus_ring(ui, &response, rect);
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, on, if partly { "Switch, partly on" } else { "Switch" }));
    response.on_hover_cursor(if enabled {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::Default
    })
}

/// A row of tabs with the accent underline under the selected one.
/// The underline slides to the tab you pick, stretching as it goes.
pub fn tabs<T: PartialEq + Copy>(ui: &mut Ui, current: &mut T, items: &[(T, &str)]) {
    let pal = p();
    let id = ui.next_auto_id();
    let mut under = None;
    ui.horizontal(|ui| {
        for (i, (value, label)) in items.iter().enumerate() {
            let selected = *current == *value;
            let text = RichText::new(*label).size(15.0).color(if selected { pal.text } else { pal.text2 });
            let r = ui.add(egui::Label::new(if selected { text.font(theme::semibold(15.0)) } else { text }).sense(Sense::click()));
            focus_ring(ui, &r, r.rect.expand2(Vec2::new(6.0, 2.0)));
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, *label));
            if selected {
                under = Some(r.rect);
            }
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *current = *value;
            }
            // Space between tabs only, so a full row still fits a narrow window.
            if i + 1 < items.len() {
                ui.add_space(20.0);
            }
        }
    });
    if let Some(r) = under {
        let x = motion::follow(ui.ctx(), id.with("x"), r.center().x, motion::NORMAL);
        let travel = (x - r.center().x).abs();
        let half = 8.0 + (travel * 0.25).min(24.0);
        let y = r.bottom() + 4.0;
        ui.painter()
            .line_segment([egui::pos2(x - half, y), egui::pos2(x + half, y)], Stroke::new(3.0, pal.accent));
    }
    ui.add_space(14.0);
}

/// A card that is still loading: a spinner, a line of text, and soft
/// placeholder bars with a shimmer passing over them.
pub fn loading_card(ui: &mut Ui, text: &str) {
    card(ui, |ui| {
        working(ui, text);
        ui.add_space(10.0);
        let pal = p();
        let time = ui.input(|i| i.time) as f32;
        for (i, width) in [0.92f32, 0.74, 0.55].into_iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width() * width, 10.0), Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, CornerRadius::same(5), pal.subtle_strong);
            if motion::enabled() {
                // A soft band of light, moving left to right every 1.4 s.
                let phase = ((time / 1.4) + i as f32 * 0.12).fract();
                let cx = rect.left() - 80.0 + phase * (rect.width() + 160.0);
                for step in 0..8 {
                    let w = 10.0;
                    let x = cx - 40.0 + step as f32 * w;
                    let strength = 1.0 - ((step as f32 - 3.5).abs() / 4.0);
                    let band = Rect::from_min_max(egui::pos2(x, rect.top()), egui::pos2(x + w, rect.bottom()));
                    painter.rect_filled(band.intersect(rect), CornerRadius::ZERO, pal.text.gamma_multiply(0.05 * strength));
                }
                ui.ctx().request_repaint();
            }
            ui.add_space(8.0);
        }
    });
}

fn help_slot() -> egui::Id {
    static ID: std::sync::OnceLock<egui::Id> = std::sync::OnceLock::new();
    *ID.get_or_init(|| egui::Id::unique("pctools-help-topic"))
}

/// A small "?" that opens the help page for `topic`.
pub fn help_button(ui: &mut Ui, topic: &'static str) -> Response {
    let r = icon_button(ui, icon::QUESTION, 16.0, "What does this mean?");
    if r.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(help_slot(), topic));
    }
    r
}

/// Opens a help page, as its ? button does.
pub fn open_help(ctx: &egui::Context, topic: &'static str) {
    ctx.data_mut(|d| d.insert_temp(help_slot(), topic));
}

/// The open help page, if any, over everything else. Call once a frame;
/// returns where its "What to do" button asked to go.
pub fn help_window(ctx: &egui::Context) -> Option<crate::search::Target> {
    let id = ctx.data(|d| d.get_temp::<&'static str>(help_slot()))?;
    let Some(topic) = pctools_core::help::topic(id) else {
        ctx.data_mut(|d| d.remove::<&'static str>(help_slot()));
        return None;
    };
    let go = crate::search::help_target(id);
    let mut went = None;
    let pal = p();
    let fade = motion::intro(ctx, help_slot().with(id), motion::FAST);
    let modal = egui::Modal::new(help_slot().with("modal"))
        .frame(
            egui::Frame::new()
                .fill(pal.card)
                .stroke(Stroke::new(1.0, pal.card_stroke))
                .corner_radius(CARD_RADIUS)
                .shadow(shadow())
                .inner_margin(egui::Margin::same(22)),
        )
        .show(ctx, |ui| {
            ui.multiply_opacity(fade);
            ui.set_max_width(520.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::LIFEBUOY).size(22.0).color(pal.accent_text));
                ui.label(RichText::new(topic.title).font(theme::semibold(18.0)).color(pal.text));
            });
            ui.add_space(10.0);
            for (head, body) in [
                ("What it means", topic.means),
                ("How PC Tools found it", topic.found),
                ("What to do", topic.todo),
            ] {
                ui.label(RichText::new(head).small().strong().color(pal.text2));
                ui.label(RichText::new(body).color(pal.text));
                ui.add_space(10.0);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let done = primary_button(ui, icon::CHECK, "Got it").clicked();
                if let Some((target, label)) = go
                    && button(ui, icon::ARROW_RIGHT, label).clicked()
                {
                    went = Some(target);
                }
                done
            })
            .inner
        });
    if modal.inner || went.is_some() || modal.should_close() {
        ctx.data_mut(|d| d.remove::<&'static str>(help_slot()));
    }
    went
}
