//! The latency and throttling check: how late a high-priority thread
//! wakes from a 1 ms timer, and each processor's time in drivers, speed
//! and speed limit from Windows' performance counters, once a second.
//! It only reads. The measuring thread's priority is put back afterwards.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use pctools_core::checks::Memory;
use pctools_core::latency::{
    self, Cpu, CpuReading, FIRMWARE_DAYS, FirmwareLimits, LatencyProgress, LatencyReport, Lateness, PERIOD, Plan, Power, Sample, Second,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree, WAIT_OBJECT_0};
use windows::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT, PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER,
    PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue,
    PdhOpenQueryW,
};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, PowerGetActiveScheme, PowerReadACValueIndex, PowerReadDCValueIndex, PowerReadFriendlyName, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemServices::{
    GUID_MAX_POWER_SAVINGS, GUID_MIN_POWER_SAVINGS, GUID_PROCESSOR_SETTINGS_SUBGROUP, GUID_PROCESSOR_THROTTLE_MAXIMUM,
    GUID_PROCESSOR_THROTTLE_MINIMUM, GUID_TYPICAL_POWER_SAVINGS,
};
use windows::Win32::System::Threading::{
    ALL_PROCESSOR_GROUPS, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, GetActiveProcessorCount, GetCurrentThread,
    GetThreadPriority, SetThreadInformation, SetThreadPriority, SetWaitableTimer, THREAD_POWER_THROTTLING_CURRENT_VERSION,
    THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE, THREAD_PRIORITY, THREAD_PRIORITY_TIME_CRITICAL,
    TIMER_ALL_ACCESS, ThreadPowerThrottling, WaitForSingleObject,
};
use windows::Win32::System::WindowsProgramming::THREAD_PRIORITY_ERROR_RETURN;
use windows::core::{GUID, HSTRING, Owned, PCWSTR};

/// pdh.h's PDH_FMT_NOCAP100, which the windows crate doesn't carry:
/// without it, a processor boosting past its rated speed reads 100%.
const PDH_FMT_NOCAP100: u32 = 0x0000_8000;

const FORMAT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | PDH_FMT_NOCAP100);

/// Event 37 comes once per processor, so a busy week on a big processor
/// can bring many; more than this is read as "at least".
const FIRMWARE_MAX_EVENTS: usize = 1000;

/// A timer that hasn't fired after this long is broken, not late.
const TIMER_GIVE_UP_MS: u32 = 5000;

pub(crate) fn measure(secs: u32, progress: &LatencyProgress) -> Result<LatencyReport, String> {
    let length = Duration::from_secs(u64::from(secs.max(1)));
    if let Ok(mut s) = progress.seconds.lock() {
        s.reserve(secs as usize + 1);
    }
    let (tx, rx) = mpsc::channel();
    // The counters thread starts the clock once its first reading is in,
    // so both threads' seconds line up.
    let (counters, wakes) = std::thread::scope(|s| {
        let counters = s.spawn(move || sample_counters(length, progress, tx));
        let wakes = s.spawn(move || match rx.recv() {
            Ok(start) => wake_ups(start, length, progress),
            Err(_) => Err("the measurement didn't start".to_string()),
        });
        (counters.join(), wakes.join())
    });
    let (start, seconds) = counters.map_err(|_| "the counters stopped unexpectedly".to_string())?;
    let wakes = wakes.unwrap_or_else(|_| Err("the timer thread stopped unexpectedly".to_string()));
    let measured = start.elapsed();
    let measured_ms = u64::try_from(measured.as_millis()).unwrap_or(u64::MAX);
    let mut r = LatencyReport {
        planned_secs: secs,
        measured_ms,
        // A Stop pressed after the last second changed nothing.
        stopped: progress.cancelled() && measured < length,
        ..Default::default()
    };
    if let (Err(w), Err(c)) = (&wakes, &seconds) {
        return Err(format!("nothing could be measured: {w}; {c}"));
    }
    match wakes {
        Ok((samples, notes)) => {
            r.lateness = Lateness::from_samples(&samples, measured_ms);
            r.notes.extend(notes);
        }
        Err(e) => r.notes.push(format!("How late programs wake couldn't be measured: {e}.")),
    }
    match seconds {
        Ok((seconds, notes)) => {
            r.seconds = seconds;
            r.notes.extend(notes);
        }
        Err(e) => r.notes.push(format!("Time in drivers and processor speed couldn't be read: {e}.")),
    }

    // SAFETY: plain call with a documented constant.
    let processors = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    r.processors = (processors > 0).then_some(processors);
    r.power = power();
    let xpath = format!(
        "*[System[Provider[@Name='Microsoft-Windows-Kernel-Processor-Power'] and EventID=37 and TimeCreated[timediff(@SystemTime) <= {}]]]",
        u64::from(FIRMWARE_DAYS) * 86_400_000
    );
    match super::eventlog::query("System", &xpath, FIRMWARE_MAX_EVENTS) {
        Ok(events) => {
            if events.len() == FIRMWARE_MAX_EVENTS {
                r.notes.push(format!(
                    "Only the newest {FIRMWARE_MAX_EVENTS} firmware speed limit reports were read."
                ));
            }
            r.firmware_limits = Some(FirmwareLimits::from_events(&events));
        }
        Err(e) => r.notes.push(format!("The firmware's speed limits couldn't be read: {e:#}")),
    }
    r.memory = memory();
    match machine() {
        Ok(vm) => r.virtual_machine = vm.map(String::from),
        Err(e) => r.notes.push(format!("Whether this is a virtual machine couldn't be read: {e:#}")),
    }
    Ok(r)
}

