<div align="center">

<img src="assets/pctools-256.png" width="112" alt="">

# PC Tools

**Windows maintenance and diagnostics in one small native app.**

It tells you what is wrong with a PC and why, shows you every change before it makes it, and can undo what it changed.

[![CI](https://github.com/likeBloodMoon/pctools/actions/workflows/ci.yml/badge.svg)](https://github.com/likeBloodMoon/pctools/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/likeBloodMoon/pctools?include_prereleases&label=release)](https://github.com/likeBloodMoon/pctools/releases)
![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows)
![Rust](https://img.shields.io/badge/built%20with-Rust-orange?logo=rust)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)

[Website](https://pctools-docs.vercel.app) · [Download](#download) · [What it does](#what-it-does) · [Safety](#safety) · [Documentation](#documentation) · [Command line](#command-line) · [Roadmap](docs/roadmap.md)

<img src="docs/images/dashboard.png" alt="The Dashboard: a health score, four tiles and a list of what to look at" width="860">

<sub>The Dashboard, shown with sample data.</sub>

</div>

---

You download one `.exe` and run it. There is no installer, nothing runs in the background, and it never goes online unless you ask it to. It is a rewrite in Rust of [pc-powershelltools](https://github.com/likeBloodMoon/pc-powershelltools).

## What it does

- **Health score with reasons.** A score out of 100 and the findings that pulled it down, worst first, each with a button to where it is fixed.
- **Start from the problem.** Pick "It starts slowly", "It crashes or freezes", "Games or video stutter", "Sound crackles or cuts out", "Wi-Fi keeps dropping", "The battery drains", "Updates fail" or "An old program or game won't start", and get what was found, marked likely, possible or a lead, with the evidence.
- **Storage.** Free space per drive, a fast scan for the largest folders and files, and files with identical bytes.
- **Cleanup with a preview.** 16 cleanup actions that show every file before anything is deleted.
- **Network.** Which part of the connection fails, a speed test that also measures lag under load, Wi-Fi signal and channels, and DNS.
- **Tweaks.** 68 Windows settings for privacy, ads, AI features, the right-click menu, Bluetooth sound and more, each with a preview and an exact undo, plus startup apps and optional services.
- **Repair and software.** DISM, SFC and CHKDSK in the right order behind a restore point; Windows Update, app updates with winget, built-in app removal, and driver backup.
- **Uninstaller.** Runs a program's own uninstaller, then finds what it left behind and moves it to a quarantine you can put back.
- **Classic Windows.** Brings back Photo Viewer, classic Notepad, Media Player Legacy, .NET 3.5, DirectPlay and more, from Windows itself or an older Windows you have.
- **Several PCs.** Runs from a USB stick without leaving its files behind, saves a report of each PC, writes a plain page for its owner, and compares them all.
- **History.** Every change PC Tools made, with Undo, and whether a cleanup or startup change actually helped.

<table>
<tr>
<td width="33%"><a href="docs/diagnose.md"><img src="docs/images/guided-check.png" alt="A guided check for Wi-Fi that keeps dropping"></a><br><sub><b>Guided checks</b> say what was found and how sure it is.</sub></td>
<td width="33%"><a href="docs/diagnose.md"><img src="docs/images/stutter.png" alt="The Stutter check after a 15-second measurement"></a><br><sub><b>Stutter</b> measures for 15 seconds what holds the PC up.</sub></td>
<td width="33%"><a href="docs/storage.md"><img src="docs/images/identical-files.png" alt="Identical files on the Storage page"></a><br><sub><b>Identical files</b> are compared byte for byte.</sub></td>
</tr>
</table>

Press **Ctrl+K** anywhere to find any page, tab, tweak or help page by name.

## Download

Grab `pctools.exe` from the [latest release](https://github.com/likeBloodMoon/pctools/releases/latest) and double-click it. `pctools-cli.exe` is the same engine for the terminal and scheduled tasks. The release zip has both.

With [Scoop](https://scoop.sh):

```powershell
scoop install https://raw.githubusercontent.com/likeBloodMoon/pctools/main/packaging/scoop/pctools.json
```

Only download PC Tools from this repository's releases. Any other site offering it is not this project.

Each release ships a `SHA256SUMS` file. To check a download before you run it:

```powershell
(Get-FileHash .\pctools.exe -Algorithm SHA256).Hash.ToLower()
Get-Content .\SHA256SUMS
```

The two hashes should match. If they don't, delete the file.

> [!TIP]
> Windows SmartScreen may warn about the `.exe` until releases are code-signed. Click **More info**, then **Run anyway**. Signing is planned once the project qualifies for a free open-source certificate.

## Safety

- Most of PC Tools only reads. Where it changes something, it shows a plan or a preview first.
- Every change is written to a journal with its value before and after, and can be undone from History unless it was clearly marked as permanent before you confirmed.
- Repairs make a restore point before they start, and stop if one can't be made.
- Security settings are reported and never changed.
- No telemetry, no accounts, nothing running in the background.

The full list, the places it can reach online and the code signing policy are in [Safety and trust](docs/safety.md). Found a security problem? See [SECURITY.md](SECURITY.md).

## Documentation

All of it is also on the [documentation site](https://pctools-docs.vercel.app), with search.

| | |
|---|---|
| [What each page shows](docs/pages.md) | Every page in one table, and how the health score is worked out |
| [Diagnose](docs/diagnose.md) | Guided checks, crashes, start-up times, the Stutter check, the autostart audit and the privacy overview |
| [Storage](docs/storage.md) | Identical files: how they are compared and what is skipped |
| [Cleanup, profiles and reports](docs/cleanup.md) | The 16 cleanup actions, your own profiles, schedules and health reports |
| [Network](docs/network.md) | The connection check, speed test, Wi-Fi and DNS |
| [Tweaks](docs/tweaks.md) | The 68 settings, startup apps and services, and how undo works |
| [Repair](docs/repair.md) | DISM, SFC, CHKDSK and the common fixes |
| [Software](docs/software.md) | Windows Update, app updates, the uninstaller, built-in apps, drivers and older parts of Windows |
| [History](docs/history.md) | The journal, Undo, "Did it help?" and what changed on the PC |
| [Technician mode](docs/technician.md) | Several PCs from one USB stick: reports, a page for the owner, a comparison |
| [Design](docs/design.md) | How the app and the website should look, and why |
| [Command line](docs/command-line.md) | Every `pctools-cli` command with examples |
| [JSON for scripts](docs/json.md) | The `--json` format, what stays stable and every field |
| [Safety and trust](docs/safety.md) | The safety rules, code signing and how it stays fast |
| [Roadmap](docs/roadmap.md) | What each version added and what comes next |
| [Building from source](docs/building.md) | Building and testing it yourself |

What changed in each version is in the [changelog](CHANGELOG.md).

## Command line

`pctools-cli.exe` is the same engine for the terminal and scheduled tasks:

```powershell
pctools-cli health                       # the score and its reasons
pctools-cli check wifi-drops             # a guided check: also slow-start, crashes, battery, updates, stutter, sound, old-program
pctools-cli classic list                 # older parts of Windows and which can come back
pctools-cli duplicates --path D:\Photos  # identical files, reported only
pctools-cli --profile Quick --preview    # what a cleanup would delete, deleting nothing
```

Every command is in [Command line](docs/command-line.md). With `--json` each one prints a versioned document described in [JSON for scripts](docs/json.md).

## Building from source

```powershell
git clone https://github.com/likeBloodMoon/pctools
cd pctools
cargo build --release
```

More in [Building from source](docs/building.md).

## License

MIT. See [LICENSE](LICENSE).

PC Tools is provided as is, without warranty. You run it at your own risk.
