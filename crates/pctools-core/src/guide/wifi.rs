//! The Wi-Fi drops guide: how often Windows logged leaving a Wi-Fi network,
//! and what PC Tools can read that often causes drops: a weak signal, a
//! busy channel, the power plan letting the adapter save power, and the
//! adapter's driver and state.

use chrono::{DateTime, Duration, Local};
use serde::Serialize;

use crate::checks::devices;
use crate::crashes::Confidence;
use crate::drivers::Driver;
use crate::net::AdapterKind;
use crate::net::wifi::{SignalGrade, WifiStatus, channel_loads, quieter_channel};
use crate::sleep::{Severity, Wake};

use super::{Go, Step, answer, listing, old_driver, step};

/// One time Windows left a Wi-Fi network, from WLAN-AutoConfig event 8003.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Disconnect {
    pub time: Option<DateTime<Local>>,
    /// The event's reason code. Microsoft doesn't document what the codes
    /// of this event mean, so they are only counted and shown.
    pub code: Option<u32>,
    /// Windows' own words for the reason, in the PC's language. Shown,
    /// never read.
    pub reason: String,
}

/// `None` for any other event.
pub fn parse_disconnect(xml: &str) -> Option<Disconnect> {
    let (id, time) = crate::boot::header(xml);
    if id != 8003 || !xml.contains("Microsoft-Windows-WLAN-AutoConfig") {
        return None;
    }
    let code = crate::boot::data(xml, "ReasonCode").and_then(|v| {
        let v = v.trim();
        match v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => v.parse().ok(),
        }
    });
    Some(Disconnect {
        time,
        code,
        reason: crate::boot::data(xml, "Reason").unwrap_or_default().trim().to_string(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiState {
    /// Neither the WLAN API nor the adapter list knows a Wi-Fi adapter.
    NoAdapter,
    /// The adapter list has one, but Windows' Wi-Fi service reports none.
    NotAnswering,
    Present,
}

/// Everything the guide reads. Parts that couldn't be read are `None`,
/// with the reason in `notes`.
#[derive(Debug, Clone, Default)]
pub struct WifiReading {
    /// What the WLAN API answered; `None` when it knows no Wi-Fi interface.
    pub status: Option<WifiStatus>,
    /// Windows' list of network adapters has a Wi-Fi one.
    pub adapter_listed: bool,
    /// The kind of adapter the PC is connected through, when it is.
    pub connected_by: Option<AdapterKind>,
    /// The power plan's "Power Saving Mode" for wireless adapters, plugged
    /// in and on battery. 0 is Maximum Performance; higher values save
    /// power.
    pub power_saving_ac: Option<u32>,
    pub power_saving_dc: Option<u32>,
    /// Whether the PC has a battery.
    pub battery: Option<bool>,
    /// The Wi-Fi adapter's driver, and Windows' problem code for the
    /// adapter (0 when it works).
    pub driver: Option<Driver>,
    pub problem: Option<u32>,
    /// Disconnects in the last `days` days, newest first.
    pub disconnects: Option<Vec<Disconnect>>,
    /// Set when PC Tools stopped reading at this many disconnects, so the
    /// count is of the newest ones only.
    pub read_limit: Option<usize>,
    /// The oldest event Windows' Wi-Fi log still holds, so a count can say
    /// how far back it reaches; `None` when the log holds none.
    pub log_oldest: Option<DateTime<Local>>,
    /// Sleep and Modern Standby in the same days.
    pub wakes: Option<Vec<Wake>>,
    pub days: u32,
    pub notes: Vec<String>,
}

impl WifiReading {
    pub fn state(&self) -> WifiState {
        match (&self.status, self.adapter_listed) {
            (Some(_), _) => WifiState::Present,
            (None, true) => WifiState::NotAnswering,
            (None, false) => WifiState::NoAdapter,
        }
    }
}

/// Windows leaves the network when the PC goes to sleep and joins again
/// when it wakes, so disconnects while it slept or this close to either
/// end aren't drops.
const AROUND_SLEEP_SECS: i64 = 60;

/// A stretch of Modern Standby, from Kernel-Power event 507, which
/// Windows writes on leaving standby with how long it lasted. `None` for
/// any other event. Returned as a [`Wake`] so it counts as sleep.
pub fn parse_standby(xml: &str) -> Option<Wake> {
    let (id, time) = crate::boot::header(xml);
    if id != 507 || !xml.contains("Microsoft-Windows-Kernel-Power") {
        return None;
    }
    let woke = time?;
    // A corrupt length past the calendar gives no stretch, not a panic.
    let us = crate::boot::data(xml, "DurationInUs")?
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|&us| us >= 0)?;
    Some(Wake {
        slept: Some(woke.checked_sub_signed(Duration::microseconds(us))?),
        woke: Some(woke),
        kind: crate::sleep::WakeKind::Unknown,
        source: String::new(),
        timer: None,
    })
}

fn around_sleep(d: &Disconnect, wakes: &[Wake]) -> bool {
    let Some(t) = d.time else { return false };
    let near = Duration::seconds(AROUND_SLEEP_SECS);
    wakes.iter().any(|w| match (w.slept, w.woke) {
        (Some(slept), Some(woke)) => t >= slept - near && t <= woke + near,
        (Some(at), None) | (None, Some(at)) => (t - at).abs() <= near,
        (None, None) => false,
    })
}

/// The disconnects that count as drops, and how many were set apart
/// because they came with sleep.
fn drops<'a>(r: &'a WifiReading, all: &'a [Disconnect]) -> (Vec<&'a Disconnect>, usize) {
    let wakes = r.wakes.as_deref().unwrap_or(&[]);
    let (sleep, counted): (Vec<&Disconnect>, Vec<&Disconnect>) = all.iter().partition(|d| around_sleep(d, wakes));
    (counted, sleep.len())
}

/// How much of the days asked for Windows' Wi-Fi log holds.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Span {
    All,
    Since(DateTime<Local>),
    /// Less than a day: too little to call a clean result.
    Short(DateTime<Local>),
    /// The log holds no events at all.
    Empty,
    /// Its oldest event is dated in the future, after a clock change.
    Unknown,
}

