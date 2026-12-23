//! How old the PC's firmware (BIOS or UEFI) is and where its maker keeps
//! newer versions. Age alone is no problem, so this never adds a finding,
//! and PC Tools doesn't look online whether a newer version exists.

use chrono::{Months, NaiveDate};
use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FirmwareAge {
    pub version: String,
    pub released: Option<NaiveDate>,
    /// The board's maker for a PC built from parts, else the PC's.
    pub maker: String,
    pub product: String,
    pub virtual_machine: bool,
    /// Whole years since `released`.
    pub years: Option<u32>,
    pub support_page: Option<&'static str>,
}

/// What the firmware says about itself, as Windows keeps it under
/// `HARDWARE\DESCRIPTION\System\BIOS`.
#[derive(Debug, Default)]
pub struct Raw {
    pub version: String,
    /// "03/12/2021", month first.
    pub date: String,
    pub system: (String, String),
    pub board: (String, String),
}

/// Makers with a page to look a model up on. Matched on the start of the
/// name, which makers write in several ways ("ASUSTeK COMPUTER INC.").
const PAGES: [(&str, &str); 13] = [
    ("asrock", "https://www.asrock.com/support/index.asp?cat=BIOS"),
    ("asus", "https://www.asus.com/support/"),
    ("acer", "https://www.acer.com/support"),
    ("dell", "https://www.dell.com/support"),
    ("alienware", "https://www.dell.com/support"),
    ("framework", "https://resources.frame.work/"),
    ("gigabyte", "https://www.gigabyte.com/Support"),
    ("hp", "https://support.hp.com"),
    ("hewlett-packard", "https://support.hp.com"),
    ("lenovo", "https://support.lenovo.com"),
    ("micro-star", "https://www.msi.com/support"),
    ("msi", "https://www.msi.com/support"),
    (
        "microsoft",
        "https://support.microsoft.com/en-us/surface/download-drivers-and-firmware-for-surface-09bb2e09-2a4b-cb69-0951-078a7739e120",
    ),
];

/// Words that boards ship with when nobody filled the field in.
fn filled(s: &str) -> bool {
    let s = s.trim().to_ascii_lowercase();
    !s.is_empty()
        && ![
            "to be filled",
            "system manufacturer",
            "system product",
            "default string",
            "o.e.m",
            "not applicable",
        ]
        .iter()
        .any(|p| s.starts_with(p))
}

fn is_virtual(maker: &str, product: &str) -> bool {
    let (m, p) = (maker.to_ascii_lowercase(), product.to_ascii_lowercase());
    p.contains("virtual")
        || p.contains("vmware")
        || p.contains("kvm")
        || ["qemu", "vmware", "innotek", "xen", "parallels"].iter().any(|v| m.starts_with(v))
}

