# Roadmap

[← Back to the README](../README.md)

Riskier features come later, and each version stops for testing before the next one starts.

| Version | Adds |
|---|---|
| v0.1 | Read-only dashboard, health score, storage analysis, security checks ✅ |
| v0.2 | Cleanup: 16 actions with a preview of exactly what goes, Quick and Storage profiles ✅ |
| v0.3 | Network diagnostics that name the failing layer, a speed test with a bufferbloat grade, Wi-Fi advice, DNS comparison and settings, and a Windows 11 style interface ✅ |
| v0.4 | A Tweaks page: 44 Windows settings with a preview and an exact undo, startup apps, and optional services from an allowlist ✅ |
| v0.5 | Repair: DISM, SFC and CHKDSK in the right order behind a restore point, with live progress, the files SFC couldn't fix by name, and fixes for Windows Update, the print queue, the clock and WMI ✅ |
| v0.6 | A Software page with Windows Update, app updates with winget and built-in app removal from an allowlist; your own profiles; schedules in Task Scheduler; health reports as HTML, CSV or JSON ✅ |

### v0.7: Evidence ✅

- A change journal: every change PC Tools makes is written down with the value before and after, and anything in it can be undone from one History page. Undo checks that nothing else changed the setting since, and says so instead of overwriting.
- Snapshots of how the PC is set up (services, drivers, scheduled tasks, autostarts, installed programs and apps, DNS, proxy and the hosts file), and a "What changed" view that compares any two.
- A crash timeline: blue screens, sudden restarts, hardware errors reported by Windows, and app crashes and hangs, read from the event log, crash dumps and Windows' reliability records. Each crash names the driver it points at, with a plain confidence level.
- Boot history: how long each start took, split into the part before the desktop and the part after, and which app, driver or service Windows found slowing it down.
- Signed releases, packages for the common Windows package managers, and full keyboard and screen reader support.

### v0.8: Explain ✅

- Whole-drive storage scans in seconds: as administrator on NTFS, PC Tools reads the drive's file table in one pass instead of opening every folder, and falls back to the folder walk anywhere else.
- Sleep and battery diagnosis: overnight drain per hour, what kept the PC awake, and what woke it.
- A storage explainer for what Windows itself uses (component store, hibernation file, page file, restore points, reserved storage, old Windows versions), with the safe action for each and the ones to leave alone.
- Disk health over time, with a forecast of when a drive fills up or reaches its rated wear.
- Guided checks that start from the problem you have: slow boot, crashes, battery drain, failing updates.
- A built-in help page for every finding: what it means, how it was found, what to do.

### v0.9: Prove and protect ✅

- A detail view for every run and every item: each repair step with its full output, timing and what it found; each Windows update with its KB article, what it changes, its download and install progress, the result code in plain words and its history on this PC; the same for app updates, cleanups and tweaks. ✅
- Drive details under each drive on Storage, and TRIM or defragmenting through Windows' own optimiser. ✅
- Windows support status: whether this version and edition still gets security updates and until when, and for Windows 10 whether Extended Security Updates are arriving. ✅
- The 2023 Secure Boot certificates: Windows' progress from the registry, and as administrator the firmware's own lists. ✅
- Activation, devices with a problem in Device Manager with their code explained, memory errors from the Windows Memory Diagnostic and the hardware, and Defender exclusions that let a lot through. ✅
- What grew on a drive since the last scan. ✅
- Ctrl+K search for every page, tab, tweak and help page. ✅
- Before and after receipts: cleanups measured in free space, startup and service changes in start time at the next start, with a verdict on History. ✅
- An autostart audit that checks signatures and points out unsigned programs, odd locations, script hosts and anything new since the last snapshot. It reports and never quarantines. ✅
- Backup readiness: System Restore, File History, folder sync and whether a BitLocker recovery key exists. ✅
- A Windows 11 readiness check for Windows 10 PCs. ✅
- Driver list with age and signer, and a one-click driver backup and restore. ✅

### v0.10: Smooth ✅

- A duplicate file finder that never counts hard links twice and never downloads cloud-only files. ✅
- A latency and throttling check for audio crackle and stutter. ✅
- Guided checks for stutter, audio problems and Wi-Fi drops. ✅

### v0.11: Technician ✅

- 23 more settings on Tweaks, with groups for the right-click menu (Copy to folder, Move to folder, hiding entries) and for sound and Bluetooth (absolute volume). ✅
- A technician mode: runs from a USB stick, leaves none of its files behind, collects reports from several PCs, compares them, and writes a plain summary for the PC's owner. ✅
- A privacy overview: which apps used the camera, microphone and location, and what each browser extension may do. ✅
- The firmware's version and age on Health, with a link to the maker's support page. ✅

### v0.12: Classic ✅

- Older parts of Windows brought back, each with a plan and an undo: what is only hidden, Windows' own optional features, and programs copied from an older Windows you have. ✅
- A guided check for an old program or game that won't start, from what its file says it needs. ✅
- Live tests on Windows 11 beside Windows Server. ✅

### v0.13: Play

- Power plans and game profiles, journaled and measured.

### v1.0: Trust release

- An outside security review of everything that runs as administrator or deletes files.
- Reproducible builds and a software bill of materials with every release. ✅
- A stable, versioned JSON format for the command line. ✅
- A documentation site. ✅
- A long-term support branch.

### After 1.0

- An uninstaller that removes what a program leaves behind, always previewed and kept in quarantine. ✅ (in 0.11)
- Check packs: read-only checks anyone can write as data files, with no code to run.
- An optional, separately downloaded on-device assistant that explains findings and never leaves the PC.

These rules hold for every version: read-only by default; every change previewed, journaled and undoable, or clearly marked as permanent before you confirm; security settings reported and never changed; no finding without evidence, so a healthy PC can score 100; nothing running in the background; and no network traffic you didn't start.
