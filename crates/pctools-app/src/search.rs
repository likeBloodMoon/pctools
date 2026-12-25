//! Ctrl+K: one box that finds any page, tab, section, tweak or help page by
//! name and goes there. Typing narrows the list, the arrows pick, Enter
//! opens. Links between pages go to the same places.

use eframe::egui::{self, Key, Modifiers, RichText, Stroke};
use egui_phosphor::regular as icon;

use pctools_core::tweaks::catalogue::TWEAKS;

use crate::app::Page;
use crate::theme::{self, CARD_RADIUS, p};

/// Where an entry or a link leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Page(Page),
    StartupApps,
    Services,
    WindowsUpdate,
    AppUpdates,
    BuiltinApps,
    Uninstall,
    Drivers,
    /// Older parts of Windows to bring back.
    Classic,
    Crashes,
    Boot,
    Sleep,
    Latency,
    Autostart,
    Privacy,
    Changes,
    Receipts,
    PcChanges,
    /// "Where did the space go?", with a drive's letter filled in.
    Scan(Option<char>),
    Duplicates,
    DnsSettings,
    DnsCache,
    /// A row or section on Health, by the help topic it explains.
    HealthRow(&'static str),
    /// A guided check on Diagnose, Start here, with its problem chosen.
    Guide(pctools_core::guide::Problem),
    Tweak(&'static str),
    Help(&'static str),
}

impl Target {
    /// Where a guided step's button leads; None for Power Options, which
    /// opens in Windows rather than here.
    pub fn for_go(go: pctools_core::guide::Go) -> Option<Self> {
        use pctools_core::guide::Go;
        Some(match go {
            Go::Health => Target::Page(Page::Health),
            Go::Storage => Target::Page(Page::Storage),
            Go::Maintenance => Target::Page(Page::Maintenance),
            Go::Repair => Target::Page(Page::Repair),
            Go::Network => Target::Page(Page::Network),
            Go::Software => Target::WindowsUpdate,
            Go::Drivers => Target::Drivers,
            Go::Classic => Target::Classic,
            Go::StartupApps => Target::StartupApps,
            Go::Crashes => Target::Crashes,
            Go::Boot => Target::Boot,
            Go::Sleep => Target::Sleep,
            Go::Stutter => Target::Latency,
            Go::PowerOptions => return None,
        })
    }
}

/// Where a help page's "What to do" sends you, with the button's words.
pub fn help_target(topic: &str) -> Option<(Target, &'static str)> {
    Some(match topic {
        "health/low-space" => (Target::Scan(None), "Open Storage"),
        "health/startup" | "boot/startup-app" => (Target::StartupApps, "Open startup apps"),
        "health/crashes" | "windows-space/crash-dumps" => (Target::Crashes, "Open Crashes"),
        "health/disk-errors" | "updates/failed" | "repair/system-files" => (Target::Page(Page::Repair), "Open Repair"),
        "network/dns-typos" => (Target::DnsSettings, "Open DNS settings"),
        "windows/support" | "windows/win11" => (Target::WindowsUpdate, "Open Windows Update"),
        "windows-space/component-store"
        | "windows-space/old-windows"
        | "windows-space/upgrade-leftovers"
        | "windows-space/update-downloads"
        | "windows-space/delivery-optimization" => (Target::Page(Page::Maintenance), "Open Maintenance"),
        "program/needs" => (Target::Classic, "Open Classic Windows"),
        _ => return None,
    })
}

struct Entry {
    title: String,
    /// Shown on the right: "Page", "Tweak · Privacy", "Help".
    kind: String,
    /// Extra words it is found by.
    words: String,
    glyph: &'static str,
    target: Target,
}

/// What each page holds, so a search for it finds the page.
fn page_words(p: Page) -> &'static str {
    match p {
        Page::Dashboard => "score overview findings",
        Page::Storage => "space disk drive scan largest folders files trim defrag optimise grew duplicate identical copies",
        Page::Health => {
            "system report secure boot certificates activation devices memory ram exclusions defender bitlocker firewall battery"
        }
        Page::Maintenance => "clean cleanup temp cache recycle bin browser profile",
        Page::Diagnose => "crash blue screen bsod freeze startup start-up boot slow sleep battery drain",
        Page::Repair => "dism sfc chkdsk restore point fix windows update reset print wmi clock",
        Page::Network => "dns wifi wi-fi speed test ping latency bufferbloat traceroute router internet",
        Page::Tweaks => "settings privacy telemetry ads",
        Page::Software => "updates winget apps",
        Page::History => "undo journal changes snapshot",
        Page::Log => "log session",
        Page::Technician => "usb stick portable several pcs compare customer owner summary collect reports",
    }
}

fn entries() -> Vec<Entry> {
    let mut out: Vec<Entry> = Page::ALL
        .iter()
        .map(|p| Entry {
            title: p.title().into(),
            kind: "Page".into(),
            words: page_words(*p).into(),
            glyph: p.icon(),
            target: Target::Page(*p),
        })
        .collect();
    // Tabs and sections, with the page they are on.
    let place = |title: &str, page: &str, words: &str, glyph, target| Entry {
        title: title.into(),
        kind: page.into(),
        words: words.into(),
        glyph,
        target,
    };
    out.extend([
        place("Startup apps", "Tweaks", "autostart run", icon::ROCKET_LAUNCH, Target::StartupApps),
        place(
            "Services",
            "Tweaks",
            "optional telemetry sysmain spooler",
            icon::GEAR_SIX,
            Target::Services,
        ),
        place(
            "Windows Update",
            "Software",
            "updates kb install",
            icon::ARROW_CIRCLE_DOWN,
            Target::WindowsUpdate,
        ),
        place("App updates", "Software", "winget upgrade", icon::PACKAGE, Target::AppUpdates),
        place(
            "Uninstall a program",
            "Software",
            "remove uninstaller leftovers quarantine programs apps edge delete",
            icon::TRASH,
            Target::Uninstall,
        ),
        place(
            "Built-in apps",
            "Software",
            "bloatware remove copilot",
            icon::TRASH,
            Target::BuiltinApps,
        ),
        place(
            "Drivers",
            "Software",
            "driver backup restore device old",
            icon::CPU,
            Target::Drivers,
        ),
        place(
            "Classic Windows",
            "Software",
            "old bring back restore legacy features windows 7 10 games optional",
            icon::CLOCK_COUNTER_CLOCKWISE,
            Target::Classic,
        ),
        place(
            "Crashes",
            "Diagnose",
            "blue screen bsod freeze hang crash dumps stop code",
            icon::WARNING_OCTAGON,
            Target::Crashes,
        ),
        place("Startup", "Diagnose", "boot slow start times", icon::TIMER, Target::Boot),
        place(
            "Sleep and battery",
            "Diagnose",
            "drain wake timers standby wear",
            icon::MOON,
            Target::Sleep,
        ),
        place(
            "Stutter",
            "Diagnose",
            "crackle latency dpc drivers audio sound lag throttling slow processor speed",
            icon::WAVEFORM,
            Target::Latency,
        ),
        place(
            "What starts by itself",
            "Diagnose",
            "autostart services scheduled tasks hooks signature",
            icon::LIST_CHECKS,
            Target::Autostart,
        ),
        place(
            "Privacy",
            "Diagnose",
            "camera webcam microphone location browser extensions add-ons spying",
            icon::EYE,
            Target::Privacy,
        ),
        place(
            "PC Tools' changes",
            "History",
            "undo journal",
            icon::CLOCK_COUNTER_CLOCKWISE,
            Target::Changes,
        ),
        place(
            "Did it help?",
            "History",
            "receipts result before after measured",
            icon::CHECK_CIRCLE,
            Target::Receipts,
        ),
        place(
            "What changed on this PC",
            "History",
            "installed programs drivers updates since",
            icon::LIST_PLUS,
            Target::PcChanges,
        ),
        place(
            "Where did the space go?",
            "Storage",
            "scan largest folders files space",
            icon::FOLDER_OPEN,
            Target::Scan(None),
        ),
        place(
            "Identical files",
            "Storage",
            "duplicate duplicates copies same files space hard links",
            icon::COPY,
            Target::Duplicates,
        ),
        place(
            "DNS settings",
            "Network",
            "dns servers cloudflare google quad9 automatic change",
            icon::GLOBE,
            Target::DnsSettings,
        ),
        place("DNS cache", "Maintenance", "dns flush clear", icon::ADDRESS_BOOK, Target::DnsCache),
    ]);
    for (problem, words, glyph) in [
        (
            pctools_core::guide::Problem::Stutter,
            "stutter lag fps frames choppy game video",
            icon::GAME_CONTROLLER,
        ),
        (
            pctools_core::guide::Problem::Sound,
            "sound audio crackle crackling pops clicks dropouts cuts out speakers headphones",
            icon::SPEAKER_HIGH,
        ),
        (
            pctools_core::guide::Problem::WifiDrops,
            "wifi wi-fi wireless disconnect disconnects drops dropping connection",
            icon::WIFI_SLASH,
        ),
        (
            pctools_core::guide::Problem::OldProgram,
            "old program game start open launch compatibility dll missing 16-bit",
            icon::APP_WINDOW,
        ),
    ] {
        out.push(Entry {
            title: problem.title().into(),
            kind: "Guided check".into(),
            words: words.into(),
            glyph,
            target: Target::Guide(problem),
        });
    }
    // The items with a tweak of their own are found there too.
    for i in pctools_core::classic::ITEMS {
        out.push(Entry {
            title: i.title.into(),
            kind: "Classic Windows".into(),
            words: format!("old classic bring back restore windows 7 {} {}", i.id, i.what),
            glyph: icon::CLOCK_COUNTER_CLOCKWISE,
            target: Target::Classic,
        });
    }
    for t in TWEAKS {
        out.push(Entry {
            title: t.title.into(),
            kind: format!("Tweak · {}", t.category.label()),
            words: format!("{} {}", t.id, t.description),
            glyph: icon::TOGGLE_RIGHT,
            target: Target::Tweak(t.id),
        });
    }
    for h in pctools_core::help::TOPICS {
        out.push(Entry {
            title: h.title.into(),
            kind: "Help".into(),
            words: h.id.replace(['/', '-'], " "),
            glyph: icon::LIFEBUOY,
            target: Target::Help(h.id),
        });
    }
    out
}

/// How well `query` fits: None when a word is missing; lower is better.
fn rank(e: &Entry, query: &str) -> Option<u8> {
    let title = e.title.to_lowercase();
    let all = format!("{title} {} {}", e.kind.to_lowercase(), e.words.to_lowercase());
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return matches!(e.target, Target::Page(_)).then_some(0);
    }
    if !q.split_whitespace().all(|w| all.contains(w)) {
        return None;
    }
    // A guided check answers its symptom words, ahead of any page about
    // them, but only whole words: "st" is still the start of "Startup".
    if matches!(e.target, Target::Guide(_)) {
        let words = format!("{title} {}", e.words.to_lowercase());
        if q.split_whitespace().any(|w| words.split_whitespace().any(|x| x == w)) {
            return Some(0);
        }
    }
    let base = if title == q {
        0
    } else if title.starts_with(&q) {
        1
    } else if title.contains(&q) {
        2
    } else if q.split_whitespace().all(|w| title.contains(w)) {
        3
    } else {
        4
    };
    // Help pages after everything that goes somewhere; pages before tabs
    // and tweaks at the same fit.
    Some(match e.target {
        Target::Help(_) => 20 + base,
        Target::Page(_) => base * 2,
        _ => base * 2 + 1,
    })
}

