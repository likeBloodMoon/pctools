//! Windows Update through the Windows Update Agent's COM API: what is
//! waiting, the last install, and installing chosen updates.

use std::time::Duration;

use anyhow::{Context, Result};
use pctools_core::format::{count, format_bytes};
use pctools_core::software::updates::{HistoryEntry, UpdateStatus, WinUpdate, from_ole_date, safe_link};
use pctools_core::steps::{Outcome, Steps};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::UpdateAgent::{
    ISystemInformation, IUpdate, IUpdate3, IUpdateCollection, IUpdateSearcher, IUpdateSession, SystemInformation, UpdateCollection,
    UpdateSession, dphInitializing, dphVerifying, irbNeverReboots, orcAborted, orcFailed, orcSucceeded, orcSucceededWithErrors,
    uoInstallation, uoUninstallation, utDriver,
};
use windows::Win32::System::Variant::VARIANT;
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
        let categories = u
            .Categories()
            .map(|c| {
                (0..c.Count().unwrap_or(0))
                    .filter_map(|i| c.get_Item(i).and_then(|c| c.Name()).ok())
                    .map(|n| n.to_string())
                    .collect()
            })
            .unwrap_or_default();
        // Many are recorded as http; Microsoft's pages all answer on https.
        let support_url = u
            .SupportUrl()
            .map(|s| s.to_string().trim().replacen("http://", "https://", 1))
            .ok()
            .filter(|s| safe_link(s));
        Ok(WinUpdate {
            id: u.Identity()?.UpdateID()?.to_string(),
            title: u.Title()?.to_string(),
            kb,
            size,
            severity: u.MsrcSeverity().map(|s| s.to_string()).unwrap_or_default(),
            driver: u.Type()? == utDriver,
            optional: u.cast::<IUpdate3>().and_then(|u| u.BrowseOnly()).is_ok_and(|b| b.as_bool()),
            may_restart: u.InstallationBehavior()?.RebootBehavior()? != irbNeverReboots,
            description: u.Description().map(|d| d.to_string().trim().to_string()).unwrap_or_default(),
            support_url,
            released: u.LastDeploymentChangeTime().ok().and_then(from_ole_date).map(|t| t.date_naive()),
            categories,
            downloaded: u.IsDownloaded().is_ok_and(|d| d.as_bool()),
        })
    }
}

/// What is waiting. `online` asks Microsoft's servers, which can take
/// minutes; otherwise the list Windows Update kept from its last check is
/// read, in seconds.
pub fn status(online: bool) -> Result<UpdateStatus> {
    let session = session()?;
    // SAFETY: plain COM calls on live interfaces.
    unsafe {
        let searcher = session.CreateUpdateSearcher()?;
        searcher.SetOnline(online.into())?;
        let pending = search(&searcher)?.iter().filter_map(|u| describe(u).ok()).collect();
        let restart_pending = CoCreateInstance::<_, ISystemInformation>(&SystemInformation, None, CLSCTX_INPROC_SERVER)
            .and_then(|s| s.RebootRequired())
            .is_ok_and(|b| b.as_bool());
        let history = history(&searcher);
        // History is newest first; the first successful install is the last one.
        let last_installed = history
            .iter()
            .find(|e| !e.uninstall && e.result == orcSucceeded.0)
            .and_then(|e| e.date);
        Ok(UpdateStatus {
            pending,
            restart_pending,
            last_installed,
            paused_until: paused_until(),
            history,
        })
    }
}

/// Lines of Windows Update's history kept for the detail views.
const HISTORY: i32 = 300;

/// Windows Update's history on this PC, newest first. Lines it can't read
/// are skipped; an unreadable history is an empty one.
fn history(searcher: &IUpdateSearcher) -> Vec<HistoryEntry> {
    // SAFETY: plain COM calls on live interfaces.
    unsafe {
        let total = searcher.GetTotalHistoryCount().unwrap_or(0).min(HISTORY);
        let Ok(list) = searcher.QueryHistory(0, total) else {
            return Vec::new();
        };
        (0..list.Count().unwrap_or(0))
            .filter_map(|i| list.get_Item(i).ok())
            .filter_map(|e| {
                let op = e.Operation().ok()?;
                (op == uoInstallation || op == uoUninstallation).then(|| HistoryEntry {
                    date: e.Date().ok().and_then(from_ole_date),
                    update_id: e
                        .UpdateIdentity()
                        .and_then(|i| i.UpdateID())
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                    title: e.Title().map(|t| t.to_string()).unwrap_or_default(),
                    uninstall: op == uoUninstallation,
                    result: e.ResultCode().map(|r| r.0).unwrap_or(0),
                    hresult: e.HResult().unwrap_or(0),
                    by: e.ClientApplicationID().map(|s| s.to_string()).unwrap_or_default(),
                })
            })
            .collect()
    }
}

