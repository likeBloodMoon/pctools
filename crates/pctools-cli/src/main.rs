//! `pctools-cli`: the same core as the window, for scripts, scheduled tasks
//! and remote sessions. Exit codes match the old PowerShell CLI.

mod text;

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{ArgMatches, CommandFactory, FromArgMatches, Parser, Subcommand};
use serde::Serialize;

use pctools_core::action::{ActionContext, ActionResult, Mode, Risk};
use pctools_core::exit;
use pctools_core::health::{ReportOptions, build_report};
use pctools_core::journal::{self, Undo};
use pctools_core::json;
use pctools_core::log::Logger;
use pctools_core::net::{self, NetProbe};
use pctools_core::probe::SystemProbe;
use pctools_core::profiles::{Every, OwnProfiles, Schedule};
use pctools_core::runner;
use pctools_core::services;
use pctools_core::tweaks::{self, catalogue::TWEAKS};
use pctools_core::usage::{ScanOptions, ScanProgress};
use pctools_win::storage::scan;
use pctools_win::{WindowsNet, WindowsProbe};

#[derive(Parser)]
#[command(
    name = "pctools-cli",
    version,
    about = "Windows health, storage, security and cleanup from the command line.",
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// Print one JSON document on stdout instead of text (schema 1, see
    /// docs/json.md).
    #[arg(long, global = true)]
    json: bool,

    /// The command as typed, "apps updates", for the JSON envelope.
    #[arg(skip)]
    name: String,

    /// Print nothing; only set the exit code.
    #[arg(long, short, global = true)]
    quiet: bool,

    /// Run a profile: Health (read-only), Quick, Storage, Repair or one of
    /// your own (see `profiles`).
    #[arg(long, value_name = "NAME")]
    profile: Option<String>,

    /// Show what a cleanup would delete, and delete nothing.
    #[arg(long, global = true)]
    preview: bool,

    /// Network verdict: which layer fails, in plain words. Same as `net diagnose`.
    #[arg(long, conflicts_with = "profile")]
    diagnose: bool,

    /// Confirm an action that cannot be undone (Prefetch, Windows.old,
    /// upgrade leftovers, network reset, uninstalling). Without it they only preview.
    #[arg(long, global = true)]
    yes: bool,

    /// Let repairs run when no restore point can be made (System
    /// Protection off). Without it they stop and change nothing.
    #[arg(long, global = true)]
    no_restore_point: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Health score out of 100 with the reasons behind it (the default).
    Health {
        /// How many days of crash and disk-error history to look at.
        #[arg(long, default_value_t = 7, value_parser = clap::value_parser!(u32).range(1..=90))]
        days: u32,
    },
    /// Save the health report as a file: HTML (default), JSON or CSV.
    Report {
        /// File or folder to write to. A folder, or nothing, gets a dated
        /// name; the extension picks the format.
        path: Option<PathBuf>,
        /// html, json or csv, when `path` is a folder.
        #[arg(long)]
        format: Option<String>,
        #[arg(long, default_value_t = 7, value_parser = clap::value_parser!(u32).range(1..=90))]
        days: u32,
    },
    /// Windows Update: what is waiting, and installing it.
    Updates {
        #[command(subcommand)]
        what: Option<UpdateCommand>,
    },
    /// App updates with winget, and removing built-in apps.
    Apps {
        #[command(subcommand)]
        what: AppCommand,
    },
    /// Older parts of Windows: which are on this PC, and bringing them back.
    Classic {
        #[command(subcommand)]
        what: ClassicCommand,
    },
    /// Blue screens, sudden restarts, hardware errors and app crashes, with
    /// the driver each points at. Reading crash dumps needs admin rights.
    Crashes {
        #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..=365))]
        days: u32,
    },
    /// How long Windows took to start, and what slowed it down.
    Boot {
        /// How many starts to show.
        #[arg(long, default_value_t = 10)]
        last: usize,
    },
    /// The help page behind a finding: what it means, how it was found,
    /// what to do. Without a topic, lists them all.
    Explain { topic: Option<String> },
    /// Windows and hardware: whether this Windows still gets updates, the
    /// 2023 Secure Boot certificates, activation, devices with a problem,
    /// memory errors and Defender exclusions. Read-only.
    Windows,
    /// Everything that starts by itself, with signatures, odd places and
    /// what is new since the last snapshot. Read-only.
    Autostart,
    /// What used the camera, microphone and location, and what each browser
    /// extension may do. Read-only.
    Privacy,
    /// Before-and-after receipts: did each cleanup and startup change help?
    Receipts,
    /// Installed drivers with their age and signer; `backup` copies the
    /// third-party ones to a folder, `restore` installs them from one.
    Drivers {
        #[command(subcommand)]
        what: Option<DriverCommand>,
    },
    /// Start from the problem: slow-start, crashes, battery, updates,
    /// stutter, sound, wifi-drops or old-program. Lists what usually causes
    /// it, worst first, with where to fix it. Stutter and sound measure
    /// first; old-program reads the file given with --program.
    Check {
        #[arg(value_parser = ["slow-start", "crashes", "battery", "updates", "stutter", "sound", "wifi-drops", "old-program"])]
        problem: String,
        /// The .exe that doesn't start, for old-program. It is never run.
        #[arg(long, required_if_eq("problem", "old-program"))]
        program: Option<String>,
        /// How long stutter and sound measure.
        #[arg(long, default_value_t = pctools_core::latency::DEFAULT_SECS, value_parser = clap::value_parser!(u32).range(3..=120))]
        seconds: u32,
    },
    /// Battery wear, battery used while asleep, what woke the PC and what
    /// keeps it awake now.
    Sleep {
        #[arg(long, default_value_t = 14, value_parser = clap::value_parser!(u32).range(1..=60))]
        days: u32,
    },
    /// Measures whether something holds the processor up (drivers, late
    /// wake-ups) or slows it down (a speed limit, the power plan): the
    /// usual causes of crackling sound and stutter. Read-only.
    Latency {
        /// How long to measure.
        #[arg(long, default_value_t = pctools_core::latency::DEFAULT_SECS, value_parser = clap::value_parser!(u32).range(3..=120))]
        seconds: u32,
    },
    /// Record how this PC is set up, and show what changed since the last
    /// time: services, drivers, tasks, autostarts, programs and more.
    Snapshot {
        #[command(subcommand)]
        what: Option<SnapshotCommand>,
    },
    /// Every change PC Tools made, and undoing one: `history undo 12`.
    History {
        #[command(subcommand)]
        what: Option<HistoryCommand>,
    },
    /// Your own profiles: list, save, delete.
    Profiles {
        #[command(subcommand)]
        what: Option<ProfileCommand>,
    },
    /// Run profiles on a schedule with Windows Task Scheduler.
    Schedule {
        #[command(subcommand)]
        what: Option<ScheduleCommand>,
    },
    /// Free space per drive, and where the space went.
    Storage {
        /// Folder to scan. Defaults to your user profile.
        #[arg(long)]
        path: Option<PathBuf>,
        /// Entries per list.
        #[arg(long, default_value_t = 20)]
        top: usize,
        /// Ignore anything smaller than this many MB.
        #[arg(long, default_value_t = 10)]
        min_size_mb: u64,
        /// Only list drives; skip the folder scan.
        #[arg(long)]
        drives_only: bool,
    },
    /// Files with identical bytes, largest waste first. Hard links count
    /// once; files only in the cloud are never downloaded. Reports only.
    Duplicates {
        /// Folder to search. Defaults to your user profile.
        #[arg(long)]
        path: Option<PathBuf>,
        /// Groups to list; the totals always cover all of them.
        #[arg(long, default_value_t = 20)]
        top: usize,
        /// Ignore files smaller than this many MB.
        #[arg(long, default_value_t = 1)]
        min_size_mb: u64,
        /// Also look in Windows, Program Files and ProgramData, where
        /// Windows and programs keep copies on purpose.
        #[arg(long)]
        include_system: bool,
    },
    /// What Windows itself keeps on the system drive (page file, restore
    /// points, Windows.old...) and what is safe to do about each.
    WindowsSpace {
        /// Also measure the component store with DISM (admin; a minute or two).
        #[arg(long)]
        component_store: bool,
    },
    /// Defender, firewall, BitLocker, UAC, SmartScreen. Reported, never changed.
    Security,
    /// Computer, Windows version, processor, memory, firmware.
    System,
    /// Programs that start with Windows; `startup off <name>` switches one
    /// off the way Task Manager does, `startup on <name>` back on.
    Startup {
        #[command(subcommand)]
        what: Option<StartupCommand>,
    },
    /// Windows settings with a preview and an undo. See `tweaks list`.
    Tweaks {
        #[command(subcommand)]
        what: TweakCommand,
    },
    /// Optional Windows services from an allowlist. See `services list`.
    Services {
        #[command(subcommand)]
        what: ServiceCommand,
    },
    /// Delete caches and leftovers. Use --preview first to see what would go.
    Clean {
        /// Actions to run, by id (see --list). Prefetch, windows-old and
        /// upgrade-leftovers run only when named here.
        ids: Vec<String>,
        /// List every cleanup action and exit.
        #[arg(long)]
        list: bool,
    },
    /// DISM, SFC, CHKDSK and common fixes. A restore point is made first.
    Repair {
        /// Repairs to run, by id (see --list). `--profile Repair` runs
        /// DISM, then SFC, then a disk check.
        ids: Vec<String>,
        /// List every repair and exit.
        #[arg(long)]
        list: bool,
        /// List the System Restore points and exit.
        #[arg(long)]
        points: bool,
    },
    /// Several PCs from one USB stick: check each, leave its owner a page
    /// to read, compare them all.
    Technician {
        #[command(subcommand)]
        what: TechnicianCommand,
    },
    /// Network diagnosis, speed test, DNS and settings.
    Net {
        #[command(subcommand)]
        what: NetCommand,
    },
}

