//! Windows and hardware checks: each part read on its own, in parallel.
//! Nothing here writes.

use anyhow::{Context, Result};
use chrono::Local;
use serde::Deserialize;

use pctools_core::checks::backup::Backup;
use pctools_core::checks::defender::Exclusions;
use pctools_core::checks::devices::{ProblemDevice, worth_showing};
use pctools_core::checks::firmware::{FirmwareAge, Raw};
use pctools_core::checks::secureboot::{DB_NAMES, Firmware, KEK_NAMES, SecureBootCerts, Servicing, names_in};
use pctools_core::checks::support::{Support, WindowsVersion};
use pctools_core::checks::win11::{Win11, newest_key, reasons};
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
        let backup = s.spawn(|| text(backup()));
        let firmware_age = s.spawn(|| text(firmware_age()));
        let win11 = s.spawn(|| on_windows_10().then(|| text(win11())));
        PcChecks {
            support: join(support),
            secure_boot: join(secure_boot),
            activation: join(activation),
            devices: join(devices),
            memory: join(memory),
            exclusions: join(exclusions),
            backup: join(backup),
            firmware: join(firmware_age),
            win11: win11.join().unwrap_or_else(|_| Some(Err("the check crashed".into()))),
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

fn firmware_age() -> Result<FirmwareAge> {
    let hklm = reg::hklm();
    let read = |name: &str| reg::string(&hklm, r"HARDWARE\DESCRIPTION\System\BIOS", name).unwrap_or_default();
    let raw = Raw {
        version: read("BIOSVersion"),
        date: read("BIOSReleaseDate"),
        system: (read("SystemManufacturer"), read("SystemProductName")),
        board: (read("BaseBoardManufacturer"), read("BaseBoardProduct")),
    };
    anyhow::ensure!(
        !raw.version.is_empty() || !raw.date.is_empty(),
        "Windows has no record of the firmware"
    );
    Ok(FirmwareAge::new(raw, Local::now().date_naive()))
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

fn on_windows_10() -> bool {
    let hklm = reg::hklm();
    let build: u32 = reg::string(&hklm, CURRENT, "CurrentBuildNumber")
        .and_then(|b| b.trim().parse().ok())
        .unwrap_or(0);
    let server = reg::string(&hklm, CURRENT, "EditionID").is_some_and(|e| e.starts_with("Server"));
    build > 0 && build < 22000 && !server
}

fn known_folder(id: &windows::core::GUID) -> Option<String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: the returned string is copied, then freed with the allocator
    // the documentation names.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        path
    }
}

