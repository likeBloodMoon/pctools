# Changelog

## Unreleased

## 0.11.0

- **Technician mode**, for several PCs from one USB stick. With a folder named `PC Tools data` beside the program, PC Tools keeps everything it writes on the stick, with a separate folder per PC so undo values never mix, and none of its files on the PC. A new Technician page (in the sidebar on a stick, in Ctrl+K everywhere) sets up a stick, checks a PC, writes its owner a page in plain words (how it is doing, what was done today, what still needs attention) and compares every PC checked so far, worst first. Schedules are refused there, since the program leaves with the stick. CLI: `technician set-up`, `technician collect`, `technician compare`. See [Technician mode](docs/technician.md).
- **23 more settings on Tweaks**, 67 in all, with two new groups. *Right-click menu* adds Copy to folder, Move to folder and Open Command Prompt here, and hides Ask Copilot, Edit with Notepad, Paint and Clipchamp, Cast to Device, Give access to and the Store search for unknown files. *Sound and Bluetooth* turns off Bluetooth absolute volume, the lower volume during calls and the startup sound. The other groups gain compact view, no check boxes, the same layout for every folder, no "- Shortcut" in new shortcuts, details while copying, taskbar buttons that never combine, seconds on the clock, a Print Screen key that only copies, no snap layouts on the maximize button, full-quality wallpaper, a clear sign-in screen and Windows Photo Viewer. Each shows its registry values first and switches back like the rest.
- **Find a setting on the page**: Tweaks has a list of groups and a filter box above the settings.
- **Fixed: undoing a tweak could remove other programs' entries.** When a tweak had to create a registry key, its undo deleted that key with everything in it. If another program, or another tweak, had put something there since, that went too: undoing "Full right-click menu" on an account that had no `Software\Classes\CLSID` key of its own removed every entry added to it later. Undo now removes only its own values and the keys it created that are empty.
- **Fixed: `scoop install` failed**, because the manifest had a placeholder where the checksum of 0.10.0 belongs.
- **JSON you can build on.** `--json` now prints one document in the same envelope for every command: `schema`, `command`, `pctools` (the version) and `data`, or `error` with the reason when the command failed, so a script can tell a failure from a result without reading stderr. Commands that only confirmed something (saving a profile, adding a schedule, backing up drivers, `report`) used to print a line of text even with `--json`; they now answer with `data.message` or `data.path`. `report --format json` saves the same envelope. Schema 1 promises every field listed in `docs/json/`: fields may be added, and removing, renaming or retyping one raises the schema to 2. A test runs the commands and fails if a promised field is gone. This changes the shape of the old output: what was the whole document is now under `data`. See [JSON for scripts](docs/json.md).
- **Reproducible from any folder.** Releases are built by `build/reproducible.ps1`, which writes the checkout's folder and the Cargo home into the programs as `.` and `/cargo`. Before, only a rebuild from the same folder as GitHub's runner matched the release byte for byte, and crates' paths named the Cargo home. A weekly workflow builds twice from two folders with two Cargo homes and fails if the programs differ.
- **A software bill of materials** with each release: `pctools-sbom.spdx.json` lists every crate with its version and licence, attested to the two programs.

## 0.10.0

This release also brings everything listed under 0.9.0 and 0.8.0 below, which were not released on their own.

- **Identical files** on Storage: finds files with exactly the same bytes under a folder (your user folder unless you pick another), largest waste first, with what keeping one of each would free. Same-size files are narrowed by their first and last few KB, then read side by side and compared byte for byte, so a match is never a hash guess. Several names for one file (hard links) are listed together and count once; a file with more names than the search found is asked for all of them, so names outside the folder are shown and the file isn't counted as space you'd get back. Files only in OneDrive or another cloud, and files marked offline, are counted and never opened, and every file is opened as the name itself and never recalled, so nothing is downloaded and a link that takes a file's name isn't followed; Windows still hands over the real bytes of files it compressed. The space you could get back is what the copies take on disk, so compressed and sparse copies count for what they really free. Links and junctions aren't followed, a file that changes while it's read is left out, and Windows, Program Files, ProgramData, the Recycle Bin and System Volume Information are left out, compared by real path so a short name or a junction doesn't get around them. Each copy shows in Explorer or copies its path; nothing is deleted. Stop keeps the groups already compared. CLI: `duplicates`.
- **Stutter**, a new tab on Diagnose, for sound that crackles and games or video that stutter. It measures for 15 seconds, with live progress and Stop, while you play what stutters: how late a high-priority program thread wakes from a 1 ms timer, how much of each processor's time drivers take (DPCs and interrupts, every processor group), each processor's speed against its rated speed and any limit on it, the power plan's maximum processor state, battery and energy saver, the firmware's speed limits from the last 7 days, and memory. It then says in one sentence whether something held programs up or slowed the processor down, judging delays against Windows' 10 ms sound blocks and the 2.7 ms smallest block of its HD Audio driver, with a finding and a help page for each cause. It needs no administrator rights, only reads, and never names a driver it didn't measure. CLI: `latency`.