/// Raises the measuring thread to the highest normal priority and keeps
/// Windows from slowing it to save power; puts both back when dropped,
/// so also on Stop and on an error.
struct Raised {
    priority: i32,
}

fn power_throttling(control: u32) -> windows::core::Result<()> {
    let state = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: control,
        StateMask: 0,
    };
    // SAFETY: the structure and its size are passed as the documentation
    // for ThreadPowerThrottling describes; the handle is this thread's own.
    unsafe {
        SetThreadInformation(
            GetCurrentThread(),
            ThreadPowerThrottling,
            (&state as *const THREAD_POWER_THROTTLING_STATE).cast(),
            std::mem::size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
        )
    }
}

impl Raised {
    fn new(notes: &mut Vec<String>) -> Result<Self, String> {
        // SAFETY: the pseudo-handle of the current thread needs no closing.
        let priority = unsafe { GetThreadPriority(GetCurrentThread()) };
        if priority == THREAD_PRIORITY_ERROR_RETURN as i32 {
            return Err("the thread's priority couldn't be read".into());
        }
        // SAFETY: as above.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) }
            .map_err(|e| format!("the thread's priority couldn't be raised ({e})"))?;
        let raised = Raised { priority };
        // Control on, state off: always run at full speed.
        if power_throttling(THREAD_POWER_THROTTLING_EXECUTION_SPEED).is_err() {
            notes.push(
                "Windows' power saving couldn't be switched off for the measuring thread, so Windows may have run it slower to save power."
                    .into(),
            );
        }
        Ok(raised)
    }
}

impl Drop for Raised {
    fn drop(&mut self) {
        // Nothing more can be done if putting it back fails; the thread
        // ends straight after.
        let _ = power_throttling(0);
        // SAFETY: the pseudo-handle of the current thread needs no closing.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(self.priority)) };
    }
}

type Wakes = (Vec<Sample>, Vec<String>);

