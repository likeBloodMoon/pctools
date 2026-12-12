//! Crashes, from what Windows already records: the event log, crash dumps
//! and its own reliability records. Pure parsing and reasoning; reading
//! the files and logs is in pctools-win.
//!
//! A driver named here is a lead, not proof: a crash shows where things
//! went wrong, which is often but not always where they were made wrong.

use chrono::{DateTime, Local};
use serde::Serialize;

// ------------------------------------------------------------ bug checks ---

/// A stop code's name and what it usually means. The high bit some codes
/// carry in the event log (0x1000007E) is the same code.
pub fn bugcheck(code: u32) -> (&'static str, &'static str) {
    let code = if code & 0x1000_0000 != 0 { code & 0xFFFF } else { code };
    match code {
        0x0A => (
            "IRQL_NOT_LESS_OR_EQUAL",
            "A driver touched memory it wasn't allowed to at that moment. Usually a driver.",
        ),
        0x19 => (
            "BAD_POOL_HEADER",
            "Kernel memory bookkeeping was damaged. Usually a driver, sometimes faulty memory.",
        ),
        0x1A => (
            "MEMORY_MANAGEMENT",
            "Windows' memory bookkeeping broke. Often faulty RAM, sometimes a driver.",
        ),
        0x1E => ("KMODE_EXCEPTION_NOT_HANDLED", "A driver hit an error it didn't handle."),
        0x3B => (
            "SYSTEM_SERVICE_EXCEPTION",
            "An error inside kernel code a program called. Often graphics or security software drivers.",
        ),
        0x50 => (
            "PAGE_FAULT_IN_NONPAGED_AREA",
            "Memory that should always be there wasn't. A driver, faulty RAM or a failing disk.",
        ),
        0x77 => (
            "KERNEL_STACK_INPAGE_ERROR",
            "Windows couldn't read its own data back from the disk. Check the disk and its cable.",
        ),
        0x7A => (
            "KERNEL_DATA_INPAGE_ERROR",
            "Windows couldn't read data back from the disk into memory. Check the disk, its cable and RAM.",
        ),
        0x7E => ("SYSTEM_THREAD_EXCEPTION_NOT_HANDLED", "A driver hit an error it didn't handle."),
        0x7F => (
            "UNEXPECTED_KERNEL_MODE_TRAP",
            "The processor raised a fault the kernel couldn't handle. Hardware, overheating or overclocking, or a driver.",
        ),
        0x9F => (
            "DRIVER_POWER_STATE_FAILURE",
            "A driver didn't finish going to sleep or waking up in time.",
        ),
        0xA0 => (
            "INTERNAL_POWER_ERROR",
            "Sleep or hibernation failed. Often a driver or the firmware.",
        ),
        0xC2 => ("BAD_POOL_CALLER", "A driver misused kernel memory."),
        0xD1 => (
            "DRIVER_IRQL_NOT_LESS_OR_EQUAL",
            "A driver touched memory it wasn't allowed to. Network and storage drivers are common causes.",
        ),
        0xE2 => ("MANUALLY_INITIATED_CRASH", "Started on purpose, from the keyboard or a debugger."),
        0xEF => (
            "CRITICAL_PROCESS_DIED",
            "A process Windows can't run without stopped. Damaged system files or a failing disk are common causes.",
        ),
        0xF4 => (
            "CRITICAL_OBJECT_TERMINATION",
            "A process Windows can't run without stopped. Often the disk.",
        ),
        0x101 => (
            "CLOCK_WATCHDOG_TIMEOUT",
            "A processor core stopped answering. The processor, overclocking or firmware.",
        ),
        0x116 => (
            "VIDEO_TDR_FAILURE",
            "The graphics driver stopped responding and couldn't be restarted.",
        ),
        0x117 => ("VIDEO_TDR_TIMEOUT_DETECTED", "The graphics driver stopped responding."),
        0x119 => (
            "VIDEO_SCHEDULER_INTERNAL_ERROR",
            "The graphics scheduler found a fault. Usually the graphics driver.",
        ),
        0x124 => (
            "WHEA_UNCORRECTABLE_ERROR",
            "The hardware reported an error it couldn't correct: processor, memory, overheating, power or overclocking.",
        ),
        0x133 => (
            "DPC_WATCHDOG_VIOLATION",
            "A driver took far too long. Often a storage driver or SSD firmware.",
        ),
        0x139 => (
            "KERNEL_SECURITY_CHECK_FAILURE",
            "Kernel data was found damaged. A driver or faulty memory.",
        ),
        0x13A => ("KERNEL_MODE_HEAP_CORRUPTION", "A driver damaged kernel memory."),
        0x154 => (
            "UNEXPECTED_STORE_EXCEPTION",
            "Compressed memory couldn't be read back. The disk or memory.",
        ),
        0x1E0 => ("ILLEGAL_ATS_INITIALIZATION", "A device was set up wrongly. A driver or firmware."),
        0xC000_021A => (
            "STATUS_SYSTEM_PROCESS_TERMINATED",
            "A core Windows process stopped. Damaged system files are a common cause.",
        ),
        _ => ("", "Look this stop code up by its number."),
    }
}