impl FirmwareAge {
    pub fn new(raw: Raw, today: NaiveDate) -> Self {
        let (system, board) = (raw.system, raw.board);
        let (maker, product) = if filled(&system.0) && filled(&system.1) { &system } else { &board };
        let released = NaiveDate::parse_from_str(raw.date.trim(), "%m/%d/%Y")
            .ok()
            // A clock that was never set, or a date no PC firmware has.
            .filter(|d| *d <= today && *d >= NaiveDate::from_ymd_opt(1990, 1, 1).unwrap_or_default());
        let virtual_machine = is_virtual(&system.0, &system.1);
        let name = maker.trim().to_ascii_lowercase();
        let starts = |m: &str| {
            name.strip_prefix(m)
                .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric()) || m == "asus")
        };
        Self {
            version: raw.version.trim().into(),
            years: released.and_then(|d| today.years_since(d)),
            released,
            support_page: PAGES.iter().find(|(m, _)| !virtual_machine && starts(m)).map(|(_, url)| *url),
            maker: if filled(maker) { maker.trim().into() } else { String::new() },
            product: if filled(product) { product.trim().into() } else { String::new() },
            virtual_machine,
        }
    }

    pub fn sentence(&self) -> String {
        self.sentence_on(chrono::Local::now().date_naive())
    }

    fn sentence_on(&self, today: NaiveDate) -> String {
        if self.virtual_machine {
            return "This is a virtual machine; its firmware comes with the program that runs it.".into();
        }
        let mut s = match self.version.as_str() {
            "" => "The version isn't known".to_string(),
            v => format!("Version {v}"),
        };
        match self.released {
            Some(d) => {
                let age = match self.years {
                    Some(y) if y >= 1 => format!("{} old", crate::format::count(y as u64, "year")),
                    _ if d + Months::new(1) > today => "less than a month old".into(),
                    _ => "less than a year old".into(),
                };
                s.push_str(&format!(", from {}, {age}.", crate::format::date(&d)));
            }
            None => s.push_str("; the firmware doesn't give a date."),
        }
        if self.years.is_some_and(|y| y >= 2) {
            s.push_str(" See whether its maker has a newer one that fixes something you need.");
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn age(date: &str, system: (&str, &str), board: (&str, &str)) -> FirmwareAge {
        let own = |(a, b): (&str, &str)| (a.to_string(), b.to_string());
        FirmwareAge::new(
            Raw {
                version: " F38 ".into(),
                date: date.into(),
                system: own(system),
                board: own(board),
            },
            today(),
        )
    }

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 23).unwrap()
    }

    #[test]
    fn age_and_sentence() {
        let f = age("03/12/2021", ("Gigabyte Technology Co., Ltd.", "X570 GAMING X"), ("", ""));
        assert_eq!((f.version.as_str(), f.years), ("F38", Some(5)));
        assert_eq!(
            f.sentence_on(today()),
            "Version F38, from 12 Mar 2021, 5 years old. See whether its maker has a newer one that fixes something you need."
        );
        let new = age("12/24/2025", ("LENOVO", "21HM"), ("", ""));
        assert_eq!(new.years, Some(0), "a day short of a year");
        assert_eq!(new.sentence_on(today()), "Version F38, from 24 Dec 2025, less than a year old.");
        assert!(
            age("12/01/2026", ("LENOVO", "21HM"), ("", ""))
                .sentence_on(today())
                .ends_with("less than a month old.")
        );
        for odd in ["", "13/40/2020", "01/01/1980", "12/24/2026", "2021-03-12"] {
            let f = age(odd, ("HP", "EliteBook"), ("", ""));
            assert_eq!((f.released, f.years), (None, None), "{odd}");
            assert_eq!(f.sentence_on(today()), "Version F38; the firmware doesn't give a date.");
        }
    }

    #[test]
    fn makers_and_their_pages() {
        let page = |maker: &str| age("", (maker, "Model"), ("", "")).support_page;
        for (maker, host) in [
            ("ASUSTeK COMPUTER INC.", "www.asus.com"),
            ("Micro-Star International Co., Ltd.", "www.msi.com"),
            ("Dell Inc.", "www.dell.com"),
            ("HP", "support.hp.com"),
            ("Hewlett-Packard", "support.hp.com"),
            ("Microsoft Corporation", "support.microsoft.com"),
        ] {
            assert!(page(maker).is_some_and(|p| p.contains(host)), "{maker}");
        }
        for other in ["HPE Labs", "Acerola", "Unknown"] {
            assert_eq!(page(other), None, "{other}");
        }
        for (_, url) in PAGES {
            assert!(crate::software::updates::safe_link(url), "{url}");
        }
        // A PC built from parts: the board stands in for the PC.
        let built = age("", ("To Be Filled By O.E.M.", "To Be Filled By O.E.M."), ("ASRock", "B450M Pro4"));
        assert_eq!((built.maker.as_str(), built.product.as_str()), ("ASRock", "B450M Pro4"));
        assert!(built.support_page.is_some());
        let bare = age("", ("System manufacturer", "System Product Name"), ("Default string", ""));
        assert_eq!((bare.maker.as_str(), bare.product.as_str(), bare.support_page), ("", "", None));
    }

    #[test]
    fn a_virtual_machine_gets_no_link() {
        for (m, p) in [
            ("Microsoft Corporation", "Virtual Machine"),
            ("QEMU", "Standard PC"),
            ("innotek GmbH", "VirtualBox"),
        ] {
            let f = age("01/01/2020", (m, p), ("", ""));
            assert!(f.virtual_machine && f.support_page.is_none(), "{m}");
            assert!(f.sentence_on(today()).starts_with("This is a virtual machine"));
        }
    }
}
