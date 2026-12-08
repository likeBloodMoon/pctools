//! Windows Update through the Windows Update Agent's COM API: what is
//! waiting, the last install, and installing chosen updates.

use anyhow::{Context, Result};
use pctools_core::software::updates::{UpdateStatus, WinUpdate, from_ole_date};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::UpdateAgent::{
    ISystemInformation, IUpdate, IUpdate3, IUpdateCollection, IUpdateSearcher, IUpdateSession, SystemInformation, UpdateCollection,
    UpdateSession, irbNeverReboots, orcSucceeded, uoInstallation, utDriver,
};
use windows::core::{BSTR, Interface};

/// Not installed and not hidden: what Settings shows, optional ones included.
const CRITERIA: &str = "IsInstalled=0 and IsHidden=0";

fn session() -> Result<IUpdateSession> {
    // SAFETY: COM is set up for this thread (a second call is harmless) and
    // the object comes back as an owned interface.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let s: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER).context("Windows Update Agent")?;
        s.SetClientApplicationID(&BSTR::from("PC Tools"))?;
        Ok(s)
    }
}

fn search(searcher: &IUpdateSearcher) -> Result<Vec<IUpdate>> {
    // SAFETY: plain COM calls on live interfaces.
    unsafe {
        let found = searcher.Search(&BSTR::from(CRITERIA)).context("searching for updates")?.Updates()?;
        (0..found.Count()?).map(|i| Ok(found.get_Item(i)?)).collect()
    }
}

/// Above this, Windows Update's "maximum download size" isn't what the PC
/// will fetch.
const MAX_PLAUSIBLE: u64 = 8 << 30;

fn describe(u: &IUpdate) -> Result<WinUpdate> {
    // SAFETY: plain COM calls on a live interface; DECIMAL's low 64 bits are
    // the whole value for any real download size.
    unsafe {
        let kbs = u.KBArticleIDs()?;
        let kb = (0..kbs.Count()?)
            .filter_map(|i| kbs.get_Item(i).ok())
            .map(|k| format!("KB{k}"))
            .collect();
        // For a cumulative update the maximum counts every variant of the
        // package (90 GB has been seen) while a PC downloads well under one
        // of them, so a figure that large is left out as unknown.
        let size = u.MaxDownloadSize().map(|d| d.Anonymous2.Lo64).unwrap_or(0);
        let size = if size > MAX_PLAUSIBLE { 0 } else { size };
        Ok(WinUpdate {
            id: u.Identity()?.UpdateID()?.to_string(),
            title: u.Title()?.to_string(),
            kb,
            size,
            severity: u.MsrcSeverity().map(|s| s.to_string()).unwrap_or_default(),
            driver: u.Type()? == utDriver,
            optional: u.cast::<IUpdate3>().and_then(|u| u.BrowseOnly()).is_ok_and(|b| b.as_bool()),
            may_restart: u.InstallationBehavior()?.RebootBehavior()? != irbNeverReboots,
        })
    }
}

pub fn status() -> Result<UpdateStatus> {
    let session = session()?;
    // SAFETY: plain COM calls on live interfaces.
    unsafe {
        let searcher = session.CreateUpdateSearcher()?;
        let pending = search(&searcher)?.iter().filter_map(|u| describe(u).ok()).collect();
        let restart_pending = CoCreateInstance::<_, ISystemInformation>(&SystemInformation, None, CLSCTX_INPROC_SERVER)
            .and_then(|s| s.RebootRequired())
            .is_ok_and(|b| b.as_bool());
        // History is newest first; the first successful install is the last one.
        let mut last_installed = None;
        let total = searcher.GetTotalHistoryCount().unwrap_or(0).min(50);
        if let Ok(history) = searcher.QueryHistory(0, total) {
            for i in 0..history.Count().unwrap_or(0) {
                let Ok(e) = history.get_Item(i) else { continue };
                if e.Operation().ok() == Some(uoInstallation) && e.ResultCode().ok() == Some(orcSucceeded) {
                    last_installed = e.Date().ok().and_then(from_ole_date);
                    break;
                }
            }
        }
        Ok(UpdateStatus {
            pending,
            restart_pending,
            last_installed,
            paused_until: paused_until(),
        })
    }
}

/// Settings' "Pause updates", read from where Settings keeps it.
fn paused_until() -> Option<String> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\WindowsUpdate\UX\Settings")
        .ok()?;
    let until: String = key.get_value("PauseUpdatesExpiryTime").ok()?;
    let t = chrono::DateTime::parse_from_rfc3339(&until).ok()?;
    (t > chrono::Utc::now()).then(|| t.with_timezone(&chrono::Local).format("%-d %B %Y").to_string())
}

/// Downloads and installs the updates with these ids. `step` is told what is
/// happening. Returns (result code, installed, failed titles, restart).
pub fn install(ids: &[String], step: &dyn Fn(&str)) -> Result<(i32, usize, Vec<String>, bool)> {
    let session = session()?;
    // SAFETY: plain COM calls on live interfaces.
    unsafe {
        step("Looking up the updates");
        let chosen: Vec<IUpdate> = search(&session.CreateUpdateSearcher()?)?
            .into_iter()
            .filter(|u| {
                u.Identity()
                    .and_then(|i| i.UpdateID())
                    .is_ok_and(|id| ids.contains(&id.to_string()))
            })
            .collect();
        if chosen.is_empty() {
            anyhow::bail!("none of these updates is waiting any more");
        }
        let list: IUpdateCollection = CoCreateInstance(&UpdateCollection, None, CLSCTX_INPROC_SERVER)?;
        for u in &chosen {
            if !u.EulaAccepted()?.as_bool() {
                u.AcceptEula()?;
            }
            list.Add(u)?;
        }
        step(&format!(
            "Downloading {}",
            pctools_core::format::count(chosen.len() as u64, "update")
        ));
        let downloader = session.CreateUpdateDownloader()?;
        downloader.SetUpdates(&list)?;
        downloader.Download().context("downloading")?;
        step(&format!(
            "Installing {}",
            pctools_core::format::count(chosen.len() as u64, "update")
        ));
        let installer = session.CreateUpdateInstaller()?;
        installer.SetUpdates(&list)?;
        let result = installer.Install().context("installing")?;
        let mut installed = 0;
        let mut failed = Vec::new();
        for (i, u) in chosen.iter().enumerate() {
            match result.GetUpdateResult(i as i32).and_then(|r| r.ResultCode()) {
                Ok(c) if c == orcSucceeded || c.0 == 3 => installed += 1,
                _ => failed.push(u.Title().map(|t| t.to_string()).unwrap_or_default()),
            }
        }
        Ok((result.ResultCode()?.0, installed, failed, result.RebootRequired()?.as_bool()))
    }
}
