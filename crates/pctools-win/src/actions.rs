//! Every cleanup action PC Tools knows, in one registry.
//!
//! The list goes beyond the PowerShell version. Sources: the categories
//! Windows' own Disk Cleanup registers (VolumeCaches), Storage Sense,
//! BleachBit's cleaners, and the GPU vendors' documented shader-cache
//! folders. Every location is a cache, a log or a leftover that Windows or
//! the owning program rebuilds or no longer needs.
//!
//! Deliberately left out: Minidump files (small, and the only evidence after
//! a blue screen), event logs (the Health page reads crash history from
//! them), Spotify's cache (it shares a folder with offline downloads), and
//! anything in Downloads or Documents (that is your data, not junk).

use std::any::Any;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use pctools_core::action::{Action, ActionContext, ActionResult, Change, Mode, Risk, Status};
use pctools_core::clean::{CleanReport, CleanTarget, TargetKind};
use pctools_core::cleanup::{CleanupAction, NoteFn, PrepareFn};
use pctools_core::format::{count, format_bytes};
use pctools_core::winspace::{Item, Kind, Previous};

use crate::dism::{self, DismOutcome};
use crate::process::run_hidden;
use crate::sys;

const DAY: Duration = Duration::from_secs(86_400);

// ------------------------------------------------------------- places ---

fn env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}
fn local() -> Option<PathBuf> {
    env("LOCALAPPDATA")
}
fn roaming() -> Option<PathBuf> {
    env("APPDATA")
}
fn local_low() -> Option<PathBuf> {
    local().and_then(|l| l.parent().map(|p| p.join("LocalLow")))
}
fn system_root() -> Option<PathBuf> {
    env("SystemRoot")
}
fn program_data() -> Option<PathBuf> {
    env("ProgramData")
}
fn system_drive() -> PathBuf {
    PathBuf::from(format!("{}\\", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())))
}
fn home() -> Option<PathBuf> {
    env("USERPROFILE")
}

/// A relative path written Windows-style, split into components so it joins
/// correctly on any platform (and so the tests can run anywhere).
fn rel(path: &str) -> PathBuf {
    path.split(['\\', '/']).filter(|s| !s.is_empty()).collect()
}

/// `base\sub` as a Contents target, if `base` is known.
fn under(label: &str, base: Option<PathBuf>, sub: &str) -> Option<CleanTarget> {
    base.map(|b| CleanTarget::contents(label, b.join(rel(sub))))
}

/// Chromium keeps one cache set per profile (Default, Profile 1, …) and a
/// few shared ones at the top of User Data.
fn chromium(name: &str, user_data: PathBuf) -> Vec<CleanTarget> {
    let mut targets = Vec::new();
    let mut profiles = Vec::new();
    // Opera puts the profile directly in its User Data folder.
    if user_data.join("Cache").exists() || user_data.join("Code Cache").exists() {
        profiles.push(user_data.clone());
    }
    if let Ok(entries) = std::fs::read_dir(&user_data) {
        for entry in entries.flatten() {
            let n = entry.file_name().to_string_lossy().into_owned();
            if n == "Default" || n.starts_with("Profile ") || n == "Guest Profile" {
                profiles.push(entry.path());
            }
        }
    }
    for profile in profiles {
        let pname = profile.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        for sub in ["Cache", "Code Cache", "GPUCache", "DawnGraphiteCache", "DawnWebGPUCache"] {
            targets.push(CleanTarget::contents(format!("{name} ({pname}) {sub}"), profile.join(sub)));
        }
    }
    for sub in ["GrShaderCache", "ShaderCache", "GraphiteDawnCache"] {
        targets.push(CleanTarget::contents(format!("{name} {sub}"), user_data.join(sub)));
    }
    targets
}

fn firefox() -> Vec<CleanTarget> {
    let mut targets = Vec::new();
    let Some(profiles) = local().map(|l| l.join(rel("Mozilla\\Firefox\\Profiles"))) else {
        return targets;
    };
    if let Ok(entries) = std::fs::read_dir(&profiles) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            for sub in ["cache2", "startupCache", "thumbnails"] {
                targets.push(CleanTarget::contents(format!("Firefox ({name}) {sub}"), entry.path().join(sub)));
            }
        }
    }
    targets
}