/// When the newest successful install whose title passes `wanted` went in,
/// from Windows Update's history alone, without a search.
pub fn last_installed(wanted: impl Fn(&str) -> bool) -> Option<chrono::DateTime<chrono::Local>> {
    let session = session().ok()?;
    // SAFETY: a plain COM call on a live interface.
    let searcher = unsafe { session.CreateUpdateSearcher() }.ok()?;
    history(&searcher)
        .into_iter()
        .find(|e| !e.uninstall && e.result == orcSucceeded.0 && wanted(&e.title))
        .and_then(|e| e.date)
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

/// Windows Update's asynchronous download and install want a progress and
/// a "finished" callback. PC Tools asks the job how far it is instead, every
/// half second, so all four callbacks are one static object that does
/// nothing: they share the layout IUnknown plus `Invoke(job, args)`.
mod quiet {
    use std::ffi::c_void;

    use windows::Win32::Foundation::{E_NOINTERFACE, S_OK};
    use windows::Win32::System::UpdateAgent::{
        IDownloadCompletedCallback, IDownloadProgressChangedCallback, IInstallationCompletedCallback, IInstallationProgressChangedCallback,
    };
    use windows::core::{GUID, HRESULT, IUnknown, Interface};

    #[repr(C)]
    struct Vtable {
        query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
    }

    #[repr(C)]
    struct Object {
        vtable: &'static Vtable,
    }

    unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
        // SAFETY: COM passes a valid IID and out pointer.
        unsafe {
            let iid = *iid;
            let ours = [
                IUnknown::IID,
                IDownloadProgressChangedCallback::IID,
                IDownloadCompletedCallback::IID,
                IInstallationProgressChangedCallback::IID,
                IInstallationCompletedCallback::IID,
            ];
            if ours.contains(&iid) {
                *out = this;
                S_OK
            } else {
                *out = std::ptr::null_mut();
                E_NOINTERFACE
            }
        }
    }

    // A static object: counting references would change nothing.
    unsafe extern "system" fn add_ref(_: *mut c_void) -> u32 {
        1
    }
    unsafe extern "system" fn release(_: *mut c_void) -> u32 {
        1
    }
    unsafe extern "system" fn invoke(_: *mut c_void, _: *mut c_void, _: *mut c_void) -> HRESULT {
        S_OK
    }

    static VTABLE: Vtable = Vtable {
        query,
        add_ref,
        release,
        invoke,
    };
    static OBJECT: Object = Object { vtable: &VTABLE };

    /// The object's address, shareable between threads: it never changes.
    struct Address(*mut c_void);
    // SAFETY: the address of an immutable static, never written through.
    unsafe impl Sync for Address {}
    static ADDRESS: Address = Address(&OBJECT as *const Object as *mut c_void);

    /// The callback, as the IUnknown the Begin calls take.
    pub fn callback() -> &'static IUnknown {
        // SAFETY: OBJECT is a valid COM object for the life of the process,
        // and a borrowed interface is never released.
        unsafe { IUnknown::from_raw_borrowed(&ADDRESS.0) }.expect("a static object is never null")
    }
}

const POLL: Duration = Duration::from_millis(500);

/// Why an update known to take a while installs slowly, in a line.
fn slow_install(title: &str) -> Option<&'static str> {
    if title.contains("Malicious Software Removal Tool") {
        Some("This one scans the PC for known malware while it installs, which takes a few minutes.")
    } else if title.contains("Cumulative Update") || title.contains("Security Update") || title.contains("Feature update") {
        Some("A cumulative update replaces many system files; most of the work happens now, the rest during the restart.")
    } else {
        None
    }
}

fn title(u: &IUpdate) -> String {
    // SAFETY: a plain COM call on a live interface.
    unsafe { u.Title() }.map(|t| t.to_string()).unwrap_or_default()
}

/// "0x80240022: Its downloaded files were incomplete. …"
fn explain(hresult: i32) -> String {
    let code = hresult as u32;
    format!("0x{code:08X}: {}", pctools_core::guide::update_error(code).0)
}

