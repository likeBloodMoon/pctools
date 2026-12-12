//! Charts drawn by hand, so they match the rest of the app: soft gradient
//! areas, quiet grid lines, labels in the theme's fonts, a hover read-out,
//! and widths that follow the window.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2,
    epaint::{PathShape, PathStroke},
};

use crate::motion;
use crate::theme::p;

/// Series colours, chosen to sit together on both themes: blue, violet,
/// emerald, amber, rose. Brighter on dark, deeper on light.
pub fn color(i: usize) -> Color32 {
    const DARK: [Color32; 5] = [
        Color32::from_rgb(0x4F, 0x8C, 0xFF),
        Color32::from_rgb(0xA7, 0x8B, 0xFA),
        Color32::from_rgb(0x34, 0xD3, 0x99),
        Color32::from_rgb(0xFB, 0xBF, 0x24),
        Color32::from_rgb(0xFB, 0x71, 0x85),
    ];
    const LIGHT: [Color32; 5] = [
        Color32::from_rgb(0x25, 0x63, 0xEB),
        Color32::from_rgb(0x7C, 0x3A, 0xED),
        Color32::from_rgb(0x05, 0x96, 0x69),
        Color32::from_rgb(0xD9, 0x77, 0x06),
        Color32::from_rgb(0xE1, 0x1D, 0x48),
    ];
    (if p().dark { DARK } else { LIGHT })[i % 5]
}

fn dashed(painter: &egui::Painter, a: Pos2, b: Pos2, color: Color32) {
    painter.extend(Shape::dashed_line(&[a, b], Stroke::new(1.0, color), 3.0, 4.0));
}

pub struct Series<'a> {
    pub name: &'a str,
    pub color: Color32,
    /// (x, y) in data units, sorted by x. Gaps (lost pings) are `None`.
    pub points: Vec<(f64, Option<f64>)>,
    /// Shade the area under the line.
    pub fill: bool,
    /// The legend's figure, already formatted; the latest point if None.
    pub value: Option<String>,
}

/// A labelled stretch of the x axis, shaded behind the lines.
pub struct Band<'a> {
    pub from: f64,
    pub to: f64,
    pub label: &'a str,
}

pub struct LineChart<'a> {
    pub id: &'a str,
    pub series: Vec<Series<'a>>,
    pub bands: Vec<Band<'a>>,
    /// Unit after hover values and on the top grid label ("Mbit/s").
    pub unit: &'a str,
    /// The x axis runs at least this far, so a live chart doesn't rescale
    /// every half second.
    pub x_min_span: f64,
    pub height: f32,
    /// How x values read on the axis and in the hover; seconds if `None`.
    pub x_label: Option<Box<dyn Fn(f64) -> String>>,
    /// Fit the y axis to the data instead of starting at zero, for slow
    /// trends like a drive filling up.
    pub zoom: bool,
}

/// A rounded "nice" maximum and its step, with at most `ticks` steps:
/// 0, 20, 40, 60 rather than 0, 11.75, 23.5, 47.
fn nice_scale(max: f64, ticks: usize) -> (f64, f64) {
    let max = if max.is_finite() && max > 0.0 { max } else { 1.0 };
    let mag = 10f64.powf((max / ticks as f64).log10().floor());
    for m in [1.0, 2.0, 2.5, 5.0, 10.0, 20.0] {
        let step = m * mag;
        let n = (max / step).ceil();
        if n <= ticks as f64 {
            return (n.max(1.0) * step, step);
        }
    }
    (max, max)
}

fn number(v: f64) -> String {
    if v >= 100.0 || v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

/// The legend: a dot and name per series, with its figure.
fn legend(ui: &mut Ui, series: &[Series], unit: &str) {
    let pal = p();
    ui.horizontal_wrapped(|ui| {
        for s in series {
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, s.color);
            ui.label(egui::RichText::new(s.name).small().color(pal.text2));
            let figure = s.value.clone().or_else(|| {
                s.points
                    .iter()
                    .rev()
                    .find_map(|p| p.1)
                    .map(|last| format!("{} {unit}", number(last)))
            });
            if let Some(figure) = figure {
                ui.label(egui::RichText::new(figure).small().strong().color(pal.text));
            }
            ui.add_space(10.0);
        }
    });
}