/// Steam's install folder, from the registry, or the default location.
fn steam_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        if let Ok(path) = winreg::RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Software\\Valve\\Steam")
            .and_then(|k| k.get_value::<String, _>("SteamPath"))
        {
            return Some(PathBuf::from(path.replace('/', "\\")));
        }
    }
    env("ProgramFiles(x86)").map(|p| p.join("Steam"))
}

// -------------------------------------------------------------- notes ---

/// "Chrome and Edge are open; close them to clear everything."
fn open_apps_note(apps: &'static [(&'static str, &'static str)]) -> NoteFn {
    Box::new(move |_mode, _report: &CleanReport| {
        let running = sys::running_processes();
        let mut open: Vec<&str> = apps
            .iter()
            .filter(|(exe, _)| running.contains(*exe))
            .map(|(_, name)| *name)
            .collect();
        open.dedup(); // Steam runs two processes under one name
        let edge = if open.contains(&"Edge") {
            ", Edge's background process included,"
        } else {
            ""
        };
        match open.as_slice() {
            [] => None,
            [one] => Some(format!("{one} is open; close it{edge} to clear everything")),
            [rest @ .., last] => Some(format!(
                "{} and {last} are open; close them{edge} to clear everything",
                rest.join(", ")
            )),
        }
    })
}

fn static_note(text: &'static str) -> NoteFn {
    Box::new(move |_, report: &CleanReport| (report.locked() > 0).then(|| text.to_string()))
}

fn pause(services: &'static [&'static str]) -> PrepareFn {
    Box::new(move |_ctx| {
        let mut paused = Vec::new();
        for name in services {
            if let Some(p) = sys::pause_service(name)? {
                paused.push(p);
            }
        }
        Ok(Some(Box::new(paused) as Box<dyn Any>))
    })
}

/// Takes ownership of protected setup folders so they can be deleted.
/// Uses the Administrators SID, not the group's name, which is translated
/// ("Administratoren" on German Windows).
fn take_ownership(paths: fn() -> Vec<PathBuf>) -> PrepareFn {
    Box::new(move |_ctx| {
        for path in paths().into_iter().filter(|p| p.exists()) {
            let p = path.to_string_lossy().into_owned();
            let takeown = run_hidden("takeown.exe", &["/F", &p, "/R", "/A"], Duration::from_secs(1200))?;
            if takeown.timed_out {
                return Err("taking ownership timed out".into());
            }
            let icacls = run_hidden(
                "icacls.exe",
                &[&p, "/grant", "*S-1-5-32-544:F", "/T", "/C", "/Q"],
                Duration::from_secs(1200),
            )?;
            if icacls.timed_out {
                return Err("granting access timed out".into());
            }
        }
        Ok(None)
    })
}

// ------------------------------------------------------------ the list ---

const BROWSERS: &[(&str, &str)] = &[
    ("chrome.exe", "Chrome"),
    ("msedge.exe", "Edge"),
    ("brave.exe", "Brave"),
    ("vivaldi.exe", "Vivaldi"),
    ("opera.exe", "Opera"),
    ("firefox.exe", "Firefox"),
];

const APPS: &[(&str, &str)] = &[
    ("discord.exe", "Discord"),
    ("slack.exe", "Slack"),
    ("code.exe", "VS Code"),
    ("teams.exe", "Teams"),
    ("steam.exe", "Steam"),
    ("steamwebhelper.exe", "Steam"),
];

fn upgrade_leftover_paths() -> Vec<PathBuf> {
    let drive = system_drive();
    [
        "$Windows.~BT",
        "$Windows.~WS",
        "$WINDOWS.~Q",
        "$GetCurrent",
        "Windows10Upgrade",
        "ESD",
    ]
    .iter()
    .map(|d| drive.join(d))
    .collect()
}

fn windows_old_paths() -> Vec<PathBuf> {
    vec![system_drive().join("Windows.old")]
}

