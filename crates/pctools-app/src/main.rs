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

/// The graphics set-up, for a window that draws text and boxes: small
/// memory blocks instead of the large ones meant for games, and only
/// Direct3D 12, which every Windows 10 and 11 has, in software if need be.
/// Asking Vulkan and OpenGL too costs memory and time at every start.
fn renderer() -> eframe::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};
    use eframe::wgpu;
    let mut new = WgpuSetupCreateNew::without_display_handle();
    if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
        new.instance_descriptor.backends = wgpu::Backends::DX12;
    }
    let usual = new.device_descriptor.clone();
    new.device_descriptor = std::sync::Arc::new(move |adapter| wgpu::DeviceDescriptor {
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..usual(adapter)
    });
    eframe::WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(new),
        ..Default::default()
    }
}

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
        wgpu_options: renderer().with_surface_config(eframe::SurfaceConfig::LOW_LATENCY),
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