- **Three more guided checks** on Diagnose, Start here: "Games or video stutter", "Sound crackles or cuts out" and "Wi-Fi keeps dropping". Each leads with one line that counts its findings, and marks every finding likely, possible or a lead. Stutter and sound reuse the session's stutter measurement and say how old it is, or offer to measure with progress and Stop, and meanwhile report what PC Tools already knows: memory, a nearly full or failing disk, startup apps and old graphics drivers for stutter; sound devices with a problem code and old sound drivers for sound. Wi-Fi drops counts WLAN AutoConfig disconnects over 7 days, or as far back as the log goes, by event number and reason code, apart from those during sleep or Modern Standby, and reads the signal, how busy the channel is, the power plan's Wi-Fi power saving and the adapter's driver and state. Without Wi-Fi it says so. Each says what it can't see, and a reading that is missing (no measurement, a log that is off, location access off) keeps the headline from calling the result clean. Left out on purpose: a pending restart and the Game Bar's recording for stutter. CLI: `check stutter`, `check sound` (with `--seconds`) and `check wifi-drops`.
- **Links go where they say**: the Dashboard's Open buttons and tiles land on the page, tab and row that deal with the finding, scroll it into view and outline it for a moment: a full drive opens the scan on Storage with that drive filled in, a pending restart opens Windows Update, crashes open Diagnose › Crashes, startup apps open Tweaks › Startup apps, and BitLocker, backups, devices and the other checks open their row on Health. Health, Diagnose and History have buttons where they used to say "on the Tweaks page", and a help page whose advice is on another page has a button to it. Ctrl+K also finds every tab of Diagnose, History and Software, "Where did the space go?", DNS settings and the DNS cache, and puts pages and tabs above help pages.
- **Health opens with what needs a look**: a main card counts the findings and lists the worst, each with a button to its row, with Check again on the right. Security rows say On, Off or Partly in a badge with a help page, like the rows above them; folder sync that covers some folders says Partly, not Missing.
- **The main action stays in sight**: on Maintenance and on Software's lists, the selection count and Preview sit in a bar under the page while the list scrolls. A preview that finds nothing to free says what Clean now will still do, and each row keeps its description with the preview's result under it. "Clear selection" sits beside the count, and "Chosen by name only" is called "Can't be undone".
- **Tweaks read without double negatives**: each tweak says Applied, Not applied or Partly applied, and History says "Applied: Turn off the advertising ID" and "Undone: …"; changes recorded by earlier versions read the same. "6 of 44 applied" heads the list, the list keeps to a narrower column on a wide window, and a service's "Manual" is called "Start when needed".
- **One way to say "needs administrator"**: the row has a "Needs admin" badge, with the reason on hover and for screen readers, and what would change Windows is disabled with the reason beside it, on Maintenance, Tweaks, Network, Repair, Storage and Software. Seeing a preview needs no rights on Network and Tweaks alike; on Maintenance such items stay picked, are counted as skipped and are skipped by the run, so a profile saved without admin keeps them. A preview of a change looks the same on Network and Tweaks, inside its row with Apply and Cancel, and "Reset the network stack" has a section of its own. Every plan-first button says Preview, and every refresh says Check again, at the top right.
- **Smaller things**: Storage lists the scan right under the drives; Windows.old says "None" when there is none, and "Not yet", with its real size, until it can be removed; a drive has the same colour in its meter and in the chart, and chart bars use the status colours; dates PC Tools writes read "12 Dec 2026", with the weekday only over a day's entries (schedule times stay as Task Scheduler gives them, in the PC's own date format); History shows each change with its page's icon; within a row, Tab goes left to right; stat tiles that open nothing are no Tab stop; Identical files and Stutter use the same controls as the rest of the app.