/// Asks to be woken 1 ms from now, again and again, and notes how late
/// each wake-up is. Nothing is allocated once it runs.
fn wake_ups(start: Instant, length: Duration, progress: &LatencyProgress) -> Result<Wakes, String> {
    let mut notes = Vec::new();
    // SAFETY: no name and no security attributes; the handle is owned
    // and closed when `timer` drops.
    let timer = unsafe {
        Owned::new(
            CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
                .map_err(|e| format!("Windows' high-resolution timer isn't available ({e}); it needs Windows 10 version 1803 or later"))?,
        )
    };
    let _raised = Raised::new(&mut notes)?;
    let mut samples = Vec::with_capacity(usize::try_from(length.as_millis()).unwrap_or(0) + 1000);
    // Negative: relative to now, in 100 ns units.
    let due = -i64::try_from(PERIOD.as_nanos() / 100).unwrap_or(10_000);
    let mut warm = false;
    while !progress.cancelled() && samples.len() < samples.capacity() {
        let asked = Instant::now();
        if asked.saturating_duration_since(start) >= length {
            break;
        }
        // SAFETY: the handle is valid for the loop; no completion routine.
        unsafe { SetWaitableTimer(*timer, &due, 0, None, None, false) }.map_err(|e| format!("the timer couldn't be set ({e})"))?;
        // SAFETY: as above.
        let wait = unsafe { WaitForSingleObject(*timer, TIMER_GIVE_UP_MS) };
        let woke = Instant::now();
        if wait != WAIT_OBJECT_0 {
            return Err(format!("the timer didn't fire within {} seconds", TIMER_GIVE_UP_MS / 1000));
        }
        // The first wake-up pays for setting things up; it isn't counted.
        if !warm {
            warm = true;
            continue;
        }
        let s = Sample::new(
            woke.saturating_duration_since(start),
            woke.saturating_duration_since(asked + PERIOD),
        );
        progress.worst_us.fetch_max(s.late_us, Ordering::Relaxed);
        progress.elapsed_ms.fetch_max(u64::from(s.at_ms), Ordering::Relaxed);
        samples.push(s);
    }
    Ok((samples, notes))
}

/// The "Processor Information" counters, which cover every processor
/// group, by their English names so any language of Windows answers.
struct Counters {
    query: Owned<PDH_HQUERY>,
    dpc: Option<PDH_HCOUNTER>,
    interrupt: Option<PDH_HCOUNTER>,
    performance: Option<PDH_HCOUNTER>,
    rated: Option<PDH_HCOUNTER>,
    limit: Option<PDH_HCOUNTER>,
    page_reads: Option<PDH_HCOUNTER>,
}

