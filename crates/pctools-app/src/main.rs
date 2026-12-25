//! PC Tools window. All slow work runs on background threads; the window
//! never waits on WMI or a disk scan.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart_view;
mod changes;
mod charts;
mod checks_view;
mod classic_view;
mod demo;
mod diagnose;
mod drivers_view;
mod drives;
mod duplicates_view;
mod history;
mod job;
mod latency_view;
mod maintenance;
mod motion;
mod network;
mod pages;
mod privacy_view;
mod receipts_view;
mod repair;
mod schedules;
mod search;
mod settings;
mod sleeptab;
mod software;
mod steps_view;
mod technician;
mod theme;
mod tweaks;
mod ui;
mod uninstall_view;
mod widgets;
mod winspace;
mod work;

use eframe::egui;

fn main() -> eframe::Result {
    // Before anything is read or written: it may all belong on a stick.
    let stick = pctools_win::technician::start();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let remembered = settings::Settings::load();
    let options = app::LaunchOptions::from_args(&args, &remembered);

    pctools_win::process::favour_this_thread();
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("PC Tools {}", pctools_core::VERSION))
            .with_inner_size(remembered.size)
            .with_maximized(remembered.maximized)
            .with_min_inner_size([900.0, 600.0])
            .with_icon(std::sync::Arc::new(theme::window_icon())),
        // One frame queued instead of two: the window answers the mouse a
        // frame sooner. The app draws little, so it never needs the second.
        wgpu_options: eframe::WgpuConfiguration::default().with_surface_config(eframe::SurfaceConfig::LOW_LATENCY),
        ..Default::default()
    };

    eframe::run_native(
        "PC Tools",
        native,
        Box::new(move |cc| {
            Ok(Box::new({
                let mut app = app::PcToolsApp::new(cc, options);
                app.status = stick.err();
                app
            }))
        }),
    )
}