/// Every action, in the order the Maintenance page lists them.
pub fn registry() -> Vec<Box<dyn Action>> {
    vec![
        Box::new(
            CleanupAction::new(
                "temp",
                "Temporary files",
                "Your temp folder and Windows' own. Files from the last 24 hours are kept, so an installer that is running is not broken.",
                Box::new(|| {
                    // TEMP and TMP are usually the same folder; the engine cleans it once.
                    let mut t: Vec<CleanTarget> = [env("TEMP"), env("TMP"), local().map(|l| l.join("Temp"))]
                        .into_iter()
                        .flatten()
                        .map(|path| CleanTarget::contents("Your temp folder", path).older_than(DAY))
                        .collect();
                    if let Some(root) = system_root() {
                        t.push(CleanTarget::contents("Windows temp folder", root.join("Temp")).older_than(DAY).admin());
                    }
                    t
                }),
            ),
        ),
        Box::new(RecycleBin),
        Box::new(
            CleanupAction::new(
                "browser-cache",
                "Browser caches",
                "Cached web pages and scripts for Chrome, Edge, Brave, Vivaldi, Opera and Firefox, every profile. Logins, history and bookmarks are not touched.",
                Box::new(|| {
                    let mut t = Vec::new();
                    if let Some(l) = local() {
                        t.extend(chromium("Chrome", l.join(rel("Google\\Chrome\\User Data"))));
                        t.extend(chromium("Edge", l.join(rel("Microsoft\\Edge\\User Data"))));
                        t.extend(chromium("Brave", l.join(rel("BraveSoftware\\Brave-Browser\\User Data"))));
                        t.extend(chromium("Vivaldi", l.join(rel("Vivaldi\\User Data"))));
                        t.extend(chromium("Opera", l.join(rel("Opera Software\\Opera Stable"))));
                        t.extend(chromium("Opera GX", l.join(rel("Opera Software\\Opera GX Stable"))));
                    }
                    t.extend(firefox());
                    t
                }),
            )
            .note(open_apps_note(BROWSERS)),
        ),
        Box::new(DnsCache),
        Box::new(
            CleanupAction::new(
                "app-caches",
                "App caches",
                "Web caches of Discord, Slack, Teams (classic), VS Code and Steam. Chats, settings and game files are not touched.",
                Box::new(|| {
                    let mut t = Vec::new();
                    for (name, base) in [("Discord", "discord"), ("Slack", "Slack"), ("Teams", "Microsoft\\Teams")] {
                        for sub in ["Cache", "Code Cache", "GPUCache"] {
                            t.extend(under(&format!("{name} {sub}"), roaming().map(|r| r.join(base)), sub));
                        }
                    }
                    for sub in ["Cache", "CachedData", "Code Cache", "GPUCache", "CachedExtensionVSIXs"] {
                        t.extend(under(&format!("VS Code {sub}"), roaming().map(|r| r.join("Code")), sub));
                    }
                    t.extend(under("Steam web cache", local(), "Steam\\htmlcache"));
                    t.extend(under("Steam download cache", steam_dir(), "appcache\\httpcache"));
                    t
                }),
            )
            .note(open_apps_note(APPS)),
        ),
        Box::new(
            CleanupAction::new(
                "shader-cache",
                "Graphics shader caches",
                "DirectX, NVIDIA, AMD and Intel shader caches. They can grow to several GB. Games rebuild them, so the first launch afterwards can stutter briefly.",
                Box::new(|| {
                    let mut t = Vec::new();
                    t.extend(under("DirectX shader cache", local(), "D3DSCache"));
                    t.extend(under("DirectX shader cache (alt)", local(), "Microsoft\\D3DSCache"));
                    for sub in ["DXCache", "GLCache"] {
                        t.extend(under(&format!("NVIDIA {sub}"), local(), &format!("NVIDIA\\{sub}")));
                        t.extend(under(&format!("NVIDIA {sub} (per driver)"), local_low(), &format!("NVIDIA\\PerDriverVersion\\{sub}")));
                    }
                    t.extend(under("NVIDIA NV_Cache", local(), "NVIDIA Corporation\\NV_Cache"));
                    if let Some(pd) = program_data() {
                        t.push(CleanTarget::contents("NVIDIA NV_Cache (all users)", pd.join(rel("NVIDIA Corporation\\NV_Cache"))).admin());
                    }
                    for sub in ["DxCache", "DxcCache", "GLCache", "VkCache"] {
                        t.extend(under(&format!("AMD {sub}"), local(), &format!("AMD\\{sub}")));
                    }
                    t.extend(under("Intel shader cache", local_low(), "Intel\\ShaderCache"));
                    t
                }),
            )
            .note(static_note("files a running game has open stay until it closes")),
        ),
        Box::new(
            CleanupAction::new(
                "thumbnail-cache",
                "Thumbnail cache",
                "Explorer's thumbnail and icon caches. Explorer is restarted to release them (the taskbar disappears for a second).",
                Box::new(|| {
                    local()
                        .map(|l| {
                            vec![CleanTarget::new(
                                "Explorer thumbnails and icons",
                                l.join(rel("Microsoft\\Windows\\Explorer")),
                                TargetKind::Matching { prefixes: &["thumbcache_", "iconcache_"], suffix: ".db" },
                            )]
                        })
                        .unwrap_or_default()
                }),
            )
            .prepare(Box::new(|ctx: &ActionContext| Ok(sys::stop_explorer(ctx.is_admin).map(|g| Box::new(g) as Box<dyn Any>))))
            .note(Box::new(|_, report: &CleanReport| {
                (report.locked() > 0).then(|| "Some cache files were still in use. They go after you next sign in, or when this runs without admin rights.".to_string())
            })),
        ),
        Box::new(
            CleanupAction::new(
                "crash-dumps",
                "Crash dumps and error reports",
                "Full memory dumps, live kernel reports and queued Windows error reports. Minidumps are kept: they are small and the only evidence after a blue screen.",
                Box::new(|| {
                    let mut t = Vec::new();
                    if let Some(root) = system_root() {
                        t.push(CleanTarget::new("Memory dump", root.join("MEMORY.DMP"), TargetKind::File).admin());
                        t.push(CleanTarget::contents("Live kernel reports", root.join("LiveKernelReports")).admin());
                    }
                    if let Some(pd) = program_data() {
                        for sub in ["ReportQueue", "ReportArchive", "Temp"] {
                            t.push(CleanTarget::contents(format!("Error reports ({sub}, all users)"), pd.join(rel("Microsoft\\Windows\\WER")).join(sub)).admin());
                        }
                    }
                    for sub in ["ReportQueue", "ReportArchive"] {
                        t.extend(under(&format!("Error reports ({sub})"), local(), &format!("Microsoft\\Windows\\WER\\{sub}")));
                    }
                    t.extend(under("App crash dumps", local(), "CrashDumps"));
                    t
                }),
            ),
        ),
        Box::new(
            CleanupAction::new(
                "windows-logs",
                "Old Windows log files",
                "Setup, servicing (CBS/DISM) and update logs older than a week, and CHKDSK leftovers (found.000). The CBS folder alone can reach several GB.",
                Box::new(|| {
                    let mut t = Vec::new();
                    if let Some(root) = system_root() {
                        for sub in ["CBS", "DISM", "MoSetup", "WindowsUpdate"] {
                            t.push(CleanTarget::contents(format!("{sub} logs"), root.join("Logs").join(sub)).older_than(7 * DAY).admin());
                        }
                    }
                    let drive = system_drive();
                    for i in 0..10 {
                        t.push(CleanTarget::new(format!("CHKDSK fragments (found.{i:03})"), drive.join(format!("found.{i:03}")), TargetKind::Folder).admin());
                    }
                    t
                }),
            )
            .needs_admin(),
        ),
        Box::new(
            CleanupAction::new(
                "windows-update-cache",
                "Windows Update downloads",
                "Update files Windows has already installed. The update service is paused while they are deleted and started again afterwards.",
                Box::new(|| system_root().map(|r| vec![CleanTarget::contents("Update downloads", r.join(rel("SoftwareDistribution\\Download"))).admin()]).unwrap_or_default()),
            )
            .needs_admin()
            .prepare(pause(&["wuauserv"])),
        ),
        Box::new(
            CleanupAction::new(
                "delivery-optimization",
                "Delivery Optimization cache",
                "Update pieces Windows keeps to share with other PCs. The service is paused while they are deleted.",
                Box::new(|| {
                    let mut t = Vec::new();
                    if let Some(r) = system_root() {
                        t.push(CleanTarget::contents("Delivery Optimization", r.join(rel("SoftwareDistribution\\DeliveryOptimization"))).admin());
                        t.push(
                            CleanTarget::contents("Delivery Optimization cache", r.join(rel("ServiceProfiles\\NetworkService\\AppData\\Local\\Microsoft\\Windows\\DeliveryOptimization"))).admin(),
                        );
                    }
                    t
                }),
            )
            .needs_admin()
            .prepare(pause(&["DoSvc"])),
        ),
        Box::new(
            CleanupAction::new(
                "dev-caches",
                "Developer package caches",
                "Download caches of npm, Yarn, pip, NuGet, Go, Cargo and Gradle. Your projects are not touched; the tools download packages again when needed.",
                Box::new(|| {
                    let mut t = Vec::new();
                    t.extend(under("npm cache", local(), "npm-cache"));
                    t.extend(under("Yarn cache", local(), "Yarn\\Cache"));
                    t.extend(under("pip cache", local(), "pip\\cache"));
                    t.extend(under("NuGet HTTP cache", local(), "NuGet\\v3-cache"));
                    t.extend(under("NuGet plugin cache", local(), "NuGet\\plugins-cache"));
                    t.extend(under("Go build cache", local(), "go-build"));
                    t.extend(under("Cargo download cache", home(), ".cargo\\registry\\cache"));
                    t.extend(under("Gradle cache", home(), ".gradle\\caches"));
                    t
                }),
            ),
        ),
        Box::new(ComponentStore),
        Box::new(
            CleanupAction::new(
                "prefetch",
                "Prefetch",
                "Windows' record of how programs start. Programs start more slowly until it is rebuilt, which is why this is never part of a profile.",
                Box::new(|| system_root().map(|r| vec![CleanTarget::contents("Prefetch", r.join("Prefetch")).admin()]).unwrap_or_default()),
            )
            .risk(Risk::ByNameOnly)
            .needs_admin(),
        ),
        Box::new(WindowsOld { inner: windows_old() }),
        Box::new(
            CleanupAction::new(
                "upgrade-leftovers",
                "Windows upgrade leftovers",
                "Setup folders left by feature updates and the Media Creation Tool ($Windows.~BT, $Windows.~WS, ESD, Windows10Upgrade). Files from the last 10 days are kept, so an upgrade in progress is safe.",
                Box::new(|| upgrade_leftover_paths().into_iter().map(|p| {
                    let label = p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                    CleanTarget::new(label, p, TargetKind::Folder).older_than(10 * DAY).admin()
                }).collect()),
            )
            .risk(Risk::ByNameOnly)
            .needs_admin()
            .prepare(take_ownership(upgrade_leftover_paths)),
        ),
    ]
}

