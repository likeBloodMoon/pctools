<div align="center">

# PC Tools

**Windows maintenance and diagnostics in one small native app.**

A health score with the reasons behind it, where your disk space went, a cleanup that shows you every file before it goes, and a security check that reads and never changes anything.

[![CI](https://github.com/likeBloodMoon/pctools/actions/workflows/ci.yml/badge.svg)](https://github.com/likeBloodMoon/pctools/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/likeBloodMoon/pctools?include_prereleases&label=release)](https://github.com/likeBloodMoon/pctools/releases)
![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows)
![Rust](https://img.shields.io/badge/built%20with-Rust-orange?logo=rust)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)

[Download](#download) · [What it checks](#what-it-checks) · [Cleanup](#cleanup) · [Command line](#command-line) · [Safety](#safety) · [Roadmap](#roadmap)

</div>

---

PC Tools is a rewrite in Rust of [pc-powershelltools](https://github.com/likeBloodMoon/pc-powershelltools). You download one `.exe` and run it. There is no installer, no execution policy to change and no PowerShell version to worry about. The window stays responsive while it works, because every check runs on a background thread.

> [!NOTE]
> Every page except Maintenance only reads. Maintenance deletes caches and leftovers, and only after you have previewed exactly what will go.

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

## What it checks

| Page | What you get |
|---|---|
| **Dashboard** | A score out of 100, a grade, and a list of what pulled the score down, worst first. Each finding says where to go next. |
| **Storage** | Free space per drive with a plain grade (Comfortable, Tight, Low, Critical) and a fast scan for the largest folders and files. Click any result to show it in Explorer. |
| **Health** | Your PC's model, Windows build, CPU, memory, firmware and Secure Boot; disk health from Windows' own verdict plus wear and temperature; battery wear; crashes and disk errors from the last 7 days; and every program that starts with Windows. |
| **Security** | Defender, any other antivirus, the three firewall profiles, BitLocker, UAC, SmartScreen and a pending restart. Reported only. |
| **Log** | Everything the session did, also saved to `%LOCALAPPDATA%\PCTools\logs`. |

Network, Software and Preferences are in the sidebar with the version they arrive in.

Some details need administrator rights to read: BitLocker status, SSD wear and the battery's design capacity. So do the system cleanup locations. PC Tools starts without admin, marks what needs it, and offers **Restart as admin**.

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

## Cleanup

The Maintenance page lists 16 cleanup actions. Pick some, or start from the Quick or Storage profile, and press **Preview**. Each action then shows what it would delete and how much space that frees. **Clean now** appears only for a preview of exactly what is ticked: change a checkbox and you preview again.

| Action | What goes | In profiles |
|---|---|---|
| Temporary files | Your temp folder and `C:\Windows\Temp`, except anything from the last 24 hours | Quick, Storage |
| Recycle Bin | Everything in it, on every drive | Quick, Storage |
| Browser caches | Chrome, Edge, Brave, Vivaldi, Opera and Firefox caches, every profile. Logins, history and bookmarks stay. | Quick, Storage |
| DNS cache | Cached website addresses. Frees no space. | Quick |
| App caches | Web caches of Discord, Slack, Teams (classic), VS Code and Steam | Storage |
| Windows Update downloads | Updates that are already installed. The update service is paused and restarted. | Storage |
| Delivery Optimization | Update pieces Windows keeps to share with other PCs | Storage |
| Crash dumps | `MEMORY.DMP`, live kernel reports and queued error reports. Minidumps stay. | Storage |
| Old Windows logs | CBS, DISM, setup and update logs older than a week, and CHKDSK fragments | Storage |
| Thumbnail cache | Explorer's thumbnail and icon caches | Storage |
| Graphics shader caches | DirectX, NVIDIA, AMD and Intel shader caches, often several GB | |
| Developer caches | npm, Yarn, pip, NuGet, Go, Cargo and Gradle download caches | |
| Component store | Superseded update components, cleaned by DISM. Takes 5 to 30 minutes. | |
| Prefetch | Windows' record of how programs start | by name only |
| Previous Windows installation | `Windows.old`, once it is at least 10 days old | by name only |
| Windows upgrade leftovers | `$Windows.~BT`, `$Windows.~WS`, `ESD` and other setup folders | by name only |

The list goes further than the old PowerShell version. It draws on the categories Windows' own Disk Cleanup registers, on Storage Sense, on BleachBit's cleaners and on the folders NVIDIA, AMD and Intel document for their shader caches.

A few things are left out on purpose. Minidumps are small and are the only evidence after a blue screen. Event logs hold the crash history the Health page reads. Spotify's cache shares a folder with your offline downloads. Downloads and Documents hold your files, so they aren't junk.

Every location goes through the same engine, with these rules:

- The preview and the real run are the same walk, so the preview can't promise what the cleanup won't do.
- A filesystem root or a protected folder (Windows, System32, Program Files, your profile, AppData itself) is refused outright. The check ignores letter case and trailing slashes.
- Links and junctions are never followed, so a cleanup can't wander out of the folder it was given.
- Files in use are left in place and counted. The result tells you, for example, to close Chrome to clear the rest.
- Services that are paused for a cleanup are started again afterwards, even if the cleanup fails.
- Taking ownership of `Windows.old` uses the Administrators group's SID, so it works on German, Hungarian or any other language of Windows.

On a test tree of 194,000 files the preview took 0.3 seconds and deleting everything took 14 seconds, against 20 seconds for `rm -rf` on the same machine.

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

pctools-cli clean --list                     # every cleanup action
pctools-cli --profile Quick --preview        # what Quick would delete
pctools-cli --profile Storage                # run it
pctools-cli clean shader-cache dev-caches    # pick actions by name
pctools-cli clean windows-old --preview      # by-name-only actions work here
```

The exit codes are the same as in the PowerShell CLI, so existing scripts keep working:

| Code | Meaning |
|---:|---|
| `0` | Everything succeeded |
| `1` | Finished with a warning (a check couldn't be read, an action needed admin rights) |
| `2` | Failed |
| `3010` | Succeeded, but a restart is required |

The window takes two optional arguments: `pctools.exe --theme light --page storage`.

## Speed

Every check in the health report runs at the same time, so the report takes as long as its slowest check rather than the sum of all of them. `pctools-cli health` prints which check was slowest, and the JSON output has a timing for each one.

The storage scan reads directories on several threads from one shared queue. A user profile is lopsided, with AppData often holding most of the files, and the shared queue keeps every thread busy instead of leaving one stuck on the biggest folder. It doesn't follow links or junctions, so nothing is counted twice and it can't loop. On a test tree of 194,000 files it finished in 0.16 seconds, about twice as fast as `du` on the same machine. You can stop a scan at any point and keep the partial totals.

## Safety

- Nothing is deleted without a preview. In the window, **Clean now** only exists for a preview of exactly what is ticked.
- Actions that give up something for good (Prefetch, `Windows.old`, upgrade leftovers) are never part of a profile. In the window you also have to tick "I understand this cannot be undone".
- Repairs and resets (from v0.5) take a restore point first and stop if one can't be created.
- Service changes and app removal (from v0.4 and v0.6) work from allowlists, with a hard refusal list for services that break Windows.
- Security settings are reported and never changed. A maintenance tool that turns off your antivirus looks exactly like malware.
- No telemetry. The only network traffic will be what a network test sends and what an update downloads.
- Everything is logged to `%LOCALAPPDATA%\PCTools\logs`, rotated at 2 MB.

## Roadmap

Riskier features come later, and each version stops for testing before the next one starts.

| Version | Adds |
|---|---|
| v0.1 | Read-only dashboard, health score, storage analysis, security checks ✅ |
| **v0.2** | Cleanup: 16 actions with a preview of exactly what goes, Quick and Storage profiles ✅ |
| v0.3 | Network diagnostics that name the failing layer, then DNS and adapter settings. A redesigned interface. |
| v0.4 | Startup programs, services and Windows preferences, plus a Tweaks page: privacy, telemetry, ads and suggestions, Copilot and Recall, gaming and visual settings. Every tweak shows what it changes first and has its own undo |
| v0.5 | Repair: DISM, SFC and CHKDSK, behind a restore point |
| v0.6 | Windows Update, winget, bloatware from an allowlist, your own profiles, scheduling, HTML/JSON/CSV reports |

## Building from source

You need Rust 1.95 or newer.

```powershell
git clone https://github.com/likeBloodMoon/pctools
cd pctools
cargo build --release
.\target\release\pctools.exe
```

`cargo test --workspace` runs the unit tests and, on Windows, live tests that call every check and preview every cleanup on your own machine. Those only read. The tests that really delete run only when `PCTOOLS_DESTRUCTIVE_TESTS=1` is set, which CI does on its throwaway GitHub Windows runner, so running the tests on your own PC never cleans anything.

```
crates/
  pctools-core   models, health score, disk scan, the action contract, logging (no Windows code)
  pctools-win    WMI, registry and Win32 reads
  pctools-app    the window (egui)
  pctools-cli    the command line
```

Actions that change things are tested on CI runners, in Windows Sandbox or in a VM, never on a main PC.

## License

MIT. See [LICENSE](LICENSE).

PC Tools is provided as is, without warranty. You run it at your own risk.
