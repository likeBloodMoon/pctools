//! Built-in apps that can be removed, from an allowlist. Each one is
//! removed for your account only and comes back from the Microsoft Store:
//! the page records which Store page that is.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub struct BuiltinApp {
    /// Short id for the command line.
    pub id: &'static str,
    /// The package name Windows knows it by.
    pub package: &'static str,
    pub title: &'static str,
    /// What you lose, in a sentence.
    pub what: &'static str,
}

const fn app(id: &'static str, package: &'static str, title: &'static str, what: &'static str) -> BuiltinApp {
    BuiltinApp { id, package, title, what }
}

pub const REMOVABLE: &[BuiltinApp] = &[
    app(
        "copilot",
        "Microsoft.Copilot",
        "Copilot",
        "The Copilot app. Copilot in Edge and on the web are separate and stay.",
    ),
    app("news", "Microsoft.BingNews", "News", "The News app."),
    app(
        "weather",
        "Microsoft.BingWeather",
        "Weather",
        "The Weather app. Weather in Widgets is separate.",
    ),
    app("bing", "Microsoft.BingSearch", "Microsoft Bing", "The Bing app."),
    app(
        "clipchamp",
        "Clipchamp.Clipchamp",
        "Clipchamp",
        "The Clipchamp video editor. Projects saved to your account stay there.",
    ),
    app(
        "solitaire",
        "Microsoft.MicrosoftSolitaireCollection",
        "Solitaire & Casual Games",
        "The card games collection and its ads.",
    ),
    app("tips", "Microsoft.Getstarted", "Tips", "Windows' tips app."),
    app(
        "get-help",
        "Microsoft.GetHelp",
        "Get Help",
        "Microsoft's support chat. Some troubleshooting links in Settings open it.",
    ),
    app(
        "office-hub",
        "Microsoft.MicrosoftOfficeHub",
        "Microsoft 365 (Office)",
        "The hub app that advertises Microsoft 365. Office apps themselves stay.",
    ),
    app(
        "todo",
        "Microsoft.Todos",
        "Microsoft To Do",
        "The To Do app. Your lists stay in your Microsoft account.",
    ),
    app(
        "feedback-hub",
        "Microsoft.WindowsFeedbackHub",
        "Feedback Hub",
        "Sending feedback to Microsoft. Needed for Windows Insider builds.",
    ),
    app(
        "maps",
        "Microsoft.WindowsMaps",
        "Maps",
        "The Maps app, which Microsoft has retired.",
    ),
    app(
        "power-automate",
        "Microsoft.PowerAutomateDesktop",
        "Power Automate",
        "Desktop automation flows. Any flows you built need it.",
    ),
    app(
        "phone-link",
        "Microsoft.YourPhone",
        "Phone Link",
        "Texts, calls and photos from your phone on the PC.",
    ),
    app(
        "teams",
        "MSTeams",
        "Microsoft Teams",
        "The Teams app. Chats and meetings stay in your account; Teams still works in a browser.",
    ),
    app(
        "outlook-new",
        "Microsoft.OutlookForWindows",
        "Outlook (new)",
        "The new Outlook. Keep it if you read your mail in it.",
    ),
    app(
        "xbox",
        "Microsoft.GamingApp",
        "Xbox",
        "The Xbox app. PC Game Pass games install and start from it.",
    ),
    app(
        "game-bar",
        "Microsoft.XboxGamingOverlay",
        "Game Bar",
        "The Win+G overlay: game clips, screenshots and performance widgets.",
    ),
    app(
        "movies",
        "Microsoft.ZuneVideo",
        "Films & TV",
        "The old video player. Media Player stays.",
    ),
    app("people", "Microsoft.People", "People", "The old contacts app."),
    app(
        "sticky-notes",
        "Microsoft.MicrosoftStickyNotes",
        "Sticky Notes",
        "Sticky Notes. Notes synced to your account stay there.",
    ),
    app(
        "quick-assist",
        "MicrosoftCorporationII.QuickAssist",
        "Quick Assist",
        "Remote help from someone you trust. Scammers often ask people to open it.",
    ),
    app(
        "family",
        "MicrosoftCorporationII.MicrosoftFamily",
        "Microsoft Family Safety",
        "The Family Safety app. Family settings stay in your account.",
    ),
    app(
        "dev-home",
        "Microsoft.Windows.DevHome",
        "Dev Home",
        "Dev Home, which Microsoft has retired.",
    ),
    app(
        "cortana",
        "Microsoft.549981C3F5F10",
        "Cortana",
        "Cortana, which Microsoft has retired.",
    ),
    app(
        "sound-recorder",
        "Microsoft.WindowsSoundRecorder",
        "Sound Recorder",
        "The voice recorder app.",
    ),
    app(
        "clock",
        "Microsoft.WindowsAlarms",
        "Clock",
        "Alarms, timers, the stopwatch and focus sessions.",
    ),
    app(
        "linkedin",
        "7EE7776C.LinkedInforWindows",
        "LinkedIn",
        "The LinkedIn app. linkedin.com still works.",
    ),
    app(
        "spotify",
        "SpotifyAB.SpotifyMusic",
        "Spotify",
        "The Spotify app from the Store. Keep it if this is the Spotify you use.",
    ),
];