#[derive(Subcommand)]
enum TechnicianCommand {
    /// Copy PC Tools to a stick. Started from there, it keeps everything on
    /// the stick and nothing on the PC.
    SetUp { folder: PathBuf },
    /// Check this PC and save its report, with a page for its owner.
    Collect {
        /// A note for the owner's page.
        #[arg(long, default_value = "")]
        note: String,
    },
    /// Every PC checked so far, the one that needs the most work first.
    Compare {
        /// Folder with the reports. Defaults to the stick's, or to
        /// Documents\PC Tools.
        dir: Option<PathBuf>,
        /// Also write the comparison as a page.
        #[arg(long, value_name = "FILE")]
        html: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum StartupCommand {
    On { name: String },
    Off { name: String },
}

#[derive(Subcommand)]
enum TweakCommand {
    /// Every tweak and whether it is applied.
    List,
    /// Apply tweaks, by id.
    On { ids: Vec<String> },
    /// Revert tweaks: back to what was there before PC Tools applied them.
    Off { ids: Vec<String> },
}

#[derive(Subcommand)]
enum DriverCommand {
    /// Copy every third-party driver package into this folder.
    Backup { dir: PathBuf },
    /// Install every driver package found in this folder (after a restore
    /// point). Without --yes, only says what it would do.
    Restore {
        dir: PathBuf,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum UpdateCommand {
    /// Waiting and optional updates, the last install, a pending restart.
    List,
    /// Install waiting updates: all that aren't optional, or these KBs.
    Install { kbs: Vec<String> },
    /// One waiting update in full, and how earlier tries of it went.
    Show { kb: String },
}

#[derive(Subcommand)]
enum ClassicCommand {
    /// Every older part PC Tools knows, and whether it is on this PC. As
    /// administrator it also says what Windows still offers.
    List,
    /// Bring parts back by id; look at --preview first.
    Restore {
        #[arg(required = true)]
        ids: Vec<String>,
        /// The drive or folder of an older Windows, for the programs that
        /// are copied from one: classic Paint, Calculator and WordPad.
        #[arg(long)]
        from: Option<PathBuf>,
    },
    /// Take away again what PC Tools brought back.
    Undo {
        #[arg(required = true)]
        ids: Vec<String>,
    },
}

#[derive(Subcommand)]
enum AppCommand {
    /// Apps with a newer version, from winget.
    Updates,
    /// Update apps by winget id, or all of them with --all.
    Upgrade {
        ids: Vec<String>,
        #[arg(long)]
        all: bool,
    },
    /// Built-in apps on the allowlist that are installed for you.
    Removable,
    /// Remove built-in apps by id (see `apps removable`), for your account.
    Remove { ids: Vec<String> },
    /// Apps PC Tools removed, with the Store page to get each back.
    Removed,
    /// Installed programs, desktop and Store; give words to narrow it down.
    Installed { words: Vec<String> },
    /// Uninstall programs by name with their own uninstallers, then list what
    /// each left behind. Needs --yes; look at --preview first.
    Uninstall {
        #[arg(required = true)]
        names: Vec<String>,
        /// Let each uninstaller show its own window.
        #[arg(long)]
        window: bool,
        /// Then move leftovers that are certainly the program's to quarantine.
        #[arg(long)]
        clear: bool,
    },
    /// Leftovers in quarantine, with the id to put each back.
    Quarantine,
    /// Put a quarantine session's leftovers back where they were.
    PutBack { id: String },
    /// Delete a quarantine session for good. Needs --yes.
    DeleteQuarantine { id: String },
}

#[derive(Subcommand)]
enum SnapshotCommand {
    /// Take one now, save it, and show what changed since the one before.
    Take,
    /// The saved snapshots, numbered oldest first.
    List,
    /// Compare two saved snapshots by number (see `snapshot list`); the
    /// second defaults to the newest.
    Diff { from: usize, to: Option<usize> },
}

#[derive(Subcommand)]
enum HistoryCommand {
    /// The changes, newest last.
    List {
        /// Include changes that were undone, and the undos themselves.
        #[arg(long)]
        all: bool,
    },
    /// Undo a change by its number, if nothing else has changed it since.
    Undo { number: u64 },
}

#[derive(Subcommand)]
enum ProfileCommand {
    /// The built-in profiles and yours.
    List,
    /// Save a profile of your own from action ids (see `clean --list` and
    /// `repair --list`). Saving under an existing name replaces it.
    Save {
        name: String,
        ids: Vec<String>,
    },
    Delete {
        name: String,
    },
}

#[derive(Subcommand)]
enum ScheduleCommand {
    /// PC Tools' scheduled tasks, with their next and last run.
    List,
    /// Run a profile on a schedule, or save a health report with `Health`.
    Add {
        profile: String,
        /// daily, weekly or monthly.
        #[arg(long, default_value = "weekly")]
        every: String,
        /// The weekday for weekly (sun, mon...), or 1 to 28 for monthly.
        #[arg(long, default_value = "sun")]
        day: String,
        /// The time of day, 24-hour.
        #[arg(long, default_value = "10:00")]
        at: String,
    },
    Remove {
        profile: String,
    },
    /// Start a scheduled task now.
    Run {
        profile: String,
    },
}

#[derive(Subcommand)]
enum ServiceCommand {
    List,
    Disable {
        id: String,
    },
    Manual {
        id: String,
    },
    /// Back to the start type it had before PC Tools first changed it.
    Restore {
        id: String,
    },
}

#[derive(Serialize)]
pub struct TweakRow {
    pub id: &'static str,
    pub title: &'static str,
    pub category: &'static str,
    pub state: String,
    pub needs_admin: bool,
}

#[derive(Serialize)]
pub struct ServiceRow {
    pub id: &'static str,
    pub title: &'static str,
    pub now: String,
    pub cost: &'static str,
}

#[derive(Subcommand)]
enum NetCommand {
    /// Which layer fails, in plain words.
    Diagnose,
    /// Download, upload and lag under load (moves a few hundred MB).
    Speed,
    /// Your DNS against five public resolvers.
    Dns,
    /// Every hop to an address.
    Trace {
        #[arg(default_value = "1.1.1.1")]
        target: Ipv4Addr,
    },
    /// Signal, channel and congestion of the Wi-Fi connection.
    Wifi,
    /// Change a network setting: dns-cloudflare, dns-google, dns-quad9,
    /// dns-adguard, dns-opendns, dns-automatic, dns-restore, network-reset.
    Set { id: String },
}

fn main() -> ExitCode {
    let matches = Cli::command().get_matches();
    let mut cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    cli.name = command_name(&cli, &matches);
    // Before anything is read or written: it may all belong on a stick.
    if let Err(e) = pctools_win::technician::start() {
        eprintln!("warning: {e}");
    }
    let logger = Logger::new();
    match run(&cli, &logger) {
        Ok(code) => to_exit(code),
        Err(error) => {
            let words = format!("{error:#}");
            logger.error(&words);
            if !cli.quiet {
                if cli.json {
                    println!("{}", json::to_string(&json::Envelope::error(&cli.name, &words)));
                }
                eprintln!("error: {words}");
            }
            to_exit(exit::FAILED)
        }
    }
}

/// "storage", "net speed": the subcommands as typed, with the old-style
/// flags named after what they run.
fn command_name(cli: &Cli, matches: &ArgMatches) -> String {
    if cli.diagnose {
        return "net diagnose".into();
    }
    if cli.profile.as_ref().is_some_and(|p| !p.eq_ignore_ascii_case("health")) {
        return "clean".into();
    }
    let mut parts = Vec::new();
    let mut m = matches;
    while let Some((name, sub)) = m.subcommand() {
        parts.push(name);
        m = sub;
    }
    if parts.is_empty() { "health".into() } else { parts.join(" ") }
}

fn to_exit(code: i32) -> ExitCode {
    // 3010 does not fit in a u8; std::process::exit carries the full value.
    if code > u8::MAX as i32 {
        std::process::exit(code);
    }
    ExitCode::from(code as u8)
}

fn run(cli: &Cli, logger: &Logger) -> Result<i32> {
    if cli.diagnose {
        return network(cli, logger, &NetCommand::Diagnose);
    }
    if let Some(name) = &cli.profile
        && !name.eq_ignore_ascii_case("health")
    {
        let actions = profile_actions(name)?;
        let ids: Vec<&str> = actions.iter().map(String::as_str).collect();
        return clean(cli, logger, &ids, true);
    }

    let probe = WindowsProbe;
    let command = cli.command.as_ref().unwrap_or(&Command::Health { days: 7 });
    logger.info(format!("CLI: {}", std::env::args().skip(1).collect::<Vec<_>>().join(" ")));

    match command {
        Command::Health { days } => {
            let report = build_report(&probe, &ReportOptions { days: *days });
            if report.sections_read == 0 {
                let reasons: Vec<_> = report.unavailable.iter().map(|u| u.error.as_str()).collect();
                anyhow::bail!(
                    "none of the health checks could be read ({})",
                    reasons.first().copied().unwrap_or("unknown reason")
                );
            }
            logger.info(format!(
                "Health report: score {} ({}), {}",
                report.score,
                report.grade.label(),
                pctools_core::format::count(report.findings.len() as u64, "finding")
            ));
            let sample = pctools_core::diskhistory::Sample::from_report(&report);
            if let Err(e) = pctools_core::diskhistory::History::at(pctools_core::diskhistory::History::default_path()).record(&sample) {
                logger.warn(format!("Disk history not saved: {e}"));
            }
            emit(cli, &report, text::health)?;
            // The report itself succeeded; a section it could not read is a warning.
            Ok(if report.unavailable.is_empty() {
                exit::SUCCESS
            } else {
                exit::WARNING
            })
        }
        Command::Report { path, format, days } => {
            let report = build_report(&probe, &ReportOptions { days: *days });
            let path = report_path(&report, path.as_deref(), format.as_deref())?;
            let format = pctools_core::report::Format::from_path(&path).unwrap_or(pctools_core::report::Format::Html);
            std::fs::write(&path, pctools_core::report::render(&report, format))
                .map_err(|e| anyhow::anyhow!("could not write {}: {e}", path.display()))?;
            logger.info(format!("Report saved to {}", path.display()));
            #[derive(Serialize)]
            struct Saved {
                path: PathBuf,
            }
            emit(cli, &Saved { path }, |s| format!("{}\n", s.path.display()))?;
            Ok(exit::SUCCESS)
        }
        Command::Technician { what } => technician(cli, logger, what),
        Command::Updates { what } => updates_command(cli, logger, what.as_ref().unwrap_or(&UpdateCommand::List)),
        Command::Classic { what } => classic_command(cli, logger, what),
        Command::Apps { what } => apps_command(cli, logger, what),
        Command::Crashes { days } => {
            let r = pctools_win::crashes::report(*days);
            emit(cli, &r, text::crashes)?;
            Ok(exit::SUCCESS)
        }
        Command::Boot { last } => {
            let r = pctools_win::boot::report(*last);
            emit(cli, &r, text::boot)?;
            Ok(exit::SUCCESS)
        }
        Command::Explain { topic } => match topic {
            Some(id) => {
                let t =
                    pctools_core::help::topic(id).with_context(|| format!("no help topic {id}; run 'pctools-cli explain' for the list"))?;
                emit(cli, t, |t: &pctools_core::help::Topic| {
                    format!(
                        "{}\n\nWhat it means\n  {}\n\nHow PC Tools found it\n  {}\n\nWhat to do\n  {}\n",
                        t.title, t.means, t.found, t.todo
                    )
                })?;
                Ok(exit::SUCCESS)
            }
            None => {
                emit(cli, pctools_core::help::TOPICS, |all: &[pctools_core::help::Topic]| {
                    all.iter().map(|t| format!("{:<36} {}\n", t.id, t.title)).collect()
                })?;
                Ok(exit::SUCCESS)
            }
        },
        Command::Privacy => {
            emit(cli, &pctools_win::privacy::overview(), text::privacy)?;
            Ok(exit::SUCCESS)
        }
        Command::Autostart => {
            let audit = pctools_win::autostart_audit().map_err(anyhow::Error::msg)?;
            emit(cli, &audit, text::autostart)?;
            Ok(if audit.flagged() == 0 { exit::SUCCESS } else { exit::WARNING })
        }
        Command::Receipts => {
            let all = pctools_win::receipts::settled();
            emit(cli, &all, text::receipts)?;
            Ok(exit::SUCCESS)
        }
        Command::Drivers { what } => drivers_command(cli, logger, what.as_ref()),
        Command::Windows => {
            let checks = probe.pc_checks()?;
            emit(cli, &checks, text::pc_checks)?;
            Ok(if checks.findings().is_empty() {
                exit::SUCCESS
            } else {
                exit::WARNING
            })
        }
        Command::Check { problem, seconds, program } => {
            use pctools_core::guide;
            if problem == "old-program" {
                let path = program.as_deref().unwrap_or_default();
                let r = pctools_win::program::read(path).map_err(anyhow::Error::msg)?;
                return finish_check(cli, guide::old_program(&r));
            }
            if problem == "wifi-drops" {
                let r = pctools_win::wifi_drops(7).map_err(anyhow::Error::msg)?;
                let steps = guide::wifi_drops(&r);
                return finish_check(cli, steps);
            }
            let health = build_report(&probe, &ReportOptions::default());
            let steps = match problem.as_str() {
                "slow-start" => guide::slow_start(&pctools_win::boot::report(12), &health),
                "crashes" => guide::crashes(&pctools_win::crashes::report(30), &health),
                "battery" => guide::battery(&pctools_win::sleep::report(14)),
                "stutter" | "sound" => {
                    if !cli.quiet && !cli.json {
                        eprintln!("Measuring for {seconds} seconds. Play the game, video or sound that stutters or crackles meanwhile…");
                    }
                    let run = pctools_win::measure_latency(*seconds, &Default::default());
                    let measured = match &run {
                        Ok(r) => guide::Measured::Done(r),
                        Err(e) => guide::Measured::Failed(e),
                    };
                    let drivers = pctools_win::drivers::list();
                    if problem == "stutter" {
                        guide::stutter(measured, &health, &drivers)
                    } else {
                        guide::sound(measured, &health, &drivers)
                    }
                }
                _ => match pctools_win::updates::failures(30) {
                    Ok(f) => guide::updates(&f, &health),
                    Err(e) => {
                        logger.warn(format!("Update history unreadable: {e}"));
                        guide::updates(&[], &health)
                    }
                },
            };
            finish_check(cli, steps)
        }
        Command::Sleep { days } => {
            let r = pctools_win::sleep::report(*days);
            emit(cli, &r, text::sleep)?;
            Ok(exit::SUCCESS)
        }
        Command::Latency { seconds } => {
            if !cli.quiet && !cli.json {
                eprintln!("Measuring for {seconds} seconds. Play the sound or game that stutters meanwhile…");
            }
            let r = pctools_win::measure_latency(*seconds, &Default::default()).map_err(anyhow::Error::msg)?;
            logger.info(format!("Latency check: {}", r.verdict()));
            emit(cli, &r, text::latency)?;
            let worst = r.findings().iter().map(|f| f.severity).max();
            Ok(match worst {
                Some(pctools_core::sleep::Severity::Bad | pctools_core::sleep::Severity::Caution) => exit::WARNING,
                _ => exit::SUCCESS,
            })
        }
        Command::Snapshot { what } => snapshot_command(cli, logger, what.as_ref().unwrap_or(&SnapshotCommand::Take)),
        Command::History { what } => history_command(cli, logger, what.as_ref().unwrap_or(&HistoryCommand::List { all: false })),
        Command::Profiles { what } => profiles_command(cli, what.as_ref().unwrap_or(&ProfileCommand::List)),
        Command::Schedule { what } => schedule_command(cli, logger, what.as_ref().unwrap_or(&ScheduleCommand::List)),
        Command::Storage {
            path,
            top,
            min_size_mb,
            drives_only,
        } => {
            let drives = match probe.disk_space() {
                Ok(drives) => drives,
                Err(error) => {
                    logger.warn(format!("Drive list unavailable: {error:#}"));
                    if !cli.quiet && !cli.json {
                        eprintln!("warning: drive list unavailable: {error:#}");
                    }
                    Vec::new()
                }
            };
            let usage = if *drives_only {
                None
            } else {
                let root = folder_or_profile(path.as_ref())?;
                let options = ScanOptions {
                    top: *top,
                    minimum_size: min_size_mb * 1024 * 1024,
                    ..Default::default()
                };
                let mut usage =
                    scan(&root, &options, &ScanProgress::default()).with_context(|| format!("cannot scan {}", root.display()))?;
                pctools_core::growth::note(&mut usage);
                logger.info(format!("Scanned {} in {} ms", root.display(), usage.duration_ms));
                Some(usage)
            };
            let history = pctools_core::diskhistory::History::at(pctools_core::diskhistory::History::default_path()).read();
            let forecasts = drives
                .iter()
                .filter_map(|d| Some((d.drive.clone(), pctools_core::diskhistory::space(&history, &d.drive)?)))
                .collect();
            let report = StorageReport { drives, usage, forecasts };
            emit(cli, &report, text::storage)?;
            let skipped = report.usage.as_ref().is_some_and(|u| u.skipped_folders > 0);
            Ok(if skipped { exit::WARNING } else { exit::SUCCESS })
        }
        Command::Duplicates {
            path,
            top,
            min_size_mb,
            include_system,
        } => {
            use pctools_core::duplicates::Options;
            let root = folder_or_profile(path.as_ref())?;
            let options = Options {
                minimum_size: min_size_mb.saturating_mul(1024 * 1024),
                leave_out: if *include_system {
                    Vec::new()
                } else {
                    pctools_win::duplicates::system_folders(&root)
                },
                ..Default::default()
            };
            let mut found = pctools_win::duplicates::find(&root, &options, &ScanProgress::default())
                .with_context(|| format!("cannot search {}", root.display()))?;
            logger.info(format!(
                "Duplicates under {}: {} in {}, {} ms",
                root.display(),
                pctools_core::format::format_bytes(found.wasted),
                pctools_core::format::count(found.group_count, "group"),
                found.duration_ms
            ));
            found.groups.truncate(*top);
            emit(cli, &found, text::duplicates)?;
            let unread = found.skipped.unreadable > 0 || found.skipped.folders > 0 || found.skipped.no_id > 0;
            Ok(if unread { exit::WARNING } else { exit::SUCCESS })
        }
        Command::WindowsSpace { component_store } => {
            let admin = pctools_win::is_elevated();
            let mut space = pctools_win::winspace::report(admin);
            if *component_store && admin {
                let item = pctools_win::winspace::component_store();
                if let Some(slot) = space.items.iter_mut().find(|i| i.kind == item.kind) {
                    *slot = item;
                }
                space.sort();
            }
            emit(cli, &space, text::windows_space)?;
            Ok(exit::SUCCESS)
        }
        Command::Security => {
            emit(cli, &probe.security()?, text::security)?;
            Ok(exit::SUCCESS)
        }
        Command::System => {
            emit(cli, &probe.system_info()?, text::system)?;
            Ok(exit::SUCCESS)
        }
        Command::Clean { ids, list } => {
            if *list {
                let list: Vec<ActionInfo> = action_list()
                    .into_iter()
                    .filter(|a| !pctools_win::repair::is_repair(a.id))
                    .collect();
                emit(cli, &list, |l: &Vec<_>| text::action_list(l))?;
                return Ok(exit::SUCCESS);
            }
            if ids.is_empty() {
                anyhow::bail!("name at least one action (see 'pctools-cli clean --list'), or use --profile Quick");
            }
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            clean(cli, logger, &ids, false)
        }
        Command::Repair { list: true, .. } => {
            let list: Vec<ActionInfo> = action_list().into_iter().filter(|a| pctools_win::repair::is_repair(a.id)).collect();
            emit(cli, &list, |l: &Vec<_>| text::action_list(l))?;
            Ok(exit::SUCCESS)
        }
        Command::Repair { points: true, .. } => {
            let points = pctools_win::repair::restore_points().map_err(anyhow::Error::msg)?;
            emit(cli, &points, |p: &Vec<_>| text::restore_points(p))?;
            Ok(exit::SUCCESS)
        }
        Command::Repair { ids, .. } => {
            if ids.is_empty() {
                anyhow::bail!("name at least one repair (see 'pctools-cli repair --list'), or use --profile Repair");
            }
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            clean(cli, logger, &ids, false)
        }
        Command::Startup { what: None } => {
            emit(cli, &probe.startup_items()?, |items: &Vec<_>| text::startup(items))?;
            Ok(exit::SUCCESS)
        }
        Command::Startup { what: Some(what) } => {
            let (name, on) = match what {
                StartupCommand::On { name } => (name, true),
                StartupCommand::Off { name } => (name, false),
            };
            let items = probe.startup_items()?;
            let item = items
                .iter()
                .find(|i| i.name.eq_ignore_ascii_case(name))
                .with_context(|| format!("no startup app named '{name}'; see 'pctools-cli startup'"))?;
            let toggle = item
                .toggle
                .as_ref()
                .with_context(|| format!("'{}' is a RunOnce entry and cannot be switched", item.name))?;
            let mut r = ActionResult::simple(
                "startup",
                if cli.preview { Mode::Preview } else { Mode::Apply },
                pctools_core::action::Status::Success,
                "",
            );
            r.detail = format!(
                "{} {} start with Windows.",
                item.name,
                match (cli.preview, on) {
                    (true, true) => "would",
                    (true, false) => "would no longer",
                    (false, true) => "will",
                    (false, false) => "will no longer",
                }
            );
            if !cli.preview {
                if let Err(e) = pctools_win::set_startup_enabled(toggle, on) {
                    r.status = pctools_core::action::Status::Failed;
                    r.detail = format!("Could not switch {}: {e:#}", item.name);
                } else {
                    logger.info(format!("startup {}: {}", if on { "on" } else { "off" }, item.name));
                    let (title, undo) = journal::startup(toggle, &item.name, on);
                    logger.record(&r, &title, undo);
                }
            }
            report(cli, vec![r])
        }
        Command::Tweaks { what: TweakCommand::List } => {
            let rows: Vec<TweakRow> = TWEAKS
                .iter()
                .map(|t| TweakRow {
                    id: t.id,
                    title: t.title,
                    category: t.category.label(),
                    state: match tweaks::state(&pctools_win::WinRegistry, t) {
                        Ok(s) => format!("{s:?}").to_lowercase(),
                        Err(_) => "?".into(),
                    },
                    needs_admin: t.needs_admin(),
                })
                .collect();
            emit(cli, &rows, |r: &Vec<_>| text::tweak_list(r))?;
            Ok(exit::SUCCESS)
        }
        Command::Tweaks {
            what: TweakCommand::On { ids } | TweakCommand::Off { ids },
        } => {
            let on = matches!(
                command,
                Command::Tweaks {
                    what: TweakCommand::On { .. }
                }
            );
            if ids.is_empty() {
                anyhow::bail!("name at least one tweak (see 'pctools-cli tweaks list')");
            }
            let chosen = ids
                .iter()
                .map(|id| tweaks::catalogue::find(id).with_context(|| format!("unknown tweak '{id}'; see 'pctools-cli tweaks list'")))
                .collect::<Result<Vec<_>>>()?;
            let path = tweaks::Backups::default_path();
            let mut backups = tweaks::Backups::load(&path);
            let mode = if cli.preview { Mode::Preview } else { Mode::Apply };
            let admin = pctools_win::is_elevated();
            let results: Vec<_> = chosen
                .iter()
                .map(|t| tweaks::set(&pctools_win::WinRegistry, t, on, mode, admin, &mut backups))
                .collect();
            if mode == Mode::Apply {
                backups.save(&path).context("could not save tweaks-backup.json")?;
                for (r, t) in results.iter().zip(&chosen) {
                    logger.info(format!("tweak {}: {:?}, {}", r.action, r.status, r.detail));
                    let (title, undo) = journal::tweak(t, on);
                    logger.record(r, &title, undo);
                }
            }
            report(cli, results)
        }
        Command::Services { what } => services_command(cli, logger, what),
        Command::Net { what } => network(cli, logger, what),
    }
}

fn report(cli: &Cli, results: Vec<ActionResult>) -> Result<i32> {
    let run = CleanRun {
        mode: if cli.preview { Mode::Preview } else { Mode::Apply },
        elevated: pctools_win::is_elevated(),
        total_bytes: 0,
        results,
    };
    emit(cli, &run, text::clean)?;
    Ok(exit::from_results(&run.results))
}

fn services_command(cli: &Cli, logger: &Logger, what: &ServiceCommand) -> Result<i32> {
    use pctools_win::servicectl::{self, Target};
    let (id, target) = match what {
        ServiceCommand::List => {
            let rows: Vec<ServiceRow> = services::OPTIONAL
                .iter()
                .map(|s| ServiceRow {
                    id: s.id,
                    title: s.title,
                    now: match servicectl::states(s).iter().find_map(|(_, st)| *st) {
                        Some((start, running)) => format!("{}{}", start.label(), if running { ", running" } else { "" }),
                        None => "not installed".into(),
                    },
                    cost: s.cost,
                })
                .collect();
            emit(cli, &rows, |r: &Vec<_>| text::service_list(r))?;
            return Ok(exit::SUCCESS);
        }
        ServiceCommand::Disable { id } => (id, Target::Disabled),
        ServiceCommand::Manual { id } => (id, Target::Manual),
        ServiceCommand::Restore { id } => (id, Target::Restore),
    };
    let svc =
        services::find(id).with_context(|| format!("'{id}' is not on the list of optional services; see 'pctools-cli services list'"))?;
    let path = services::ServiceBackups::default_path();
    let mut backups = services::ServiceBackups::load(&path);
    let mode = if cli.preview { Mode::Preview } else { Mode::Apply };
    let r = servicectl::change(svc, target, mode, pctools_win::is_elevated(), &mut backups);
    if mode == Mode::Apply {
        backups.save(&path).context("could not save services-backup.json")?;
        logger.info(format!("service {}: {:?}, {}", r.action, r.status, r.detail));
        let set = match target {
            Target::Disabled => Some(services::StartType::Disabled),
            Target::Manual => Some(services::StartType::Manual),
            Target::Restore => None,
        };
        let (title, undo) = journal::service(svc, set);
        logger.record(&r, &title, undo);
    }
    report(cli, vec![r])
}

fn network(cli: &Cli, logger: &Logger, what: &NetCommand) -> Result<i32> {
    match what {
        NetCommand::Diagnose => {
            let d = net::diagnose(&WindowsNet, &net::Targets::default());
            logger.info(format!("Network: {} ({} ms)", d.verdict.title, d.duration_ms));
            emit(cli, &d, text::diagnosis)?;
            Ok(if d.verdict.healthy { exit::SUCCESS } else { exit::FAILED })
        }
        NetCommand::Speed => {
            let r = net::speed::run(&WindowsNet, &net::speed::SpeedTargets::default(), &Default::default());
            emit(cli, &r, text::speed)?;
            Ok(if r.download_mbps > 0.0 && r.upload_mbps > 0.0 {
                exit::SUCCESS
            } else {
                exit::FAILED
            })
        }
        NetCommand::Dns => {
            let adapters = WindowsNet.adapters().unwrap_or_default();
            let yours = net::primary_adapter(&adapters).map(|a| a.dns_servers.clone()).unwrap_or_default();
            let mut rows = net::dns::benchmark(
                &net::dns::bench_servers(&yours),
                &net::dns::BENCH_NAMES,
                std::time::Duration::from_millis(1500),
            );
            net::dns::rank(&mut rows);
            emit(cli, &rows, |r: &Vec<_>| text::dns(r))?;
            Ok(exit::SUCCESS)
        }
        NetCommand::Trace { target } => {
            emit(cli, &net::traceroute(&WindowsNet, *target, 30), |h: &Vec<_>| text::trace(h))?;
            Ok(exit::SUCCESS)
        }
        NetCommand::Wifi => match pctools_win::wifi_status()? {
            Some(status) => {
                let advice = net::wifi::advise(&status);
                emit(cli, &(status, advice), |(s, a): &(_, _)| text::wifi(s, a))?;
                Ok(exit::SUCCESS)
            }
            None => anyhow::bail!("this PC has no Wi-Fi adapter, or Wi-Fi is turned off"),
        },
        NetCommand::Set { id } => {
            let registry = pctools_win::netsettings::registry();
            let chosen = runner::select(&registry, &[id.as_str()], false)?;
            run_actions(cli, logger, chosen)
        }
    }
}

#[derive(Serialize)]
pub struct ActionInfo {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub needs_admin: bool,
    pub by_name_only: bool,
    pub in_profiles: Vec<&'static str>,
}

fn action_list() -> Vec<ActionInfo> {
    pctools_win::all_actions()
        .iter()
        .map(|a| ActionInfo {
            id: a.id(),
            title: a.title(),
            description: a.description(),
            needs_admin: a.needs_admin(),
            by_name_only: a.risk() == Risk::ByNameOnly,
            in_profiles: runner::PROFILES
                .iter()
                .filter(|p| p.actions.contains(&a.id()))
                .map(|p| p.name)
                .collect(),
        })
        .collect()
}

#[derive(Serialize)]
pub struct CleanRun {
    pub mode: Mode,
    pub elevated: bool,
    pub total_bytes: u64,
    pub results: Vec<ActionResult>,
}

fn clean(cli: &Cli, logger: &Logger, ids: &[&str], from_profile: bool) -> Result<i32> {
    let registry = pctools_win::all_actions();
    let chosen = runner::select(&registry, ids, from_profile)?;
    run_actions(cli, logger, chosen)
}

fn run_actions(cli: &Cli, logger: &Logger, chosen: Vec<&dyn pctools_core::action::Action>) -> Result<i32> {
    let irreversible: Vec<&str> = chosen.iter().filter(|a| a.risk() == Risk::ByNameOnly).map(|a| a.id()).collect();
    if !cli.preview && !cli.yes && !irreversible.is_empty() {
        anyhow::bail!(
            "{} cannot be undone; look at --preview first, then add --yes",
            irreversible.join(", ")
        );
    }
    let mode = if cli.preview { Mode::Preview } else { Mode::Apply };
    let mut ctx = ActionContext::new(pctools_win::is_elevated());
    ctx.allow_no_restore_point = cli.no_restore_point;
    let chatty = !cli.quiet && !cli.json;
    let done = std::sync::atomic::AtomicBool::new(false);
    let results = std::thread::scope(|s| {
        if chatty && mode == Mode::Apply {
            s.spawn(|| progress_lines(&ctx, &done));
        }
        let results = runner::run(&chosen, mode, &ctx, logger, |i, action| {
            if chatty {
                eprintln!("[{}/{}] {}…", i + 1, chosen.len(), action.title());
            }
        });
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        results
    });
    let run = CleanRun {
        mode,
        elevated: ctx.is_admin,
        total_bytes: runner::total_freed(&results),
        results,
    };
    emit(cli, &run, text::clean)?;
    Ok(exit::from_results(&run.results))
}

/// Prints DISM and SFC progress to stderr every few seconds while it moves.
fn progress_lines(ctx: &ActionContext, done: &std::sync::atomic::AtomicBool) {
    use std::sync::atomic::Ordering;
    let mut last = (String::new(), u32::MAX);
    while !done.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let now = (ctx.progress.step(), ctx.progress.permille.load(Ordering::Relaxed));
        if now.1 > 0 && (now.0 != last.0 || now.1 / 50 != last.1 / 50) {
            eprintln!("      {}: {:.1}%", now.0, now.1 as f32 / 10.0);
            last = now;
        }
    }
}

/// Prints a guide's steps; a warning exit when any is Caution or worse.
fn finish_check(cli: &Cli, steps: Vec<pctools_core::guide::Step>) -> Result<i32> {
    use pctools_core::sleep::Severity;
    emit(cli, &steps, |s: &Vec<pctools_core::guide::Step>| text::steps(s))?;
    Ok(match steps.iter().map(|s| s.severity).max() {
        Some(Severity::Bad | Severity::Caution) => exit::WARNING,
        _ => exit::SUCCESS,
    })
}

fn drivers_command(cli: &Cli, logger: &Logger, what: Option<&DriverCommand>) -> Result<i32> {
    match what {
        None => {
            let list = pctools_win::drivers::list().map_err(anyhow::Error::msg)?;
            emit(cli, &list, |l: &Vec<_>| text::drivers(l))?;
            Ok(exit::SUCCESS)
        }
        Some(DriverCommand::Backup { dir }) => {
            anyhow::ensure!(pctools_win::is_elevated(), "backing up drivers needs administrator rights");
            let n = pctools_win::drivers::backup(dir).map_err(anyhow::Error::msg)?;
            logger.info(format!("Backed up {n} driver packages to {}", dir.display()));
            say(cli, format!("Saved {n} driver files (.inf) to {}.", dir.display()))?;
            Ok(exit::SUCCESS)
        }
        Some(DriverCommand::Restore { dir, yes }) => {
            let infs = pctools_core::drivers::inf_files(dir);
            anyhow::ensure!(!infs.is_empty(), "no driver files (.inf) in {}", dir.display());
            if !yes {
                say(
                    cli,
                    format!(
                        "Would make a restore point, then install {} driver packages from {}. Run again with --yes to do it.",
                        infs.len(),
                        dir.display()
                    ),
                )?;
                return Ok(exit::SUCCESS);
            }
            anyhow::ensure!(pctools_win::is_elevated(), "installing drivers needs administrator rights");
            pctools_win::repair::create_restore_point("PC Tools: before restoring drivers")
                .map_err(|e| anyhow::anyhow!("no restore point, so nothing was installed: {e}"))?;
            let (restart, words) = pctools_win::drivers::restore(dir).map_err(anyhow::Error::msg)?;
            logger.info(format!("Restored drivers from {}: {words}", dir.display()));
            say(cli, words)?;
            Ok(if restart { exit::RESTART_REQUIRED } else { exit::SUCCESS })
        }
    }
}

/// Does this update carry the KB the user typed, with or without "KB"?
fn names(u: &pctools_core::software::updates::WinUpdate, typed: &str) -> bool {
    u.kb.iter()
        .any(|k| typed.eq_ignore_ascii_case(k) || format!("KB{typed}").eq_ignore_ascii_case(k))
}

fn updates_command(cli: &Cli, logger: &Logger, what: &UpdateCommand) -> Result<i32> {
    eprintln!("Asking Windows Update… (this can take a minute)");
    let status = pctools_win::updates::status().map_err(anyhow::Error::msg)?;
    match what {
        UpdateCommand::List => {
            emit(cli, &status, text::updates)?;
            Ok(exit::SUCCESS)
        }
        UpdateCommand::Show { kb } => {
            let Some(u) = status.pending.iter().find(|u| names(u, kb)) else {
                anyhow::bail!("no waiting update has {kb} (see 'pctools-cli updates')");
            };
            let details = text::UpdateDetails {
                history: status.history_of(u).into_iter().cloned().collect(),
                update: u.clone(),
            };
            emit(cli, &details, text::update_details)?;
            Ok(exit::SUCCESS)
        }
        UpdateCommand::Install { kbs } => {
            let chosen: Vec<_> = status
                .pending
                .iter()
                .filter(|u| {
                    if kbs.is_empty() {
                        !u.optional
                    } else {
                        kbs.iter().any(|x| names(u, x))
                    }
                })
                .cloned()
                .collect();
            let mode = if cli.preview { Mode::Preview } else { Mode::Apply };
            let steps = if cli.quiet {
                pctools_core::steps::Steps::new()
            } else {
                pctools_core::steps::Steps::echoing()
            };
            let r = pctools_win::updates::install(&chosen, mode, pctools_win::is_elevated(), &steps, &|| false);
            logger.info(format!("windows-update {:?}: {}", r.status, r.detail));
            logger.record(&r, "Installed Windows updates", None);
            finish(cli, vec![r])
        }
    }
}

fn classic_command(cli: &Cli, logger: &Logger, what: &ClassicCommand) -> Result<i32> {
    use pctools_core::classic::{self, ITEMS};
    let is_admin = pctools_win::is_elevated();
    let (ids, from, back) = match what {
        ClassicCommand::List => {
            let list = pctools_win::classic::list(is_admin);
            emit(cli, &list, |l: &Vec<_>| text::classic(l))?;
            return Ok(exit::SUCCESS);
        }
        ClassicCommand::Restore { ids, from } => (ids, from.as_deref(), true),
        ClassicCommand::Undo { ids } => (ids, None, false),
    };
    // Every id is checked before the first change.
    let mut items = Vec::new();
    for id in ids {
        let Some(item) = classic::find(id) else {
            let known: Vec<_> = ITEMS.iter().map(|i| i.id).collect();
            anyhow::bail!("'{id}' is not one of: {}", known.join(", "));
        };
        items.push(item);
    }
    let mode = if cli.preview { Mode::Preview } else { Mode::Apply };
    let mut results = Vec::new();
    for item in items {
        if !cli.quiet && !cli.json && mode == Mode::Apply {
            eprintln!("{}…", item.title);
        }
        let steps = pctools_core::steps::Steps::new();
        results.push(pctools_win::classic::change(item, back, from, mode, is_admin, &steps, logger));
    }
    finish(cli, results)
}

fn apps_command(cli: &Cli, logger: &Logger, what: &AppCommand) -> Result<i32> {
    use pctools_core::software::apps::{self, RemovedApps};
    let fail = anyhow::Error::msg;
    let mode = if cli.preview { Mode::Preview } else { Mode::Apply };
    match what {
        AppCommand::Updates => {
            let list = pctools_win::winget::upgrades().map_err(fail)?;
            emit(cli, &list, |l: &Vec<_>| text::app_updates(l))?;
            Ok(exit::SUCCESS)
        }
        AppCommand::Upgrade { ids, all } => {
            let list = pctools_win::winget::upgrades().map_err(fail)?;
            if !all && ids.is_empty() {
                anyhow::bail!("name apps by winget id (see 'pctools-cli apps updates'), or use --all");
            }
            for id in ids {
                if !list.iter().any(|a| a.id.eq_ignore_ascii_case(id)) {
                    anyhow::bail!("'{id}' has no update waiting (see 'pctools-cli apps updates')");
                }
            }
            let chosen: Vec<_> = list
                .iter()
                .filter(|a| *all || ids.iter().any(|i| i.eq_ignore_ascii_case(&a.id)))
                .collect();
            let mut results = Vec::new();
            for (i, a) in chosen.iter().enumerate() {
                if !cli.quiet && !cli.json && mode == Mode::Apply {
                    eprintln!("[{}/{}] {}…", i + 1, chosen.len(), a.name);
                }
                let r = pctools_win::winget::upgrade(a, mode, &|| false);
                logger.info(format!("winget {} {:?}: {}", a.id, r.status, r.detail));
                logger.record(&r, &format!("Updated {} to {}", a.name, a.available), None);
                results.push(r);
            }
            finish(cli, results)
        }
        AppCommand::Removable => {
            let list = pctools_win::apps::installed().map_err(fail)?;
            emit(cli, &list, |l: &Vec<_>| text::removable_apps(l))?;
            Ok(exit::SUCCESS)
        }
        AppCommand::Remove { ids } => {
            if ids.is_empty() {
                anyhow::bail!("name apps by id (see 'pctools-cli apps removable')");
            }
            for id in ids {
                if apps::find(id).is_none() {
                    let known: Vec<_> = apps::REMOVABLE.iter().map(|a| a.id).collect();
                    anyhow::bail!("'{id}' is not on the list of removable apps: {}", known.join(", "));
                }
            }
            let installed = pctools_win::apps::installed().map_err(fail)?;
            let path = RemovedApps::default_path();
            let mut removed = RemovedApps::load(&path);
            let mut results = Vec::new();
            for id in ids {
                let r = match installed.iter().find(|a| a.id.eq_ignore_ascii_case(id)) {
                    Some(app) => {
                        let r = pctools_win::apps::remove(app, mode, &mut removed);
                        let (title, undo) = journal::app_removed(app);
                        logger.record(&r, &title, undo);
                        r
                    }
                    None => ActionResult::simple(id, mode, pctools_core::action::Status::Skipped, "Not installed for you."),
                };
                logger.info(format!("app {} {:?}: {}", r.action, r.status, r.detail));
                results.push(r);
            }
            if mode == Mode::Apply {
                removed.save(&path)?;
            }
            finish(cli, results)
        }
        AppCommand::Installed { words } => {
            let words: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
            let mut list = pctools_win::uninstall::programs().map_err(fail)?;
            list.retain(|p| {
                let text = format!("{} {}", p.name, p.publisher.as_deref().unwrap_or_default()).to_lowercase();
                !p.hidden && words.iter().all(|w| text.contains(w))
            });
            emit(cli, &list, |l: &Vec<_>| text::programs(l))?;
            Ok(exit::SUCCESS)
        }
        AppCommand::Uninstall { names, window, clear } => uninstall_command(cli, logger, names, !window, *clear),
        AppCommand::Quarantine => {
            let list: Vec<QuarantineRow> = pctools_win::uninstall::sessions()
                .iter()
                .map(|s| QuarantineRow {
                    id: s.dir.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                    app: s.app.clone(),
                    items: s.held(),
                    waiting_for_admin: s.denied(),
                    bytes: s.bytes(),
                })
                .collect();
            emit(cli, &list, |l: &Vec<_>| text::quarantine(l))?;
            Ok(exit::SUCCESS)
        }
        AppCommand::PutBack { id } | AppCommand::DeleteQuarantine { id } => {
            use pctools_win::uninstall::{delete, put_back, sessions};
            let Some(s) = sessions().into_iter().find(|s| s.dir.ends_with(id)) else {
                anyhow::bail!("'{id}' is not in quarantine (see 'pctools-cli apps quarantine')");
            };
            let back = matches!(what, AppCommand::PutBack { .. });
            if mode == Mode::Preview {
                let text = format!(
                    "Would {} {} items of {}.",
                    if back { "put back" } else { "delete for good" },
                    s.held(),
                    s.app
                );
                return finish(
                    cli,
                    vec![ActionResult::simple("leftovers", mode, pctools_core::action::Status::Success, text)],
                );
            }
            anyhow::ensure!(
                back || cli.yes,
                "deleting cannot be undone; look at --preview first, then add --yes"
            );
            let r = if back { put_back(id) } else { delete(id) };
            logger.info(format!("quarantine {id} {:?}: {}", r.status, r.detail));
            logger.record(
                &r,
                &format!("{}: {}", if back { "Put back" } else { "Deleted for good" }, s.app),
                None,
            );
            finish(cli, vec![r])
        }
        AppCommand::Removed => {
            let removed = RemovedApps::load(&RemovedApps::default_path());
            emit(cli, &removed, text::removed_apps)?;
            Ok(exit::SUCCESS)
        }
    }
}

#[derive(Serialize)]
pub struct QuarantineRow {
    pub id: String,
    pub app: String,
    pub items: usize,
    pub waiting_for_admin: usize,
    pub bytes: u64,
}

/// One program of `apps uninstall`, and what it left behind.
#[derive(Serialize)]
pub struct UninstallRow {
    pub result: ActionResult,
    pub leftovers: Vec<pctools_core::uninstall::leftovers::Leftover>,
    pub cleared: Option<ActionResult>,
}

fn uninstall_command(cli: &Cli, logger: &Logger, names: &[String], quiet: bool, clear: bool) -> Result<i32> {
    use pctools_core::uninstall::leftovers::Depth;
    use pctools_core::uninstall::plan::Plan;
    use pctools_win::uninstall;
    let mut installed = uninstall::programs().map_err(anyhow::Error::msg)?;
    // Every name is looked up before the first uninstaller starts.
    let mut chosen: Vec<pctools_core::uninstall::Program> = Vec::new();
    for name in names {
        let p = pctools_core::uninstall::find(&installed, name).map_err(anyhow::Error::msg)?;
        if !chosen.iter().any(|c| c.same(p)) {
            chosen.push(p.clone());
        }
    }
    let plans: Vec<Plan> = chosen.iter().map(|p| uninstall::plan(p, quiet)).collect();
    if cli.preview {
        return finish(
            cli,
            chosen.iter().zip(&plans).map(|(p, plan)| uninstall::preview(p, plan)).collect(),
        );
    }
    anyhow::ensure!(cli.yes, "uninstalling cannot be undone; look at --preview first, then add --yes");
    let steps = if cli.quiet || cli.json {
        pctools_core::steps::Steps::new()
    } else {
        pctools_core::steps::Steps::echoing()
    };
    let admin = pctools_win::is_elevated();
    let never = std::sync::atomic::AtomicBool::new(false);
    let mut rows = Vec::new();
    for (p, plan) in chosen.iter().zip(&plans) {
        steps.begin(format!("Uninstall {}", p.name));
        let outcome = uninstall::run(p, plan, admin, &never, &steps);
        let result = uninstall::result(p, &outcome);
        logger.info(format!("uninstall {} {:?}: {}", p.name, result.status, result.detail));
        steps.finish(result.status.into(), result.detail.clone());
        let mut row = UninstallRow {
            result,
            leftovers: Vec::new(),
            cleared: None,
        };
        if outcome.removed() {
            if *plan != Plan::EntryOnly {
                let (title, undo) = uninstall::journal(p, &outcome);
                logger.record(&row.result, &title, undo);
            }
            installed = uninstall::without(&installed, p);
            row.leftovers = uninstall::leftovers(p, &installed, Depth::Deep);
            let sure: Vec<_> = row.leftovers.iter().filter(|l| l.preselected()).cloned().collect();
            if clear && !sure.is_empty() {
                let (r, undo) = uninstall::clear(&p.name, &sure, &steps);
                logger.info(format!("leftovers of {} {:?}: {}", p.name, r.status, r.detail));
                logger.record(&r, &format!("Cleared up after: {}", p.name), undo);
                row.cleared = Some(r);
            }
        }
        rows.push(row);
    }
    emit(cli, &rows, |r: &Vec<_>| text::uninstalled(r))?;
    let results: Vec<ActionResult> = rows.into_iter().flat_map(|r| [Some(r.result), r.cleared]).flatten().collect();
    Ok(exit::from_results(&results))
}

#[derive(Serialize)]
pub struct SnapshotRow {
    pub number: usize,
    pub taken: String,
    pub items: usize,
}

fn snapshot_command(cli: &Cli, logger: &Logger, what: &SnapshotCommand) -> Result<i32> {
    use pctools_core::snapshot;
    let dir = snapshot::default_dir();
    let files = snapshot::list(&dir);
    let (old, new) = match what {
        SnapshotCommand::List => {
            let rows: Vec<SnapshotRow> = files
                .iter()
                .enumerate()
                .filter_map(|(i, f)| {
                    let s = snapshot::load(f).ok()?;
                    Some(SnapshotRow {
                        number: i + 1,
                        taken: s.taken.format("%Y-%m-%d %H:%M").to_string(),
                        items: s.items.len(),
                    })
                })
                .collect();
            emit(cli, &rows, |r: &Vec<_>| text::snapshots(r))?;
            return Ok(exit::SUCCESS);
        }
        SnapshotCommand::Take => {
            if !cli.quiet && !cli.json {
                eprintln!("Reading how this PC is set up…");
            }
            let new = pctools_win::snapshot::take().map_err(anyhow::Error::msg)?;
            let path = snapshot::save(&dir, &new)?;
            logger.info(format!("Snapshot saved to {}", path.display()));
            let old = files.last().and_then(|f| snapshot::load(f).ok());
            (old, new)
        }
        SnapshotCommand::Diff { from, to } => {
            let pick = |n: usize| -> Result<pctools_core::snapshot::Snapshot> {
                let f = files
                    .get(n.wrapping_sub(1))
                    .with_context(|| format!("there is no snapshot {n}; see 'pctools-cli snapshot list'"))?;
                snapshot::load(f)
            };
            (Some(pick(*from)?), pick(to.unwrap_or(files.len()))?)
        }
    };
    let changes = old.as_ref().map(|o| snapshot::diff(o, &new)).unwrap_or_default();
    emit(cli, &changes, |c: &Vec<_>| text::snapshot_diff(old.as_ref(), &new, c))?;
    Ok(exit::SUCCESS)
}

fn history_command(cli: &Cli, logger: &Logger, what: &HistoryCommand) -> Result<i32> {
    let read = logger.journal().map(|j| j.read()).unwrap_or_default();
    match what {
        HistoryCommand::List { all } => {
            let shown: Vec<journal::Entry> = read
                .entries
                .iter()
                .filter(|e| *all || (e.undoes.is_none() && !read.is_undone(e.seq)))
                .cloned()
                .collect();
            emit(cli, &shown, |s: &Vec<_>| text::history(s))?;
            if read.damaged > 0 {
                eprintln!(
                    "{} could not be read and were skipped.",
                    pctools_core::format::count(read.damaged as u64, "line")
                );
            }
            Ok(exit::SUCCESS)
        }
        HistoryCommand::Undo { number } => {
            let Some(e) = read.entries.iter().find(|e| e.seq == *number && e.undoes.is_none()) else {
                anyhow::bail!("there is no change #{number}; see 'pctools-cli history'");
            };
            if read.is_undone(e.seq) {
                anyhow::bail!("change #{number} was already undone");
            }
            let Some(undo) = &e.undo else {
                anyhow::bail!(
                    "change #{number} ({}) can't be undone",
                    pctools_core::journal::shown_title(&e.title)
                );
            };
            if cli.preview {
                say(
                    cli,
                    format!(
                        "Would undo #{number} ({}): {}.",
                        pctools_core::journal::shown_title(&e.title),
                        undo.describe()
                    ),
                )?;
                return Ok(exit::SUCCESS);
            }
            let undoer = pctools_win::journal::Undoer {
                registry: &pctools_win::WinRegistry,
                service_lookup: &pctools_win::servicectl::state,
                is_admin: pctools_win::is_elevated(),
            };
            let r = undoer.undo(e, logger);
            report(cli, vec![r])
        }
    }
}

/// Prints results the way `clean` does and returns the exit code.
fn finish(cli: &Cli, results: Vec<ActionResult>) -> Result<i32> {
    let run = CleanRun {
        mode: if cli.preview { Mode::Preview } else { Mode::Apply },
        elevated: pctools_win::is_elevated(),
        total_bytes: 0,
        results,
    };
    emit(cli, &run, text::clean)?;
    Ok(exit::from_results(&run.results))
}

/// A built-in profile's actions, or one of yours.
fn profile_actions(name: &str) -> Result<Vec<String>> {
    if let Some(p) = runner::profile(name) {
        return Ok(p.actions.iter().map(|s| s.to_string()).collect());
    }
    let own = OwnProfiles::load(&OwnProfiles::default_path());
    match own.find(name) {
        Some(p) => Ok(p.actions.clone()),
        None => {
            let mut names: Vec<String> = runner::PROFILES.iter().map(|p| p.name.to_string()).collect();
            names.extend(own.profiles.iter().map(|p| p.name.clone()));
            anyhow::bail!("unknown profile '{name}'. Profiles: Health, {}", names.join(", "))
        }
    }
}

#[derive(Serialize)]
pub struct ProfileRow {
    pub name: String,
    pub built_in: bool,
    pub actions: Vec<String>,
}

fn profiles_command(cli: &Cli, what: &ProfileCommand) -> Result<i32> {
    let path = OwnProfiles::default_path();
    let mut own = OwnProfiles::load(&path);
    match what {
        ProfileCommand::List => {
            let mut rows: Vec<ProfileRow> = runner::PROFILES
                .iter()
                .map(|p| ProfileRow {
                    name: p.name.into(),
                    built_in: true,
                    actions: p.actions.iter().map(|s| s.to_string()).collect(),
                })
                .collect();
            rows.extend(own.profiles.iter().map(|p| ProfileRow {
                name: p.name.clone(),
                built_in: false,
                actions: p.actions.clone(),
            }));
            emit(cli, &rows, |r: &Vec<_>| text::profiles(r))?;
        }
        ProfileCommand::Save { name, ids } => {
            let registry = pctools_win::all_actions();
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            // Same check as running it: known ids, nothing by-name-only.
            let chosen = runner::select(&registry, &ids, true)?;
            own.put(name, chosen.iter().map(|a| a.id().to_string()).collect())?;
            own.save(&path)?;
            say(cli, format!("Saved profile '{}' ({}).", name.trim(), ids.join(", ")))?;
        }
        ProfileCommand::Delete { name } => {
            if !own.remove(name) {
                anyhow::bail!("no profile of yours is called '{name}'");
            }
            own.save(&path)?;
            say(cli, format!("Deleted profile '{name}'."))?;
        }
    }
    Ok(exit::SUCCESS)
}

fn schedule_command(cli: &Cli, logger: &Logger, what: &ScheduleCommand) -> Result<i32> {
    use pctools_win::schedule;
    let fail = anyhow::Error::msg;
    match what {
        ScheduleCommand::List => {
            let tasks = schedule::list().map_err(fail)?;
            emit(cli, &tasks, |t: &Vec<_>| text::schedules(t))?;
        }
        ScheduleCommand::Add { profile, every, day, at } => {
            let profile = if profile.eq_ignore_ascii_case("health") {
                "Health".to_string()
            } else {
                // Checks it exists, and takes the name as it was saved.
                profile_actions(profile)?;
                runner::profile(profile)
                    .map(|p| p.name.to_string())
                    .or_else(|| {
                        OwnProfiles::load(&OwnProfiles::default_path())
                            .find(profile)
                            .map(|p| p.name.clone())
                    })
                    .unwrap_or_else(|| profile.clone())
            };
            let at = pctools_core::profiles::parse_time(at)?;
            let s = Schedule {
                profile,
                every: Every::parse(every, day)?,
                at,
                elevated: pctools_win::is_elevated(),
            };
            let rights = if s.elevated {
                "with administrator rights"
            } else {
                "without administrator rights, so system-wide parts are skipped"
            };
            if cli.preview {
                say(cli, format!("Would schedule: {}, {rights}.", s.describe()))?;
                return Ok(exit::SUCCESS);
            }
            let reports = pctools_win::output_dir();
            schedule::create(&s, &schedule::cli_path().map_err(fail)?, &reports).map_err(fail)?;
            logger.info(format!("Scheduled: {}", s.describe()));
            logger.note(
                "schedule",
                &format!("Scheduled: {}", s.describe()),
                "",
                Some(Undo::Schedule {
                    profile: s.profile.clone(),
                }),
            );
            say(cli, format!("Scheduled: {}, {rights}.", s.describe()))?;
        }
        ScheduleCommand::Remove { profile } => {
            schedule::remove(profile).map_err(fail)?;
            logger.info(format!("Schedule removed: {profile}"));
            logger.note("schedule", &format!("Removed the schedule for {profile}"), "", None);
            say(cli, format!("Removed the schedule for {profile}."))?;
        }
        ScheduleCommand::Run { profile } => {
            schedule::run_now(profile).map_err(fail)?;
            say(cli, format!("Started {profile}."))?;
        }
    }
    Ok(exit::SUCCESS)
}

fn technician(cli: &Cli, logger: &Logger, what: &TechnicianCommand) -> Result<i32> {
    use pctools_core::technician as tech;
    let fail = |e: String| anyhow::anyhow!(e);
    match what {
        TechnicianCommand::SetUp { folder } => {
            let at = pctools_win::technician::set_up(folder).map_err(fail)?;
            logger.info(format!("Stick set up in {}", at.display()));
            say(
                cli,
                format!("Ready. Start PC Tools from {} on the PC you want to check.", at.display()),
            )?;
        }
        TechnicianCommand::Collect { note } => {
            let report = build_report(&WindowsProbe, &ReportOptions::default());
            let journal = logger.journal().map(|j| j.read()).unwrap_or_default();
            let saved = tech::collect(&pctools_win::output_dir(), &report, &journal, note).map_err(fail)?;
            logger.info(format!("Report collected: {}", saved.report.display()));
            emit(cli, &saved, |s| {
                format!(
                    "Report:           {}\nFor the owner:    {}\n",
                    s.report.display(),
                    s.summary.display()
                )
            })?;
        }
        TechnicianCommand::Compare { dir, html } => {
            let dir = dir.clone().unwrap_or_else(pctools_win::output_dir);
            let found = tech::read_dir(&dir).map_err(fail)?;
            if let Some(file) = html {
                std::fs::write(file, tech::comparison_html(&found)).with_context(|| format!("could not write {}", file.display()))?;
            }
            emit(cli, &found, text::comparison)?;
        }
    }
    Ok(exit::SUCCESS)
}

/// `path` as given, or a dated file inside it (or in the current folder).
fn report_path(report: &pctools_core::health::HealthReport, path: Option<&std::path::Path>, format: Option<&str>) -> Result<PathBuf> {
    use pctools_core::report::{Format, file_name};
    let format = match format.map(str::to_ascii_lowercase).as_deref() {
        None | Some("html") => Format::Html,
        Some("json") => Format::Json,
        Some("csv") => Format::Csv,
        Some(other) => anyhow::bail!("unknown format '{other}': use html, json or csv"),
    };
    let dir = match path {
        Some(p) if !p.is_dir() => {
            if Format::from_path(p).is_none() {
                anyhow::bail!("{} must end in .html, .json or .csv", p.display());
            }
            return Ok(p.to_path_buf());
        }
        Some(p) => p.to_path_buf(),
        None => PathBuf::from("."),
    };
    Ok(dir.join(file_name(report, format)))
}

#[derive(Serialize)]
pub struct StorageReport {
    pub drives: Vec<pctools_core::model::DiskSpace>,
    pub usage: Option<pctools_core::usage::DiskUsage>,
    /// Where each drive's use is heading, from the recorded history.
    pub forecasts: Vec<(String, pctools_core::diskhistory::Forecast)>,
}

/// `--path`, or the user's profile folder.
fn folder_or_profile(path: Option<&PathBuf>) -> Result<PathBuf> {
    match path {
        Some(p) => Ok(p.clone()),
        None => std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .context("no user profile folder; pass --path"),
    }
}

fn emit<T: Serialize + ?Sized>(cli: &Cli, value: &T, render: impl Fn(&T) -> String) -> Result<()> {
    if cli.quiet {
        return Ok(());
    }
    if cli.json {
        println!("{}", json::to_string(&json::Envelope::data(&cli.name, value)));
    } else {
        print!("{}", render(value));
    }
    Ok(())
}

#[derive(Serialize)]
struct Said {
    message: String,
}

/// A one-line result, as `{"message": …}` under --json.
fn say(cli: &Cli, message: String) -> Result<()> {
    emit(cli, &Said { message }, |s| format!("{}\n", s.message))
}