impl Counters {
    fn open(notes: &mut Vec<String>) -> Result<Self, String> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: a live (not logged) query; the handle is owned and
        // closed, with its counters, when `query` drops.
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if status != ERROR_SUCCESS.0 {
            return Err(format!("Windows' performance counters couldn't be opened (error {status:#010x})"));
        }
        // SAFETY: as above.
        let query = unsafe { Owned::new(query) };
        let add = |path: &str| {
            let mut counter = PDH_HCOUNTER::default();
            // SAFETY: the query is open and the path outlives the call.
            let status = unsafe { PdhAddEnglishCounterW(*query, &HSTRING::from(path), 0, &mut counter) };
            (status == ERROR_SUCCESS.0).then_some(counter)
        };
        let c = Counters {
            dpc: add(r"\Processor Information(*)\% DPC Time"),
            interrupt: add(r"\Processor Information(*)\% Interrupt Time"),
            performance: add(r"\Processor Information(*)\% Processor Performance"),
            rated: add(r"\Processor Information(*)\Processor Frequency"),
            limit: add(r"\Processor Information(*)\% Performance Limit"),
            page_reads: add(r"\Memory\Page Reads/sec"),
            query,
        };
        if c.dpc.is_none() && c.interrupt.is_none() && c.performance.is_none() && c.limit.is_none() {
            return Err("Windows' processor counters aren't available on this PC".into());
        }
        let missing: Vec<&str> = [
            (c.dpc.is_none() || c.interrupt.is_none(), "time in drivers"),
            (c.performance.is_none(), "processor speed"),
            (c.limit.is_none(), "speed limit"),
            (c.page_reads.is_none(), "memory read from disk"),
        ]
        .into_iter()
        .filter_map(|(gone, what)| gone.then_some(what))
        .collect();
        if !missing.is_empty() {
            notes.push(format!("Windows' counters didn't offer some readings: {}.", missing.join(", ")));
        }
        Ok(c)
    }

    fn collect(&self) -> bool {
        // SAFETY: the query is open.
        unsafe { PdhCollectQueryData(*self.query) == ERROR_SUCCESS.0 }
    }

    /// Calls `each` with every processor's value of `counter`, skipping
    /// the totals and any value Windows marks as not valid (a counter that
    /// went backwards, or one with only one reading so far). `buf` is kept
    /// between calls so it only grows when Windows needs more room.
    fn each(counter: Option<PDH_HCOUNTER>, buf: &mut Vec<u64>, mut each: impl FnMut(Cpu, f64)) {
        let Some(counter) = counter else { return };
        let (mut size, mut count) = (0u32, 0u32);
        // SAFETY: a size query, with no buffer, as the documentation asks.
        let status = unsafe { PdhGetFormattedCounterArrayW(counter, FORMAT, &mut size, &mut count, None) };
        if status != PDH_MORE_DATA {
            return;
        }
        let words = size as usize / 8 + 1;
        if buf.len() < words {
            buf.resize(words, 0);
        }
        let mut size = u32::try_from(buf.len() * 8).unwrap_or(u32::MAX);
        // SAFETY: `buf` holds `size` bytes, aligned for the items (u64).
        let status = unsafe { PdhGetFormattedCounterArrayW(counter, FORMAT, &mut size, &mut count, Some(buf.as_mut_ptr().cast())) };
        let item = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        if status != ERROR_SUCCESS.0 || count as usize * item > buf.len() * 8 {
            return;
        }
        // SAFETY: Windows wrote `count` items at the start of `buf`, which
        // the check above shows fit; the names point into the same buffer.
        let items = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(), count as usize) };
        for i in items {
            if !matches!(i.FmtValue.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA) || i.szName.is_null() {
                continue;
            }
            // SAFETY: a non-null, NUL-terminated name inside `buf`; the
            // value is a double because FORMAT asked for one.
            let (name, value) = unsafe { (i.szName.as_wide(), i.FmtValue.Anonymous.doubleValue) };
            if let Some(cpu) = latency::cpu_instance(name.iter().copied()) {
                each(cpu, value);
            }
        }
    }

    fn page_reads(&self) -> Option<f64> {
        let counter = self.page_reads?;
        let mut v = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: the counter belongs to the open query.
        let status = unsafe { PdhGetFormattedCounterValue(counter, FORMAT, None, &mut v) };
        if status != ERROR_SUCCESS.0 || !matches!(v.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA) {
            return None;
        }
        // SAFETY: a double, because FORMAT asked for one.
        Some(unsafe { v.Anonymous.doubleValue })
    }

    fn read(&self, readings: &mut Vec<CpuReading>, buf: &mut Vec<u64>) -> Second {
        readings.clear();
        fn slot(readings: &mut Vec<CpuReading>, cpu: Cpu) -> &mut CpuReading {
            match readings.iter().position(|r| r.cpu == cpu) {
                Some(i) => &mut readings[i],
                None => {
                    readings.push(CpuReading { cpu, ..Default::default() });
                    let last = readings.len() - 1;
                    &mut readings[last]
                }
            }
        }
        Self::each(self.dpc, buf, |c, v| slot(readings, c).dpc = Some(v));
        Self::each(self.interrupt, buf, |c, v| slot(readings, c).interrupt = Some(v));
        Self::each(self.performance, buf, |c, v| slot(readings, c).performance = Some(v));
        Self::each(self.rated, buf, |c, v| slot(readings, c).rated_mhz = Some(v));
        Self::each(self.limit, buf, |c, v| slot(readings, c).limit = Some(v));
        latency::summarize(readings, self.page_reads())
    }
}

type Seconds = (Vec<Second>, Vec<String>);

/// Reads the counters once a second until the end or Stop. Sends the
/// start time as soon as the first reading is in, or the counters failed.
fn sample_counters(length: Duration, progress: &LatencyProgress, ready: Sender<Instant>) -> (Instant, Result<Seconds, String>) {
    let mut notes = Vec::new();
    // Rates need two readings; the first one is the baseline.
    let counters = Counters::open(&mut notes).and_then(|c| {
        if c.collect() {
            Ok(c)
        } else {
            Err("the first reading of the counters failed".to_string())
        }
    });
    let start = Instant::now();
    let _ = ready.send(start);
    let counters = match counters {
        Ok(c) => c,
        Err(e) => return (start, Err(e)),
    };
    let secs = length.as_secs();
    let mut seconds = Vec::with_capacity(secs as usize);
    // SAFETY: plain call with a documented constant.
    let mut readings = Vec::with_capacity(unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) } as usize);
    let mut buf = Vec::new();
    'test: for n in 1..=secs {
        let due = start + Duration::from_secs(n);
        // Short naps, so Stop answers within a moment.
        loop {
            let now = Instant::now();
            if progress.cancelled() {
                break 'test;
            }
            if now >= due {
                break;
            }
            std::thread::sleep((due - now).min(Duration::from_millis(50)));
        }
        // A failed reading keeps its place, so second n stays second n.
        let second = if counters.collect() {
            counters.read(&mut readings, &mut buf)
        } else {
            Second::default()
        };
        seconds.push(second);
        if let Ok(mut s) = progress.seconds.lock() {
            s.push(second);
        }
        progress.elapsed_ms.fetch_max(n * 1000, Ordering::Relaxed);
    }
    (start, Ok((seconds, notes)))
}

