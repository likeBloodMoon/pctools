//! Your own profiles: named lists of actions, saved in `profiles.json`, and
//! the schedules that run them through Windows Task Scheduler.
//!
//! The same rules hold as for the built-in profiles: by-name-only actions
//! can't be in one, which [`crate::runner::select`] checks when a profile is
//! saved and again when it runs.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use chrono::NaiveTime;
use serde::{Deserialize, Serialize};

use crate::runner::PROFILES;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnProfile {
    pub name: String,
    pub actions: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnProfiles {
    pub profiles: Vec<OwnProfile>,
}

impl OwnProfiles {
    pub fn default_path() -> PathBuf {
        crate::data_dir().join("profiles.json")
    }

    /// An unreadable file counts as empty, so one bad edit can't stop the app.
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    pub fn find(&self, name: &str) -> Option<&OwnProfile> {
        self.profiles.iter().find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// Adds or replaces a profile. The caller has checked the actions.
    pub fn put(&mut self, name: &str, actions: Vec<String>) -> Result<()> {
        check_name(name)?;
        if actions.is_empty() {
            bail!("a profile needs at least one action");
        }
        let profile = OwnProfile {
            name: name.trim().to_string(),
            actions,
        };
        match self.profiles.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name.trim())) {
            Some(p) => *p = profile,
            None => self.profiles.push(profile),
        }
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.profiles.len();
        self.profiles.retain(|p| !p.name.eq_ignore_ascii_case(name));
        self.profiles.len() != before
    }
}

/// Letters, digits, spaces, `-` and `_`, up to 40 characters, and not the
/// name of a built-in profile. The name also becomes a scheduled task name.
pub fn check_name(name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 40 {
        bail!("a profile name needs 1 to 40 characters");
    }
    if !name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')) {
        bail!("a profile name can only have letters, digits, spaces, - and _");
    }
    if name.eq_ignore_ascii_case("Health") || PROFILES.iter().any(|p| p.name.eq_ignore_ascii_case(name)) {
        bail!("'{name}' is a built-in profile; pick another name");
    }
    Ok(())
}

// ----------------------------------------------------------- schedules ---

/// The folder in Task Scheduler that holds PC Tools' tasks, and nothing else.
pub const TASK_FOLDER: &str = r"\PC Tools\";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Every {
    Day,
    /// 0 = Sunday.
    Week(u8),
    /// Day of the month, 1 to 28 so every month has it.
    Month(u8),
}

pub const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

impl Every {
    pub fn describe(self) -> String {
        match self {
            Every::Day => "every day".into(),
            Every::Week(d) => format!("every {}", DAYS[d as usize % 7]),
            Every::Month(d) => format!("on day {d} of every month"),
        }
    }

    /// "daily", "weekly sun", "monthly 1" and the like.
    pub fn parse(every: &str, day: &str) -> Result<Every> {
        match every.to_ascii_lowercase().as_str() {
            "daily" | "day" => Ok(Every::Day),
            "weekly" | "week" => {
                let d = day.to_ascii_lowercase();
                match DAYS.iter().position(|n| d.len() >= 3 && n.to_ascii_lowercase().starts_with(&d)) {
                    Some(i) => Ok(Every::Week(i as u8)),
                    None => bail!("'{day}' is not a day of the week"),
                }
            }
            "monthly" | "month" => match day.parse::<u8>() {
                Ok(d @ 1..=28) => Ok(Every::Month(d)),
                _ => bail!("the day of the month must be 1 to 28"),
            },
            _ => bail!("'{every}': use daily, weekly or monthly"),
        }
    }
}

/// "10:00" or "9:30", 24-hour.
pub fn parse_time(s: &str) -> Result<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").map_err(|_| anyhow::anyhow!("'{s}' is not a time like 10:00"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Schedule {
    /// A built-in profile, one of yours, or "Health" for a saved report.
    pub profile: String,
    pub every: Every,
    pub at: NaiveTime,
    /// Runs with administrator rights. Needs them to be created.
    pub elevated: bool,
}

impl Schedule {
    pub fn task_name(&self) -> String {
        format!("{TASK_FOLDER}{}", self.profile)
    }

