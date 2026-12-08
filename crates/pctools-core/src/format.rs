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

#[cfg(test)]
mod tests {
    use super::*;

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
