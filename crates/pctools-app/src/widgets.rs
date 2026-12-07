//! Shared look: colours, cards, the score gauge, drive bars.

use std::f32::consts::PI;

use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Stroke, Ui};

use pctools_core::format::format_bytes;
use pctools_core::health::Severity;
use pctools_core::model::{DiskSpace, Pressure};

pub const GOOD: Color32 = Color32::from_rgb(76, 175, 80);
pub const FAIR: Color32 = Color32::from_rgb(205, 190, 60);
pub const WARN: Color32 = Color32::from_rgb(230, 150, 40);
pub const BAD: Color32 = Color32::from_rgb(220, 70, 60);
pub const INFO: Color32 = Color32::from_rgb(90, 150, 220);
const ACCENT: Color32 = Color32::from_rgb(64, 132, 214);

pub fn install_style(ctx: &egui::Context, light: bool) {
    let mut visuals = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    visuals.selection.bg_fill = ACCENT;
    visuals.hyperlink_color = ACCENT;
    if !light {
        visuals.panel_fill = Color32::from_rgb(24, 26, 30);
        visuals.window_fill = Color32::from_rgb(30, 33, 38);
        visuals.faint_bg_color = Color32::from_rgb(33, 36, 42);
        visuals.extreme_bg_color = Color32::from_rgb(18, 20, 23);
    }
    ctx.set_visuals(visuals);
}

pub fn score_color(score: u8) -> Color32 {
    match score {
        90.. => GOOD,
        75..=89 => Color32::from_rgb(140, 190, 70),
        55..=74 => FAIR,
        35..=54 => WARN,
        _ => BAD,
    }
}

pub fn severity_color(severity: Severity) -> Color32 {
    match severity {
        Severity::Critical => BAD,
        Severity::Warning => WARN,
        Severity::Info => INFO,
    }
}

pub fn pressure_color(pressure: Pressure) -> Color32 {
    match pressure {
        Pressure::Comfortable => GOOD,
        Pressure::Tight => FAIR,
        Pressure::Low => WARN,
        Pressure::Critical => BAD,
        Pressure::Unknown => Color32::GRAY,
    }
}

/// A rounded panel with a title.
pub fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color))
        .corner_radius(10.0)
        .inner_margin(16.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(RichText::new(title).size(15.0).strong());
                ui.add_space(8.0);
            }
            add(ui)
        })
        .inner
}

pub fn page_title(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).size(26.0).strong());
    if !subtitle.is_empty() {
        ui.label(RichText::new(subtitle).weak());
    }
    ui.add_space(14.0);
}

/// The dashboard's ring: an arc filled to `score` out of 100.
pub fn score_gauge(ui: &mut Ui, score: u8, grade: &str) {
    let size = 170.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let radius = size / 2.0 - 12.0;
    let color = score_color(score);

    painter.circle_stroke(
        center,
        radius,
        Stroke::new(12.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );

    // Start at the top, go clockwise.
    let fraction = f32::from(score) / 100.0;
    let steps = (fraction * 96.0).ceil().max(1.0) as usize;
    let points: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let angle = -PI / 2.0 + 2.0 * PI * fraction * (i as f32 / steps as f32);
            center + radius * egui::vec2(angle.cos(), angle.sin())
        })
        .collect();
    if score > 0 {
        painter.add(egui::Shape::line(points, Stroke::new(12.0, color)));
    }

    painter.text(
        center - egui::vec2(0.0, 10.0),
        Align2::CENTER_CENTER,
        score.to_string(),
        FontId::proportional(46.0),
        ui.visuals().strong_text_color(),
    );
    painter.text(
        center + egui::vec2(0.0, 28.0),
        Align2::CENTER_CENTER,
        grade,
        FontId::proportional(16.0),
        color,
    );
}

/// "C:  Windows  [=======    ]  48.2 GB free of 931.5 GB  Comfortable"
pub fn drive_bar(ui: &mut Ui, disk: &DiskSpace) {
    ui.horizontal(|ui| {
        let label = if disk.label.is_empty() {
            disk.drive.clone()
        } else {
            format!("{}  {}", disk.drive, disk.label)
        };
        ui.add_sized([150.0, 20.0], egui::Label::new(RichText::new(label).strong()).truncate());
        let used = if disk.size > 0 { disk.used as f32 / disk.size as f32 } else { 0.0 };
        ui.add(
            egui::ProgressBar::new(used)
                .desired_width((ui.available_width() - 330.0).max(120.0))
                .fill(pressure_color(disk.pressure)),
        );
        ui.label(format!("{} free of {}", format_bytes(disk.free), format_bytes(disk.size)));
        ui.label(RichText::new(disk.pressure.label()).color(pressure_color(disk.pressure)));
    });
}

/// A two-column key/value grid.
pub fn facts(ui: &mut Ui, id: &str, rows: &[(&str, String)]) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([24.0, 6.0])
        .striped(true)
        .show(ui, |ui| {
            for (key, value) in rows {
                ui.label(RichText::new(*key).weak());
                ui.label(if value.is_empty() { "-" } else { value.as_str() });
                ui.end_row();
            }
        });
}

/// Shows a file or folder in Explorer, selected. Opens nothing else.
pub fn reveal_in_explorer(path: &std::path::Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer parses its own command line; /select needs the path quoted
        // exactly once, which Command::arg would not guarantee.
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// Opens a folder in Explorer.
pub fn open_folder(path: &std::path::Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(not(windows))]
    let _ = path;
}