// ----------------------------------------------------- custom actions ---

/// The Recycle Bin, through the shell, so it is right on every drive and
/// for every kind of item.
struct RecycleBin;

impl Action for RecycleBin {
    fn id(&self) -> &'static str {
        "recycle-bin"
    }
    fn title(&self) -> &'static str {
        "Recycle Bin"
    }
    fn description(&self) -> &'static str {
        "Everything in the Recycle Bin, on every drive."
    }
    fn needs_admin(&self) -> bool {
        false
    }
    fn risk(&self) -> Risk {
        Risk::Low
    }

    fn execute(&self, mode: Mode, _ctx: &ActionContext) -> ActionResult {
        let (bytes, items) = match sys::recycle_bin_size() {
            Ok(size) => size,
            Err(e) => {
                return ActionResult::simple(self.id(), mode, Status::Failed, format!("Could not read the Recycle Bin: {e}"));
            }
        };
        if items == 0 {
            return ActionResult::simple(self.id(), mode, Status::Skipped, "The Recycle Bin is already empty.");
        }
        let what = if mode == Mode::Preview { "empty" } else { "emptied" };
        let mut result = ActionResult::simple(self.id(), mode, Status::Success, "");
        result.changes.push(Change {
            target: "Recycle Bin (all drives)".into(),
            what: format!("{what} {}", count(items, "item")),
            bytes: Some(bytes),
        });
        result.freed_bytes = Some(bytes);
        if mode == Mode::Preview {
            result.detail = format!("Would empty {}, freeing {}.", count(items, "item"), format_bytes(bytes));
        } else if let Err(e) = sys::empty_recycle_bin() {
            result.status = Status::Failed;
            result.freed_bytes = None;
            result.detail = format!("Windows could not empty the Recycle Bin: {e}");
        } else {
            result.detail = format!("Emptied {}, {} freed.", count(items, "item"), format_bytes(bytes));
        }
        result
    }
}

