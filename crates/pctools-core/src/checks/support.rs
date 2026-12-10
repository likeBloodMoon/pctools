//! Whether this version of Windows still gets security updates, and until
//! when, from Microsoft's published end dates. Windows 10 22H2 gets them
//! only through Extended Security Updates; enrolment can't be read
//! reliably, so the last installed Windows 10 cumulative update stands in
//! as the evidence.

use chrono::{DateTime, Local, NaiveDate};
use serde::Serialize;

/// What the PC runs, as the registry has it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct WindowsVersion {
    /// "Windows 11" or "Windows 10", from the build number.
    pub product: String,
    /// "25H2"; empty on old Windows 10 builds.
    pub display_version: String,
    /// "Professional", "Core", "Enterprise", "EnterpriseS"…
    pub edition_id: String,
    pub build: u32,
    /// The last Windows 10 cumulative update that installed, for ESU.
    pub last_win10_update: Option<DateTime<Local>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Track {
    /// Home, Pro, Pro Education, Pro for Workstations, SE: 24 months.
    HomePro,
    /// Enterprise, Education, IoT Enterprise: 36 months.
    Enterprise,
    /// Long-Term Servicing and Windows Server: dates of their own, not
    /// judged here.
    Ltsc,
}

pub fn track(edition_id: &str) -> Track {
    let e = edition_id.to_ascii_lowercase();
    if e.starts_with("server") {
        Track::Ltsc
    } else if e.ends_with('s') && (e.starts_with("enterprise") || e.starts_with("iotenterprise")) {
        Track::Ltsc
    } else if e.starts_with("enterprise") || e.starts_with("education") || e.starts_with("iotenterprise") {
        Track::Enterprise
    } else {
        Track::HomePro
    }
}

/// End of updates per Windows 11 version, from Microsoft's lifecycle pages
/// (Pacific time). None: not announced yet.
type Ymd = (i32, u32, u32);

const WINDOWS_11: &[(&str, Ymd, Option<Ymd>)] = &[
    ("21H2", (2023, 10, 10), Some((2024, 10, 8))),
    ("22H2", (2024, 10, 8), Some((2025, 10, 14))),
    ("23H2", (2025, 11, 11), Some((2026, 11, 10))),
    ("24H2", (2026, 10, 13), Some((2027, 10, 12))),
    ("25H2", (2027, 10, 12), Some((2028, 10, 10))),
    ("26H1", (2028, 3, 14), Some((2029, 3, 13))),
    ("26H2", (2028, 10, 10), None),
];

/// Windows 10's end of support, and the end of the free Extended Security
/// Updates for home PCs.
const WINDOWS_10_END: Ymd = (2025, 10, 14);
const WINDOWS_10_ESU_END: Ymd = (2027, 10, 12);

/// A Windows 10 update this recent means ESU updates are arriving.
const ESU_RECENT_DAYS: i64 = 45;