pub(crate) fn backup() -> Result<Backup> {
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Pictures};
    let hklm = reg::hklm();
    const SR: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore";
    let system_restore = if reg::dword(&hklm, SR, "DisableSR") == Some(1) {
        Some(false)
    } else {
        reg::dword(&hklm, SR, "RPSessionInterval").map(|v| v >= 1)
    };
    let points = super::restore::restore_points().ok();
    let file_history = std::env::var_os("LOCALAPPDATA")
        .map(|d| {
            std::path::PathBuf::from(d)
                .join(r"Microsoft\Windows\FileHistory\Configuration\Config1.xml")
                .is_file()
        })
        .unwrap_or(false);
    let roots: Vec<String> = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .filter(|r| !r.is_empty())
        .map(|r| r.to_lowercase())
        .collect();
    let synced = [
        ("Desktop", &FOLDERID_Desktop),
        ("Documents", &FOLDERID_Documents),
        ("Pictures", &FOLDERID_Pictures),
    ]
    .iter()
    .filter_map(|(name, id)| {
        let path = known_folder(id)?.to_lowercase();
        Some((name.to_string(), roots.iter().any(|r| path.starts_with(r.as_str()))))
    })
    .collect();
    Ok(Backup {
        system_restore,
        restore_points: points.as_ref().map(Vec::len),
        newest_point: points.as_ref().and_then(|p| p.iter().filter_map(|p| p.created).max()),
        file_history,
        synced,
        recovery_keys: recovery_keys(),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Encryptable {
    drive_letter: Option<String>,
    protection_status: Option<u32>,
}

/// Each BitLocker-protected drive and whether it has a recovery password.
/// Both need administrator rights; without them the list is empty.
fn recovery_keys() -> Vec<(String, Option<bool>)> {
    let Ok(volumes) = query_in::<Encryptable>(
        "ROOT\\CIMV2\\Security\\MicrosoftVolumeEncryption",
        "SELECT DriveLetter, ProtectionStatus FROM Win32_EncryptableVolume",
    ) else {
        return Vec::new();
    };
    volumes
        .into_iter()
        .filter(|v| v.protection_status == Some(1))
        .filter_map(|v| v.drive_letter)
        .map(|drive| {
            // The protector types are enum names, the same in every language.
            let script = format!("(Get-BitLockerVolume -MountPoint '{drive}').KeyProtector | ForEach-Object {{ $_.KeyProtectorType }}");
            let has = crate::process::run_hidden(
                "powershell.exe",
                &["-NoProfile", "-NonInteractive", "-Command", &script],
                std::time::Duration::from_secs(30),
            )
            .ok()
            .filter(|o| o.code == Some(0))
            .map(|o| o.stdout.lines().any(|l| l.trim() == "RecoveryPassword"));
            (drive, has)
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Tpm {
    spec_version: Option<String>,
}

/// Windows 11 readiness. Public to the crate so a live test can read it on
/// any Windows, not only on Windows 10.
pub(crate) fn win11() -> Result<Win11> {
    use windows::Win32::System::SystemInformation::{
        FIRMWARE_TYPE, FirmwareTypeUefi, GetFirmwareType, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    let hklm = reg::hklm();
    const APPRAISER: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\TargetVersionUpgradeExperienceIndicators";
    let appraiser = hklm.open_subkey(APPRAISER).ok().and_then(|root| {
        let keys: Vec<String> = root.enum_keys().filter_map(|k| k.ok()).collect();
        let key = newest_key(keys.iter().map(String::as_str))?.to_string();
        let verdict = reg::string(&hklm, &format!(r"{APPRAISER}\{key}"), "UpgEx")?;
        let why = reg::string(&hklm, &format!(r"{APPRAISER}\{key}"), "RedReason").unwrap_or_default();
        Some((key, verdict, reasons(&why)))
    });
    let tpm = query_in::<Tpm>("ROOT\\CIMV2\\Security\\MicrosoftTpm", "SELECT SpecVersion FROM Win32_Tpm")
        .ok()
        .and_then(|t| t.into_iter().next())
        .and_then(|t| t.spec_version);
    let mut firmware = FIRMWARE_TYPE::default();
    // SAFETY: a plain call filling one value.
    let uefi = unsafe { GetFirmwareType(&mut firmware) }.ok().map(|_| firmware == FirmwareTypeUefi);
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure's length field is set as the call requires.
    let memory = unsafe { GlobalMemoryStatusEx(&mut m) }.map(|_| m.ullTotalPhys).unwrap_or(0);
    Ok(Win11 {
        appraiser,
        tpm,
        uefi,
        secure_boot: reg::dword(&hklm, r"SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled").map(|v| v == 1),
        memory,
        system_drive: drive_size(&format!("{}\\", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()))).unwrap_or(0),
    })
}

fn drive_size(root: &str) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut total = 0u64;
    // SAFETY: one out-parameter, valid for the call.
    unsafe { GetDiskFreeSpaceExW(&windows::core::HSTRING::from(root), None, Some(&mut total), None) }.ok()?;
    Some(total)
}

#[cfg(test)]
mod tests {
    // Live: these read this PC, whatever its Windows version.
    #[test]
    fn firmware_reads() {
        let f = super::firmware_age().unwrap();
        println!("{f:#?}\n{}", f.sentence());
        assert!(!f.version.is_empty() && f.released.is_some());
    }

    #[test]
    fn win11_and_backup_read_on_any_windows() {
        let w = super::win11().unwrap();
        println!("{w:#?}\n{}", w.sentence());
        assert!(w.memory > 1 << 30);
        assert!(w.system_drive > 10 << 30);
        assert!(w.uefi.is_some());
        let b = super::backup().unwrap();
        println!("{b:#?}");
        for (part, ready, text) in b.lines() {
            println!("{part}: {ready:?} {text}");
        }
    }
}