/// Whether the code points at hardware more than at a driver.
pub fn hardware_code(code: u32) -> bool {
    let code = if code & 0x1000_0000 != 0 { code & 0xFFFF } else { code };
    matches!(code, 0x124 | 0x101 | 0x7F | 0x7A | 0x77 | 0x1A | 0x154)
}

// ------------------------------------------------------------ minidumps ---

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Module {
    pub name: String,
    pub base: u64,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DumpInfo {
    pub bugcheck: u32,
    pub params: [u64; 4],
    /// The module the processor was in when it stopped.
    pub stopped_in: Option<String>,
    /// Modules with return addresses on the crashing thread's stack, most
    /// first. Windows' kernel and HAL are left out; they are always there.
    pub on_stack: Vec<(String, u32)>,
    /// Modules a bug check parameter points into.
    pub in_params: Vec<String>,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    b.get(at..at + 8).map(|s| u64::from_le_bytes(s.try_into().unwrap()))
}

/// Reads a 64-bit kernel crash dump. Every size and offset in the file is
/// checked against its length, so a damaged dump gives an error, never a
/// panic. Full and kernel dumps have only the header, which is enough for
/// the stop code; small dumps (the default) also have the module list.
pub fn parse_dump(b: &[u8]) -> Result<DumpInfo, String> {
    if b.get(0..8) != Some(b"PAGEDU64") {
        return Err("not a 64-bit Windows crash dump".into());
    }
    let bugcheck = u32_at(b, 0x38).ok_or("too short")?;
    let mut params = [0u64; 4];
    for (i, p) in params.iter_mut().enumerate() {
        *p = u64_at(b, 0x40 + i * 8).ok_or("too short")?;
    }
    let mut info = DumpInfo {
        bugcheck,
        params,
        stopped_in: None,
        on_stack: Vec::new(),
        in_params: Vec::new(),
    };
    // DumpType 4 is a small ("triage") dump, with its header at 0x2000.
    if u32_at(b, 0xF98) != Some(4) {
        return Ok(info);
    }
    let t = |field: usize| u32_at(b, 0x2000 + field * 4).map(|v| v as usize);
    let (Some(context), Some(stack), Some(stack_size), Some(list), Some(count), Some(pool), Some(pool_size)) =
        (t(3), t(10), t(11), t(12), t(13), t(14), t(15))
    else {
        return Ok(info);
    };
    let modules = read_modules(b, list, count, pool, pool_size);
    let find = |addr: u64| {
        modules
            .iter()
            .find(|m| addr >= m.base && addr - m.base < m.size)
            .map(|m| m.name.clone())
    };

    // CONTEXT.Rip on x64 is at 0xF8.
    info.stopped_in = u64_at(b, context + 0xF8).and_then(find);
    for p in params {
        if let Some(m) = find(p)
            && !info.in_params.contains(&m)
        {
            info.in_params.push(m);
        }
    }
    let mut counts: Vec<(String, u32)> = Vec::new();
    let end = stack.saturating_add(stack_size).min(b.len());
    for at in (stack..end.saturating_sub(7)).step_by(8) {
        if let Some(m) = u64_at(b, at).and_then(find) {
            if is_core(&m) {
                continue;
            }
            match counts.iter_mut().find(|(n, _)| *n == m) {
                Some((_, c)) => *c += 1,
                None => counts.push((m, 1)),
            }
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    info.on_stack = counts;
    Ok(info)
}

/// Windows' kernel and hardware layer: on every crash's stack.
fn is_core(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "ntoskrnl.exe" | "ntkrnlmp.exe" | "ntkrnlpa.exe" | "hal.dll" | "ntkrla57.exe"
    )
}

/// The driver list. Each entry's size changed between Windows versions, so
/// the stride is the one under which every name lands in the string pool.
fn read_modules(b: &[u8], list: usize, count: usize, pool: usize, pool_size: usize) -> Vec<Module> {
    if count == 0 || count > 4096 {
        return Vec::new();
    }
    let in_pool = |o: usize| o >= pool && o < pool.saturating_add(pool_size);
    let Some(stride) = [0x90usize, 0xA0, 0xB0, 0xC0, 0x98, 0xA8, 0xB8]
        .into_iter()
        .find(|s| (0..count).all(|i| u32_at(b, list + i * s).is_some_and(|o| in_pool(o as usize))))
    else {
        return Vec::new();
    };
    (0..count)
        .filter_map(|i| {
            let e = list + i * stride;
            let name_at = u32_at(b, e)? as usize;
            let len = u32_at(b, name_at)? as usize;
            let raw = b.get(name_at + 4..name_at + 4 + len.min(512) * 2)?;
            let wide: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let path = String::from_utf16_lossy(&wide);
            Some(Module {
                name: path.rsplit('\\').next().unwrap_or(&path).to_string(),
                base: u64_at(b, e + 56)?,
                size: u64_at(b, e + 72)? & 0xFFFF_FFFF,
            })
        })
        .collect()
}

// ------------------------------------------------------------- timeline ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Kind {
    /// A stop error ("blue screen").
    BlueScreen,
    /// Windows restarted without shutting down and without a stop error:
    /// power loss, a hard freeze, or a crash too sudden to record.
    Unexpected,
    /// The power button was held down: the PC had frozen.
    Frozen,
    /// The hardware reported an error (corrected or not).
    Hardware,
    AppCrash,
    AppHang,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::BlueScreen => "Blue screen",
            Kind::Unexpected => "Unexpected restart",
            Kind::Frozen => "Froze; turned off with the power button",
            Kind::Hardware => "Hardware error",
            Kind::AppCrash => "App crashed",
            Kind::AppHang => "App stopped responding",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Crash {
    pub time: Option<DateTime<Local>>,
    pub kind: Kind,
    /// The stop code for a blue screen.
    pub code: Option<u32>,
    /// The app for app crashes and hangs; the component for hardware.
    pub subject: String,
    /// The module or driver it points at, if any.
    pub module: Option<String>,
    pub detail: String,
    pub dump: Option<String>,
}

/// Event 41 (Kernel-Power), from its event data in template order:
/// BugcheckCode (decimal), four parameters, SleepInProgress,
/// PowerButtonTimestamp, ...
pub fn from_kernel_power(time: Option<DateTime<Local>>, data: &[String]) -> Crash {
    let code = data
        .first()
        .and_then(|c| c.trim().parse::<u64>().ok())
        .filter(|c| *c != 0)
        .map(|c| c as u32);
    let held = data.get(6).and_then(|t| t.trim().parse::<u64>().ok()).is_some_and(|t| t != 0);
    let sleeping = data.get(5).and_then(|s| s.trim().parse::<u32>().ok()).is_some_and(|s| s != 0);
    let (kind, detail) = match (code, held) {
        (Some(c), _) => (Kind::BlueScreen, bugcheck(c).1.to_string()),
        (None, true) => (
            Kind::Frozen,
            "The PC stopped responding and was turned off with the power button.".to_string(),
        ),
        (None, false) if sleeping => (
            Kind::Unexpected,
            "It lost power or crashed while going to sleep or waking up.".to_string(),
        ),
        (None, false) => (
            Kind::Unexpected,
            "It lost power, froze hard, or crashed too suddenly to record why.".to_string(),
        ),
    };
    Crash {
        time,
        kind,
        code,
        subject: String::new(),
        module: None,
        detail,
        dump: None,
    }
}

/// Event 1001 (BugCheck / WER-SystemErrorReporting): "0x0000001a (0x...,
/// ...)" then the dump file path.
pub fn from_bugcheck_event(time: Option<DateTime<Local>>, data: &[String]) -> Option<Crash> {
    let first = data.first()?;
    let hex = first.trim().strip_prefix("0x").unwrap_or(first).split([' ', '(']).next()?;
    let code = u32::from_str_radix(hex, 16).ok()?;
    let dump = data.get(1).map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
    Some(Crash {
        time,
        kind: Kind::BlueScreen,
        code: Some(code),
        subject: String::new(),
        module: None,
        detail: bugcheck(code).1.to_string(),
        dump,
    })
}

/// Event 1000 (Application Error): app, version, timestamp, faulting
/// module, its version, its timestamp, exception code, ...
pub fn from_app_error(time: Option<DateTime<Local>>, data: &[String]) -> Option<Crash> {
    let app = data.first()?.trim().to_string();
    let module = data
        .get(3)
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case(&app));
    let exception = data.get(6).map(|e| e.trim().to_string()).unwrap_or_default();
    Some(Crash {
        time,
        kind: Kind::AppCrash,
        detail: if exception.is_empty() {
            String::new()
        } else {
            format!("Exception {exception}")
        },
        subject: app,
        module,
        code: None,
        dump: None,
    })
}

/// Event 1002 (Application Hang): app, version, ...
pub fn from_app_hang(time: Option<DateTime<Local>>, data: &[String]) -> Option<Crash> {
    Some(Crash {
        time,
        kind: Kind::AppHang,
        subject: data.first()?.trim().to_string(),
        module: None,
        detail: String::new(),
        code: None,
        dump: None,
    })
}

/// Where a crash points, with how sure that is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Confidence {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Lead {
    pub confidence: Confidence,
    pub title: String,
    pub detail: String,
}

