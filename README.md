<div align="center">

# PC Tools

**Windows maintenance and diagnostics in one small native app.**

A health score with the reasons behind it, where your disk space went, and a security check that reads and never changes anything.

[![CI](https://github.com/likeBloodMoon/pctools/actions/workflows/ci.yml/badge.svg)](https://github.com/likeBloodMoon/pctools/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/likeBloodMoon/pctools?include_prereleases&label=release)](https://github.com/likeBloodMoon/pctools/releases)
![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows)
![Rust](https://img.shields.io/badge/built%20with-Rust-orange?logo=rust)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)

[Download](#download) · [What it checks](#what-v01-checks) · [Command line](#command-line) · [Safety](#safety) · [Roadmap](#roadmap)

</div>

---

PC Tools is a rewrite in Rust of [pc-powershelltools](https://github.com/likeBloodMoon/pc-powershelltools). You download one `.exe` and run it. There is no installer, no execution policy to change and no PowerShell version to worry about. The window stays responsive while it works, because every check runs on a background thread.

> [!NOTE]
> **v0.1 is read-only.** It looks at your PC and tells you what it found. Nothing in this version deletes, disables or changes anything, so it is safe to run on any machine, including a customer's.

## Download

Grab `pctools.exe` from the [latest release](https://github.com/likeBloodMoon/pctools/releases/latest) and double-click it. `pctools-cli.exe` is the same engine for the terminal and scheduled tasks.

Each release ships a `SHA256SUMS` file. To check a download before you run it:

```powershell
(Get-FileHash .\pctools.exe -Algorithm SHA256).Hash.ToLower()
Get-Content .\SHA256SUMS
```

The two hashes should match. If they don't, delete the file.

> [!TIP]
> Windows SmartScreen may warn about the `.exe` until releases are code-signed. Click **More info**, then **Run anyway**. Signing is planned once the project qualifies for a free open-source certificate.

## What v0.1 checks

| Page | What you get |
|---|---|
| **Dashboard** | A score out of 100, a grade, and a list of what pulled the score down, worst first. Each finding says where to go next. |
| **Storage** | Free space per drive with a plain grade (Comfortable, Tight, Low, Critical) and a fast scan for the largest folders and files. Click any result to show it in Explorer. |
| **Health** | Your PC's model, Windows build, CPU, memory, firmware and Secure Boot; disk health from Windows' own verdict plus wear and temperature; battery wear; crashes and disk errors from the last 7 days; and every program that starts with Windows. |
| **Security** | Defender, any other antivirus, the three firewall profiles, BitLocker, UAC, SmartScreen and a pending restart. Reported only. |
| **Log** | Everything the session did, also saved to `%LOCALAPPDATA%\PCTools\logs`. |

Maintenance, Network, Software and Preferences are in the sidebar with the version they arrive in.

Some details need administrator rights to read: BitLocker status, SSD wear and the battery's design capacity. PC Tools starts without admin and offers **Restart as admin** when you want those.

### How the score works

The score starts at 100 and loses points for each finding. The penalties are the same as in the PowerShell version, so old and new scores compare directly.

| Finding | Points |
|---|---:|
| A disk Windows marks as failing, or over 80% worn | −30 |
| A drive under 5% free | −25 |
| A crash or unexpected shutdown in the last 7 days | −20 |
| Disk or filesystem errors in the event log | −15 |
| A drive under 10% free | −12 |
| Each security finding (firewall off, UAC off, old signatures…) | −8 |
| A battery under 60% of its design capacity | −8 |
| More than 15 programs starting with Windows | −5 |
| A drive under 20% free | −4 |
| A battery under 80% of its design capacity | −3 |
| A pending restart | −3 |

90 and up is Excellent, 75 Good, 55 Fair, 35 Poor, and anything lower is Critical. If a check can't be read (BitLocker on Windows Home, a battery on a desktop), it costs nothing, and the dashboard tells you how many of the seven checks the score is based on.

## Command line

`pctools-cli` is built for scripts, remote sessions and scheduled tasks.

```powershell
pctools-cli                          # health report (the default)
pctools-cli health --days 30         # look back 30 days for crashes
pctools-cli storage                  # drives, then scan your user folder
pctools-cli storage --path D:\ --top 50
pctools-cli security
pctools-cli system
pctools-cli startup

pctools-cli health --json            # JSON on stdout
pctools-cli --profile Health --quiet # old-style flag; exit code only
```

The exit codes are the same as in the PowerShell CLI, so existing scripts keep working:

| Code | Meaning |
|---:|---|
| `0` | Everything succeeded |
| `1` | Finished with a warning (a check couldn't be read, a folder couldn't be opened) |
| `2` | Failed |
| `3010` | Succeeded, but a restart is required (from v0.5) |

The window takes two optional arguments: `pctools.exe --theme light --page storage`.

## Speed

Every check in the health report runs at the same time, so the report takes as long as its slowest check rather than the sum of all of them. `pctools-cli health` prints which check was slowest, and the JSON output has a timing for each one.

The storage scan reads directories on several threads from one shared queue. A user profile is lopsided, with AppData often holding most of the files, and the shared queue keeps every thread busy instead of leaving one stuck on the biggest folder. It doesn't follow links or junctions, so nothing is counted twice and it can't loop. On a test tree of 194,000 files it finished in 0.16 seconds, about twice as fast as `du` on the same machine. You can stop a scan at any point and keep the partial totals.

## Safety

The rules from the PowerShell version carry over, and later versions are built around them:

- Every action that changes something will show a preview first. Preview and the real run are the same function with a different mode, so what you see is what runs.
- Repairs and resets take a restore point first and stop if one can't be created.
- Service changes and app removal work from allowlists. Some services are on a hard refusal list.
- Security settings are reported and never changed. A maintenance tool that turns off your antivirus looks exactly like malware.
- Startup changes are reversible.
- Risky items (Prefetch, the Winsock reset, `Windows.old`, event logs, app removal) are never part of a profile. You have to pick them by name.
- No telemetry. The only network traffic will be what a network test sends and what an update downloads.
- Local logs, rotated at 2 MB.

## Roadmap

Riskier features come later, and each version stops for testing before the next one starts.

| Version | Adds |
|---|---|
| **v0.1** | Read-only dashboard, health score, storage analysis, security checks ✅ |
| v0.2 | Cleanup (temp files, caches, Recycle Bin…) with a preview of exactly what would be deleted |
| v0.3 | Network diagnostics that name the failing layer, then DNS and adapter settings |
| v0.4 | Startup programs and services, reversible |
| v0.5 | Repair: DISM, SFC and CHKDSK, behind a restore point |
| v0.6 | Windows Update, winget, bloatware from an allowlist, profiles, scheduling, HTML/JSON/CSV reports |

## Building from source

You need Rust 1.88 or newer.

```powershell
git clone https://github.com/likeBloodMoon/pctools
cd pctools
cargo build --release
.\target\release\pctools.exe
```

`cargo test --workspace` runs the unit tests and, on Windows, live tests that call every check on your own machine. They only read, so they're safe to run anywhere. CI runs them on a GitHub Windows runner on every push and prints how long each check took.

```
crates/
  pctools-core   models, health score, disk scan, the action contract, logging (no Windows code)
  pctools-win    WMI, registry and Win32 reads
  pctools-app    the window (egui)
  pctools-cli    the command line
```

Mutating actions from v0.2 on are tested in Windows Sandbox or a VM, never on a main PC.

## License

MIT. See [LICENSE](LICENSE).

PC Tools is provided as is, without warranty. You run it at your own risk.
