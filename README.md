<div align="center">

<img src="assets/pctools-256.png" width="112" alt="">

# PC Tools

**Windows maintenance and diagnostics in one small native app.**

A health score with the reasons behind it, where your disk space went, a cleanup that shows you every file before it goes, a network check that tells you which part of the connection is broken, Windows tweaks you can switch back off, DISM and SFC repairs behind a restore point, Windows and app updates, built-in app removal you can undo, crash and start-up history that names the likely cause, a record of everything that changed, and a security check that reads and never changes anything.

[![CI](https://github.com/likeBloodMoon/pctools/actions/workflows/ci.yml/badge.svg)](https://github.com/likeBloodMoon/pctools/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/likeBloodMoon/pctools?include_prereleases&label=release)](https://github.com/likeBloodMoon/pctools/releases)
![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows)
![Rust](https://img.shields.io/badge/built%20with-Rust-orange?logo=rust)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)

[Download](#download) · [What it checks](#what-it-checks) · [Network](#network) · [Tweaks](#tweaks) · [Diagnose](#diagnose) · [History](#history) · [Repair](#repair) · [Software](#software) · [Cleanup](#cleanup) · [Identical files](#identical-files) · [Profiles and schedules](#profiles-and-schedules) · [Reports](#reports) · [Command line](#command-line) · [Safety](#safety) · [Roadmap](#roadmap)

</div>

---

PC Tools is a rewrite in Rust of [pc-powershelltools](https://github.com/likeBloodMoon/pc-powershelltools). You download one `.exe` and run it. There is no installer, no execution policy to change and no PowerShell version to worry about. The window stays responsive while it works, because every check runs on a background thread.

> [!NOTE]
> Most of PC Tools only reads. Five places change things: Maintenance deletes caches and leftovers, Repair runs Windows' own repair tools, Software installs updates and removes built-in apps, the DNS settings on the Network page switch your DNS server, and the Tweaks page changes Windows settings, startup apps and services. All of them show you a plan or a preview first. Repairs make a restore point before they start, a removed app comes back from the Microsoft Store, and everything on the Network and Tweaks pages can be switched back.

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

## What it checks

| Page | What you get |
|---|---|
| **Dashboard** | A score out of 100, a grade, and a list of what pulled the score down, worst first. Each finding says where to go next. |
| **Storage** | Free space per drive with a plain grade (Comfortable, Tight, Low, Critical), a fast scan for the largest folders and files, and files with identical bytes. Click any result to show it in Explorer. |
| **Health** | Your PC's model, Windows build, CPU, memory, firmware and Secure Boot; disk health from Windows' own verdict plus wear and temperature; battery wear; crashes and disk errors from the last 7 days; and every program that starts with Windows. |
| **Windows and hardware** (on Health) | Whether this version of Windows still gets security updates and until when, whether the PC has Microsoft's 2023 Secure Boot certificates, activation, devices with a problem in Device Manager and what their code means, memory errors, Defender exclusions that let a lot through, backups (System Restore, File History, OneDrive folder sync, BitLocker recovery keys) and, on Windows 10, whether the PC can take Windows 11. Reported only; these don't change the score. |
| **Security** | Defender, any other antivirus, the three firewall profiles, BitLocker, UAC, SmartScreen and a pending restart. Reported only. |
| **Network** | Which part of the connection fails, a speed test that also measures lag under load, Wi-Fi signal and channels, a DNS comparison and DNS settings. [More below.](#network) |
| **Tweaks** | 44 Windows settings as switches, startup apps, and optional services. [More below.](#tweaks) |
| **Diagnose** | Blue screens, freezes, hardware errors and app crashes over 30 days with the driver they point at, how long each start took, a 15-second check for what makes sound crackle and games stutter, and an autostart audit of everything that starts by itself with its signature. [More below.](#diagnose) |
| **Repair** | DISM, SFC and CHKDSK in the right order, behind a restore point. [More below.](#repair) |
| **Software** | Windows Update, app updates with winget, built-in apps to remove, and drivers with their age and signer, backed up and restored through Windows' own pnputil. [More below.](#software) |
| **History** | Every change PC Tools made, with Undo; "Did it help?", which measures a cleanup in free space and a startup change in start time, before and after; and what changed on the PC from any cause. [More below.](#history) |
| **Log** | Everything the session did, also saved to `%LOCALAPPDATA%\PCTools\logs`. |

Press **Ctrl+K** anywhere, or click Search in the sidebar, to find any page, tab, tweak or help page by name and go straight there.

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

## Network

The Network page opens with a verdict in one sentence, such as "Your router isn't answering" or "This network wants you to sign in". It gets there by testing each part of the connection at the same time, so the whole check takes about two seconds:

| Step | How it is tested |
|---|---|
| Adapter | Is a network adapter connected, and did the router hand out an address? A 169.254.x.x address means it didn't. |
| Router | A ping to the default gateway. Many routers ignore pings, so a silent router only counts when nothing beyond it answers either. |
| Internet | Pings to 1.1.1.1 and 8.8.8.8, and a TCP connection on port 443 for networks that block pings. |
| DNS | Your own DNS server, Cloudflare's, and Windows' own test name. If only yours fails, switching DNS fixes it, and the page says so. |
| Sign-in page | The same web check Windows uses (`msftconnecttest.com`). A hotel or train sign-in page shows up here as a redirect. |
| Filter | Addresses resolve and pings work, but connections don't: a firewall, proxy or security product is in the way. |

Below the verdict:

- **Speed test.** Download and upload over four parallel connections to Cloudflare's speed test servers, with live graphs. While it runs, it keeps pinging, so you also get a grade for lag under load (bufferbloat), on the A+ to F scale Waveform's test made popular. A bad grade is the reason calls stutter when someone else is downloading, and the page tells you which router setting fixes it. A test moves a few hundred MB, so skip it on a metered connection.
- **Wi-Fi.** Signal strength in dBm with a plain grade, band and channel, Wi-Fi standard and link rate, and a chart of how crowded each channel is around you. It suggests a quieter channel, and notices when you are on 2.4 GHz while the same network is available on 5 GHz.
- **Is it my Wi-Fi or my internet?** Pings the router and the internet side by side for 15 seconds, then says where loss and jitter start: before the router (Wi-Fi, cable, router) or after it (the line or the provider).
- **DNS comparison.** Your DNS server against Cloudflare, Google, Quad9, AdGuard and OpenDNS: lookup time, cached lookup time, failures, and whether a made-up name gets sent to an ad page instead of "not found".
- **DNS settings.** Switch the active adapter to any of those five, back to the router's DNS, or back to whatever it had before PC Tools first changed it. Each change shows a preview of the exact before and after. The old settings are saved to `%LOCALAPPDATA%\PCTools\dns-backup.json`, and the result is read back from Windows to confirm it took.
- **Network reset.** Resets Winsock and TCP/IP to Windows defaults, the fix of last resort after a VPN or security product breaks the network stack. It needs a restart, and static addresses have to be set again, so it only runs when you ask for it by name.
- **Tools.** Traceroute, with every hop probed at the same time, so 30 hops take about as long as one. Path MTU, the largest packet that gets through unsplit, found by binary search; 1492 bytes means PPPoE and is normal.

> [!NOTE]
> On Windows 11 24H2 and later, Windows hides nearby Wi-Fi networks from apps unless location access is turned on, because they can reveal where you are. If it is off, the Wi-Fi section says so and has a button that opens the right Settings page.

## Tweaks

The Tweaks page has three tabs.

**Settings** lists 44 Windows settings as switches, in eight groups: privacy, ads and suggestions, AI features, File Explorer, taskbar and Start, gaming and input, look and feel, and system. Each switch shows what is set on this PC right now: on, off, or partly (some of its values are set and some aren't). Flipping one opens a preview of every registry value it would change, from what it is now to what it would be, and nothing is written until you press Apply.

A few examples:

| Group | Tweaks |
|---|---|
| Privacy | Advertising ID, tailored experiences, only required diagnostic data, activity history, typing and handwriting data, online speech, location |
| Ads and suggestions | Suggested apps and tips in Start, tips and tricks, suggestions in Settings, "finish setting up" screens, lock screen tips, OneDrive ads in Explorer, Bing results in Windows search |
| AI features | Recall, Click to Do, AI in Notepad and Paint, Widgets |
| File Explorer | File extensions, hidden files, the full right-click menu, open to This PC, hide Gallery and Home |
| Taskbar and Start | Icons on the left, Task View button, search as an icon, "End task" on right-click, hide Recommended (Pro and up), battery percentage |
| Gaming and input | Background game recording, mouse acceleration, the Sticky Keys pop-up |
| System | Fast Startup, long file paths, detailed blue screens, verbose startup messages |

Switching a tweak off puts back exactly what was there before PC Tools first switched it on. That includes deleting values and keys that didn't exist before, so an undo leaves no trace. The earlier values are saved in `%LOCALAPPDATA%\PCTools\tweaks-backup.json`. If a tweak was switched on some other way, there is nothing saved to go back to, and switching it off writes Windows' defaults instead; the preview says which of the two will happen. Every value is read back after it is written, because Windows sometimes ignores a write without reporting an error.

Some things are left out on purpose:

- Anything that weakens security: Defender, SmartScreen, the firewall, UAC, BitLocker and Windows Update. A test fails the build if a tweak ever touches them.
- Settings Windows now protects, such as the Widgets taskbar button, which the UserChoice Protection Driver blocks. Widgets are switched off through Microsoft's supported policy instead.
- Microsoft's old "Turn off Windows Copilot" policy, which Microsoft has deprecated and newer builds ignore. The Copilot app itself can be removed on the Software page.
- Edge policies, which make Edge say it is "managed by your organization".

**Startup apps** switches apps on and off the way Task Manager does: the entry and the app stay in place, so Task Manager shows the same state and either tool can switch it back. RunOnce entries can't be switched, because Windows runs them once and removes them itself.

**Services** lists 12 optional services, such as telemetry, error reporting, search indexing, SysMain, the print spooler, Xbox services and Fax. Each one says what it does and what stops working without it. You can disable one or set it to start only when needed, after a preview. The first change saves the original setting in `services-backup.json`, and **Restore** puts it back. Nothing outside this list can be changed, and a second list of services that are never touched (security, updates, networking, sign-in, audio and the core of Windows) is checked as well.

## Diagnose

Windows records far more about its own problems than it shows. The Diagnose page reads those records and puts them in one place, in plain words.

**Start here** begins with the problem you have and lists what it found, worst first, each with a button to where it is fixed: a slow start, crashes, a draining battery, failing updates, games or video that stutter, sound that crackles or cuts out, and Wi-Fi that keeps dropping. The last three lead with one line that counts what they found, and mark each finding as likely (measured now), possible (a setting or state that often causes it) or a lead (history):

- **Stutter** and **sound** build on the 15-second measurement below, reuse one made earlier in the session and say how old it is, or offer to make one; until then they show what PC Tools already knows. Stutter adds memory, free space and disk health, startup apps and graphics drivers at least five years old. Sound adds the sound devices Device Manager marks with a problem code and old sound drivers, and says when Windows lists no sound driver at all. A pending restart isn't counted for stutter, for want of evidence that it causes any; nor is the Game Bar's recording, because the Tweaks setting PC Tools reads doesn't say whether background recording is on. Whether the default sound device is Bluetooth or USB isn't read, for want of a simple documented way to tell; sound enhancements and exclusive mode aren't read either, because Windows keeps them in undocumented places.
- **Wi-Fi drops** counts the times Windows logged leaving a Wi-Fi network over 7 days (WLAN AutoConfig event 8003, by number, never by message text), or over as many days as the log goes back when that is less, and never calls a log that is off or empty a clean result. It sets apart those while the PC slept or was in Modern Standby, or within a minute of either end (Power-Troubleshooter event 1, Kernel-Power event 507), and names a reason code that most of them share with Windows' own words for it. It adds the signal and how busy the channel is right now, the power plan's power saving for wireless adapters on battery and plugged in, and the adapter's driver and problem code. When Windows hides the signal or nearby networks for want of location access, it says which and doesn't call the result clean. On a PC without Wi-Fi it says so and nothing else.

Each one also says what it can't see: the game itself, the speakers or headphones, the router. CLI: `check slow-start | crashes | battery | updates | stutter | sound | wifi-drops`, with `--seconds` for the measurement.

**Crashes** covers the last 30 days:

- Blue screens, with the stop code's name and what it usually means.
- Sudden restarts, told apart: a frozen PC turned off with the power button, power lost while going to sleep, or a restart with no record at all.
- Errors the hardware itself reported (processor, memory, PCI Express).
- Apps that crashed or stopped responding, and the module they usually crashed in.
- Windows' own stability index.

Small crash dumps (Windows writes one per blue screen) are read directly. PC Tools finds the module the processor stopped in, the modules a stop code's parameters point into, and the drivers on the crashing thread's stack, then sets aside the ones that are part of Windows by checking each file's publisher. What's left goes into **What it points at**, with a confidence: the same driver in most dumps is likely, signs of hardware or repeated freezes are possible, and a single sighting is only a lead. A crash shows where things went wrong, which is usually but not always where they were made wrong, and the page says so.

**Start-up** charts each start, split into the time to the desktop (drivers, the disk, the firmware) and the time until it's usable (apps that start with Windows), from Windows' own boot measurements. It lists the apps, drivers and services Windows found slowing starts down, and how much each one added.

**Stutter** answers "my sound crackles, or games and video stutter: is something holding this PC up, or slowing it down?" It measures for 15 seconds while you play whatever stutters, then says what it saw in one sentence, with the evidence under it:

| What | How it is measured |
|---|---|
| Programs held up | A program thread at the highest normal priority asks a high-resolution timer to wake it 1 ms later, again and again, and every wake-up's delay is noted. Windows plays sound in 10 ms blocks by default, and 2.7 ms is the smallest block its own HD Audio driver supports, so delays are judged against those two. This is what a program experiences, not a measurement inside the kernel. |
| Time in drivers | Windows' "% DPC Time" and "% Interrupt Time" counters for every processor, in every processor group, once a second. |
| Processor speed and limits | "% Processor Performance" and "% Performance Limit" for every processor, the power plan's maximum processor state, battery and energy saver, and the firmware's own speed limits from Kernel-Processor-Power event 37 over 7 days. |
| Memory | Memory in use, memory promised to programs, and how often Windows read memory back from the disk each second. |

Counters are read by their English names, so any language of Windows answers. In a virtual machine the check says so, and leaves out speed readings that don't describe a real processor. It needs no administrator rights. It can't name the driver behind a delay, which would take a kernel trace, so it never names one.

Reading crash dumps and boot measurements needs administrator rights. Without them, the page works from the event logs and says what it couldn't see.

## History

**PC Tools' changes** lists everything PC Tools ever changed on this PC, newest first: cleanups, repairs, tweaks, services, startup apps, DNS, updates, removed apps and schedules. Each entry says how to undo it, or that it is permanent (a cleanup can't be undone, and the list says so instead of pretending). **Undo** goes back through the same code that made the change, and only if the setting is still the way PC Tools left it. If something else has changed it since, Undo says so and leaves it alone.

The journal is a plain text file, `%LOCALAPPDATA%\PCTools\journal.jsonl`, one change per line. Lines are only ever added; an undo is a new line pointing back at the change it undid.

**What changed on this PC** answers "it was fine last week". A snapshot records how the PC is set up:

- what starts with Windows, services and drivers, and scheduled tasks
- installed programs and Store apps
- proxy, hand-set DNS servers and `hosts` entries
- hooks into Windows that unwanted software likes (a program set to run in place of another, the sign-in shell, DLLs loaded into every app, WMI commands)
- trusted root certificates

Opening the tab takes a snapshot when the last one is a day old, so there is always something to compare with. Any saved snapshot can be compared with the newest. Changes are grouped, with the places unwanted software settles listed first. A part that couldn't be read (often for lack of admin rights) is left out of the comparison rather than shown as removed. The newest 12 snapshots are kept.

## Repair

The Repair page runs the tools Microsoft's own support pages send you to, in the order they recommend.

**Check and repair** does three things one after another: DISM repairs the Windows component store (the copies Windows fixes its own files from), SFC then replaces any damaged system files from that store, and CHKDSK scans the system drive. It shows the plan first, then a progress bar with DISM's and SFC's own percentages. The whole run takes 20 to 45 minutes and you can keep using the PC.

Each tool can also run on its own. The checks change nothing and run straight away:

| Check | What it runs |
|---|---|
| Check the Windows image | `DISM /ScanHealth` |
| Check system files | `SFC /verifyonly` |
| Check the system drive | `CHKDSK C: /scan` |

The fixes show a plan first:

| Fix | What it does |
|---|---|
| Repair the Windows image | `DISM /RestoreHealth`, with good copies from Windows Update |
| Repair system files | `SFC /scannow` |
| Repair the system drive at the next restart | Marks the drive so Windows repairs it before anything has files open |
| Reset Windows Update | Stops the update services, renames the download folder and signature database (nothing is deleted), and starts them again |
| Clear stuck print jobs | Stops the spooler, empties the queue, starts it again |
| Sync the clock | `w32tm /resync`; a wrong clock breaks sign-ins and secure websites |
| Check and repair WMI | Verifies the WMI repository and salvages it only if it is inconsistent |

SFC only says "some files could not be repaired". PC Tools reads the lines SFC wrote to `CBS.log` during this run and lists those files by name, with the next step (repair the image, then run SFC again).

Before any fix that changes Windows, a System Restore point is made. Windows normally allows one restore point a day and silently skips the rest, so PC Tools lifts that limit for the moment it needs and puts your setting back. One point covers every repair in the next hour. If System Protection is off and no restore point can be made, the repair stops and changes nothing. The page then explains how to turn System Protection on, and offers "Repair without a restore point" as a separate tick box (`--no-restore-point` on the command line).

Stop ends a check at once. A repair is never cut off halfway: Stop waits for the step that is running and skips the rest.

## Software

The Software page has three tabs. Each one lists what it found, shows a plan when you press Review, and changes nothing until you press the plan's own button.

**Windows Update** asks the Windows Update Agent, the same service Settings uses, for what is waiting. Each update shows its KB number, its severity for security updates, the most it downloads, and whether it may need a restart. Waiting updates are ticked and optional ones (often drivers) are not. Installing needs administrator rights and installs only what you ticked. Each row opens downwards into its details: the Microsoft article for each KB, when it was published, what kind of update it is, whether it is already downloaded, Microsoft's description, and what Windows Update's own history says about it on this PC. That history lists each earlier try with its date, its result, who started it (Windows Update, Defender or PC Tools) and, for a failure, the error code in plain words. So an update that has failed three times says so, and why, before you try it a fourth time. The page also shows when the last update went in, whether a restart is still needed, and a pause you set in Settings. That pause is left alone, like every other Windows Update setting.

Each app update opens into what winget knows about the new version (publisher, licence, release notes with a link to the full ones) and when PC Tools updated it before.

**App updates** come from winget, Windows' own package manager, so each app updates silently with its own installer. winget prints its list as a table that cuts long ids short. PC Tools reads that table by position in any display language, then fills in shortened ids from `winget export` when only one id fits. An app whose id is still unclear is listed but can't be ticked; update it from the app itself.

**Built-in apps** lists the preinstalled apps on PC Tools' list that are installed for you, each with what you lose without it:

| Group | Apps |
|---|---|
| AI and Bing | Copilot, Microsoft Bing, News, Weather |
| Microsoft 365 and Teams | Microsoft 365 (Office) hub, Teams, Outlook (new), To Do, Clipchamp, Power Automate |
| Games | Xbox, Game Bar, Solitaire & Casual Games |
| Help and tips | Tips, Get Help, Feedback Hub, Quick Assist |
| Others | Phone Link, Maps, Films & TV, People, Sticky Notes, Family Safety, Dev Home, Cortana, Sound Recorder, Clock, LinkedIn, Spotify |

Apps are removed for your account only, without administrator rights, the way Settings' own Uninstall does it. Each one can come back from the Microsoft Store, and the page keeps a **Get it back** button that opens its Store page. A second list wins over the first: the Store, App Installer (which winget needs), Windows Security, Terminal, Notepad, Calculator, Photos, Paint, the Snipping Tool, the shell and every framework package are never removed, and a test keeps the two lists apart.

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
| Thumbnail cache | Explorer's thumbnail and icon caches. Explorer restarts, so open Explorer windows close. | |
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
- A filesystem root, a protected folder (Windows, System32, Program Files, your profile, AppData) or any folder above one is refused outright. The check compares real paths, so letter case, trailing slashes and short 8.3 names don't slip past it.
- Links and junctions are never followed, so a cleanup can't wander out of the folder it was given. Each folder's real path is checked before it is cleaned, and a cleanup running as admin holds the folder open while it works, so nothing can swap it for a junction halfway. When a whole folder goes, such as `Windows.old`, the links inside it are removed without following them.
- "Recent" means the newer of a file's modified and created times. An installer that copies or unpacks files keeps their old modified time, so checking that alone would delete files an install is still using.
- Files in use are left in place and counted. The result tells you, for example, to close Chrome to clear the rest.
- Services that are paused for a cleanup are started again afterwards, even if the cleanup fails.
- Taking ownership of `Windows.old` uses the Administrators group's SID, so it works on German, Hungarian or any other language of Windows.

On a test tree of 194,000 files the preview took 0.3 seconds and deleting everything took 14 seconds, against 20 seconds for `rm -rf` on the same machine.

## Identical files

On the Storage page, **Find identical files** looks through a folder (your user folder unless you pick another) for files with exactly the same bytes, and lists them in groups, the most wasted space first. Each group opens into its copies, each with a button to show it in Explorer and one to copy its path. PC Tools never deletes, moves or links any of them; what to remove is your call.

- Files are only compared with files of the same size, then by their first and last 4 KB, and then read side by side and compared byte for byte. The verdict never rests on a hash, so two different files can't be reported as the same.
- Several names for one file (hard links) are one file: they're listed together and counted once. A file with more names than the search found is asked for all of them, so names the folder listing missed are added and names outside the folder are shown as such. A file that lives on under another name frees nothing when removed here, and the space you could get back says so.
- Files that are only in OneDrive or another cloud, or marked offline, are counted and never opened, so nothing is downloaded. Links and junctions aren't followed. Every file is opened as the name itself and never recalled, so a link that takes a file's name mid-search is opened as a link and passed over, and a file that goes back to the cloud mid-search isn't fetched. Windows still hands over the real bytes of files it compressed (CompactOS).
- On a drive that gives no file IDs (some network shares), hard links can't be told from copies, so files there aren't compared, and the result says how many.
- A file that changes while it's being read is left out rather than judged.
- The space you could get back is what the copies take on disk, so a compressed or sparse copy counts for what removing it really frees, and the copy kept is the one that takes the least. If a copy's size on disk can't be read, its full size counts and the figure says "up to".
- Windows, Program Files, ProgramData, the Recycle Bin and System Volume Information are left out by default: Windows and programs keep copies there on purpose, and removing one breaks them. They're compared by their real paths, so a short 8.3 name or a junction doesn't get around them, and a folder whose real path can't be found isn't searched. `--include-system` on the command line looks there too.
- Files under 1 MB are skipped unless you choose otherwise; empty files are never compared.

## Profiles and schedules

Tick some actions on the Maintenance page, type a name and press **Save ticked as a profile**. Your profile then sits next to Quick and Storage, works with `--profile` on the command line, and follows the same rule: actions that can't be undone are never part of one. Profiles are kept in `%LOCALAPPDATA%\PCTools\profiles.json`.

Under the cleanup list, **Schedules** runs a profile (or saves a health report) every day, every week or on a day of the month, through Windows Task Scheduler. The tasks live in Task Scheduler's `PC Tools` folder and PC Tools never touches any other task. They run only while you are signed in, so no password is stored. A run that was missed because the PC was off happens at the next chance, and on battery a run waits for the charger. Set one up while running as admin and it runs as admin; otherwise the system-wide parts are skipped. The list shows each task's next run and how the last one went.

Schedules run `pctools-cli.exe`, so keep it in the same folder as `pctools.exe`.

## Reports

The Health page saves the health report as a single HTML page, a CSV file or JSON, into `Documents\PC Tools`. The HTML page loads nothing from the internet, follows light and dark mode, and prints cleanly. The CSV file has one fact per row (section, item, value, note), and a value that starts like a spreadsheet formula is defused so opening it can't run anything.

## Command line

`pctools-cli` is built for scripts, remote sessions and scheduled tasks.

```powershell
pctools-cli                          # health report (the default)
pctools-cli health --days 30         # look back 30 days for crashes
pctools-cli storage                  # drives, then scan your user folder
pctools-cli storage --path D:\ --top 50
pctools-cli duplicates                       # identical files in your user folder
pctools-cli duplicates --path D:\Photos --min-size-mb 10
pctools-cli security
pctools-cli system
pctools-cli startup
pctools-cli windows                  # support status, Secure Boot, activation, devices, memory, exclusions, backups
pctools-cli autostart                # everything that starts by itself, with signatures
pctools-cli receipts                 # did each cleanup and startup change help?
pctools-cli drivers                  # drivers with age and signer
pctools-cli drivers backup D:\Drivers # needs admin
pctools-cli drivers restore D:\Drivers --yes   # after a restore point

pctools-cli health --json            # JSON on stdout
pctools-cli --profile Health --quiet # old-style flag; exit code only

pctools-cli clean --list                     # every cleanup action
pctools-cli --profile Quick --preview        # what Quick would delete
pctools-cli --profile Storage                # run it
pctools-cli clean shader-cache dev-caches    # pick actions by name
pctools-cli clean windows-old --preview      # by-name-only actions work here
pctools-cli clean windows-old --yes          # and need --yes to run

pctools-cli --diagnose                       # which part of the connection fails
pctools-cli net speed                        # speed test with a bufferbloat grade
pctools-cli net dns                          # compare DNS servers
pctools-cli net trace 1.1.1.1
pctools-cli net wifi
pctools-cli net set dns-quad9 --preview      # then without --preview to switch
pctools-cli net set dns-restore              # back to what you had

pctools-cli tweaks list                      # every tweak, on or off
pctools-cli tweaks on recall file-extensions --preview
pctools-cli tweaks off recall                # back to what was there before
pctools-cli startup off Spotify              # like Task Manager
pctools-cli services list
pctools-cli services disable telemetry --preview
pctools-cli services restore telemetry

pctools-cli repair --list                    # every check and fix
pctools-cli --profile Repair --preview       # DISM, then SFC, then CHKDSK
pctools-cli --profile Repair                 # run it, restore point first
pctools-cli repair system-files-check        # one at a time, by id
pctools-cli repair windows-update-reset
pctools-cli repair --points                  # list restore points

pctools-cli updates                          # what Windows Update has waiting
pctools-cli updates install --preview        # then without --preview
pctools-cli updates install KB5071234        # just this one
pctools-cli updates show KB5071234           # its article, details and earlier tries
pctools-cli apps updates                     # app updates from winget
pctools-cli apps upgrade Git.Git 7zip.7zip
pctools-cli apps upgrade --all
pctools-cli apps removable                   # built-in apps you can remove
pctools-cli apps remove copilot news --preview
pctools-cli apps removed                     # with Store links to get them back

pctools-cli report                           # HTML health report in this folder
pctools-cli report C:\Reports --format csv
pctools-cli profiles save "Weekly" temp recycle-bin browser-cache dev-caches
pctools-cli --profile Weekly --preview
pctools-cli schedule add Weekly --every weekly --day sun --at 10:00
pctools-cli schedule add Health --every monthly --day 1 --at 9:00
pctools-cli schedule list
pctools-cli schedule remove Weekly

pctools-cli crashes                          # the last 30 days, with leads
pctools-cli crashes --days 90
pctools-cli boot                             # start times and what slowed them
pctools-cli latency                          # 15 s: what holds the processor up or slows it down
pctools-cli history                          # every change PC Tools made
pctools-cli history undo 12
pctools-cli snapshot                         # take one, show what changed
pctools-cli snapshot list
pctools-cli snapshot diff 1 4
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

- Nothing is deleted without a preview. In the window, **Clean now** only exists for a finished preview of exactly what is ticked; a preview you stopped halfway doesn't count.
- Actions that give up something for good (Prefetch, `Windows.old`, upgrade leftovers, a network reset) are never part of a profile. In the window you also have to tick "I understand this cannot be undone", and on the command line you have to add `--yes`.
- Every change goes into the journal with its value before and after. Tweaks, services, startup apps, DNS, removed apps and schedules can be undone from History, and only while nothing else has changed them since.
- Repairs and resets take a restore point first and stop if one can't be created, unless you choose otherwise in a separate tick box or with `--no-restore-point`.
- Service changes and app removal work from allowlists, each with a refusal list that wins: services that break Windows, and apps you need to get anything back (the Store, App Installer) or to stay safe.
- Security settings are reported and never changed. A maintenance tool that turns off your antivirus looks exactly like malware.
- No telemetry, no accounts, nothing running in the background. PC Tools only goes online when you ask it to, and these are all the places it can reach:
  - the network check: the addresses Windows' own connection test uses (`www.msftconnecttest.com`, `dns.msftncsi.com`), 1.1.1.1 and 8.8.8.8, and the public DNS servers it compares
  - the speed test: Cloudflare's speed test servers
  - the Software page: Microsoft, through Windows Update and winget
  - a Store page you open to get an app back
- Windows tools such as DISM, netsh and ipconfig are started from `System32` by full path, never by bare name, so a file with the same name sitting next to `pctools.exe` can't run in their place.
- Everything is logged to `%LOCALAPPDATA%\PCTools\logs`, rotated at 2 MB.

## Roadmap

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

### v0.8: Explain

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

### v0.10: Smooth

- A duplicate file finder that never counts hard links twice and never downloads cloud-only files. ✅
- A latency and throttling check for audio crackle and stutter. ✅
- Guided checks for stutter, audio problems and Wi-Fi drops. ✅

### v1.0: Trust release

- An outside security review of everything that runs as administrator or deletes files.
- Reproducible builds and a software bill of materials with every release.
- A stable, versioned JSON format for the command line.
- A technician mode: runs from a USB stick, leaves nothing behind, collects reports from several PCs, compares them, and writes a plain summary for the PC's owner.
- A documentation site and a long-term support branch.

### After 1.0

- An uninstaller that removes what a program leaves behind, found by exact name only and always previewed.
- A privacy overview and a read-only audit of browser extensions.
- Check packs: read-only checks anyone can write as data files, with no code to run.
- Windows optional features, power plans and game profiles, all journaled and measured.
- Firmware age awareness with a link to the maker's support page.
- An optional, separately downloaded on-device assistant that explains findings and never leaves the PC.

These rules hold for every version: read-only by default; every change previewed, journaled and undoable, or clearly marked as permanent before you confirm; security settings reported and never changed; no finding without evidence, so a healthy PC can score 100; nothing running in the background; and no network traffic you didn't start.

## Code signing policy

Releases are built only by this repository's Release workflow, from the tagged source, with the toolchain pinned in `rust-toolchain.toml` and dependencies locked by `Cargo.lock`. Each release lists SHA-256 hashes and carries a build provenance attestation, so anyone can check a file came from that workflow:

```powershell
gh attestation verify pctools.exe --repo likeBloodMoon/pctools
```

Signing is being set up through a free open-source code signing program. Once it is, every release will be signed, and each signing will be approved by hand by the maintainer, [@likeBloodMoon](https://github.com/likeBloodMoon). The program's certificate will be named here.

Found a security problem? See [SECURITY.md](SECURITY.md).

## Building from source

You need Rust 1.95 or newer.

```powershell
git clone https://github.com/likeBloodMoon/pctools
cd pctools
cargo build --release
.\target\release\pctools.exe
```

`cargo test --workspace` runs the unit tests and, on Windows, live tests that call every check and preview every cleanup on your own machine. Those only read. The tests that really delete run only when `PCTOOLS_DESTRUCTIVE_TESTS=1` is set, which CI does on its throwaway GitHub Windows runner, so running the tests on your own PC never cleans anything. SFC, CHKDSK and the component store analysis take minutes each, so they run only with `PCTOOLS_SLOW_TESTS=1`, which a separate workflow sets once a week and whenever the repair code changes.

```
crates/
  pctools-core   models, health score, disk scan, cleanup engine, network diagnosis, logging (no Windows code)
  pctools-win    WMI, registry, IP Helper, WLAN and Win32 calls; cleanup and network actions
  pctools-app    the window (egui)
  pctools-cli    the command line
```

Actions that change things are tested on CI runners, in Windows Sandbox or in a VM, never on a main PC.

## License

MIT. See [LICENSE](LICENSE).

PC Tools is provided as is, without warranty. You run it at your own risk.