/// What the crashes together point at, most certain first. `third_party`
/// says whether a module is not Windows' own (checked on the file).
pub fn leads(crashes: &[Crash], dumps: &[DumpInfo], third_party: &dyn Fn(&str) -> bool) -> Vec<Lead> {
    let mut out = Vec::new();
    let blue: Vec<&Crash> = crashes.iter().filter(|c| c.kind == Kind::BlueScreen).collect();

    // The same driver in several dumps is the strongest sign there is.
    let mut suspects: Vec<(String, usize)> = Vec::new();
    for d in dumps {
        let mut named: Vec<&String> = d.stopped_in.iter().chain(&d.in_params).collect();
        named.extend(d.on_stack.iter().take(3).map(|(m, _)| m));
        named.sort();
        named.dedup();
        for m in named.into_iter().filter(|m| third_party(m)) {
            match suspects.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(m)) {
                Some((_, c)) => *c += 1,
                None => suspects.push((m.clone(), 1)),
            }
        }
    }
    suspects.sort_by_key(|s| std::cmp::Reverse(s.1));
    if let Some((m, n)) = suspects.first() {
        let total = dumps.len();
        let confidence = if *n >= 2 && *n * 2 > total {
            Confidence::High
        } else if *n >= 2 {
            Confidence::Medium
        } else {
            Confidence::Low
        };
        out.push(Lead {
            confidence,
            title: format!("{m} appears in {n} of {total} crash dumps"),
            detail: format!(
                "{m} is not part of Windows. Update it from its maker (or the PC maker's support page); if crashes started after installing it, roll it back."
            ),
        });
    }

    let hardware_codes = blue.iter().filter(|c| c.code.is_some_and(hardware_code)).count();
    let whea = crashes.iter().filter(|c| c.kind == Kind::Hardware).count();
    let mut codes: Vec<u32> = blue.iter().filter_map(|c| c.code).collect();
    codes.sort();
    codes.dedup();
    if whea > 0 || hardware_codes > 0 || (codes.len() >= 3 && suspects.is_empty()) {
        let confidence = if whea >= 5 || hardware_codes >= 2 {
            Confidence::Medium
        } else {
            Confidence::Low
        };
        let mut why = Vec::new();
        if whea > 0 {
            why.push(format!("{} reported by the hardware", crate::format::count(whea as u64, "error")));
        }
        if hardware_codes > 0 {
            why.push(format!(
                "{} with stop codes that usually mean hardware",
                crate::format::count(hardware_codes as u64, "crash")
            ));
        }
        if codes.len() >= 3 {
            why.push(format!("{} different stop codes with no driver in common", codes.len()));
        }
        out.push(Lead {
            confidence,
            title: "This may be hardware".into(),
            detail: format!(
                "{}. Undo any overclocking, check temperatures, test the memory (Windows Memory Diagnostic, or a longer test overnight), and make sure the BIOS is up to date.",
                why.join("; ")
            ),
        });
    }

    let frozen = crashes.iter().filter(|c| c.kind == Kind::Frozen).count();
    let sudden = crashes.iter().filter(|c| c.kind == Kind::Unexpected).count();
    if frozen > 0 {
        out.push(Lead {
            confidence: Confidence::Low,
            title: format!(
                "The PC froze {} and had to be turned off",
                crate::format::times(frozen as u64)
            ),
            detail: "A freeze leaves no crash record. Look at the hardware errors and disk health; a graphics or storage driver is the other usual cause.".into(),
        });
    }
    if sudden >= 2 {
        out.push(Lead {
            confidence: Confidence::Low,
            title: format!("{sudden} restarts with no record of why"),
            detail: "Usually power: a loose cable, a failing power supply or battery, or overheating that trips the protection.".into(),
        });
    }
    out
}