/// A smooth path through the points: Catmull-Rom, a few steps per segment.
fn smooth(points: &[Pos2]) -> Vec<Pos2> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len() * 6);
    for i in 0..points.len() - 1 {
        let p0 = points[i.saturating_sub(1)];
        let (p1, p2) = (points[i], points[i + 1]);
        let p3 = points[(i + 2).min(points.len() - 1)];
        for step in 0..6 {
            let t = step as f32 / 6.0;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (3.0 * b - a - 3.0 * c + d) * t3)
            };
            let mut p = Pos2::new(f(p0.x, p1.x, p2.x, p3.x), f(p0.y, p1.y, p2.y, p3.y));
            // Keep the curve from overshooting between its two points.
            p.y = p.y.clamp(p1.y.min(p2.y), p1.y.max(p2.y));
            out.push(p);
        }
    }
    out.push(*points.last().unwrap());
    out
}

/// The area under a line, fading from `color` at the line to clear at the base.
fn gradient_fill(line: &[Pos2], base: f32, color: Color32) -> Shape {
    let mut mesh = Mesh::default();
    let top = color.gamma_multiply(if p().dark { 0.42 } else { 0.30 });
    for (i, &pt) in line.iter().enumerate() {
        mesh.colored_vertex(pt, top);
        mesh.colored_vertex(Pos2::new(pt.x, base), color.gamma_multiply(0.02));
        if i > 0 {
            let n = (i * 2) as u32;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    Shape::mesh(mesh)
}

pub fn line_chart(ui: &mut Ui, chart: LineChart) -> Response {
    let pal = p();
    legend(ui, &chart.series, chart.unit);
    ui.add_space(4.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), chart.height), Sense::hover());
    let painter = ui.painter_at(rect.expand(2.0));
    let font = FontId::proportional(11.0);

    let all = chart.series.iter().flat_map(|s| s.points.iter());
    let x_max = all.clone().map(|p| p.0).fold(chart.x_min_span, f64::max);
    let y_data = all.clone().filter_map(|p| p.1).fold(0.0, f64::max);
    // About one label every 30 px: a short chart gets fewer.
    let ticks = ((chart.height - 24.0) / 30.0).clamp(2.0, 4.0) as usize;
    let (y_lo, y_max, y_step) = if chart.zoom {
        let low = all.filter_map(|p| p.1).fold(f64::MAX, f64::min).min(y_data);
        let (span, step) = nice_scale(((y_data - low) * 1.4).max(1.0), ticks);
        let mut lo = ((low - (span - (y_data - low)) / 2.0) / step).floor().max(0.0) * step;
        if chart.unit == "%" && lo + span > 100.0 {
            lo = (100.0 - span).max(0.0);
        }
        (lo, lo + span, step)
    } else {
        let (max, step) = nice_scale(y_data * 1.08, ticks);
        (0.0, if chart.unit == "%" { max.min(100.0) } else { max }, step)
    };
    let label_w = painter.layout_no_wrap(number(y_max), font.clone(), pal.text3).size().x + 10.0;
    let plot = Rect::from_min_max(rect.min + Vec2::new(label_w, 6.0), rect.max - Vec2::new(4.0, 18.0));
    let to_screen = |x: f64, y: f64| {
        Pos2::new(
            plot.left() + (x / x_max) as f32 * plot.width(),
            plot.bottom() - ((y - y_lo) / (y_max - y_lo)) as f32 * plot.height(),
        )
    };

    // Phase bands, alternately shaded, labelled at the bottom.
    for (i, b) in chart.bands.iter().enumerate() {
        let (l, r) = (to_screen(b.from, 0.0).x, to_screen(b.to.min(x_max), 0.0).x);
        if r <= l {
            continue;
        }
        if i % 2 == 1 {
            painter.rect_filled(Rect::from_x_y_ranges(l..=r, plot.y_range()), 0.0, pal.subtle.gamma_multiply(0.7));
        }
        if r - l > 50.0 {
            painter.text(
                Pos2::new((l + r) / 2.0, rect.bottom() - 2.0),
                Align2::CENTER_BOTTOM,
                b.label,
                font.clone(),
                pal.text3,
            );
        }
    }

    // Without bands, a few dates or times along the bottom.
    if chart.bands.is_empty()
        && let Some(label) = &chart.x_label
    {
        let n = ((plot.width() / 140.0) as usize).clamp(2, 6);
        for k in 0..n {
            let x = x_max * k as f64 / (n - 1) as f64;
            let align = match k {
                0 => Align2::LEFT_BOTTOM,
                k if k == n - 1 => Align2::RIGHT_BOTTOM,
                _ => Align2::CENTER_BOTTOM,
            };
            painter.text(
                Pos2::new(to_screen(x, 0.0).x, rect.bottom() - 2.0),
                align,
                label(x),
                font.clone(),
                pal.text3,
            );
        }
    }

    // Grid: a few quiet horizontal lines with their values.
    let mut y = y_lo;
    while y <= y_max + 1e-9 {
        let at = to_screen(0.0, y).y;
        if y == y_lo {
            painter.line_segment(
                [Pos2::new(plot.left(), at), Pos2::new(plot.right(), at)],
                Stroke::new(1.0, pal.divider),
            );
        } else {
            dashed(&painter, Pos2::new(plot.left(), at), Pos2::new(plot.right(), at), pal.divider);
        }
        painter.text(
            Pos2::new(plot.left() - 8.0, at),
            Align2::RIGHT_CENTER,
            number(y),
            font.clone(),
            pal.text3,
        );
        y += y_step;
    }

    // Lines draw in from the left the first time they appear.
    let reveal = motion::intro(ui.ctx(), ui.make_persistent_id(chart.id).with("reveal"), motion::SLOW);
    let clip = Rect::from_min_max(
        plot.min - Vec2::splat(4.0),
        Pos2::new(plot.left() + plot.width() * reveal + 4.0, plot.bottom() + 4.0),
    );
    let lines = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
    for s in &chart.series {
        // A lost ping breaks the line instead of dragging it to zero.
        for run in s.points.split(|p| p.1.is_none()) {
            let pts: Vec<Pos2> = run.iter().filter_map(|p| p.1.map(|y| to_screen(p.0, y))).collect();
            if pts.is_empty() {
                continue;
            }
            let curve = smooth(&pts);
            if s.fill && curve.len() > 1 {
                lines.add(gradient_fill(&curve, plot.bottom(), s.color));
            }
            if curve.len() == 1 {
                lines.circle_filled(curve[0], 2.5, s.color);
            } else {
                lines.add(PathShape::line(curve, PathStroke::new(2.0, s.color)));
            }
        }
    }

    // Hover: a guide line and the values at that moment.
    if let Some(pos) = response.hover_pos().filter(|p| plot.expand(4.0).contains(*p)) {
        let x = ((pos.x - plot.left()) / plot.width()) as f64 * x_max;
        let mut rows = Vec::new();
        for s in &chart.series {
            let near = s
                .points
                .iter()
                .filter(|p| p.1.is_some())
                .min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs()));
            if let Some(&(px, Some(py))) = near
                && (px - x).abs() <= x_max / 25.0
            {
                let at = to_screen(px, py);
                painter.circle(at, 4.0, s.color, Stroke::new(2.0, pal.card));
                rows.push((s.color, format!("{}  {} {}", s.name, number(py), chart.unit)));
            }
        }
        dashed(&painter, Pos2::new(pos.x, plot.top()), Pos2::new(pos.x, plot.bottom()), pal.text3);
        if !rows.is_empty() {
            let galleys: Vec<_> = rows
                .iter()
                .map(|(_, t)| painter.layout_no_wrap(t.clone(), font.clone(), pal.text))
                .collect();
            let w = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max) + 28.0;
            let h = galleys.len() as f32 * 16.0 + 26.0;
            let mut at = Pos2::new(pos.x + 12.0, plot.top() + 4.0);
            if at.x + w > rect.right() {
                at.x = pos.x - 12.0 - w;
            }
            let bubble = Rect::from_min_size(at, Vec2::new(w, h));
            painter.rect(
                bubble,
                CornerRadius::same(6),
                pal.card,
                Stroke::new(1.0, pal.card_stroke),
                egui::StrokeKind::Inside,
            );
            painter.text(
                bubble.min + Vec2::new(10.0, 6.0),
                Align2::LEFT_TOP,
                chart.x_label.as_ref().map_or_else(|| format!("{x:.1} s"), |l| l(x)),
                font.clone(),
                pal.text3,
            );
            for (i, (g, (color, _))) in galleys.into_iter().zip(&rows).enumerate() {
                let row = bubble.min + Vec2::new(10.0, 22.0 + i as f32 * 16.0);
                painter.circle_filled(row + Vec2::new(3.0, 7.0), 3.0, *color);
                painter.galley(row + Vec2::new(12.0, 0.0), g, pal.text);
            }
        }
    }
    response
}

