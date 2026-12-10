//! Windows and hardware checks: each part read on its own, in parallel.
//! Nothing here writes.

use anyhow::{Context, Result};
use chrono::Local;
use serde::Deserialize;

use pctools_core::checks::defender::Exclusions;
use pctools_core::checks::devices::{ProblemDevice, worth_showing};
use pctools_core::checks::secureboot::{DB_NAMES, Firmware, KEK_NAMES, SecureBootCerts, Servicing, names_in};
use pctools_core::checks::support::{Support, WindowsVersion};
use pctools_core::checks::{Activation, Memory, MemoryTest, PcChecks};

use super::{query_in, reg};

pub fn pc_checks() -> PcChecks {
    std::thread::scope(|s| {
        let support = s.spawn(|| text(support()));
        let secure_boot = s.spawn(|| text(secure_boot()));
        let activation = s.spawn(|| text(activation()));
        let devices = s.spawn(|| text(devices()));
        let memory = s.spawn(|| text(memory()));
        let exclusions = s.spawn(|| text(exclusions()));
        PcChecks {
            support: join(support),
            secure_boot: join(secure_boot),
            activation: join(activation),
            devices: join(devices),
            memory: join(memory),
            exclusions: join(exclusions),
        }
    })
}

fn text<T>(r: Result<T>) -> Result<T, String> {
    r.map_err(|e| format!("{e:#}"))
}

/// A part that panicked is a part that couldn't be read.
fn join<T>(h: std::thread::ScopedJoinHandle<'_, Result<T, String>>) -> Result<T, String> {
    h.join().unwrap_or_else(|_| Err("the check crashed".into()))
}

const CURRENT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

fn support() -> Result<Support> {
    let hklm = reg::hklm();
    let build: u32 = reg::string(&hklm, CURRENT, "CurrentBuildNumber")
        .and_then(|b| b.trim().parse().ok())
        .context("the Windows build number could not be read")?;
    let edition_id = reg::string(&hklm, CURRENT, "EditionID").unwrap_or_default();
    let product = if edition_id.starts_with("Server") {
        "Windows Server"
    } else if build >= 22000 {
        "Windows 11"
    } else {
        "Windows 10"
    };
    let last_win10_update = if product == "Windows 10" {
        super::update::last_installed(|title| title.contains("Cumulative Update") && title.contains("Windows 10"))
    } else {
        None
    };
    Ok(Support::new(
        WindowsVersion {
            product: product.into(),
            display_version: reg::string(&hklm, CURRENT, "DisplayVersion").unwrap_or_default(),
            edition_id,
            build,
            last_win10_update,
        },
        Local::now().date_naive(),
    ))
}

const SECURE_BOOT: &str = r"SYSTEM\CurrentControlSet\Control\SecureBoot";

fn secure_boot() -> Result<SecureBootCerts> {
    let hklm = reg::hklm();
    let on = reg::dword(&hklm, &format!(r"{SECURE_BOOT}\State"), "UEFISecureBootEnabled").map(|v| v == 1);
    // Newer builds keep these under Servicing, older ones beside it.
    let servicing = format!(r"{SECURE_BOOT}\Servicing");
    let dword = |name: &str| reg::dword(&hklm, &servicing, name).or_else(|| reg::dword(&hklm, SECURE_BOOT, name));
    let string = |name: &str| reg::string(&hklm, &servicing, name).or_else(|| reg::string(&hklm, SECURE_BOOT, name));
    let s = Servicing {
        status: string("UEFICA2023Status"),
        error: dword("UEFICA2023Error"),
        capable: dword("WindowsUEFICA2023Capable"),
    };
    let firmware = if on == Some(true) { firmware().ok() } else { None };
    Ok(SecureBootCerts::new(on, s, firmware))
}

/// The firmware's db and KEK lists, read as administrator.
fn firmware() -> Result<Firmware> {
    use windows::Win32::System::WindowsProgramming::GetFirmwareEnvironmentVariableExW;
    use windows::core::w;
    enable_privilege("SeSystemEnvironmentPrivilege")?;
    let read = |name: windows::core::PCWSTR, guid: windows::core::PCWSTR| -> Result<Vec<u8>> {
        let mut buf = vec![0u8; 256 * 1024];
        // SAFETY: the buffer is as long as the size passed, and the returned
        // length is checked before the buffer is cut to it.
        let n = unsafe { GetFirmwareEnvironmentVariableExW(name, guid, Some(buf.as_mut_ptr().cast()), buf.len() as u32, None) };
        anyhow::ensure!(
            n > 0,
            "the firmware variable could not be read: {}",
            std::io::Error::last_os_error()
        );
        buf.truncate(n as usize);
        Ok(buf)
    };
    let db = read(w!("db"), w!("{d719b2cb-3d3a-4596-a3bc-dad00e67656f}"))?;
    let kek = read(w!("KEK"), w!("{8be4df61-93ca-11d2-aa0d-00e098032b8c}"))?;
    Ok(Firmware {
        db: names_in(&db, DB_NAMES),
        kek: names_in(&kek, KEK_NAMES),
    })
}