fn power() -> Power {
    let mut p = Power::default();
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: a plain out-structure.
    if unsafe { GetSystemPowerStatus(&mut status) }.is_ok() {
        p.on_battery = match status.ACLineStatus {
            0 => Some(true),
            1 => Some(false),
            _ => None,
        };
        p.energy_saver = Some(status.SystemStatusFlag == 1);
    }
    let mut active: *mut GUID = std::ptr::null_mut();
    // SAFETY: Windows allocates the GUID; it is copied, then freed with
    // LocalFree as the documentation says.
    let scheme = unsafe {
        if PowerGetActiveScheme(None, &mut active) != ERROR_SUCCESS || active.is_null() {
            return p;
        }
        let guid = *active;
        let _ = LocalFree(Some(HLOCAL(active.cast())));
        guid
    };
    p.plan = Some(match scheme {
        GUID_TYPICAL_POWER_SAVINGS => Plan::Balanced,
        GUID_MIN_POWER_SAVINGS => Plan::HighPerformance,
        GUID_MAX_POWER_SAVINGS => Plan::PowerSaver,
        _ => Plan::Other(plan_name(&scheme).unwrap_or_else(|| "A plan of its own".into())),
    });
    let battery = p.on_battery == Some(true);
    let state = |setting: &GUID| {
        let mut v = 0u32;
        // SAFETY: the GUIDs live for the call; `v` receives the index.
        let ok = unsafe {
            if battery {
                PowerReadDCValueIndex(None, Some(&scheme), Some(&GUID_PROCESSOR_SETTINGS_SUBGROUP), Some(setting), &mut v)
                    == ERROR_SUCCESS.0
            } else {
                PowerReadACValueIndex(None, Some(&scheme), Some(&GUID_PROCESSOR_SETTINGS_SUBGROUP), Some(setting), &mut v) == ERROR_SUCCESS
            }
        };
        ok.then_some(v)
    };
    p.max_state = state(&GUID_PROCESSOR_THROTTLE_MAXIMUM);
    p.min_state = state(&GUID_PROCESSOR_THROTTLE_MINIMUM);
    p
}

/// The name a plan of its own was given.
fn plan_name(scheme: &GUID) -> Option<String> {
    let mut size = 0u32;
    // SAFETY: a size query without a buffer, then a read into one of
    // that size; the length Windows reports is checked against it.
    unsafe {
        let _ = PowerReadFriendlyName(None, Some(scheme), None, None, None, &mut size);
        if size < 2 {
            return None;
        }
        let mut buf = vec![0u16; size as usize / 2];
        let mut bytes = u32::try_from(buf.len() * 2).ok()?;
        if PowerReadFriendlyName(None, Some(scheme), None, None, Some(buf.as_mut_ptr().cast()), &mut bytes) != ERROR_SUCCESS {
            return None;
        }
        let len = (bytes as usize / 2).min(buf.len());
        let name = String::from_utf16_lossy(&buf[..len]).trim_end_matches('\0').trim().to_string();
        (!name.is_empty()).then_some(name)
    }
}

fn memory() -> Option<Memory> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure's length field is set as the call requires.
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    Some(Memory {
        total: m.ullTotalPhys,
        available: m.ullAvailPhys,
        commit_used: m.ullTotalPageFile.saturating_sub(m.ullAvailPageFile),
        commit_limit: m.ullTotalPageFile,
        ..Default::default()
    })
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ComputerSystem {
    manufacturer: Option<String>,
    model: Option<String>,
}

fn machine() -> anyhow::Result<Option<&'static str>> {
    let rows: Vec<ComputerSystem> = super::query_in("ROOT\\CIMV2", "SELECT Manufacturer, Model FROM Win32_ComputerSystem")?;
    Ok(rows
        .first()
        .and_then(|c| latency::virtual_machine(c.manufacturer.as_deref().unwrap_or(""), c.model.as_deref().unwrap_or(""))))
}