pub struct BarGroup {
    pub label: String,
    /// Stacked bottom to top: (value, colour).
    pub segments: Vec<(f64, Color32)>,
    pub highlight: bool,
    /// Shown on hover.
    pub tip: String,
}

pub struct BarChart<'a> {
    pub id: &'a str,
    pub groups: Vec<BarGroup>,
    pub legend: Vec<(&'a str, Color32)>,
    pub unit: &'a str,
    pub height: f32,
    /// A dashed reference line, e.g. the average.
    pub reference: Option<(f64, &'a str)>,
}

pub fn bar_chart(ui: &mut Ui, chart: BarChart) -> Response {
    let pal = p();
    if !chart.legend.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (name, color) in &chart.legend {
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter().rect_filled(dot.shrink(1.0), 2.0, *color);
                ui.label(egui::RichText::new(*name).small().color(pal.text2));
                ui.add_space(10.0);
            }
        });
        ui.add_space(4.0);
    }
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), chart.height), Sense::hover());
    let painter = ui.painter_at(rect.expand(2.0));
    let font = FontId::proportional(11.0);
    let tallest = chart
        .groups
        .iter()
        .map(|g| g.segments.iter().map(|s| s.0).sum::<f64>())
        .fold(chart.reference.map_or(0.0, |r| r.0), f64::max);
    let (y_max, y_step) = nice_scale(tallest * 1.05, 3);
    let label_w = if chart.unit.is_empty() {
        6.0
    } else {
        painter.layout_no_wrap(number(y_max), font.clone(), pal.text3).size().x + 10.0
    };
    let plot = Rect::from_min_max(rect.min + Vec2::new(label_w, 6.0), rect.max - Vec2::new(4.0, 18.0));
    let y_at = |v: f64| plot.bottom() - (v / y_max) as f32 * plot.height();

    if !chart.unit.is_empty() {
        let mut y = 0.0;
        while y <= y_max + 1e-9 {
            let at = y_at(y);
            if y == 0.0 {
                painter.line_segment(
                    [Pos2::new(plot.left(), at), Pos2::new(plot.right(), at)],
                    Stroke::new(1.0, pal.divider),
                );
            } else {
                dashed(&painter, Pos2::new(plot.left(), at), Pos2::new(plot.right(), at), pal.divider);
            }
            painter.text(
                Pos2::new(plot.left() - 8.0, at),
                Align2::RIGHT_CENTER,
                number(y),
                font.clone(),
                pal.text3,
            );
            y += y_step;
        }
    } else {
        painter.line_segment([plot.left_bottom(), plot.right_bottom()], Stroke::new(1.0, pal.divider));
    }

    let n = chart.groups.len().max(1);
    let slot = plot.width() / n as f32;
    let bar_w = (slot * 0.62).clamp(4.0, 56.0);
    let grow = motion::intro(ui.ctx(), ui.make_persistent_id(chart.id).with("grow"), motion::SLOW);
    let hovered = response
        .hover_pos()
        .filter(|p| plot.expand2(Vec2::new(0.0, 18.0)).contains(*p))
        .map(|p| (((p.x - plot.left()) / slot) as usize).min(n - 1));
    // Thin labels out when bars are narrow, so they never overlap.
    let widest = chart
        .groups
        .iter()
        .map(|g| painter.layout_no_wrap(g.label.clone(), font.clone(), pal.text3).size().x)
        .fold(0.0, f32::max);
    let every = ((widest + 8.0) / slot).ceil().max(1.0) as usize;

    for (i, g) in chart.groups.iter().enumerate() {
        let cx = plot.left() + slot * (i as f32 + 0.5);
        let mut base = 0.0;
        let total: f64 = g.segments.iter().map(|s| s.0).sum();
        let dim = hovered.is_some_and(|h| h != i);
        for (k, &(v, color)) in g.segments.iter().enumerate() {
            if v <= 0.0 {
                continue;
            }
            let top = base + v * grow as f64;
            let r = Rect::from_x_y_ranges(cx - bar_w / 2.0..=cx + bar_w / 2.0, y_at(top)..=y_at(base * grow as f64));
            let last = g.segments[k + 1..].iter().all(|s| s.0 <= 0.0);
            let radius = if last {
                CornerRadius {
                    nw: 4,
                    ne: 4,
                    sw: 0,
                    se: 0,
                }
            } else {
                CornerRadius::ZERO
            };
            painter.rect_filled(r, radius, if dim { color.gamma_multiply(0.45) } else { color });
            base += v;
        }
        if g.highlight {
            painter.circle_filled(Pos2::new(cx, y_at(total * grow as f64) - 7.0), 2.5, pal.accent_text);
        }
        if i % every == 0 || hovered == Some(i) {
            painter.text(
                Pos2::new(cx, rect.bottom() - 2.0),
                Align2::CENTER_BOTTOM,
                &g.label,
                font.clone(),
                if hovered == Some(i) || g.highlight { pal.text } else { pal.text3 },
            );
        }
    }

    if let Some((v, label)) = chart.reference {
        let at = y_at(v);
        let dash = Shape::dashed_line(
            &[Pos2::new(plot.left(), at), Pos2::new(plot.right(), at)],
            Stroke::new(1.0, pal.text2),
            5.0,
            4.0,
        );
        painter.extend(dash);
        // On a small tag over the line's left end, so bars never cover it.
        let galley = painter.layout_no_wrap(label.to_string(), font.clone(), pal.text2);
        let tag = Rect::from_min_size(
            Pos2::new(plot.left() + 4.0, at - galley.size().y - 6.0),
            galley.size() + Vec2::new(10.0, 4.0),
        );
        painter.rect_filled(tag, CornerRadius::same(4), pal.card);
        painter.galley(tag.min + Vec2::new(5.0, 2.0), galley, pal.text2);
    }

    if let Some(i) = hovered {
        let g = &chart.groups[i];
        let galley = painter.layout(g.tip.clone(), font.clone(), pal.text, 260.0);
        let size = galley.size() + Vec2::new(20.0, 14.0);
        let cx = plot.left() + slot * (i as f32 + 0.5);
        let mut at = Pos2::new(cx + bar_w / 2.0 + 8.0, plot.top());
        if at.x + size.x > rect.right() {
            at.x = cx - bar_w / 2.0 - 8.0 - size.x;
        }
        let bubble = Rect::from_min_size(at, size);
        painter.rect(
            bubble,
            CornerRadius::same(6),
            pal.card,
            Stroke::new(1.0, pal.card_stroke),
            egui::StrokeKind::Inside,
        );
        painter.galley(bubble.min + Vec2::new(10.0, 7.0), galley, pal.text);
    }
    response
}