    /// The command line the task runs, after the program.
    pub fn arguments(&self, report_dir: &Path) -> String {
        // Names are checked to hold no quotes, and Windows paths can't.
        if self.profile.eq_ignore_ascii_case("Health") {
            format!("report \"{}\" --quiet", report_dir.display())
        } else {
            format!("--profile \"{}\" --quiet", self.profile)
        }
    }

    pub fn describe(&self) -> String {
        let what = if self.profile.eq_ignore_ascii_case("Health") {
            "Save a health report".to_string()
        } else {
            format!("Run {}", self.profile)
        };
        format!("{what} {} at {}", self.every.describe(), self.at.format("%H:%M"))
    }

    /// The task definition for `schtasks /Create /XML`. Runs only while you
    /// are signed in, so no password is stored; a missed run happens at the
    /// next chance; on battery it waits.
    pub fn task_xml(&self, program: &Path, report_dir: &Path, start: chrono::NaiveDate) -> String {
        let trigger = match self.every {
            Every::Day => "<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>".to_string(),
            Every::Week(d) => format!(
                "<ScheduleByWeek><DaysOfWeek><{0}/></DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek>",
                DAYS[d as usize % 7]
            ),
            Every::Month(d) => {
                let months = [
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
                let mut m = String::new();
                for name in months {
                    let _ = write!(m, "<{name}/>");
                }
                format!("<ScheduleByMonth><DaysOfMonth><Day>{d}</Day></DaysOfMonth><Months>{m}</Months></ScheduleByMonth>")
            }
        };
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>{description}</Description><URI>{uri}</URI></RegistrationInfo>
  <Triggers><CalendarTrigger><StartBoundary>{start}T{time}</StartBoundary><Enabled>true</Enabled>{trigger}</CalendarTrigger></Triggers>
  <Principals><Principal id="Author"><LogonType>InteractiveToken</LogonType><RunLevel>{level}</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT3H</ExecutionTimeLimit>
    <Priority>7</Priority>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author"><Exec><Command>{program}</Command><Arguments>{arguments}</Arguments></Exec></Actions>
</Task>
"#,
            description = xml(&format!("PC Tools: {}.", self.describe())),
            uri = xml(&self.task_name()),
            start = start.format("%Y-%m-%d"),
            time = self.at.format("%H:%M:00"),
            level = if self.elevated { "HighestAvailable" } else { "LeastPrivilege" },
            program = xml(&program.display().to_string()),
            arguments = xml(&self.arguments(report_dir)),
        )
    }
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A task in PC Tools' folder, as Task Scheduler lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScheduledTask {
    /// The profile, without the folder.
    pub profile: String,
    pub next_run: String,
    pub last_run: String,
    /// PC Tools' own exit code from the last run, if it has run.
    pub last_result: Option<i64>,
    pub command: String,
}

impl ScheduledTask {
    /// The last run in words, from the CLI's exit codes.
    pub fn last_outcome(&self) -> &'static str {
        match self.last_result {
            None => "Not run yet",
            Some(0) => "Succeeded",
            Some(1) => "Finished with a warning",
            Some(3010) => "Succeeded; a restart is needed",
            Some(_) => "Failed",
        }
    }
}

/// Splits one CSV line as schtasks writes it: every field quoted.
pub fn csv_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    fields.push(cur);
    fields
}