/// From the earliest of the log's oldest event and the disconnects, so a
/// record dated in the future can't make the log look shorter.
fn span(r: &WifiReading, all: &[Disconnect], now: DateTime<Local>) -> Span {
    let earliest = [r.log_oldest, all.iter().filter_map(|d| d.time).min()].into_iter().flatten().min();
    match earliest {
        None => Span::Empty,
        Some(t) if t > now => Span::Unknown,
        Some(t) if t <= now - Duration::days(i64::from(r.days)) => Span::All,
        Some(t) if now - t < Duration::days(1) => Span::Short(t),
        Some(t) => Span::Since(t),
    }
}

/// "12 minutes", "30 hours", "3 days".
fn reach(t: DateTime<Local>, now: DateTime<Local>) -> String {
    let minutes = (now - t).num_minutes().max(1);
    match minutes {
        m if m < 60 => crate::format::count(m as u64, "minute"),
        m if m < 48 * 60 => crate::format::count((m / 60) as u64, "hour"),
        m => crate::format::count((m / (24 * 60)) as u64, "day"),
    }
}

/// "in the last 7 days", "in the 2 days the Wi-Fi log goes back".
fn period(span: Span, days: u32, now: DateTime<Local>) -> String {
    match span {
        Span::Since(t) | Span::Short(t) => format!("in the {} the Wi-Fi log goes back", reach(t, now)),
        _ => format!("in the last {days} days"),
    }
}

/// What was set apart as sleep, for the finding and the headline.
const SLEEP_APART: &str = "while the PC slept or was in standby, or within a minute of it going to sleep or waking";

/// The finding for the disconnects that count, when there are any.
fn disconnect_step(r: &WifiReading, counted: &[&Disconnect], sleep: usize, when: &str) -> Option<Step> {
    let n = counted.len();
    if n == 0 {
        return None;
    }
    let mut detail = "Counted from the WLAN AutoConfig log (event 8003), which Windows writes whenever the PC leaves a Wi-Fi network, also when you switch networks or turn Wi-Fi off yourself.".to_string();
    match &r.wakes {
        Some(_) if sleep > 0 => detail.push_str(&format!(" {sleep} more {SLEEP_APART}, aren't counted.")),
        Some(_) => {}
        None => detail.push_str(" The sleep history couldn't be read, so disconnects during sleep are counted too."),
    }
    let mut codes: Vec<(u32, usize)> = Vec::new();
    for c in counted.iter().filter_map(|d| d.code) {
        match codes.iter_mut().find(|x| x.0 == c) {
            Some(x) => x.1 += 1,
            None => codes.push((c, 1)),
        }
    }
    if let Some(&(code, same)) = codes.iter().max_by_key(|x| x.1).filter(|x| n >= 3 && x.1 * 2 > n) {
        let words = counted
            .iter()
            .find(|d| d.code == Some(code) && !d.reason.is_empty())
            .map(|d| format!(", which Windows words as \"{}\"", d.reason.trim_end_matches('.')))
            .unwrap_or_default();
        detail.push_str(&format!(" {same} of them gave the same reason code, {code}{words}."));
    }
    if let Some(t) = counted.iter().filter_map(|d| d.time).max() {
        detail.push_str(&format!(" The last was on {}.", t.format("%-d %b at %H:%M")));
    }
    let at_least = match r.read_limit {
        Some(limit) => {
            detail.push_str(&format!(" PC Tools read only the newest {limit} disconnects, so there were more."));
            "at least "
        }
        None => "",
    };
    Some(
        step(
            Severity::Info,
            format!("Wi-Fi disconnected {at_least}{} {when}", crate::format::times(n as u64)),
            detail,
            Some(Go::Network),
        )
        .about("network/wifi-disconnects")
        .sure(Confidence::Low),
    )
}