struct DnsCache;

impl Action for DnsCache {
    fn id(&self) -> &'static str {
        "dns-cache"
    }
    fn title(&self) -> &'static str {
        "DNS cache"
    }
    fn description(&self) -> &'static str {
        "Forget cached website addresses, so a site that moved is found again. Frees no space."
    }
    fn needs_admin(&self) -> bool {
        false
    }
    fn risk(&self) -> Risk {
        Risk::Low
    }

    fn execute(&self, mode: Mode, _ctx: &ActionContext) -> ActionResult {
        if mode == Mode::Preview {
            let mut r = ActionResult::simple(self.id(), mode, Status::Success, "Would clear the DNS resolver cache.");
            r.changes.push(Change {
                target: "DNS resolver cache".into(),
                what: "clear".into(),
                bytes: None,
            });
            return r;
        }
        match run_hidden("ipconfig.exe", &["/flushdns"], Duration::from_secs(30)) {
            Ok(out) if out.code == Some(0) => ActionResult::simple(self.id(), mode, Status::Success, "DNS resolver cache cleared."),
            Ok(out) => ActionResult::simple(
                self.id(),
                mode,
                Status::Failed,
                format!("ipconfig /flushdns failed (exit code {:?}).", out.code),
            ),
            Err(e) => ActionResult::simple(self.id(), mode, Status::Failed, e),
        }
    }
}