/// Everything the Crashes page shows.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CrashReport {
    pub days: u32,
    /// Newest first.
    pub crashes: Vec<Crash>,
    /// Crash dumps read: file name and what it says.
    pub dumps: Vec<(String, DumpInfo)>,
    pub leads: Vec<Lead>,
    /// Windows' own stability index, 1 (worst) to 10, if it keeps one.
    pub stability: Option<f64>,
    /// What could not be read, in words.
    pub notes: Vec<String>,
}

/// A crash record as far as telling repeats apart goes: when it was
/// logged, the stop code it names, and whether it is a Kernel-Power 41.
#[derive(Debug, Clone, Copy)]
pub struct Logged {
    pub time: Option<DateTime<Local>>,
    pub code: Option<u32>,
    pub shutdown: bool,
}

/// How long after its 41 a blue screen's 1001 can be logged. Both are
/// written during the start after it: the 41 in the kernel phase, as
/// Windows comes up, the 1001 once the crash dump has been saved (it names
/// the dump).
const SAME_START_MINUTES: i64 = 15;

/// One blue screen is logged twice at the next start: as Kernel-Power 41
/// with its stop code, and as a 1001 (BugCheck or
/// WER-SystemErrorReporting) that also names the dump. Returns, for each
/// record, whether it is a 41 that repeats a 1001 and must not count again.
/// Each 1001 takes at most one 41: the latest one logged before it with
/// the same stop code, at most 15 minutes before. A 41 logged after the
/// 1001 belongs to a later start, and a 41 without a stop code (power
/// lost, a hard freeze) is its own event; neither is ever a repeat.
/// Health and Diagnose both count through this.
pub fn repeats(records: &[Logged]) -> Vec<bool> {
    let mut repeat = vec![false; records.len()];
    for report in records.iter().filter(|r| !r.shutdown && r.code.is_some()) {
        let Some(at) = report.time else { continue };
        let nearest = records
            .iter()
            .enumerate()
            .filter(|(i, r)| r.shutdown && !repeat[*i] && r.code == report.code)
            .filter_map(|(i, r)| Some((i, (at - r.time?).num_seconds())))
            .filter(|(_, before)| (0..=SAME_START_MINUTES * 60).contains(before))
            .min_by_key(|(_, apart)| *apart);
        if let Some((i, _)) = nearest {
            repeat[i] = true;
        }
    }
    repeat
}