## 0.9.0

Released as part of 0.10.0.

- **Step by step**: every Windows Update install, app update, app removal, repair and cleanup has a small arrow under it that opens its steps as a timeline: what ran, for how long, how far along it is, what it found and what the tool printed. It opens by itself when a step fails, and "Copy all" puts the whole run on the clipboard.
- **Windows and hardware**, a new part of Health, reported beside the score without changing it. Each part is read on its own and says why when it can't be:
  - **Windows support**: the version and edition against Microsoft's end dates, so a PC still on Windows 11 24H2 Home or Pro is told it has had no security updates since 13 October 2026. On Windows 10 22H2, a cumulative update in the last 45 days counts as proof that Extended Security Updates arrive, which they do until 12 October 2027.
  - **Secure Boot certificates**: Microsoft's 2011 certificates expired in 2026. Windows' own progress is read from the registry; as administrator PC Tools also reads the firmware's db and KEK lists and looks for the 2023 certificates by name.
  - **Activation**: activated or not, and where the licence came from (the PC's maker, retail, volume).
  - **Devices**: every device with a yellow triangle in Device Manager, with its code in plain words. Disconnected devices are left out; disabled ones are listed apart.
  - **Memory**: how much is in use and promised, the Windows Memory Diagnostic's last result, and memory errors the hardware corrected in 30 days.
  - **Defender exclusions** (as administrator): every folder, file type and program Defender skips, with the ones that let a lot through pointed out (a whole drive, Temp, Downloads, AppData, .exe, PowerShell). Never changed.
  - Findings from these appear on the Dashboard with a help page each. CLI: `windows`.
- **Did it help?** on History: before-and-after receipts. A cleanup is measured in free space on the system drive before and straight after; switching off a startup app or a service is measured in how long Windows takes to start (the average of the last three starts) and again at the first start after the change, from Windows' own boot measurements. Each gets a verdict, with a margin for the noise both have on their own. CLI: `receipts`.
- **What starts by itself**, an autostart audit on Diagnose: startup apps, automatic services from other makers, scheduled tasks outside Microsoft's own folder and hooks into Windows, built on a snapshot so "new since the last snapshot" means what it does on History. Each program's signature is checked offline through WinVerifyTrust, with the signer's name; files in the Windows folder aren't checked one by one. Unsigned programs, ones in Temp, Downloads, Public or a drive's root, script hosts and missing programs are pointed out first. It only reports. CLI: `autostart`.
- **Backups** on Health: System Restore and its newest restore point, File History, whether Desktop, Documents and Pictures sync to OneDrive, and a recovery key for each BitLocker drive (as administrator). Missing pieces join the Dashboard.
- **Windows 11 readiness** on Windows 10 PCs: Windows' own compatibility verdict and its reasons, plus TPM 2.0, UEFI, memory and the system drive.
- **Drivers** on Software: every driver with its provider, version, date and signer, third-party ones first and old ones marked. Back up the third-party drivers to Documents\PC Tools\Driver backups in one click, and restore a backup after a restore point, through Windows' pnputil. CLI: `drivers`, `drivers backup`, `drivers restore --yes`.
- **Cleanup details**: each cleanup opens into what it needs, whether it can be undone, where its last preview found the most, and each time PC Tools ran it.
- **Ctrl+K search**: one box, also in the sidebar, finds any page, tab, tweak or help page by name or by what it is about ("dns", "recall", "bsod") and goes there. A tweak opens and scrolls into view.
- **Each app update opens into its details**: what winget knows about the new version (publisher, licence, description, release notes, with buttons for its links) and when PC Tools updated that app before.
- **What grew since the last scan**: each complete scan of a folder is kept, and the next scan of the same folder says how much it grew or shrank since and which folders account for it, naming the folder inside when it explains most of its parent's change. Changes under 100 MB are left out. The CLI's `storage` prints the same.
- **A cleaner look across the app**: rows that follow each other join into one card with hairlines between them, as Windows 11 Settings groups them, instead of a stack of separate boxes. A row that opens (a drive, a Windows update) opens into the lower part of its own card on a slightly recessed background. Section headings are semibold, badges have more contrast and a fine edge, fact tables are tighter, the selected page in the navigation takes a wash of your accent colour, and the logo is larger. In dark mode the caution colour is a warm amber instead of Windows' bright yellow, and a page's main card is lit by a soft glow of its status colour around the icon or score instead of a wash across the whole card.
- **Each Windows update opens into its details**: links to its KB articles, when Microsoft published it, what kind of update it is, whether it is already downloaded, Microsoft's description, and its history on this PC from Windows Update's own records: every earlier try with its date, result, who started it and, for a failure, the error code in plain words. Facts sit in small tiles, Microsoft's stock description is left out, earlier tries are drawn as a timeline, and a failure is shown first, in a bar that says what the error usually means and, where PC Tools can fix the cause, has a button to that page. A closed row already says "Failed twice". The article opens in your browser as you, not as administrator. CLI: `updates show <KB>`.
- **Each tweak opens into its details**: when it takes effect, whether it needs administrator rights or Windows Pro, and what switching it off does (put back the saved values, or write Windows' defaults when nothing was saved); every registry value it writes with its "on" value and Windows' default; and each time PC Tools changed it on this PC, from the change journal, with undone changes marked. A tweak's preview and result now open as part of its row too.
- **Windows Update installs start straight away.** Installing used to ask Microsoft's servers for the whole list again before downloading anything, which can take several minutes with nothing on screen but "Looking up the updates". It now reads the list Windows Update keeps on the PC, in seconds, and only goes online for an update that isn't in it.
- **Windows Update shows real progress**: the download shows which update, how much of how much and when it is checking the files; the install shows each update's percentage. Each update's result is listed with its error code in plain words. Stop works during the download; an install that has begun is let finish.
- **Drive details**: on Storage, a drive's row opens downwards into what is under the letter: SSD or hard disk and on which bus, the model and serial number, disk and partition number, whether TRIM is on, the disk's health, wear, temperature and hours powered on, the file system and cluster size, the page and hibernation files, and when Windows last optimised it.
- **TRIM and defragmenting**: each drive's details have a button that runs Windows' own optimiser on it, which TRIMs an SSD and defragments a hard disk, with live progress and the optimiser's output in the steps. USB sticks, network drives and FAT drives are left alone. It counts as a change to Windows, so it waits for any other.
- **A step that can't say how far it is shows a sweeping bar** instead of an empty one. Windows Update gives no install percentage for many updates (the Malicious Software Removal Tool scans the PC while it "installs" and jumps from 0 to 100% at the end), and the step now says so, and why that update takes a while.
- **Things on the right of a row line up**: badges ("Tight", "Critical", "Comfortable", "Leave alone"), sizes and On/Off labels sit in fixed-width slots, so meters and values no longer shift from row to row with the length of the text beside them.
- **Checking for updates shows something at once**: while Microsoft's servers are asked, which Windows Update can take minutes over, the page shows what was waiting at Windows Update's last check.
- **Easier to read**: small grey text, grey badges and the light theme's status colours have more contrast, and captions on a page's main card are no longer the faintest grey. A test checks every text colour on the surfaces it is drawn on (the window, cards, rows, badges, InfoBars, a page's main card and a chosen item) at 4.5:1 or better, the WCAG AA level for small text, in both themes. Text in your Windows accent colour, and on its buttons, is lightened or darkened only as far as it needs to reach that; the test covers Windows' 48 accent colours and custom colours of every hue from black to white.
- **Easier to use from the keyboard**: every button, tab, arrow and ? button shows a ring when it has keyboard focus, and a focused button no longer looks disabled. Tab reaches every control on a page (on the Dashboard it used to stop after "Check again"), and the page and the sidebar scroll to whatever the keyboard moves to; a click never makes the page jump. The arrows and ? buttons are easier to hit, and a row that opens also opens from its text.
- **Fits a small window**: at the smallest size the sidebar's page list scrolls above Restart as admin and the theme switch instead of running under them, the Network page fits a 900 px window, and a row's text takes the room its buttons leave instead of wrapping early.
- **Pages agree with each other**: the Dashboard, Health and Diagnose count crashes by one rule. Windows logs a blue screen twice, as an unexpected restart and as a stop-error report; the two count once when they name the same stop code within the same start, and a power loss or hard freeze right after a blue screen still counts on its own. The Startup chart's line is the same "usual" start the verdict gives, and the speed test's chart legend shows the same results as the tiles under it.

## 0.8.0

Released as part of 0.10.0.

- **Storage** reads an NTFS drive's file table directly as administrator, so a whole drive takes seconds instead of minutes. Folders are walked first and switch to the table if the walk takes more than 3 seconds: on a CI runner, Program Files took 113 s to walk and 6 s from the table, with totals within 0.2%. A file with several hard links counts once, under its first name inside what you scanned. Without admin rights, on FAT or exFAT drives and on network shares it walks the folders as before, and the result says which way it was read.
- **Storage** reads only the parts of the file table that are in use, and decodes a name only when the report can show it. Drives that once held many more files than they do now gain the most.
- **Storage** keeps the file table of the last two drives it read for as long as the app is open. Scanning that drive again, or any folder on it, reads only the files the NTFS change journal says changed since, so it takes a moment. Folders in "Largest folders" open on click, and an up arrow goes back one level.
- **Smoother window**: the window queues one frame instead of two, so it answers the mouse a frame sooner; its thread runs a step above normal priority, so a scan using every core can't hold up clicks and animations; progress counters redraw 30 times a second instead of 10; page entrances start part-way visible; and the Log page lays out only the lines in view (a 3,000-line session went from 2.9 ms a frame to 0.1 ms).
- **One change to Windows at a time**: a Windows Update install, a repair, a cleanup, a tweak and an undo used to be able to run together, and Windows Update, DISM and SFC all use the same servicing stack. While one runs, every other start button waits and says what for.
- **A softer, rounder look**: cards, rows, buttons and the navigation use larger corner radii (14, 12 and 8 px, the hero card 18), badges are full pills, and card shadows are lighter and wider. The theme picker is a three-part switch with icons instead of a drop-down.
- **The navigation shows what's going on**: a turning ring next to a page with work in progress, and a count next to Dashboard (findings to look at) and Software (updates waiting).
- **The window remembers** its theme, size, maximized state and the page you were on.
- **Keyboard**: Ctrl+1 to Ctrl+9 open a page (the navigation's tooltips say which), Ctrl+Tab and Ctrl+Shift+Tab step through them, F5 checks again on Dashboard and Health.
- **Storage** shows where a scan is as clickable steps (C: › Users › krist), so going back up more than one level is one click.
- **Scrolling** moves as far per mouse-wheel notch as Windows is set to (100 px at the default of 3 lines), like a browser; egui's fixed 40 px felt slow.
- Fixes from testing on a real PC: "What Windows itself uses" said safe cleanups would free 0 B while crash dumps showed 75.5 MB safe to clean; cleanups that need admin showed "0 B" instead of "not measured"; names in the largest folders and files lists were centred; a rescan emptied the lists and lost the scroll position (the previous result now stays, dimmed); clicks on a Diagnose card's description or a Dashboard tile's text were ignored; a cumulative update showed "up to 90.7 GB" (Windows' maximum counts every variant of the package); uptime read "0d 5h 38m"; Secure Boot read "no" instead of "off"; a USB stick showed as "USB Unspecified"; only the first three drives had a scan shortcut. Update error 0x80242016 (cut off during its restart) now has an explanation.
- **New icon**: a gauge with a health pulse, on the window, the taskbar and the sidebar. Both programs now carry it in the exe, with version details (product, version, description) on the file's Properties page, written by a small build script with no extra crate.
- **Help for every finding**: a ? next to each finding, crash lead, guided step, sleep finding and Windows space item opens a page with what it means, how PC Tools found it, and what to do. 43 topics; the CLI has them as `explain [topic]`.
- **Diagnose, Start here**: pick the problem (it starts slowly, it crashes or freezes, the battery drains, updates fail) and get what usually causes it, worst first, each with a button to where it's fixed. Failed updates are read from the update log and their error codes explained (space, damaged component store, incomplete download, blocked connection, driver rollback...). CLI: `check slow-start|crashes|battery|updates`.
- **Drives over time**: each health check keeps a sample of drive space and disk wear (at most every six hours, about two years' worth). Storage shows a chart of space used over time and says when each drive fills up at its recent pace; Health says when an SSD reaches its rated wear. Forecasts use the median slope between samples, so one big cleanup or download doesn't swing them.
- **Diagnose, Sleep and battery**: battery wear against its design capacity, battery used per hour on each sleep (from Windows' battery report), every wake-up of the last 14 days with what caused it (you, a device, or a timer and who set it), the devices allowed to wake the PC (read language-independently from the power driver), and what keeps the PC awake right now. Plain findings say what to change. CLI: `sleep`.
- **Storage** explains what Windows itself keeps on the system drive: page file, hibernation file, restore points, reserved storage, the component store (measured with DISM on request), Windows.old, upgrade leftovers, downloaded updates, Delivery Optimization and crash dumps. Each says what it is for and whether it is safe to clean, your choice, or best left alone. The CLI has the same as `windows-space`.
- **Charts redrawn** by hand to match the app: soft gradient areas, dashed grid lines, a hover read-out, rounded bars and a five-colour palette that works on both themes. The speed test has a live speedometer on a stretched scale next to one shared timeline for speed and ping, with the idle, download and upload stretches marked. The plotting crate is gone, which makes the exe smaller.
- The window content now grows with the window up to 1440 px and stays centred on big screens, and charts get taller as they get wider.
- **Speed test**: Cloudflare now refuses download requests of 100 MB or more with 403 Forbidden, which made the download half fail. Requests are 50 MB now, and a failed direction shows a dash instead of 0.0 Mbit/s.
- **Network**: the Cloudflare DNS row has a 1.1.1.1 for Families choice: none, block malware (1.1.1.2), or block malware and adult content (1.1.1.3), with their IPv6 addresses. Like every DNS change it is previewed first and can be undone from History.
- Disk health asks each disk for its wear and error counters separately, which works on Windows builds where the single list comes back empty.
- The boot page says plainly when an edition of Windows doesn't keep boot measurements.

## 0.7.0

Evidence, and a livelier window.

- **History**: every change PC Tools makes is written to a journal (`journal.jsonl`) with how to undo it, or a note that it is permanent. Undo goes back through the code that made the change, and only if the setting is still as PC Tools left it. Lines are only ever added, and a damaged line is skipped.
- **What changed on this PC**: snapshots of what starts with Windows, services, drivers, scheduled tasks, programs, Store apps, proxy, DNS, `hosts`, hooks into Windows and trusted root certificates, compared side by side. One a day is taken when the tab is opened; the newest 12 are kept. Parts that couldn't be read never look like removals.
- **Diagnose, Crashes**: blue screens, freezes, power losses, hardware errors and app crashes and hangs over 30 days, with Windows' stability index. Small crash dumps are read directly (stop code, where the processor stopped, parameters, drivers on the stack), Windows' own modules are set aside by their publisher, and what's left becomes leads with a confidence. One blue screen logged twice counts once.
- **Diagnose, Start-up**: each start split into before and after the desktop, Windows' own "slower than usual" flag, and the apps, drivers and services that slowed it.
- A new look: each page enters with a short fade, the navigation pill and tab underlines slide, switches and check boxes animate, the health score counts up as its ring fills, meters fill and glide, loading cards shimmer, and rows and tiles ease into their hover colour. Page headers carry their icon, each page's main card gets a wash of its status colour, and cards have a soft shadow. Motion follows Windows' Animation effects setting.
- Keyboard focus rings on custom controls, and screen readers are told what each switch, check box and page link is.
- `pctools-cli crashes`, `boot`, `history [undo N]` and `snapshot [take|list|diff]`.
- Releases: a pinned toolchain, locked dependencies, reproducible PE timestamps, a zip with both programs, build provenance attestations, a Scoop manifest and `SECURITY.md`.

## 0.6.0

Software, your own profiles, schedules and reports.

- A Software page in place of the last placeholder, with three tabs.
- Windows Update: what is waiting and what is optional, with KB numbers, severity, download size and whether a restart may follow; the last successful install; a restart still pending; a pause set in Settings, which is reported and left alone. Installs only the updates you tick, after a plan.
- App updates through winget. Its table is read by position in any display language, with East Asian characters counted as two columns, and ids winget cut short are filled in from `winget export` when only one fits. winget's error codes are explained in words.
- Built-in apps: 29 preinstalled apps, Copilot among them, each with what you lose without it. Removed for your account only, with no admin rights needed, and each one keeps a Get it back button for its Microsoft Store page. A never list (the Store, App Installer, Windows Security, Terminal, Notepad, Calculator, Photos, Paint, the Snipping Tool, the shell, frameworks) wins over the allowlist, and system packages are skipped.
- Your own profiles: save the ticked cleanup actions under a name; they work wherever Quick and Storage do, with the same rule that actions you can't undo stay out.
- Schedules through Task Scheduler, in its own `PC Tools` folder: daily, weekly or monthly, a profile or a saved health report. Runs only while you are signed in, so no password is stored; a missed run happens at the next chance; on battery it waits. The list shows the next run and the last result in words.
- The health report as HTML (one page, nothing loaded from the internet, light and dark, prints cleanly), CSV (formula characters defused) or JSON, from the Health page or `pctools-cli report`.
- `pctools-cli updates`, `apps updates|upgrade|removable|remove|removed`, `report`, `profiles list|save|delete` and `schedule list|add|remove|run`.
- Output of the Windows tools PC Tools runs now includes their error messages.

## 0.5.0

Repair.

- A Repair page. **Check and repair** runs DISM /RestoreHealth, then SFC /scannow, then CHKDSK /scan, after showing the plan, with a progress bar fed by DISM's and SFC's own percentages and a step counter.
- Three checks that change nothing (DISM /ScanHealth, SFC /verifyonly, CHKDSK /scan) and seven fixes: repair the image, repair system files, repair the drive at the next restart, reset Windows Update, clear stuck print jobs, sync the clock, and check and repair WMI.
- The files SFC could not repair are listed by name, read from the lines it wrote to CBS.log during this run. SFC's own output is only used when the log can't be read, and an outcome that can't be read is never reported as success.
- A System Restore point is made before every fix that changes Windows, and the run stops if that fails. Windows' one-a-day limit on restore points is lifted only for that moment. Going ahead without one is a separate, explicit choice.
- The Windows Update reset renames the download folder and catroot2 instead of deleting them, and the services it stops are started again even if a step fails.
- Stop ends a check at once but never cuts a repair off halfway.
- `pctools-cli repair <ids>`, `repair --list`, `repair --points`, `--profile Repair` and `--no-restore-point`. Long repairs print their progress.
- Windows tools' output is read as it arrives, in UTF-16 or UTF-8.

## 0.4.0

Tweaks, startup apps and services.

- A Tweaks page replaces the Preferences placeholder, with three tabs: Settings, Startup apps and Services.
- 44 Windows settings as switches in eight groups: privacy, ads and suggestions, AI features (Recall, Click to Do, Notepad, Paint, Widgets), File Explorer, taskbar and Start, gaming and input, look and feel, and system. Each shows whether it is on, off or partly on, and previews every registry value it would change before anything is written.
- Switching a tweak off restores exactly what was there before PC Tools switched it on, deleting the values and keys it added. Without a saved copy it writes Windows' defaults, and the preview says so. Every write is read back.
- No tweak touches Defender, SmartScreen, the firewall, UAC, BitLocker or Windows Update; a test enforces it. "Hide Recommended in Start" is marked Pro and up and disabled on Windows Home, which ignores the policy.
- Startup apps switch on and off the way Task Manager does, in the right place for each entry (your own or all users', 32-bit or 64-bit, Run key or Startup folder), so nothing is deleted.
- 12 optional services from an allowlist, each with what stops working without it. Disable or set to manual after a preview; the original start type is saved and Restore puts it back. A refusal list of essential services is checked as well.
- `pctools-cli tweaks list|on|off`, `startup on|off <name>`, and `services list|disable|manual|restore`.
- The Health page's startup list points to the new switches.

## 0.3.0

Network diagnostics, and a Windows 11 style interface.

- Network page. A verdict in one sentence that names the failing part of the connection: adapter, router, internet, DNS, a sign-in page, or a filter. Every part is tested at the same time, so the check takes about two seconds.
- Speed test with live graphs over four parallel connections, plus a lag-under-load (bufferbloat) grade from A+ to F, with advice on the router setting that fixes a bad one.
- Wi-Fi: signal in dBm with a grade, band, channel, standard and link rate, a chart of channel congestion, a quieter-channel suggestion, and a hint when the same network is available on 5 GHz. On Windows 11 24H2 it explains when location access hides nearby networks.
- "Is it my Wi-Fi or my internet?": the router and the internet pinged side by side, with loss and jitter placed before or after the router.
- DNS comparison of your server against Cloudflare, Google, Quad9, AdGuard and OpenDNS, including whether a made-up name gets sent to an ad page.
- DNS settings: switch to any of those five, back to the router's, or back to what you had, with a preview and a saved backup. Network reset (Winsock and TCP/IP), by name only.
- Traceroute with every hop probed at once, and path MTU by binary search.
- `pctools-cli --diagnose` and `pctools-cli net diagnose|speed|dns|trace|wifi|set`.
- The whole window follows Windows 11: Segoe UI, your accent colour, light and dark from your Windows setting, Settings-style rows, cards and a navigation rail with icons.
- The GUI exe is about 20% smaller.

Fixes from an independent review of the code:

- A preview you stopped halfway no longer unlocks "Clean now".
- "Recent" files are judged by the newer of their modified and created times, and folders created recently are kept, so an installer that unpacks into Temp is safe.
- Protected folders are compared by real path, and any folder above one is refused too.
- Each folder's real path is checked before it is cleaned, and an admin cleanup holds the folder open while it works, so it cannot be swapped for a junction partway through.
- Removing Windows.old removes the links inside it, so no empty skeleton is left behind.
- Windows.old's 10-day rule now blocks removal when its age cannot be read.
- A paused Windows service is started again only after it has fully stopped, and "Restart as admin" waits for running work.
- Windows tools run from System32 by full path.
- Thumbnail cache left the Storage profile, because it restarts Explorer and closes its windows.
- By-name-only actions need `--yes` on the command line.
- Counts read "1 file" and "3 files" everywhere instead of "file(s)", and Defender signatures from today read "updated today".

## 0.2.0

Cleanup, with a preview of exactly what goes.

- Maintenance page with 16 cleanup actions in three groups (everyday, deeper, by name only), the Quick and Storage profiles, and a Preview button. "Clean now" is offered only for a preview of exactly what is ticked. By-name-only actions also need an "I understand this cannot be undone" tick.
- New compared with the PowerShell version: graphics shader caches (DirectX, NVIDIA, AMD, Intel), app caches (Discord, Slack, Teams classic, VS Code, Steam), developer caches (npm, Yarn, pip, NuGet, Go, Cargo, Gradle), old Windows logs and CHKDSK fragments, live kernel reports, the component store through DISM with its own analysis as the preview, and Windows upgrade leftovers. Browser caches now cover every profile, Opera and Opera GX.
- Temp files from the last 24 hours are kept, so a running installer is not broken.
- One engine for every location: protected folders and roots are refused, links and junctions are never followed, files in use are counted and left, and the same folder reached by two names (8.3 short paths) is counted once.
- Paused services restart even if a cleanup fails. Ownership of Windows.old is taken with the Administrators SID, so it works on any display language.
- `pctools-cli clean`, `clean --list`, `--preview`, and `--profile Quick|Storage`.
- The dashboard shows what the last cleanup freed and links to Maintenance; the health report refreshes after a cleanup.

## 0.1.0

The first release of the Rust rewrite. Read-only.

- Dashboard with a health score out of 100, a grade, and findings sorted worst first. Penalties match pc-powershelltools v0.5.2.
- Storage page: free space per drive with a pressure grade, and a multi-threaded scan for the largest folders and files that can be stopped at any time.
- Health page: system info, disk health and wear, battery wear, crashes and disk errors from the System log, and startup programs.
- Security check for Defender, other antivirus, firewall profiles (group policy included), BitLocker, UAC, SmartScreen and a pending restart. Defender being off no longer counts against the score when another antivirus is registered.
- `pctools-cli` with `health`, `storage`, `security`, `system` and `startup`, `--json`, `--quiet`, `--profile Health`, and the old exit codes.
- Local log at `%LOCALAPPDATA%\PCTools\logs`, rotated at 2 MB.
- Not yet ported: boot performance timing and the scheduled-task startup source.