/// Where a speed sits on the gauge, 0 to 1. The scale is stretched at the
/// low end, so 20 and 50 Mbit/s are as easy to tell apart as 500 and 1000.
fn gauge_position(mbps: f64) -> f32 {
    const MARKS: [f64; 9] = [0.0, 5.0, 10.0, 50.0, 100.0, 250.0, 500.0, 750.0, 1000.0];
    let v = mbps.clamp(0.0, 1000.0);
    let i = MARKS.windows(2).position(|w| v <= w[1]).unwrap_or(MARKS.len() - 2);
    let within = (v - MARKS[i]) / (MARKS[i + 1] - MARKS[i]);
    ((i as f64 + within) / (MARKS.len() - 1) as f64) as f32
}

/// A speedometer: a 270° arc on a stretched scale, the live value in the
/// middle, and what is being measured under it.
pub fn gauge(ui: &mut Ui, id: &str, mbps: f64, caption: &str, color: Color32, size: f32) -> Response {
    use std::f32::consts::PI;
    let pal = p();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter_at(rect.expand(4.0));
    let center = rect.center() + Vec2::new(0.0, size * 0.04);
    let radius = size * 0.42;
    let width = (size * 0.07).max(8.0);
    let (start, sweep) = (0.75 * PI, 1.5 * PI);
    let at = |t: f32, r: f32| center + Vec2::angled(start + sweep * t) * r;
    let arc = |from: f32, to: f32| -> Vec<Pos2> {
        let n = ((to - from) * 90.0).ceil().max(2.0) as usize;
        (0..=n).map(|k| at(from + (to - from) * k as f32 / n as f32, radius)).collect()
    };
    painter.add(PathShape::line(arc(0.0, 1.0), PathStroke::new(width, pal.subtle_strong)));
    for end in [0.0, 1.0] {
        painter.circle_filled(at(end, radius), width / 2.0, pal.subtle_strong);
    }

    let shown = motion::follow(ui.ctx(), ui.make_persistent_id(id), gauge_position(mbps), 0.35);
    if shown > 0.002 {
        // Brighter towards the tip, like a glow building up.
        let tip = shown;
        let glow = PathStroke::new_uv(width, move |_, pos: Pos2| {
            let mut a = (pos - center).angle() - start;
            while a < 0.0 {
                a += 2.0 * PI;
            }
            let t = (a / sweep / tip.max(0.001)).clamp(0.0, 1.0);
            color.gamma_multiply(0.45 + 0.55 * t)
        });
        painter.add(PathShape::line(arc(0.0, shown), glow));
        painter.circle_filled(at(0.0, radius), width / 2.0, color.gamma_multiply(0.45));
        painter.circle_filled(at(shown, radius), width / 2.0, color);
        painter.circle_filled(at(shown, radius), width * 0.9, color.gamma_multiply(0.18));
    }

    let font = FontId::proportional((size * 0.05).max(10.0));
    for (mark, label) in [
        (0.0, "0"),
        (10.0, "10"),
        (50.0, "50"),
        (100.0, "100"),
        (250.0, "250"),
        (500.0, "500"),
        (1000.0, "1000"),
    ] {
        let t = gauge_position(mark);
        let lit = t <= shown;
        painter.text(
            at(t, radius - width - size * 0.06),
            Align2::CENTER_CENTER,
            label,
            font.clone(),
            if lit { pal.text2 } else { pal.text3 },
        );
    }
    let value = if mbps >= 100.0 {
        format!("{mbps:.0}")
    } else {
        format!("{mbps:.1}")
    };
    painter.text(center, Align2::CENTER_CENTER, value, crate::theme::semibold(size * 0.17), pal.text);
    painter.text(
        center + Vec2::new(0.0, size * 0.13),
        Align2::CENTER_CENTER,
        "Mbit/s",
        FontId::proportional(size * 0.06),
        pal.text3,
    );
    painter.text(
        Pos2::new(center.x, rect.bottom() - size * 0.03),
        Align2::CENTER_BOTTOM,
        caption,
        FontId::proportional(size * 0.065),
        color,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gauge_scale_is_stretched_at_the_low_end() {
        assert_eq!(gauge_position(0.0), 0.0);
        assert_eq!(gauge_position(1000.0), 1.0);
        assert_eq!(gauge_position(5000.0), 1.0);
        assert!((gauge_position(100.0) - 0.5).abs() < 1e-6);
        assert!(gauge_position(50.0) - gauge_position(10.0) > gauge_position(1000.0) - gauge_position(750.0) - 1e-6);
    }

    #[test]
    fn nice_scales_round_up() {
        assert_eq!(nice_scale(312.0, 4), (400.0, 100.0));
        assert_eq!(nice_scale(47.0, 4), (60.0, 20.0));
        assert_eq!(nice_scale(0.0, 4), (1.0, 0.25));
        assert_eq!(nice_scale(9.0, 3), (10.0, 5.0));
    }
}