/// Never removed, even if a later list named them: the Store and winget
/// (needed to get anything back), security, and what Windows' own shell,
/// apps and frameworks are built on.
pub const NEVER: &[&str] = &[
    "Microsoft.WindowsStore",
    "Microsoft.StorePurchaseApp",
    "Microsoft.DesktopAppInstaller",
    "Microsoft.SecHealthUI",
    "Microsoft.WindowsTerminal",
    "Microsoft.WindowsNotepad",
    "Microsoft.WindowsCalculator",
    "Microsoft.Windows.Photos",
    "Microsoft.ScreenSketch",
    "Microsoft.Paint",
    "Microsoft.VCLibs",
    "Microsoft.UI.Xaml",
    "Microsoft.NET.",
    "Microsoft.WindowsAppRuntime",
    "Microsoft.Services.Store",
    "Microsoft.Windows.ShellExperienceHost",
    "Microsoft.Windows.StartMenuExperienceHost",
    "Microsoft.AAD.BrokerPlugin",
    "Microsoft.AccountsControl",
    "MicrosoftWindows.Client",
    "windows.",
];

pub fn is_never(package: &str) -> bool {
    NEVER
        .iter()
        .any(|n| package.eq_ignore_ascii_case(n) || (n.ends_with('.') && package.starts_with(n)) || package.starts_with(&format!("{n}.")))
}

pub fn find(id: &str) -> Option<&'static BuiltinApp> {
    REMOVABLE.iter().find(|a| a.id.eq_ignore_ascii_case(id))
}

pub fn by_package(package: &str) -> Option<&'static BuiltinApp> {
    REMOVABLE
        .iter()
        .find(|a| a.package.eq_ignore_ascii_case(package))
        .filter(|a| !is_never(a.package))
}

/// One of the listed apps, installed for you.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstalledApp {
    pub id: &'static str,
    pub title: &'static str,
    pub what: &'static str,
    pub full_name: String,
    pub family: String,
    pub version: String,
}

/// The Microsoft Store page for a package family, to get an app back.
pub fn store_link(family: &str) -> String {
    format!("ms-windows-store://pdp/?PFN={family}")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removed {
    pub title: String,
    pub family: String,
    pub removed: String,
}

/// Apps PC Tools removed, kept so the page can link each one back to its
/// Store page: `apps-removed.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedApps(pub BTreeMap<String, Removed>);

impl RemovedApps {
    pub fn default_path() -> PathBuf {
        crate::data_dir().join("apps-removed.json")
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_sound() {
        let mut ids: Vec<_> = REMOVABLE.iter().map(|a| a.id).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n, "duplicate id");
        for a in REMOVABLE {
            assert!(!is_never(a.package), "{} is on the never list", a.package);
            assert!(!a.what.is_empty() && a.what.ends_with('.'), "{}", a.id);
        }
        assert!(find("copilot").is_some_and(|a| a.package == "Microsoft.Copilot"));
    }

    #[test]
    fn never_list_wins() {
        for p in [
            "Microsoft.WindowsStore",
            "Microsoft.VCLibs.140.00",
            "Microsoft.NET.Native.Runtime.2.2",
            "windows.immersivecontrolpanel",
            "Microsoft.DesktopAppInstaller",
        ] {
            assert!(is_never(p), "{p}");
        }
        assert!(!is_never("Microsoft.WindowsStoreFake"), "a longer name is a different package");
        assert!(by_package("microsoft.copilot").is_some());
        assert!(by_package("Microsoft.WindowsStore").is_none());
    }

    #[test]
    fn store_links_and_backups() {
        assert_eq!(
            store_link("Microsoft.Copilot_8wekyb3d8bbwe"),
            "ms-windows-store://pdp/?PFN=Microsoft.Copilot_8wekyb3d8bbwe"
        );
        let path = std::env::temp_dir().join(format!("pctools-apps-{}.json", std::process::id()));
        let mut r = RemovedApps::default();
        r.0.insert(
            "copilot".into(),
            Removed {
                title: "Copilot".into(),
                family: "F".into(),
                removed: "2026-12-08".into(),
            },
        );
        r.save(&path).unwrap();
        assert_eq!(RemovedApps::load(&path), r);
        let _ = std::fs::remove_file(path);
    }
}