/// The waiting updates with these ids. The list Windows Update keeps on the
/// PC is read first, which takes seconds; only if an update isn't in it is
/// Windows Update asked online, which can take minutes.
fn find(session: &IUpdateSession, ids: &[String], steps: &Steps) -> Result<Vec<IUpdate>> {
    let wanted = |u: &IUpdate| {
        // SAFETY: plain COM calls on a live interface.
        unsafe { u.Identity().and_then(|i| i.UpdateID()) }.is_ok_and(|id| ids.contains(&id.to_string()))
    };
    steps.begin("Finding the chosen updates");
    // SAFETY: plain COM calls on live interfaces.
    let searcher = unsafe { session.CreateUpdateSearcher()? };
    unsafe { searcher.SetOnline(false.into())? };
    let mut found: Vec<IUpdate> = search(&searcher)
        .map(|all| all.into_iter().filter(wanted).collect())
        .unwrap_or_default();
    if found.len() < ids.len() {
        steps.progress(
            None,
            "Not all on the PC's own list; asking Windows Update online, which can take a few minutes",
        );
        // SAFETY: as above.
        unsafe { searcher.SetOnline(true.into())? };
        found = search(&searcher)?.into_iter().filter(wanted).collect();
    }
    if found.is_empty() {
        steps.finish(Outcome::Failed, "None of them is waiting any more.");
        anyhow::bail!("none of these updates is waiting any more");
    }
    steps.finish(Outcome::Done, format!("Found {} of {}.", found.len(), ids.len()));
    Ok(found)
}

fn download(
    session: &IUpdateSession,
    list: &IUpdateCollection,
    chosen: &[IUpdate],
    steps: &Steps,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    // SAFETY: plain COM calls on live interfaces; the callbacks live as long
    // as the job, which ends before this returns.
    unsafe {
        let waiting: Vec<&IUpdate> = chosen.iter().filter(|u| !u.IsDownloaded().is_ok_and(|d| d.as_bool())).collect();
        if waiting.is_empty() {
            steps.note(Outcome::Done, "Download", "Already downloaded.");
            return Ok(());
        }
        steps.begin(format!("Downloading {}", count(waiting.len() as u64, "update")));
        let downloader = session.CreateUpdateDownloader()?;
        downloader.SetUpdates(list)?;
        let job = downloader
            .BeginDownload(quiet::callback(), quiet::callback(), &VARIANT::default())
            .context("starting the download")?;
        let mut current = -1;
        let mut aborted = false;
        while !job.IsCompleted()?.as_bool() {
            if cancelled() && !aborted {
                job.RequestAbort()?;
                aborted = true;
                steps.line("Stopping the download");
            }
            if let Ok(p) = job.GetProgress() {
                let index = p.CurrentUpdateIndex().unwrap_or(0);
                let name = chosen.get(index as usize).map(title).unwrap_or_default();
                if index != current {
                    current = index;
                    steps.line(&format!("Downloading {name}"));
                }
                let phase = match p.CurrentUpdateDownloadPhase() {
                    Ok(x) if x == dphInitializing => "starting",
                    Ok(x) if x == dphVerifying => "checking the download",
                    _ => "downloading",
                };
                let done = p.TotalBytesDownloaded().map(|d| d.Anonymous2.Lo64).unwrap_or(0);
                let total = p.TotalBytesToDownload().map(|d| d.Anonymous2.Lo64).unwrap_or(0);
                let bytes = if total > 0 {
                    format!(" · {} of {}", format_bytes(done), format_bytes(total))
                } else {
                    String::new()
                };
                let percent = p.PercentComplete().unwrap_or(0);
                let fraction = (percent > 0 || done > 0).then_some(percent as f32 / 100.0);
                steps.progress(fraction, format!("{} of {}: {name}, {phase}{bytes}", index + 1, chosen.len()));
            }
            std::thread::sleep(POLL);
        }
        let result = downloader.EndDownload(&job).context("downloading")?;
        let _ = job.CleanUp();
        let mut failed = 0;
        for (i, u) in chosen.iter().enumerate() {
            if let Ok(r) = result.GetUpdateResult(i as i32)
                && matches!(r.ResultCode(), Ok(c) if c == orcFailed || c == orcAborted)
            {
                failed += 1;
                steps.line(&format!("Not downloaded: {}: {}", title(u), explain(r.HResult().unwrap_or(0))));
            }
        }
        if aborted {
            steps.finish(Outcome::Skipped, "Stopped.");
            anyhow::bail!("stopped during the download");
        }
        match (result.ResultCode()?, failed) {
            (c, 0) if c == orcSucceeded || c == orcSucceededWithErrors => steps.finish(Outcome::Done, "Downloaded."),
            (_, 0) => steps.finish(Outcome::Failed, explain(result.HResult().unwrap_or(0))),
            (_, n) => steps.finish(Outcome::Warning, format!("{} couldn't be downloaded.", count(n as u64, "update"))),
        }
        Ok(())
    }
}

