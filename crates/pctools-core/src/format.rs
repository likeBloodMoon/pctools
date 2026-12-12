//! Human-readable formatting shared by the GUI, the CLI and reports.

/// Formats a byte count the way the PowerShell module did: one decimal place,
/// binary units, so "1.5 GB" means 1.5 × 1024³.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [(u64, &str); 5] = [(1 << 50, "PB"), (1 << 40, "TB"), (1 << 30, "GB"), (1 << 20, "MB"), (1 << 10, "KB")];
    for (limit, suffix) in UNITS {
        if bytes >= limit {
            return format!("{:.1} {}", bytes as f64 / limit as f64, suffix);
        }
    }
    format!("{bytes} B")
}

/// "1 item", "3 items". Every noun the app counts takes a plain "s".
pub fn count(n: impl Into<u64>, noun: &str) -> String {
    let n = n.into();
    if n == 1 { format!("1 {noun}") } else { format!("{n} {noun}s") }
}

/// Formats an uptime as "3d 4h 12m".
/// "once", "twice", "3 times".
pub fn times(n: u64) -> String {
    match n {
        1 => "once".into(),
        2 => "twice".into(),
        n => format!("{n} times"),
    }
}

pub fn format_duration_secs(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let minutes = (secs % 3_600) / 60;
    match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, _) => format!("{hours}h {minutes}m"),
        _ => format!("{days}d {hours}h {minutes}m"),
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// "12 Dec 2026": the one way the app writes a date.
pub fn date(d: &impl chrono::Datelike) -> String {
    format!("{} {} {}", d.day(), &MONTHS[d.month0() as usize][..3], d.year())
}

/// "12 Dec 2026, 10:00": a date with the time of day.
pub fn date_time<T: chrono::Datelike + chrono::Timelike>(t: &T) -> String {
    format!("{}, {:02}:{:02}", date(t), t.hour(), t.minute())
}

/// "Saturday, 12 December 2026": the long form, only for a heading over
/// one day's entries.
pub fn day_heading(d: &impl chrono::Datelike) -> String {
    use chrono::Weekday;
    let day = match d.weekday() {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    };
    format!("{day}, {} {} {}", d.day(), MONTHS[d.month0() as usize], d.year())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_have_one_short_and_one_long_form() {
        let t = chrono::NaiveDate::from_ymd_opt(2026, 12, 5)
            .and_then(|d| d.and_hms_opt(9, 7, 0))
            .expect("a valid date");
        assert_eq!(date(&t), "5 Dec 2026");
        assert_eq!(date_time(&t), "5 Dec 2026, 09:07");
        assert_eq!(day_heading(&t), "Saturday, 5 December 2026");
        let sept = chrono::NaiveDate::from_ymd_opt(2027, 9, 30).expect("a valid date");
        assert_eq!(date(&sept), "30 Sep 2027");
    }

    #[test]
    fn bytes_below_a_kilobyte_are_plain() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
    }

    #[test]
    fn bytes_use_binary_units_with_one_decimal() {
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(10 * 1024 * 1024), "10.0 MB");
        assert_eq!(format_bytes(2_000_000_000_000), "1.8 TB");
    }

    #[test]
    fn durations_leave_out_leading_zero_units() {
        assert_eq!(format_duration_secs(0), "0m");
        assert_eq!(format_duration_secs(20_280), "5h 38m");
        assert_eq!(format_duration_secs(90_061), "1d 1h 1m");
    }
}