/// The only step when there is no Wi-Fi to check.
fn unavailable(r: &WifiReading) -> Step {
    let none = "This PC has no Wi-Fi adapter";
    let (title, detail) = match (r.state(), r.connected_by) {
        (WifiState::NotAnswering, _) => (
            "Wi-Fi couldn't be read",
            "Windows lists a Wi-Fi adapter, but WLAN AutoConfig, the service that runs Wi-Fi, reported none, so nothing about Wi-Fi could be read. The service may be stopped, or the adapter turned off.",
        ),
        (_, Some(AdapterKind::Ethernet)) => (
            none,
            "It is connected by cable, so there is no Wi-Fi to drop. Network can test the connection it has.",
        ),
        (_, Some(AdapterKind::Cellular)) => (
            none,
            "It is connected by mobile broadband, so there is no Wi-Fi to drop. Network can test the connection it has.",
        ),
        (_, Some(AdapterKind::Virtual)) => (
            none,
            "It is connected through a virtual network adapter, as in a virtual machine, so there is no Wi-Fi to drop. Network can test the connection it has.",
        ),
        (_, Some(_)) => (
            none,
            "It is connected another way, so there is no Wi-Fi to drop. Network can test the connection it has.",
        ),
        (_, None) => (
            none,
            "Windows reports no Wi-Fi hardware, and the PC isn't connected right now. A USB Wi-Fi adapter shows only while it is plugged in.",
        ),
    };
    step(Severity::Info, title, detail, Some(Go::Network)).about("guide/wifi-drops")
}

/// Upper-cases the first letter.
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