/// DISM's component store cleanup: removes superseded versions of updated
/// Windows components. Windows does this itself on a schedule; this runs it
/// now. The preview runs DISM's own analysis.
struct ComponentStore;

impl Action for ComponentStore {
    fn id(&self) -> &'static str {
        "component-store"
    }
    fn title(&self) -> &'static str {
        "Component store (WinSxS)"
    }
    fn description(&self) -> &'static str {
        "Superseded Windows update components, cleaned by DISM. Often several GB. Takes 5 to 30 minutes; afterwards older updates can no longer be uninstalled."
    }
    fn needs_admin(&self) -> bool {
        true
    }
    fn risk(&self) -> Risk {
        Risk::Low
    }

    fn execute(&self, mode: Mode, ctx: &ActionContext) -> ActionResult {
        if !ctx.is_admin {
            return ActionResult::simple(self.id(), mode, Status::Warning, pctools_core::cleanup::NEEDS_ADMIN);
        }
        if mode == Mode::Preview {
            let out = match run_hidden(
                "dism.exe",
                &["/Online", "/Cleanup-Image", "/AnalyzeComponentStore", "/English"],
                Duration::from_secs(900),
            ) {
                Ok(out) => out,
                Err(e) => return ActionResult::simple(self.id(), mode, Status::Failed, e),
            };
            let (outcome, text) = dism::outcome(out.code);
            if outcome == DismOutcome::Failed {
                return ActionResult::simple(self.id(), mode, Status::Failed, text);
            }
            let analysis = dism::parse_analysis(&out.stdout);
            let mut r = ActionResult::simple(self.id(), mode, Status::Success, "");
            r.changes = analysis
                .fields
                .iter()
                .map(|(label, value)| Change {
                    target: label.clone(),
                    what: value.clone(),
                    bytes: None,
                })
                .collect();
            match (analysis.cleanup_recommended, analysis.reclaimable_packages) {
                (Some(false), _) => {
                    r.status = Status::Skipped;
                    r.detail = "Windows says no cleanup is needed right now.".into();
                }
                (_, Some(n)) => {
                    r.detail = format!(
                        "Windows recommends a cleanup: {} can go. DISM reports the space freed only afterwards.",
                        count(n as u64, "old package")
                    )
                }
                _ => r.detail = "DISM analysed the component store; see the details.".into(),
            }
            return r;
        }

        let drive = system_drive().to_string_lossy().into_owned();
        let before = sys::free_space(&drive);
        let out = match run_hidden(
            "dism.exe",
            &["/Online", "/Cleanup-Image", "/StartComponentCleanup", "/English"],
            Duration::from_secs(3600),
        ) {
            Ok(out) => out,
            Err(e) => return ActionResult::simple(self.id(), mode, Status::Failed, e),
        };
        let (outcome, text) = dism::outcome(out.code);
        let after = sys::free_space(&drive);
        let freed = match (before, after) {
            (Some(b), Some(a)) => Some(a.saturating_sub(b)),
            _ => None,
        };
        let mut r = ActionResult::simple(
            self.id(),
            mode,
            if outcome == DismOutcome::Failed {
                Status::Failed
            } else {
                Status::Success
            },
            text,
        );
        r.restart_required = outcome == DismOutcome::RestartRequired;
        if outcome != DismOutcome::Failed {
            r.freed_bytes = freed;
            if let Some(f) = freed {
                r.detail = format!("{} About {} freed.", r.detail, format_bytes(f));
            }
        }
        r
    }
}

