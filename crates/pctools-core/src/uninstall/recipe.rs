//! Removal recipes for apps whose own uninstaller refuses to run.
//!
//! A recipe tries the app's own uninstaller first. When that is blocked it
//! removes the app directly, but only a fixed list of the app's own folders
//! and registry keys, and it moves them into quarantine instead of deleting
//! them, so the whole removal can be undone.
//!
//! The Edge recipe follows the method AtlasOS uses today (Remove-Edge.ps1 by
//! he3als, GPL-3.0): a short-lived run of Edge's own uninstaller, then direct
//! removal of the browser only, leaving EdgeUpdate, EdgeCore and the WebView2
//! Runtime alone because Windows and other apps share them.

use super::Program;
use super::quarantine::{Hive, Item};

/// Recipes this build knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Recipe {
    /// Microsoft Edge (stable channel, machine-wide install).
    Edge,
}

/// Edge's own registry entries. Shared parents (EdgeUpdate itself, its COM
/// registration, Classes, Clients) are never touched; only these exact keys.
pub const EDGE_KEYS: [&str; 15] = [
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Microsoft Edge",
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\msedge.exe",
    r"SOFTWARE\Clients\StartMenuInternet\Microsoft Edge",
    r"SOFTWARE\Microsoft\Edge",
    r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{56EB18F8-B008-4CBD-B6D2-8C97FE7E9062}",
    r"SOFTWARE\Microsoft\EdgeUpdate\ClientState\{56EB18F8-B008-4CBD-B6D2-8C97FE7E9062}",
    r"SOFTWARE\Microsoft\EdgeUpdate\ClientStateMedium\{56EB18F8-B008-4CBD-B6D2-8C97FE7E9062}",
    r"SOFTWARE\Microsoft\Active Setup\Installed Components\{9459C573-B17A-45AE-9F64-1857B5D58CEE}",
    r"SOFTWARE\Microsoft\Internet Explorer\EdgeIntegration",
    r"SOFTWARE\Microsoft\Internet Explorer\EdgeDebugActivation",
    r"SOFTWARE\Classes\microsoft-edge",
    r"SOFTWARE\Classes\microsoft-edge-holographic",
    r"SOFTWARE\Classes\MSEdgeHTM",
    r"SOFTWARE\Classes\MSEdgeMHT",
    r"SOFTWARE\Classes\MSEdgePDF",
];

/// The key whose value of the same name lists Edge as a browser.
pub const REGISTERED: &str = r"SOFTWARE\RegisteredApplications";

/// Whether a registry item is one a recipe names, letter for letter. Those
/// may go although the general rules refuse Microsoft's keys.
pub fn owns(item: &Item) -> bool {
    match item {
        Item::Key {
            hive: Hive::LocalMachine,
            path,
            ..
        } => EDGE_KEYS.contains(&path.as_str()),
        Item::Value {
            hive: Hive::LocalMachine,
            path,
            name,
            ..
        } => path == REGISTERED && name == "Microsoft Edge",
        _ => false,
    }
}

impl Recipe {
    /// The recipe that applies to `app`, if any.
    pub fn for_app(app: &Program) -> Option<Self> {
        let edge = app.key == "Microsoft Edge"
            && app
                .uninstall_string
                .as_deref()
                .is_some_and(|s| s.contains("--msedge") && s.contains("--uninstall"));
        edge.then_some(Recipe::Edge)
    }

    /// Its name in the log.
    pub fn name(self) -> &'static str {
        match self {
            Recipe::Edge => "edge",
        }
    }

    /// Shown in the review screen before anything runs.
    pub fn explanation(self) -> &'static str {
        match self {
            Recipe::Edge => {
                "Microsoft blocks removing Edge outside the EU. PC Tools first tries Edge's own uninstaller; if \
                 that is blocked, it moves the Edge browser folder, its shortcuts and its registry entries into \
                 quarantine. Edge windows are closed. EdgeUpdate and the WebView2 Runtime, which Windows and other \
                 apps need, are left alone. Put it back from the quarantine on this page, or with: winget install Microsoft.Edge"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uninstall::{Installer, Source};

    fn app(key: &str, uninstall: &str) -> Program {
        Program {
            name: "Microsoft Edge".into(),
            version: None,
            publisher: None,
            source: Source::Machine32,
            key: key.into(),
            install_location: None,
            uninstall_string: Some(uninstall.into()),
            quiet_uninstall_string: None,
            icon: None,
            estimated_size_kib: None,
            installed: None,
            installer: Installer::Unknown,
            hidden: false,
            no_remove: false,
            broken: false,
        }
    }

    #[test]
    fn only_the_edge_browser_entry_gets_the_edge_recipe() {
        let setup = r#""C:\Program Files (x86)\Microsoft\Edge\Application\159.0\Installer\setup.exe""#;
        let edge = app(
            "Microsoft Edge",
            &format!("{setup} --uninstall --msedge --channel=stable --system-level"),
        );
        assert_eq!(Recipe::for_app(&edge), Some(Recipe::Edge));

        // WebView2 uses the same setup.exe but must never be force-removed.
        let webview = app(
            "Microsoft EdgeWebView",
            &format!("{setup} --uninstall --msedgewebview --system-level"),
        );
        assert_eq!(Recipe::for_app(&webview), None);
        let other = app("Microsoft Edge", r"C:\Tools\remove.exe");
        assert_eq!(Recipe::for_app(&other), None);
    }
}