/// Downloads and installs the updates with these ids, writing each step to
/// `steps`. Stopping is honoured during the download; an install is never
/// cut off. Returns (result code, installed, failed titles, restart).
pub fn install(ids: &[String], steps: &Steps, cancelled: &dyn Fn() -> bool) -> Result<(i32, usize, Vec<String>, bool)> {
    let session = session()?;
    let chosen = find(&session, ids, steps)?;
    // SAFETY: plain COM calls on live interfaces; the callbacks live as long
    // as the job, which ends before this returns.
    unsafe {
        let list: IUpdateCollection = CoCreateInstance(&UpdateCollection, None, CLSCTX_INPROC_SERVER)?;
        for u in &chosen {
            if !u.EulaAccepted()?.as_bool() {
                u.AcceptEula()?;
                steps.note(Outcome::Done, format!("Accepted the licence terms of {}", title(u)), "");
            }
            list.Add(u)?;
        }
        download(&session, &list, &chosen, steps, cancelled)?;

        steps.begin(format!("Installing {}", count(chosen.len() as u64, "update")));
        let installer = session.CreateUpdateInstaller()?;
        installer.SetUpdates(&list)?;
        let job = installer
            .BeginInstall(quiet::callback(), quiet::callback(), &VARIANT::default())
            .context("starting the install")?;
        let mut current = -1;
        while !job.IsCompleted()?.as_bool() {
            if let Ok(p) = job.GetProgress() {
                let index = p.CurrentUpdateIndex().unwrap_or(0);
                let name = chosen.get(index as usize).map(title).unwrap_or_default();
                if index != current {
                    current = index;
                    steps.line(&format!("Installing {name}"));
                    if let Some(why) = slow_install(&name) {
                        steps.line(why);
                    }
                }
                let this = p.CurrentUpdatePercentComplete().unwrap_or(0);
                let all = p.PercentComplete().unwrap_or(0);
                let of = format!("{} of {}: {name}", index + 1, chosen.len());
                // Many updates report nothing until they are done; a bar
                // stuck at 0 would look frozen, so it shows as working.
                if this == 0 && all == 0 {
                    steps.progress(
                        None,
                        format!("{of}. Windows Update gives no percentage for this one until it finishes; it is working."),
                    );
                } else {
                    steps.progress(Some(all as f32 / 100.0), format!("{of}, {this}%"));
                }
            }
            std::thread::sleep(POLL);
        }
        let result = installer.EndInstall(&job).context("installing")?;
        let _ = job.CleanUp();
        let mut installed = 0;
        let mut failed = Vec::new();
        for (i, u) in chosen.iter().enumerate() {
            let name = title(u);
            match result.GetUpdateResult(i as i32) {
                Ok(r) => match r.ResultCode() {
                    Ok(c) if c == orcSucceeded => {
                        installed += 1;
                        steps.line(&format!("Installed: {name}"));
                    }
                    Ok(c) if c == orcSucceededWithErrors => {
                        installed += 1;
                        steps.line(&format!("Installed with errors: {name}"));
                    }
                    _ => {
                        steps.line(&format!("Failed: {name}: {}", explain(r.HResult().unwrap_or(0))));
                        failed.push(name);
                    }
                },
                Err(_) => failed.push(name),
            }
        }
        let restart = result.RebootRequired()?.as_bool();
        let summary = format!("{} of {} installed.", installed, chosen.len());
        steps.finish(if failed.is_empty() { Outcome::Done } else { Outcome::Warning }, summary);
        if restart {
            steps.note(
                Outcome::Warning,
                "Restart needed",
                "Windows finishes these updates while it restarts.",
            );
        }
        Ok((result.ResultCode()?.0, installed, failed, restart))
    }
}