/// The cleanup of Windows.old, without the age rule.
fn windows_old() -> CleanupAction {
    CleanupAction::new(
        "windows-old",
        "Previous Windows installation",
        "Windows.old, kept after a feature update so you can go back. Removing it makes going back impossible. Only offered once it is 10 days old.",
        Box::new(|| windows_old_paths().into_iter().map(|p| CleanTarget::new("Windows.old", p, TargetKind::Folder).admin()).collect()),
    )
    .risk(Risk::ByNameOnly)
    .needs_admin()
    .prepare(take_ownership(windows_old_paths))
}

fn too_young_note(days: u64) -> String {
    format!(
        "Windows.old is {} old, so going back is still possible. It can be removed from day 10, and Windows usually removes it itself.",
        count(days, "day")
    )
}

/// Windows.old for Storage's list: whether there is one, its size (in its
/// first 10 days too), and whether Maintenance would remove it now.
pub fn windows_old_item(ctx: &ActionContext) -> Item {
    let path = windows_old_paths().remove(0);
    if !path.exists() {
        return Item {
            previous: Some(Previous::None),
            ..Item::new(
                Kind::OldWindows,
                Some(0),
                Some("There is no previous Windows installation on this PC.".into()),
            )
        };
    }
    let r = windows_old().preview(ctx);
    // Without admin rights the folder can't be looked into: no guess.
    let bytes = if r.detail == pctools_core::cleanup::NEEDS_ADMIN {
        None
    } else {
        r.freed_bytes.or_else(|| r.changes.iter().map(|c| c.bytes).sum())
    };
    let (previous, note) = match too_young(folder_age(&path)) {
        Some(days) => (Previous::TooYoung { days }, Some(too_young_note(days))),
        None => (
            Previous::Removable,
            (r.status != Status::Success && !r.detail.is_empty()).then(|| r.detail.clone()),
        ),
    };
    Item {
        previous: Some(previous),
        ..Item::new(Kind::OldWindows, bytes, note)
    }
}

/// Windows.old, but only once it is 10 days old: before that, going back to
/// the previous build is still possible and Windows removes it on its own.
struct WindowsOld {
    inner: CleanupAction,
}

const WINDOWS_OLD_MIN_AGE: Duration = Duration::from_secs(10 * 86_400);

/// Days old, if Windows.old is too young to remove. An age that cannot be
/// read (a clock that was wrong) counts as too young: this guard fails closed.
fn too_young(age: Option<Duration>) -> Option<u64> {
    match age {
        Some(a) if a >= WINDOWS_OLD_MIN_AGE => None,
        Some(a) => Some(a.as_secs() / 86_400),
        None => Some(0),
    }
}

