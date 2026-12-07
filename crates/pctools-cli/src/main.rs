//! `pctools-cli`: the same core as the window, for scripts, scheduled tasks
//! and remote sessions. Exit codes match the old PowerShell CLI.

mod text;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use serde::Serialize;

use pctools_core::action::{ActionContext, ActionResult, Mode, Risk};
use pctools_core::exit;
use pctools_core::health::{ReportOptions, build_report};
use pctools_core::log::Logger;
use pctools_core::probe::SystemProbe;
use pctools_core::runner;
use pctools_core::usage::{ScanOptions, ScanProgress, scan};
use pctools_win::WindowsProbe;

#[derive(Parser)]
#[command(
    name = "pctools-cli",
    version,
    about = "Windows health, storage, security and cleanup from the command line.",
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// Print JSON on stdout instead of text.
    #[arg(long, global = true)]
    json: bool,

    /// Print nothing; only set the exit code.
    #[arg(long, short, global = true)]
    quiet: bool,

    /// Run a profile: Health (read-only), Quick or Storage.
    #[arg(long, value_name = "NAME")]
    profile: Option<String>,

    /// Show what a cleanup would delete, and delete nothing.
    #[arg(long, global = true)]
    preview: bool,

    /// Network verdict (arrives in v0.3).
    #[arg(long, conflicts_with = "profile")]
    diagnose: bool,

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
    /// Defender, firewall, BitLocker, UAC, SmartScreen. Reported, never changed.
    Security,
    /// Computer, Windows version, processor, memory, firmware.
    System,
    /// Programs that start with Windows.
    Startup,
    /// Delete caches and leftovers. Use --preview first to see what would go.
    Clean {
        /// Actions to run, by id (see --list). Prefetch, windows-old and
        /// upgrade-leftovers run only when named here.
        ids: Vec<String>,
        /// List every cleanup action and exit.
        #[arg(long)]
        list: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let logger = Logger::new();
    match run(&cli, &logger) {
        Ok(code) => to_exit(code),
        Err(error) => {
            logger.error(format!("{error:#}"));
            if !cli.quiet {
                eprintln!("error: {error:#}");
            }
            to_exit(exit::FAILED)
        }
    }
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
        anyhow::bail!("network diagnostics arrive in v0.3");
    }
    if let Some(name) = &cli.profile
        && !name.eq_ignore_ascii_case("health")
    {
        let Some(profile) = runner::profile(name) else {
            let names: Vec<_> = runner::PROFILES.iter().map(|p| p.name).collect();
            anyhow::bail!("unknown profile '{name}'. Profiles: Health, {}", names.join(", "));
        };
        return clean(cli, logger, profile.actions, true);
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
            emit(cli, &report, text::health)?;
            // The report itself succeeded; a section it could not read is a warning.
            Ok(if report.unavailable.is_empty() {
                exit::SUCCESS
            } else {
                exit::WARNING
            })
        }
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
                let root = match path {
                    Some(p) => p.clone(),
                    None => std::env::var_os("USERPROFILE")
                        .or_else(|| std::env::var_os("HOME"))
                        .map(PathBuf::from)
                        .context("no user profile folder; pass --path")?,
                };
                let options = ScanOptions {
                    top: *top,
                    minimum_size: min_size_mb * 1024 * 1024,
                    ..Default::default()
                };
                let usage = scan(&root, &options, &ScanProgress::default()).with_context(|| format!("cannot scan {}", root.display()))?;
                logger.info(format!("Scanned {} in {} ms", root.display(), usage.duration_ms));
                Some(usage)
            };
            let report = StorageReport { drives, usage };
            emit(cli, &report, text::storage)?;
            let skipped = report.usage.as_ref().is_some_and(|u| u.skipped_folders > 0);
            Ok(if skipped { exit::WARNING } else { exit::SUCCESS })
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
                emit(cli, &action_list(), |l| text::action_list(l))?;
                return Ok(exit::SUCCESS);
            }
            if ids.is_empty() {
                anyhow::bail!("name at least one action (see 'pctools-cli clean --list'), or use --profile Quick");
            }
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            clean(cli, logger, &ids, false)
        }
        Command::Startup => {
            emit(cli, &probe.startup_items()?, |items| text::startup(items))?;
            Ok(exit::SUCCESS)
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
    pctools_win::actions::registry()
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
    let registry = pctools_win::actions::registry();
    let chosen = runner::select(&registry, ids, from_profile)?;
    let mode = if cli.preview { Mode::Preview } else { Mode::Apply };
    let ctx = ActionContext::new(pctools_win::is_elevated());
    let chatty = !cli.quiet && !cli.json;
    let results = runner::run(&chosen, mode, &ctx, logger, |i, action| {
        if chatty {
            eprintln!("[{}/{}] {}…", i + 1, chosen.len(), action.title());
        }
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

#[derive(Serialize)]
pub struct StorageReport {
    pub drives: Vec<pctools_core::model::DiskSpace>,
    pub usage: Option<pctools_core::usage::DiskUsage>,
}

fn emit<T: Serialize + ?Sized>(cli: &Cli, value: &T, render: impl Fn(&T) -> String) -> Result<()> {
    if cli.quiet {
        return Ok(());
    }
    if cli.json {
        println!("{}", serde_json::to_string_pretty(value)?);
    } else {
        print!("{}", render(value));
    }
    Ok(())
}