/// Turns on one of the process's privileges. Fails without admin rights,
/// where the privilege isn't held at all.
fn enable_privilege(name: &str) -> Result<()> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
        TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::HSTRING;
    // SAFETY: the token handle is closed on every path; the structures are
    // plain data passed by pointer for the length of each call.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)?;
        let mut luid = LUID::default();
        let result = LookupPrivilegeValueW(None, &HSTRING::from(name), &mut luid).and_then(|_| {
            let privileges = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None)
        });
        // AdjustTokenPrivileges succeeds even when the privilege isn't held.
        let not_held = GetLastError() == ERROR_NOT_ALL_ASSIGNED;
        let _ = CloseHandle(token);
        result?;
        anyhow::ensure!(!not_held, "needs administrator rights");
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Licence {
    name: Option<String>,
    description: Option<String>,
    license_status: Option<u32>,
    grace_period_remaining: Option<u32>,
}

fn activation() -> Result<Activation> {
    // Windows' own application id in the licensing service.
    let rows: Vec<Licence> = query_in(
        "ROOT\\CIMV2",
        "SELECT Name, Description, LicenseStatus, GracePeriodRemaining FROM SoftwareLicensingProduct \
         WHERE ApplicationID='55c92734-d682-4d71-983e-d6ec3f16059f' AND PartialProductKey IS NOT NULL",
    )?;
    let l = rows.into_iter().next().context("no Windows licence is installed")?;
    Ok(Activation {
        name: l.name.unwrap_or_default(),
        description: l.description.unwrap_or_default(),
        status: l.license_status.unwrap_or(0),
        grace_minutes: l.grace_period_remaining.unwrap_or(0),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PnpEntity {
    name: Option<String>,
    #[serde(rename = "PNPClass")]
    pnp_class: Option<String>,
    config_manager_error_code: Option<u32>,
    #[serde(rename = "DeviceID")]
    device_id: Option<String>,
}

fn devices() -> Result<Vec<ProblemDevice>> {
    let rows: Vec<PnpEntity> = query_in(
        "ROOT\\CIMV2",
        "SELECT Name, PNPClass, ConfigManagerErrorCode, DeviceID FROM Win32_PnPEntity WHERE ConfigManagerErrorCode <> 0",
    )?;
    Ok(worth_showing(
        rows.into_iter()
            .map(|r| ProblemDevice {
                name: r.name.unwrap_or_else(|| "Unknown device".into()),
                class: r.pnp_class.unwrap_or_default(),
                code: r.config_manager_error_code.unwrap_or(0),
                device_id: r.device_id.unwrap_or_default(),
            })
            .collect(),
    ))
}

const THIRTY_DAYS_MS: u64 = 30 * 86_400_000;

fn memory() -> Result<Memory> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure's length field is set as the call requires.
    unsafe { GlobalMemoryStatusEx(&mut m)? };
    // The memory test's result is logged at the next start after it runs.
    let last_test = super::eventlog::query(
        "System",
        "*[System[Provider[@Name='Microsoft-Windows-MemoryDiagnostics-Results'] and (EventID=1201 or EventID=1202)]]",
        1,
    )
    .ok()
    .and_then(|events| events.into_iter().next())
    .map(|xml| {
        let (id, when) = pctools_core::boot::header(&xml);
        MemoryTest { when, errors: id == 1202 }
    });
    // WHEA event 47: a memory error the hardware corrected.
    let corrected = super::eventlog::query(
        "System",
        &format!(
            "*[System[Provider[@Name='Microsoft-Windows-WHEA-Logger'] and EventID=47 and TimeCreated[timediff(@SystemTime) <= {THIRTY_DAYS_MS}]]]"
        ),
        500,
    )
    .unwrap_or_default();
    Ok(Memory {
        total: m.ullTotalPhys,
        available: m.ullAvailPhys,
        commit_used: m.ullTotalPageFile.saturating_sub(m.ullAvailPageFile),
        commit_limit: m.ullTotalPageFile,
        last_test,
        last_corrected: corrected.first().and_then(|x| pctools_core::boot::header(x).1),
        corrected: corrected.len(),
    })
}

fn exclusions() -> Result<Exclusions> {
    let hklm = reg::hklm();
    let names = |path: &str| -> Result<Vec<String>> {
        match hklm.open_subkey(path) {
            Ok(key) => Ok(key.enum_values().filter_map(|v| v.ok()).map(|(name, _)| name).collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => anyhow::bail!("reading them needs administrator rights"),
            Err(e) => Err(e.into()),
        }
    };
    let mut e = Exclusions::default();
    // Defender's own list, and the one set by group policy.
    for root in [
        r"SOFTWARE\Microsoft\Windows Defender\Exclusions",
        r"SOFTWARE\Policies\Microsoft\Windows Defender\Exclusions",
    ] {
        e.paths.extend(names(&format!(r"{root}\Paths"))?);
        e.extensions.extend(names(&format!(r"{root}\Extensions"))?);
        e.processes.extend(names(&format!(r"{root}\Processes"))?);
    }
    for list in [&mut e.paths, &mut e.extensions, &mut e.processes] {
        list.sort_by_key(|s| s.to_ascii_lowercase());
        list.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    }
    Ok(e)
}