/// PC Tools' tasks from `schtasks /Query /FO CSV /V /NH`. The columns are
/// in the same place in every display language: host, task name, next run,
/// status, logon mode, last run, last result, author, task to run.
pub fn parse_task_list(text: &str) -> Vec<ScheduledTask> {
    let mut out: Vec<ScheduledTask> = Vec::new();
    for line in text.lines() {
        let f = csv_fields(line.trim());
        if f.len() < 9 {
            continue;
        }
        let Some(profile) = f[1].strip_prefix(TASK_FOLDER) else { continue };
        if profile.contains('\\') || out.iter().any(|t| t.profile == profile) {
            continue;
        }
        // 267011 (0x41303) is "has not yet run".
        let last_result = f[6].trim().parse::<i64>().ok().filter(|c| *c != 267011);
        out.push(ScheduledTask {
            profile: profile.to_string(),
            next_run: f[2].clone(),
            last_run: if last_result.is_some() { f[5].clone() } else { String::new() },
            last_result,
            command: f[8].clone(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_names() {
        assert!(check_name("Weekly clean-up_2").is_ok());
        assert!(check_name("Gyors takarítás").is_ok(), "accents are letters");
        for bad in ["", "quick", "HEALTH", "a\"b", r"a\b", "a/b", &"x".repeat(41)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn put_replaces_by_name_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("pctools-profiles-{}", std::process::id()));
        let path = dir.join("profiles.json");
        let mut p = OwnProfiles::default();
        p.put("Mine", vec!["temp".into()]).unwrap();
        p.put("MINE", vec!["temp".into(), "recycle-bin".into()]).unwrap();
        assert_eq!(p.profiles.len(), 1);
        assert!(p.put("Empty", vec![]).is_err());
        p.save(&path).unwrap();
        assert_eq!(OwnProfiles::load(&path), p);
        assert!(p.remove("mine") && !p.remove("mine"));
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(OwnProfiles::load(&path), OwnProfiles::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn schedules_parse_and_describe() {
        assert_eq!(Every::parse("weekly", "sun").unwrap(), Every::Week(0));
        assert_eq!(Every::parse("Weekly", "friday").unwrap(), Every::Week(5));
        assert_eq!(Every::parse("monthly", "28").unwrap(), Every::Month(28));
        assert!(Every::parse("monthly", "31").is_err());
        assert!(Every::parse("weekly", "s").is_err(), "too short to tell Saturday from Sunday");
        assert!(Every::parse("hourly", "").is_err());
        let s = Schedule {
            profile: "Quick".into(),
            every: Every::Week(0),
            at: NaiveTime::from_hms_opt(10, 0, 0).unwrap(),
            elevated: false,
        };
        assert_eq!(s.describe(), "Run Quick every Sunday at 10:00");
        assert_eq!(s.task_name(), r"\PC Tools\Quick");
    }

    #[test]
    fn task_xml_is_escaped_and_complete() {
        let s = Schedule {
            profile: "Health".into(),
            every: Every::Month(1),
            at: NaiveTime::from_hms_opt(9, 30, 0).unwrap(),
            elevated: true,
        };
        let x = s.task_xml(
            Path::new(r"C:\Tools & more\pctools-cli.exe"),
            Path::new(r"C:\Users\K\Documents\PC Tools"),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(),
        );
        assert!(x.contains(r"<Command>C:\Tools &amp; more\pctools-cli.exe</Command>"));
        assert!(x.contains(r"<Arguments>report &quot;C:\Users\K\Documents\PC Tools&quot; --quiet</Arguments>"));
        assert!(x.contains("<StartBoundary>2026-12-08T09:30:00</StartBoundary>"));
        assert!(x.contains("<Day>1</Day>") && x.contains("<December/>"));
        assert!(x.contains("HighestAvailable") && x.contains("InteractiveToken"));
    }

    #[test]
    fn task_list_keeps_only_our_folder() {
        let text = r#""PC","\PC Tools\Quick","12/13/2026 10:00:00 AM","Ready","Interactive only","12/6/2026 10:00:01 AM","0","K","C:\pctools-cli.exe --profile ""Quick"" --quiet"
"PC","\PC Tools\Quick","12/13/2026 10:00:00 AM","Ready","Interactive only","12/6/2026 10:00:01 AM","0","K","C:\pctools-cli.exe --profile ""Quick"" --quiet"
"PC","\PC Tools\Mine","N/A","Ready","Interactive only","11/30/1999 12:00:00 AM","267011","K","C:\pctools-cli.exe"
"PC","\Microsoft\Windows\Defrag\ScheduledDefrag","N/A","Ready","","","0","",""
"PC","\PC Tools\Sub\X","N/A","Ready","","","0","","""#;
        let t = parse_task_list(text);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].profile, "Quick");
        assert_eq!(t[0].last_outcome(), "Succeeded");
        assert_eq!(t[0].command, r#"C:\pctools-cli.exe --profile "Quick" --quiet"#);
        assert_eq!(t[1].last_result, None);
        assert_eq!(t[1].last_outcome(), "Not run yet");
        assert!(t[1].last_run.is_empty());
    }
}
