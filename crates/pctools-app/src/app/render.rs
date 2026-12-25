//! Draws pages to PNG-ready pixels without a GPU, for looking at the design
//! from a terminal: egui's own triangles, filled in software. Run with
//! `PCTOOLS_DEMO=1 PCTOOLS_SHOTS=dir cargo test -p pctools-app render -- --ignored`.

use std::collections::HashMap;
use std::io::Write;

use eframe::egui::{self, Color32, ColorImage, TextureId, epaint};

use super::{LaunchOptions, Page, PcToolsApp};
use crate::theme::ThemeChoice;

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
    textures: HashMap<TextureId, ColorImage>,
}

impl Canvas {
    fn apply(&mut self, delta: &epaint::textures::TexturesDelta) {
        for (id, deltas) in &delta.set {
            for d in deltas {
                let epaint::ImageData::Color(image) = &d.image;
                match d.pos {
                    None => {
                        self.textures.insert(*id, (**image).clone());
                    }
                    Some([x0, y0]) => {
                        if let Some(t) = self.textures.get_mut(id) {
                            let [iw, ih] = image.resolution();
                            let tw = t.width();
                            for y in 0..ih {
                                for x in 0..iw {
                                    t.pixels_mut()[(y0 + y) * tw + x0 + x] = image.pixels()[y * iw + x];
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn sample(&self, id: TextureId, u: f32, v: f32) -> [f32; 4] {
        let Some(t) = self.textures.get(&id) else { return [1.0; 4] };
        let [tw, th] = t.resolution();
        let x = ((u * tw as f32 - 0.5).round().max(0.0) as usize).min(tw - 1);
        let y = ((v * th as f32 - 0.5).round().max(0.0) as usize).min(th - 1);
        let c = t.pixels()[y * tw + x];
        [c.r() as f32, c.g() as f32, c.b() as f32, c.a() as f32].map(|v| v / 255.0)
    }

    fn mesh(&mut self, clip: egui::Rect, mesh: &epaint::Mesh, ppp: f32) {
        let col = |c: Color32| [c.r() as f32, c.g() as f32, c.b() as f32, c.a() as f32].map(|v| v / 255.0);
        for tri in mesh.indices.chunks_exact(3) {
            let v = [tri[0], tri[1], tri[2]].map(|i| &mesh.vertices[i as usize]);
            let p = v.map(|v| v.pos * ppp);
            let area = (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (p[1].y - p[0].y);
            if area.abs() < 1e-6 {
                continue;
            }
            let x0 = p
                .iter()
                .map(|p| p.x)
                .fold(f32::MAX, f32::min)
                .max(clip.min.x * ppp)
                .max(0.0)
                .floor() as i32;
            let x1 = p
                .iter()
                .map(|p| p.x)
                .fold(f32::MIN, f32::max)
                .min(clip.max.x * ppp)
                .min(self.w as f32)
                .ceil() as i32;
            let y0 = p
                .iter()
                .map(|p| p.y)
                .fold(f32::MAX, f32::min)
                .max(clip.min.y * ppp)
                .max(0.0)
                .floor() as i32;
            let y1 = p
                .iter()
                .map(|p| p.y)
                .fold(f32::MIN, f32::max)
                .min(clip.max.y * ppp)
                .min(self.h as f32)
                .ceil() as i32;
            for y in y0..y1 {
                for x in x0..x1 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = ((p[1].x - px) * (p[2].y - py) - (p[2].x - px) * (p[1].y - py)) / area;
                    let w1 = ((p[2].x - px) * (p[0].y - py) - (p[0].x - px) * (p[2].y - py)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                        continue;
                    }
                    let c = [0, 1, 2, 3].map(|k| col(v[0].color)[k] * w0 + col(v[1].color)[k] * w1 + col(v[2].color)[k] * w2);
                    let u = v[0].uv.x * w0 + v[1].uv.x * w1 + v[2].uv.x * w2;
                    let t = v[0].uv.y * w0 + v[1].uv.y * w1 + v[2].uv.y * w2;
                    let s = self.sample(mesh.texture_id, u, t);
                    let src = [0, 1, 2, 3].map(|k| c[k] * s[k]);
                    let d = &mut self.px[y as usize * self.w + x as usize];
                    for k in 0..4 {
                        d[k] = src[k] + d[k] * (1.0 - src[3]);
                    }
                }
            }
        }
    }

    fn save(&self, path: &std::path::Path) {
        let mut f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
        write!(f, "P6\n{} {}\n255\n", self.w, self.h).unwrap();
        for p in &self.px {
            f.write_all(&[0, 1, 2].map(|k| (p[k].clamp(0.0, 1.0) * 255.0).round() as u8))
                .unwrap();
        }
    }
}

#[test]
#[ignore = "writes pictures, not a check"]
fn render() {
    let Some(dir) = std::env::var_os("PCTOOLS_SHOTS").map(std::path::PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let theme = match std::env::var("PCTOOLS_SHOTS_THEME").as_deref() {
        Ok("light") => ThemeChoice::Light,
        _ => ThemeChoice::Dark,
    };
    // PCTOOLS_SHOTS_SIZE=900x1800 checks a narrow window, or a whole page.
    let size = std::env::var("PCTOOLS_SHOTS_SIZE").unwrap_or_default();
    let (w, h) = size
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or((1600.0_f32, 1000.0_f32));
    let ppp = 1.0_f32;
    let ctx = egui::Context::default();
    let mut app = PcToolsApp::with_context(
        &ctx,
        LaunchOptions {
            theme,
            page: Page::Dashboard,
        },
    );
    let mut canvas = Canvas {
        w: (w * ppp) as usize,
        h: (h * ppp) as usize,
        px: Vec::new(),
        textures: HashMap::new(),
    };
    let mut time = 0.0;
    let only = std::env::var("PCTOOLS_SHOTS_PAGES").unwrap_or_default();
    for page in Page::ALL {
        if !only.is_empty() && !only.split(',').any(|p| p.eq_ignore_ascii_case(page.title())) {
            continue;
        }
        app.page = page;
        // Storage is pictured with the system drive's details open.
        if page == Page::Storage && app.drives.open.is_empty() {
            app.drives.open.push("C:".into());
        }
        // Tweaks with one that PC Tools changed open.
        if page == Page::Tweaks && app.tweaks.open.is_empty() {
            app.tweaks.open.insert("advertising-id");
        }
        // Software with the first update's details open.
        if page == Page::Software && app.software.open_updates.is_empty() {
            app.software.open_updates.insert("1".into());
        }
        let mut last = None;
        // Long enough for the demo jobs to finish and every entrance to settle.
        for _ in 0..240 {
            time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
                time: Some(time),
                events: vec![egui::Event::PointerMoved(egui::pos2(w - 2.0, h - 2.0))],
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.draw(ui));
            canvas.apply(&out.textures_delta);
            out.textures_delta.clear();
            last = Some(out);
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        let out = last.unwrap();
        canvas.px = vec![[0.0, 0.0, 0.0, 1.0]; canvas.w * canvas.h];
        for prim in ctx.tessellate(out.shapes, ppp) {
            if let epaint::Primitive::Mesh(mesh) = &prim.primitive {
                canvas.mesh(prim.clip_rect, mesh, ppp);
            }
        }
        canvas.save(&dir.join(format!("{}.ppm", page.title().to_lowercase())));
    }

    // Tabs and opened rows that the pages above don't show.
    type Setup = fn(&mut PcToolsApp, &egui::Context);
    use crate::latency_view::Shot;
    let tabs: [(&str, Setup); 29] = [
        ("uninstall", |a, _| {
            a.page = Page::Software;
            a.software.show_uninstall();
        }),
        ("uninstall-plan", |a, _| {
            a.page = Page::Software;
            a.software.show_uninstall();
            a.software.uninstall.show_demo(false);
        }),
        ("uninstall-done", |a, _| {
            a.page = Page::Software;
            a.software.show_uninstall();
            a.software.uninstall.show_demo(true);
        }),
        ("classic", |a, _| {
            a.page = Page::Software;
            a.software.show_classic();
        }),
        ("classic-plan", |a, c| {
            a.page = Page::Software;
            a.software.show_classic();
            a.software.classic.show_plan(c, "directplay");
        }),
        ("old-program", |a, c| {
            a.page = Page::Diagnose;
            a.diagnose.show_problem(c, pctools_core::guide::Problem::OldProgram);
            a.diagnose.old_program = crate::job::Job::Done(Ok(crate::demo::diagnose::old_program()));
        }),
        ("privacy", |a, _| {
            a.page = Page::Diagnose;
            a.diagnose.show_tab(crate::diagnose::Tab::Privacy);
        }),
        ("tweaks-menu", |a, _| {
            a.page = Page::Tweaks;
            a.tweaks.show_group(Some(pctools_core::tweaks::Category::Menu), "");
        }),
        ("tweaks-filter", |a, _| {
            a.page = Page::Tweaks;
            a.tweaks.show_group(None, "bluetooth");
        }),
        ("autostart", |a, _| {
            a.page = Page::Diagnose;
            a.diagnose.show_tab(crate::diagnose::Tab::Autostart);
        }),
        ("receipts", |a, _| {
            a.page = Page::History;
            a.history.show_tab(crate::history::Tab::Receipts);
        }),
        ("drivers", |a, _| {
            a.page = Page::Software;
            a.software.show_drivers();
        }),
        ("cleanup", |a, _| {
            a.page = Page::Maintenance;
            a.maintenance.open_row("temp");
        }),
        ("latency", |a, _| {
            a.page = Page::Diagnose;
            a.diagnose.show_latency_shot(Shot::Findings);
        }),
        ("latency-idle", |a, _| {
            a.page = Page::Diagnose;
            a.diagnose.show_latency_shot(Shot::Idle);
        }),
        ("latency-measuring", |a, _| {
            a.page = Page::Diagnose;
            a.diagnose.show_latency_shot(Shot::Measuring);
        }),
        ("latency-stopped", |a, _| {
            a.page = Page::Diagnose;
            a.diagnose.show_latency_shot(Shot::Stopped);
        }),
        ("latency-clean", |a, _| {
            a.page = Page::Diagnose;
            a.diagnose.show_latency_shot(Shot::Clean);
        }),
        ("latency-error", |a, _| {
            a.page = Page::Diagnose;
            a.diagnose.show_latency_shot(Shot::Error);
        }),
        ("latency-not-admin", |a, _| {
            a.page = Page::Diagnose;
            a.diagnose.show_latency_shot(Shot::NotAdmin);
        }),
        ("latency-vm", |a, _| {
            a.page = Page::Diagnose;
            a.diagnose.show_latency_shot(Shot::VirtualMachine);
        }),
        // Identical files in each state, scrolled into view.
        ("duplicates", |a, c| {
            a.page = Page::Storage;
            a.duplicates.job = crate::job::Job::Done(Ok(std::sync::Arc::new(crate::demo::duplicates())));
            crate::ui::reveal(c, "storage/duplicates");
        }),
        ("duplicates-idle", |a, c| {
            a.page = Page::Storage;
            a.duplicates.job = crate::job::Job::Idle;
            crate::ui::reveal(c, "storage/duplicates");
        }),
        ("duplicates-searching", |a, c| {
            use std::sync::atomic::Ordering;
            a.page = Page::Storage;
            let (tx, rx) = std::sync::mpsc::channel();
            // Never answers: the picture is of a search in progress.
            std::mem::forget(tx);
            let now = std::time::Instant::now();
            a.duplicates.job = crate::job::Job::Running {
                rx,
                started: now.checked_sub(std::time::Duration::from_secs(14)).unwrap_or(now),
            };
            a.duplicates.progress = std::sync::Arc::new(pctools_core::usage::ScanProgress::default());
            a.duplicates.progress.set_step("Comparing files of the same size");
            a.duplicates.progress.files.store(1_204, Ordering::Relaxed);
            a.duplicates.progress.bytes.store(3_650_000_000, Ordering::Relaxed);
            a.duplicates.previous = Some(std::sync::Arc::new(crate::demo::duplicates()));
            crate::ui::reveal(c, "storage/duplicates");
        }),
        ("duplicates-stopped", |a, c| {
            a.page = Page::Storage;
            let mut d = crate::demo::duplicates();
            d.groups.truncate(3);
            d.group_count = 3;
            d.copies = d.groups.iter().map(|g| g.files.len() as u64).sum();
            d.wasted = d.groups.iter().map(|g| g.wasted).sum();
            d.cancelled = true;
            a.duplicates.job = crate::job::Job::Done(Ok(std::sync::Arc::new(d)));
            crate::ui::reveal(c, "storage/duplicates");
        }),
        ("duplicates-none", |a, c| {
            a.page = Page::Storage;
            let mut d = crate::demo::duplicates();
            d.groups.clear();
            (d.group_count, d.copies, d.wasted) = (0, 0, 0);
            d.skipped = pctools_core::duplicates::Skipped {
                not_on_this_pc: 12,
                ..Default::default()
            };
            d.left_out = vec![
                r"C:\$Recycle.Bin".into(),
                r"C:\ProgramData".into(),
                r"C:\Program Files".into(),
                r"C:\Windows".into(),
            ];
            d.root = r"C:\".into();
            a.duplicates.job = crate::job::Job::Done(Ok(std::sync::Arc::new(d)));
            crate::ui::reveal(c, "storage/duplicates");
        }),
        ("duplicates-outside", |a, c| {
            a.page = Page::Storage;
            let d = crate::demo::duplicates();
            a.duplicates.open.clear();
            if let Some(g) = d.groups.iter().find(|g| g.files.iter().any(|m| !m.elsewhere.is_empty())) {
                a.duplicates.open.insert(g.files[0].names[0].clone());
            }
            a.duplicates.job = crate::job::Job::Done(Ok(std::sync::Arc::new(d)));
            crate::ui::reveal(c, "storage/duplicates");
        }),
        ("duplicates-leftout", |a, c| {
            a.page = Page::Storage;
            let mut d = crate::demo::duplicates();
            d.root = r"C:\Windows\System32".into();
            d.left_out = vec![r"C:\Windows".into()];
            d.root_left_out = true;
            d.groups.clear();
            (d.group_count, d.copies, d.wasted, d.files) = (0, 0, 0, 0);
            d.skipped = Default::default();
            a.duplicates.job = crate::job::Job::Done(Ok(std::sync::Arc::new(d)));
            crate::ui::reveal(c, "storage/duplicates");
        }),
        ("duplicates-error", |a, c| {
            a.page = Page::Storage;
            a.duplicates.job = crate::job::Job::Done(Err(
                r"Cannot search D:\Old photos: The system cannot find the path specified. (os error 3)".into(),
            ));
            crate::ui::reveal(c, "storage/duplicates");
        }),
    ];
    let mut picture = |app: &mut PcToolsApp, name: &str| {
        let mut last = None;
        for _ in 0..240 {
            time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
                time: Some(time),
                events: vec![egui::Event::PointerMoved(egui::pos2(w - 2.0, h - 2.0))],
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.draw(ui));
            canvas.apply(&out.textures_delta);
            out.textures_delta.clear();
            last = Some(out);
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        let out = last.unwrap();
        canvas.px = vec![[0.0, 0.0, 0.0, 1.0]; canvas.w * canvas.h];
        for prim in ctx.tessellate(out.shapes, ppp) {
            if let epaint::Primitive::Mesh(mesh) = &prim.primitive {
                canvas.mesh(prim.clip_rect, mesh, ppp);
            }
        }
        canvas.save(&dir.join(format!("{name}.ppm")));
    };
    for (name, setup) in tabs {
        if !only.is_empty() && !only.split(',').any(|p| p.eq_ignore_ascii_case(name)) {
            continue;
        }
        setup(&mut app, &ctx);
        picture(&mut app, name);
    }

    // Every state of the three newer guided checks on Start here.
    use crate::diagnose::GuideShot;
    use pctools_core::guide::Problem;
    let measuring = [
        GuideShot::NotChosen,
        GuideShot::NotMeasured,
        GuideShot::Measuring,
        GuideShot::Findings,
        GuideShot::Clean,
        GuideShot::Error,
    ];
    let wifi = [
        GuideShot::Findings,
        GuideShot::Clean,
        GuideShot::NoWifi,
        GuideShot::NoLocation,
        GuideShot::LogOff,
        GuideShot::Error,
    ];
    for (problem, shots) in [
        (Problem::Stutter, &measuring[..]),
        (Problem::Sound, &measuring[1..]),
        (Problem::WifiDrops, &wifi[..]),
    ] {
        for &shot in shots {
            let slug = match problem {
                Problem::Stutter => "stutter",
                Problem::Sound => "sound",
                _ => "wifi",
            };
            let name = format!("guide-{slug}-{}", shot.slug());
            if !only.is_empty()
                && !only
                    .split(',')
                    .any(|p| p.eq_ignore_ascii_case(&name) || p.eq_ignore_ascii_case("guides"))
            {
                continue;
            }
            app.page = Page::Diagnose;
            app.diagnose.show_guide_shot(&ctx, problem, shot);
            picture(&mut app, &name);
        }
    }

    // Ctrl+K over the dashboard, with a word typed.
    if only.is_empty() || only.split(',').any(|p| p.eq_ignore_ascii_case("search")) {
        app.page = Page::Dashboard;
        app.search.open_with("dns");
        let mut last = None;
        for _ in 0..60 {
            time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
                time: Some(time),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.draw(ui));
            canvas.apply(&out.textures_delta);
            out.textures_delta.clear();
            last = Some(out);
        }
        let out = last.unwrap();
        canvas.px = vec![[0.0, 0.0, 0.0, 1.0]; canvas.w * canvas.h];
        for prim in ctx.tessellate(out.shapes, ppp) {
            if let epaint::Primitive::Mesh(mesh) = &prim.primitive {
                canvas.mesh(prim.clip_rect, mesh, ppp);
            }
        }
        canvas.save(&dir.join("search.ppm"));
    }

    // The detail view under a run, open, part way through.
    let steps = pctools_core::steps::Steps::new();
    use pctools_core::steps::Outcome;
    steps.note(Outcome::Done, "Creating a restore point", "Restore point 41 was made first.");
    steps.begin("Repair the Windows image");
    steps.line("Repairing the Windows image: dism.exe /Online /Cleanup-Image /RestoreHealth");
    steps.line("Deployment Image Servicing and Management tool");
    steps.line("Version: 10.0.26100.1");
    steps.line("Image Version: 10.0.26300.7171");
    steps.finish(Outcome::Done, "The image is healthy now.");
    steps.begin("Check and repair system files");
    steps.line("Beginning system scan.  This process will take some time.");
    steps.line("Beginning verification phase of system scan.");
    steps.progress(Some(0.62), "Checking system files: Verification 62% complete.");
    let mut last = None;
    for _ in 0..60 {
        time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
            time: Some(time),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.add_space(40.0);
                crate::ui::card(ui, |ui| {
                    let id = ui.make_persistent_id(("steps", "shot"));
                    ui.data_mut(|d| d.insert_temp(id, true));
                    crate::steps_view::show(ui, "shot", &steps);
                });
            });
        });
        canvas.apply(&out.textures_delta);
        out.textures_delta.clear();
        last = Some(out);
    }
    let out = last.unwrap();
    canvas.px = vec![[0.0, 0.0, 0.0, 1.0]; canvas.w * canvas.h];
    for prim in ctx.tessellate(out.shapes, ppp) {
        if let epaint::Primitive::Mesh(mesh) = &prim.primitive {
            canvas.mesh(prim.clip_rect, mesh, ppp);
        }
    }
    canvas.save(&dir.join("steps.ppm"));
}