/// Apps that crashed or hung most, with how often: (app, crashes, hangs,
/// module most often named).
pub fn worst_apps(crashes: &[Crash]) -> Vec<(String, u32, u32, Option<String>)> {
    let mut out: Vec<(String, u32, u32, Vec<String>)> = Vec::new();
    for c in crashes.iter().filter(|c| matches!(c.kind, Kind::AppCrash | Kind::AppHang)) {
        let i = match out.iter().position(|(a, ..)| a.eq_ignore_ascii_case(&c.subject)) {
            Some(i) => i,
            None => {
                out.push((c.subject.clone(), 0, 0, Vec::new()));
                out.len() - 1
            }
        };
        if c.kind == Kind::AppCrash {
            out[i].1 += 1;
        } else {
            out[i].2 += 1;
        }
        if let Some(m) = &c.module {
            out[i].3.push(m.clone());
        }
    }
    let mut out: Vec<_> = out
        .into_iter()
        .map(|(a, c, h, mods)| {
            let top = mods.iter().max_by_key(|m| mods.iter().filter(|x| x == m).count()).cloned();
            (a, c, h, top)
        })
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.1 + a.2));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn stop_codes() {
        assert_eq!(bugcheck(0x124).0, "WHEA_UNCORRECTABLE_ERROR");
        assert_eq!(bugcheck(0x1000007E).0, "SYSTEM_THREAD_EXCEPTION_NOT_HANDLED");
        assert_eq!(bugcheck(0xDEAD).0, "");
        assert!(hardware_code(0x124) && hardware_code(0x10000101) && !hardware_code(0xD1));
    }

    #[test]
    fn kernel_power_41_reads_what_happened() {
        let blue = from_kernel_power(None, &s(&["209", "0", "2", "0", "0", "0", "0"]));
        assert_eq!((blue.kind, blue.code), (Kind::BlueScreen, Some(0xD1)));
        let held = from_kernel_power(None, &s(&["0", "0", "0", "0", "0", "0", "133789012345678901"]));
        assert_eq!(held.kind, Kind::Frozen);
        let sleep = from_kernel_power(None, &s(&["0", "0", "0", "0", "0", "1", "0"]));
        assert!(sleep.kind == Kind::Unexpected && sleep.detail.contains("sleep"));
        assert_eq!(from_kernel_power(None, &[]).kind, Kind::Unexpected);
    }

    #[test]
    fn bugcheck_and_app_events() {
        let b = from_bugcheck_event(
            None,
            &s(&["0x0000001a (0x0000000000041792, 0xffff, 0x10, 0x0)", r"C:\Windows\MEMORY.DMP", "id"]),
        )
        .unwrap();
        assert_eq!(b.code, Some(0x1A));
        assert_eq!(b.dump.as_deref(), Some(r"C:\Windows\MEMORY.DMP"));
        assert!(from_bugcheck_event(None, &s(&["garbage"])).is_none());
        let a = from_app_error(None, &s(&["game.exe", "1.0", "x", "nvwgf2umx.dll", "31.0", "y", "0xc0000005"])).unwrap();
        assert_eq!((a.subject.as_str(), a.module.as_deref()), ("game.exe", Some("nvwgf2umx.dll")));
        let same = from_app_error(None, &s(&["app.exe", "1", "x", "app.exe"])).unwrap();
        assert_eq!(same.module, None, "a crash in the app itself names no other module");
    }

    /// A small synthetic dump: header, triage header, two drivers, a
    /// context and a stack that point into the third-party one.
    fn dump() -> Vec<u8> {
        let mut b = vec![0u8; 0x4000];
        b[0..8].copy_from_slice(b"PAGEDU64");
        b[0x38..0x3C].copy_from_slice(&0xD1u32.to_le_bytes());
        b[0x58..0x60].copy_from_slice(&0xFFFF_8000_0010_0050u64.to_le_bytes()); // param 4 in net.sys
        b[0xF98..0xF9C].copy_from_slice(&4u32.to_le_bytes());
        let put = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        let (context, stack, list, pool) = (0x2100usize, 0x2800usize, 0x3000usize, 0x3400usize);
        put(&mut b, 0x2000 + 3 * 4, context as u32);
        put(&mut b, 0x2000 + 10 * 4, stack as u32);
        put(&mut b, 0x2000 + 11 * 4, 0x40);
        put(&mut b, 0x2000 + 12 * 4, list as u32);
        put(&mut b, 0x2000 + 13 * 4, 2);
        put(&mut b, 0x2000 + 14 * 4, pool as u32);
        put(&mut b, 0x2000 + 15 * 4, 0x100);
        let mut name_at = pool;
        for (i, (name, base)) in [
            (r"\SystemRoot\system32\ntoskrnl.exe", 0xFFFF_8000_0000_0000u64),
            (r"\SystemRoot\System32\drivers\net.sys", 0xFFFF_8000_0010_0000),
        ]
        .iter()
        .enumerate()
        {
            let e = list + i * 0x90;
            put(&mut b, e, name_at as u32);
            b[e + 56..e + 64].copy_from_slice(&base.to_le_bytes());
            b[e + 72..e + 80].copy_from_slice(&0x10_0000u64.to_le_bytes());
            let wide: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            put(&mut b, name_at, name.len() as u32);
            b[name_at + 4..name_at + 4 + wide.len()].copy_from_slice(&wide);
            name_at += 4 + wide.len() + 4;
        }
        b[context + 0xF8..context + 0x100].copy_from_slice(&0xFFFF_8000_0010_0123u64.to_le_bytes());
        for (k, addr) in [0xFFFF_8000_0000_1000u64, 0xFFFF_8000_0010_0200, 0xFFFF_8000_0010_0300, 7]
            .iter()
            .enumerate()
        {
            b[stack + k * 8..stack + k * 8 + 8].copy_from_slice(&addr.to_le_bytes());
        }
        b
    }

    #[test]
    fn small_dump_names_the_driver() {
        let d = parse_dump(&dump()).unwrap();
        assert_eq!(d.bugcheck, 0xD1);
        assert_eq!(d.stopped_in.as_deref(), Some("net.sys"));
        assert_eq!(d.in_params, vec!["net.sys".to_string()]);
        assert_eq!(d.on_stack, vec![("net.sys".to_string(), 2)], "the kernel is left out");
    }

    /// Point PCTOOLS_TEST_DUMP at a real small dump to check it.
    #[test]
    fn a_real_dump_if_given() {
        let Ok(path) = std::env::var("PCTOOLS_TEST_DUMP") else { return };
        let d = parse_dump(&std::fs::read(path).unwrap()).unwrap();
        println!(
            "{:#x} {} stopped in {:?}, params {:?}, stack {:?}",
            d.bugcheck,
            bugcheck(d.bugcheck).0,
            d.stopped_in,
            d.in_params,
            d.on_stack
        );
        assert!(d.stopped_in.is_some());
    }

    #[test]
    fn damaged_dumps_never_panic() {
        assert!(parse_dump(b"MDMP").is_err());
        let full = dump();
        for cut in [8, 0x40, 0x100, 0x2010, 0x3010, 0x3410, 0x3FFF] {
            let _ = parse_dump(&full[..cut]);
        }
        let mut bad = full.clone();
        bad[0x2000 + 13 * 4..0x2000 + 14 * 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_dump(&bad).unwrap().stopped_in.is_none());
    }

    #[test]
    fn leads_from_repeated_drivers_and_hardware() {
        let d = parse_dump(&dump()).unwrap();
        let third = |m: &str| m == "net.sys";
        let crashes = vec![from_kernel_power(None, &s(&["209"])), from_kernel_power(None, &s(&["209"]))];
        let l = leads(&crashes, &[d.clone(), d.clone()], &third);
        assert_eq!(l[0].confidence, Confidence::High);
        assert!(l[0].title.starts_with("net.sys appears in 2 of 2"));

        let hw = vec![
            Crash {
                time: None,
                kind: Kind::Hardware,
                code: None,
                subject: "PCI Express".into(),
                module: None,
                detail: String::new(),
                dump: None
            };
            6
        ];
        let l = leads(&hw, &[], &third);
        assert_eq!(l[0].title, "This may be hardware");
        assert_eq!(l[0].confidence, Confidence::Medium);
        assert!(leads(&[], &[], &third).is_empty(), "no crashes, no leads");
    }

    fn logged(minutes: i64, code: Option<u32>, shutdown: bool) -> Logged {
        logged_at(minutes * 60, code, shutdown)
    }

    fn logged_at(seconds: i64, code: Option<u32>, shutdown: bool) -> Logged {
        let t = Local::now() - chrono::Duration::hours(3);
        Logged {
            time: Some(t + chrono::Duration::seconds(seconds)),
            code,
            shutdown,
        }
    }

    #[test]
    fn a_report_pairs_only_with_a_41_logged_before_it() {
        // A boot loop: a blue screen with a dump (41 at 0, 1001 at 5), then
        // another with the same code and no dump (41 at 6). The 1001 takes
        // the 41 before it, so the second crash keeps its own time.
        let r = repeats(&[
            logged(6, Some(0xD1), true),
            logged(5, Some(0xD1), false),
            logged(0, Some(0xD1), true),
        ]);
        assert_eq!(r, [false, false, true]);
        // A 41 a minute after the 1001 is a later start.
        assert_eq!(
            repeats(&[logged(1, Some(0xD1), true), logged(0, Some(0xD1), false)]),
            [false, false]
        );
        // Logged in the same second still pairs.
        assert_eq!(repeats(&[logged(0, Some(0xD1), true), logged(0, Some(0xD1), false)]), [true, false]);
    }

    #[test]
    fn the_window_is_fifteen_minutes_exactly() {
        let at = |report_after: i64| repeats(&[logged_at(0, Some(0xD1), true), logged_at(report_after, Some(0xD1), false)]);
        assert_eq!(at(15 * 60), [true, false]);
        assert_eq!(at(15 * 60 + 1), [false, false]);
        assert_eq!(at(15 * 60 - 1), [true, false]);
    }

    #[test]
    fn a_blue_screen_logged_twice_counts_once_in_either_order() {
        // The 41 first, as Windows comes up, then the 1001.
        assert_eq!(repeats(&[logged(0, Some(0xD1), true), logged(2, Some(0xD1), false)]), [true, false]);
        // Newest first, as the readers sort them.
        assert_eq!(repeats(&[logged(2, Some(0xD1), false), logged(0, Some(0xD1), true)]), [false, true]);
    }

    #[test]
    fn a_power_loss_after_a_blue_screen_still_counts() {
        let r = repeats(&[logged(0, Some(0xD1), true), logged(2, Some(0xD1), false), logged(10, None, true)]);
        assert_eq!(r.iter().filter(|x| !**x).count(), 2);
        assert!(!r[2], "a 41 without a stop code is never a repeat");
    }

    #[test]
    fn two_blue_screens_close_together_count_twice() {
        let both = [
            logged(0, Some(0x3B), true),
            logged(1, Some(0x3B), false),
            logged(6, Some(0x3B), true),
            logged(7, Some(0x3B), false),
        ];
        assert_eq!(repeats(&both).iter().filter(|x| !**x).count(), 2);
        // The second dump wasn't written: its 41 is the only record of it.
        let one_dump = [
            logged(0, Some(0x3B), true),
            logged(1, Some(0x3B), false),
            logged(6, Some(0x3B), true),
        ];
        assert_eq!(repeats(&one_dump), [true, false, false]);
    }

    #[test]
    fn records_that_dont_belong_together_both_count() {
        // A 41 on its own, a different stop code, and one a day apart.
        assert_eq!(repeats(&[logged(0, None, true)]), [false]);
        assert_eq!(
            repeats(&[logged(0, Some(0xD1), true), logged(2, Some(0x50), false)]),
            [false, false]
        );
        assert_eq!(
            repeats(&[logged(0, Some(0xD1), true), logged(24 * 60, Some(0xD1), false)]),
            [false, false]
        );
        // The parsers give these codes from the events' own data.
        assert_eq!(from_kernel_power(None, &s(&["209"])).code, Some(0xD1));
        assert_eq!(from_kernel_power(None, &s(&["0"])).code, None);
    }

    #[test]
    fn worst_apps_counts() {
        let c = |kind, app: &str, m: Option<&str>| Crash {
            time: None,
            kind,
            code: None,
            subject: app.into(),
            module: m.map(Into::into),
            detail: String::new(),
            dump: None,
        };
        let w = worst_apps(&[
            c(Kind::AppCrash, "game.exe", Some("gpu.dll")),
            c(Kind::AppCrash, "Game.exe", Some("gpu.dll")),
            c(Kind::AppHang, "game.exe", None),
            c(Kind::AppCrash, "other.exe", None),
        ]);
        assert_eq!(w[0], ("game.exe".to_string(), 2, 1, Some("gpu.dll".to_string())));
        assert_eq!(w.len(), 2);
    }
}