#[derive(Default)]
pub struct Search {
    open: bool,
    query: String,
    selected: usize,
    entries: Vec<Entry>,
}

const SHOWN: usize = 9;

impl Search {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.query.clear();
        self.selected = 0;
    }

    /// Opens with `query` typed, for pictures of the box.
    #[cfg(test)]
    pub fn open_with(&mut self, query: &str) {
        self.open = true;
        self.query = query.into();
        self.selected = 0;
    }

    /// The box, when open. Returns where to go when an entry is chosen.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Target> {
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::K)) {
            self.toggle();
        }
        if !self.open {
            return None;
        }
        if self.entries.is_empty() {
            self.entries = entries();
        }
        let mut hits: Vec<(u8, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| Some((rank(e, &self.query)?, i)))
            .collect();
        hits.sort();
        hits.truncate(SHOWN);
        let (up, down, enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if down {
            self.selected = (self.selected + 1).min(hits.len().saturating_sub(1));
        }
        if up {
            self.selected = self.selected.saturating_sub(1);
        }
        self.selected = self.selected.min(hits.len().saturating_sub(1));
        let pal = p();
        let mut chosen = enter
            .then(|| hits.get(self.selected).map(|(_, i)| self.entries[*i].target))
            .flatten();
        let id = egui::Id::unique("pctools-search");
        // Near the top, where the eye is when typing, as in other apps.
        let area = egui::Modal::default_area(id).anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 96.0));
        let modal = egui::Modal::new(id).area(area).frame(
            egui::Frame::new()
                .fill(pal.card)
                .stroke(Stroke::new(1.0, pal.card_stroke))
                .corner_radius(CARD_RADIUS)
                .inner_margin(egui::Margin::same(14)),
        );
        let response = modal.show(ctx, |ui| {
            ui.set_width(560.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::MAGNIFYING_GLASS).size(18.0).color(pal.text2));
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Find a page, tweak or help page")
                        .frame(egui::Frame::NONE)
                        .font(egui::FontId::proportional(17.0))
                        // Centred on the icon; without a frame the text sits at the top.
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width(f32::INFINITY),
                );
                if edit.changed() {
                    self.selected = 0;
                }
                edit.request_focus();
            });
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            if hits.is_empty() {
                ui.label(RichText::new("Nothing by that name.").color(pal.text3));
            }
            for (row, (_, i)) in hits.iter().enumerate() {
                let e = &self.entries[*i];
                let selected = row == self.selected;
                let r = egui::Frame::new()
                    .fill(if selected { pal.accent_wash() } else { egui::Color32::TRANSPARENT })
                    .corner_radius(theme::CONTROL_RADIUS)
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(e.glyph)
                                    .size(16.0)
                                    .color(if selected { pal.accent_text } else { pal.text2 }),
                            );
                            ui.label(RichText::new(&e.title).color(pal.text));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(&e.kind).small().color(if selected { pal.text2 } else { pal.text3 }));
                            });
                        });
                    })
                    .response
                    .interact(egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                    self.selected = row;
                }
                if r.clicked() {
                    chosen = Some(e.target);
                }
            }
            ui.add_space(6.0);
            // Phosphor's arrows: Segoe UI has ↑ and ↓, but not every fallback font does.
            ui.label(
                RichText::new(format!(
                    "{} {} to pick · Enter to open · Esc to close",
                    icon::ARROW_UP,
                    icon::ARROW_DOWN
                ))
                .small()
                .color(pal.text3),
            );
        });
        if chosen.is_some() || escape || response.should_close() {
            self.open = false;
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(query: &str) -> Vec<String> {
        let all = entries();
        let mut hits: Vec<(u8, &Entry)> = all.iter().filter_map(|e| Some((rank(e, query)?, e))).collect();
        hits.sort_by_key(|(r, _)| *r);
        hits.iter().map(|(_, e)| e.title.clone()).collect()
    }

    #[test]
    fn finds_by_title_and_words() {
        assert_eq!(find("")[0], "Dashboard");
        assert_eq!(find("")[..].len(), Page::ALL.len(), "an empty box lists the pages");
        assert_eq!(find("net")[0], "Network");
        assert!(find("dns").contains(&"Network".to_string()));
        assert!(find("recall").iter().any(|t| t.contains("Recall")), "{:?}", find("recall"));
        assert!(find("bing").iter().any(|t| t == "No web results in Windows search"));
        assert!(find("secure boot").iter().any(|t| t == "Secure Boot certificates from 2011"));
        assert_eq!(find("identical")[0], "Identical files");
        assert!(
            find("duplicate")[..2].contains(&"Identical files".to_string()),
            "{:?}",
            find("duplicate")
        );
        assert!(find("zzzz").is_empty());
        // The words of a tab open that tab, not its page.
        assert_eq!(find("dpc")[0], "Stutter");
        // Each guided check comes first for the words of its problem,
        // ahead of help pages and of the page or tab about them.
        for (word, guide) in [
            ("stutter", "Games or video stutter"),
            ("lag", "Games or video stutter"),
            ("crackle", "Sound crackles or cuts out"),
            ("sound", "Sound crackles or cuts out"),
            ("wifi", "Wi-Fi keeps dropping"),
            ("disconnect", "Wi-Fi keeps dropping"),
            ("drops", "Wi-Fi keeps dropping"),
        ] {
            assert_eq!(find(word)[0], guide, "{word}: {:?}", find(word));
        }
        assert_eq!(find("diagnose")[0], "Diagnose");
        // Part of a word typed so far doesn't jump the guides ahead.
        let st = find("st");
        let at = |t: &str| st.iter().position(|x| x == t);
        assert!(at("Startup apps") < at("Games or video stutter"), "{st:?}");
        let c = find("c");
        let guides = ["Games or video stutter", "Sound crackles or cuts out", "Wi-Fi keeps dropping"];
        assert!(c.iter().take(3).all(|t| !guides.contains(&t.as_str())), "{c:?}");
    }

    #[test]
    fn every_tab_and_section_is_found_by_its_name() {
        for name in [
            "Crashes",
            "Startup",
            "Sleep and battery",
            "Stutter",
            "What starts by itself",
            "PC Tools' changes",
            "Did it help?",
            "What changed on this PC",
            "Windows Update",
            "App updates",
            "Built-in apps",
            "Drivers",
            "Startup apps",
            "Services",
            "Where did the space go?",
            "Identical files",
            "DNS settings",
            "DNS cache",
        ] {
            // A guided check may come first for its own symptom word
            // ("stutter"); the tab is then next.
            let hits = find(&name.to_lowercase());
            let guide = matches!(
                entries().iter().find(|e| e.title == hits[0]).map(|e| e.target),
                Some(Target::Guide(_))
            );
            assert_eq!(hits[usize::from(guide)], name, "{hits:?}");
        }
        // Their pages' words find them too.
        assert!(find("bsod").contains(&"Crashes".to_string()));
        assert!(find("undo").contains(&"PC Tools' changes".to_string()));
    }

    #[test]
    fn help_pages_that_send_you_somewhere_have_a_button_for_it() {
        for t in pctools_core::help::TOPICS {
            let says = [
                "Storage",
                "Tweaks",
                "Diagnose",
                "Repair",
                "Maintenance",
                "DNS settings",
                "Windows Update",
                "Classic Windows",
            ]
            .iter()
            .any(|w| t.todo.contains(w));
            assert_eq!(help_target(t.id).is_some(), says, "{}: {}", t.id, t.todo);
        }
    }

    #[test]
    fn places_rank_above_help_pages() {
        let dns = find("dns");
        let help = |t: &String| entries().iter().any(|e| &e.title == t && matches!(e.target, Target::Help(_)));
        let first_help = dns.iter().position(help).expect("a help page about DNS");
        for place in ["Network", "DNS settings", "DNS cache"] {
            let at = dns.iter().position(|t| t == place).unwrap_or(usize::MAX);
            assert!(at < first_help, "{place} after a help page: {dns:?}");
        }
        // A help page whose title fits better still comes after the page
        // that holds the same words.
        let bitlocker = find("bitlocker");
        assert_eq!(bitlocker[0], "Health", "{bitlocker:?}");
    }
}