pub fn wifi_drops(r: &WifiReading) -> Vec<Step> {
    let Some(status) = r.status.as_ref() else {
        return vec![unavailable(r)];
    };
    let (mut findings, mut notes) = (Vec::new(), Vec::new());
    // The connection and the networks heard are separate readings, and
    // Windows can hide either without location access.
    let busy_read = status.connection.is_some() && !status.networks.is_empty();
    match &status.connection {
        Some(c) => {
            let grade = SignalGrade::from_rssi(c.rssi_dbm);
            let where_ = match (c.band, c.channel) {
                (Some(b), Some(ch)) => format!(" on {}, channel {ch}", b.label()),
                _ => String::new(),
            };
            let signal = |severity, confidence| {
                step(
                    severity,
                    format!("The signal is {}: {} dBm", grade.label().to_lowercase(), c.rssi_dbm),
                    format!("Read just now from \"{}\"{where_}. {}", c.ssid, grade.advice()),
                    Some(Go::Network),
                )
                .about("network/wifi-signal")
                .sure(confidence)
            };
            match grade {
                SignalGrade::Poor => findings.push(signal(Severity::Bad, Confidence::High)),
                SignalGrade::Weak => findings.push(signal(Severity::Caution, Confidence::Medium)),
                _ => {}
            }
            let loads = channel_loads(&status.networks, Some(&c.bssid));
            if let Some((ch, quiet)) = quieter_channel(c, &loads) {
                let others = match quiet.networks {
                    0 => "no other networks".to_string(),
                    n => crate::format::count(n as u64, "other network"),
                };
                findings.push(
                    step(
                        Severity::Info,
                        format!("Channel {ch} is busy around you"),
                        format!(
                            "Networks nearby use the same or overlapping channels, and they take turns with yours. Channel {} looks quieter ({others} on it); change it in the router's wireless settings.",
                            quiet.channel
                        ),
                        Some(Go::Network),
                    )
                    .about("network/wifi-channel")
                    .sure(Confidence::Medium),
                );
            }
        }
        None if !status.location_blocked => notes.push(step(
            Severity::Info,
            "Wi-Fi isn't connected right now",
            "The signal and channel weren't read. Check again while connected.",
            Some(Go::Network),
        )),
        None => {}
    }
    if status.location_blocked {
        let missed = if status.connection.is_some() {
            "So how busy the channel is wasn't checked."
        } else {
            "So whether it is connected, the signal and how busy the channel is weren't read."
        };
        notes.push(
            step(
                Severity::Info,
                "Windows hides nearby networks",
                format!("Windows hides nearby networks until location access is allowed for apps. Turn it on to see channels and congestion. {missed}"),
                Some(Go::Network),
            )
            .about("network/wifi-channel"),
        );
    }
    let saving = "The power plan's \"Power Saving Mode\" for wireless adapters lets the adapter sleep briefly between transmissions. Microsoft notes that with routers that don't support this, the connection can drop.";
    let path = "Power Options, Change plan settings, Change advanced power settings, Wireless Adapter Settings";
    if r.power_saving_ac.is_some_and(|v| v > 0) {
        findings.push(
            step(
                Severity::Caution,
                "Plugged in, Wi-Fi is set to save power",
                format!("{saving} Set Plugged in to Maximum Performance under {path}."),
                Some(Go::PowerOptions),
            )
            .sure(Confidence::Medium),
        );
    }
    if r.power_saving_dc.is_some_and(|v| v > 0) && r.battery == Some(true) {
        findings.push(
            step(
                Severity::Info,
                "On battery, Wi-Fi is set to save power",
                format!("{saving} If the drops happen mostly on battery, set On battery to Maximum Performance under {path}."),
                Some(Go::PowerOptions),
            )
            .sure(Confidence::Medium),
        );
    }
    if let Some(code) = r.problem.filter(|&c| devices::needs_attention(c)) {
        findings.push(
            step(
                Severity::Bad,
                format!("The Wi-Fi adapter has a problem (code {code})"),
                format!("Windows reports it isn't working right. {}", devices::explain(code)),
                Some(Go::Health),
            )
            .about("devices/problem")
            .sure(Confidence::High),
        );
    }
    findings.extend(r.driver.as_ref().and_then(|d| old_driver(d, "Wi-Fi drops")));
    let mut checked = String::new();
    let mut counted_all = false;
    let mut short = false;
    let now = Local::now();
    if let Some(all) = &r.disconnects {
        match span(r, all, now) {
            Span::Empty => notes.push(
                step(
                    Severity::Info,
                    "Windows' Wi-Fi log is empty",
                    "It holds no events at all, so there were no disconnects to count. It may have been cleared.",
                    Some(Go::Network),
                )
                .about("network/wifi-disconnects"),
            ),
            Span::Unknown => notes.push(
                step(
                    Severity::Info,
                    "Windows' Wi-Fi log has dates in the future",
                    "Its oldest event is dated later than now, as after a change of the PC's clock, so how far back it goes is unknown and disconnects weren't counted.",
                    Some(Go::Network),
                )
                .about("network/wifi-disconnects"),
            ),
            span => {
                if let Span::Short(t) = span {
                    short = true;
                    checked = format!("Windows' Wi-Fi log only goes back {}. ", reach(t, now));
                } else {
                    counted_all = true;
                }
                let when = period(span, r.days, now);
                let (counted, sleep) = drops(r, all);
                findings.extend(disconnect_step(r, &counted, sleep, &when));
                if counted.is_empty() {
                    checked.push_str(&match sleep {
                        0 => format!("Windows logged no Wi-Fi disconnects {when}. "),
                        n => format!(
                            "Windows logged {} {when}, all {SLEEP_APART}, which is normal. ",
                            crate::format::count(n as u64, "Wi-Fi disconnect")
                        ),
                    });
                }
            }
        }
    }
    if !r.notes.is_empty() {
        notes.push(step(Severity::Info, "Not everything could be read", r.notes.join(" "), None).about("guide/wifi-drops"));
    }
    let read = [
        (status.connection.is_some(), "the signal"),
        (busy_read, "how busy the channel is"),
        (
            r.power_saving_ac.is_some() || r.power_saving_dc.is_some(),
            "the power plan's Wi-Fi setting",
        ),
        (r.driver.is_some() && r.problem.is_some(), "the adapter's driver and state"),
        (r.driver.is_some() && r.problem.is_none(), "the adapter's driver"),
        (r.driver.is_none() && r.problem.is_some(), "the adapter's state"),
    ];
    let read: Vec<&str> = read.iter().filter(|r| r.0).map(|r| r.1).collect();
    if !read.is_empty() {
        checked.push_str(&format!("Also checked: {}. ", listing(&read)));
    }
    checked.push_str("PC Tools can't see the router, its settings or its log, or other devices on the network.");
    // The signal and the disconnects are what a clean result rests on.
    let missing: Vec<&str> = [
        (status.connection.is_none(), "the signal"),
        (short, "a full day of disconnects"),
        (!counted_all && !short, "the disconnects"),
    ]
    .iter()
    .filter(|m| m.0)
    .map(|m| m.1)
    .collect();
    if !missing.is_empty() && !findings.is_empty() {
        checked = format!("{} couldn't be checked. {checked}", capital(&listing(&missing)));
    }
    let unchecked = (!missing.is_empty()).then(|| format!("{} couldn't be checked; nothing else stood out", capital(&listing(&missing))));
    answer(findings, notes, checked, unchecked, "guide/wifi-drops")
}

#[cfg(test)]
mod tests;