impl Action for WindowsOld {
    fn id(&self) -> &'static str {
        self.inner.id()
    }
    fn title(&self) -> &'static str {
        self.inner.title()
    }
    fn description(&self) -> &'static str {
        self.inner.description()
    }
    fn needs_admin(&self) -> bool {
        true
    }
    fn risk(&self) -> Risk {
        Risk::ByNameOnly
    }

    fn execute(&self, mode: Mode, ctx: &ActionContext) -> ActionResult {
        let path = windows_old_paths().remove(0);
        if !path.exists() {
            return ActionResult::simple(
                self.id(),
                mode,
                Status::Skipped,
                "There is no previous Windows installation on this PC.",
            );
        }
        if let Some(days) = too_young(folder_age(&path)) {
            return ActionResult::simple(self.id(), mode, Status::Skipped, too_young_note(days));
        }
        self.inner.execute(mode, ctx)
    }
}

fn folder_age(path: &Path) -> Option<Duration> {
    let meta = std::fs::metadata(path).ok()?;
    let created = meta.created().or_else(|_| meta.modified()).ok()?;
    SystemTime::now().duration_since(created).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pctools_core::runner::{PROFILES, select};

    #[test]
    fn windows_old_age_rule_fails_closed() {
        assert_eq!(too_young(Some(Duration::from_secs(3 * 86_400))), Some(3));
        assert_eq!(too_young(Some(WINDOWS_OLD_MIN_AGE)), None);
        assert_eq!(too_young(None), Some(0), "an unreadable age blocks removal");
    }

    #[test]
    fn ids_are_unique_and_kebab_case() {
        let reg = registry();
        let mut ids: Vec<_> = reg.iter().map(|a| a.id()).collect();
        assert!(ids.iter().all(|id| id.chars().all(|c| c.is_ascii_lowercase() || c == '-')));
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "duplicate action id");
        assert_eq!(n, 16);
    }

    #[test]
    fn every_profile_resolves_and_contains_no_by_name_only_action() {
        let reg = crate::all_actions();
        for profile in PROFILES {
            let chosen = select(&reg, profile.actions, true).unwrap_or_else(|e| panic!("{}: {e}", profile.name));
            assert_eq!(chosen.len(), profile.actions.len());
        }
    }

    #[test]
    fn the_irreversible_ones_are_by_name_only() {
        let reg = registry();
        for id in ["prefetch", "windows-old", "upgrade-leftovers"] {
            let a = reg.iter().find(|a| a.id() == id).unwrap();
            assert_eq!(a.risk(), Risk::ByNameOnly, "{id}");
            assert!(a.needs_admin(), "{id}");
        }
    }

    #[test]
    fn every_action_has_a_title_and_a_description() {
        for a in registry() {
            assert!(!a.title().is_empty() && a.description().len() > 20, "{}", a.id());
        }
    }

    #[test]
    fn chromium_finds_every_profile() {
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        let ud = std::env::temp_dir().join(format!("pctools-chromium-{nanos}"));
        for p in ["Default", "Profile 1", "Profile 7", "System Profile", "Crashpad"] {
            std::fs::create_dir_all(ud.join(p)).unwrap();
        }
        let targets = chromium("Chrome", ud.clone());
        let profiles: std::collections::BTreeSet<_> = targets
            .iter()
            .filter_map(|t| t.label.split_once('(').map(|(_, r)| r.split(')').next().unwrap().to_string()))
            .collect();
        assert_eq!(profiles.into_iter().collect::<Vec<_>>(), vec!["Default", "Profile 1", "Profile 7"]);
        assert!(targets.iter().any(|t| t.path == ud.join("Default").join("Code Cache")));
        assert!(targets.iter().any(|t| t.path == ud.join("GrShaderCache")));
        std::fs::remove_dir_all(ud).unwrap();
    }

    #[test]
    fn previews_never_fail_on_a_machine_without_these_folders() {
        // On Linux the Windows variables are missing; every target must be
        // skipped or missing, never refused by the safety rules.
        let ctx = ActionContext::new(false);
        for a in registry() {
            if ["recycle-bin", "component-store", "windows-old"].contains(&a.id()) {
                continue; // Windows-only calls
            }
            let r = a.preview(&ctx);
            assert_ne!(r.status, Status::Failed, "{}: {}", a.id(), r.detail);
        }
    }
}