fn day((y, m, d): Ymd) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).expect("valid table date")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Verdict {
    /// Updates until this day.
    Supported { until: Option<NaiveDate> },
    /// Out of support, but ESU updates have been arriving.
    Esu { until: NaiveDate, last_update: NaiveDate },
    /// No more security updates since this day.
    Ended { since: NaiveDate },
    /// LTSC, Server or a version not in the table.
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct Support {
    pub version: WindowsVersion,
    pub verdict: Verdict,
}

impl Support {
    pub fn new(version: WindowsVersion, today: NaiveDate) -> Self {
        let verdict = verdict(&version, today);
        Self { version, verdict }
    }

    /// "Windows 11 Pro 25H2".
    pub fn name(&self) -> String {
        let edition = match self.version.edition_id.to_ascii_lowercase().as_str() {
            "core" | "coresinglelanguage" | "corecountryspecific" => "Home",
            "professional" => "Pro",
            "professionaleducation" => "Pro Education",
            "professionalworkstation" => "Pro for Workstations",
            "enterprise" => "Enterprise",
            "education" => "Education",
            "enterprises" => "Enterprise LTSC",
            "iotenterprise" => "IoT Enterprise",
            "iotenterprises" => "IoT Enterprise LTSC",
            _ => "",
        };
        [self.version.product.as_str(), edition, self.version.display_version.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// One sentence for the Health page.
    pub fn sentence(&self) -> String {
        let fmt = |d: &NaiveDate| d.format("%-d %B %Y").to_string();
        match &self.verdict {
            Verdict::Supported { until: Some(d) } => format!("Gets security updates until {}.", fmt(d)),
            Verdict::Supported { until: None } => "Gets security updates; Microsoft hasn't published the end date yet.".into(),
            Verdict::Esu { until, last_update } => format!(
                "Windows 10 support ended, but Extended Security Updates are arriving (last on {}) and run until {}.",
                fmt(last_update),
                fmt(until)
            ),
            Verdict::Ended { since } => format!("No more security updates since {}.", fmt(since)),
            Verdict::Unknown => "PC Tools doesn't know this version's end date.".into(),
        }
    }
}

fn verdict(v: &WindowsVersion, today: NaiveDate) -> Verdict {
    let t = track(&v.edition_id);
    if t == Track::Ltsc || v.build == 0 {
        return Verdict::Unknown;
    }
    if v.build < 22000 {
        // Windows 10: only 22H2 (build 19045) got ESU.
        let ended = day(WINDOWS_10_END);
        let esu_end = day(WINDOWS_10_ESU_END);
        if v.build == 19045
            && today <= esu_end
            && let Some(last) = v.last_win10_update
            && (today - last.date_naive()).num_days() <= ESU_RECENT_DAYS
        {
            return Verdict::Esu {
                until: esu_end,
                last_update: last.date_naive(),
            };
        }
        return if today > ended {
            Verdict::Ended { since: ended }
        } else {
            Verdict::Supported { until: Some(ended) }
        };
    }
    let Some((_, home, enterprise)) = WINDOWS_11.iter().find(|(name, ..)| name.eq_ignore_ascii_case(&v.display_version)) else {
        return Verdict::Unknown;
    };
    let end = match t {
        Track::Enterprise => enterprise.map(day),
        _ => Some(day(*home)),
    };
    match end {
        Some(end) if today > end => Verdict::Ended { since: end },
        until => Verdict::Supported { until },
    }
}

/// Days of updates left, when the end is known and still ahead.
pub fn days_left(s: &Support, today: NaiveDate) -> Option<i64> {
    match s.verdict {
        Verdict::Supported { until: Some(d) } => Some((d - today).num_days()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn v(product: &str, display: &str, edition: &str, build: u32) -> WindowsVersion {
        WindowsVersion {
            product: product.into(),
            display_version: display.into(),
            edition_id: edition.into(),
            build,
            last_win10_update: None,
        }
    }

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 10).unwrap()
    }

    #[test]
    fn windows_11_by_edition() {
        let s = Support::new(v("Windows 11", "24H2", "Professional", 26100), today());
        assert_eq!(
            s.verdict,
            Verdict::Ended {
                since: day((2026, 10, 13))
            }
        );
        assert_eq!(s.name(), "Windows 11 Pro 24H2");
        let s = Support::new(v("Windows 11", "24H2", "Enterprise", 26100), today());
        assert_eq!(
            s.verdict,
            Verdict::Supported {
                until: Some(day((2027, 10, 12)))
            }
        );
        let s = Support::new(v("Windows 11", "25H2", "Core", 26200), today());
        assert_eq!(s.sentence(), "Gets security updates until 12 October 2027.");
        let s = Support::new(v("Windows 11", "26H2", "Education", 26300), today());
        assert_eq!(s.verdict, Verdict::Supported { until: None });
        assert_eq!(
            Support::new(v("Windows 11", "27H2", "Core", 26400), today()).verdict,
            Verdict::Unknown
        );
        assert_eq!(
            Support::new(v("Windows 11", "24H2", "EnterpriseS", 26100), today()).verdict,
            Verdict::Unknown
        );
    }

    #[test]
    fn windows_10_and_esu() {
        let mut w = v("Windows 10", "22H2", "Professional", 19045);
        assert_eq!(
            Support::new(w.clone(), today()).verdict,
            Verdict::Ended {
                since: day(WINDOWS_10_END)
            }
        );
        w.last_win10_update = Local.with_ymd_and_hms(2026, 11, 12, 3, 0, 0).single();
        let s = Support::new(w.clone(), today());
        assert!(matches!(s.verdict, Verdict::Esu { .. }), "{:?}", s.verdict);
        assert!(s.sentence().contains("12 October 2027"));
        // An old update is no evidence of ESU.
        w.last_win10_update = Local.with_ymd_and_hms(2026, 6, 1, 3, 0, 0).single();
        assert!(matches!(Support::new(w, today()).verdict, Verdict::Ended { .. }));
        // 21H2 never got ESU.
        let mut old = v("Windows 10", "21H2", "Professional", 19044);
        old.last_win10_update = Local.with_ymd_and_hms(2026, 12, 1, 3, 0, 0).single();
        assert!(matches!(Support::new(old, today()).verdict, Verdict::Ended { .. }));
    }

    #[test]
    fn tracks() {
        assert_eq!(track("Professional"), Track::HomePro);
        assert_eq!(track("Core"), Track::HomePro);
        assert_eq!(track("EnterpriseS"), Track::Ltsc);
        assert_eq!(track("IoTEnterpriseS"), Track::Ltsc);
        assert_eq!(track("IoTEnterprise"), Track::Enterprise);
        assert_eq!(track("Education"), Track::Enterprise);
        assert_eq!(track("ProfessionalEducation"), Track::HomePro);
        assert_eq!(track("ServerDatacenter"), Track::Ltsc);
    }
}
