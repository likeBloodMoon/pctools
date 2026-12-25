//! The help page behind every finding: what it means, how PC Tools found
//! it, and what to do. Findings carry a topic id; the app and the CLI
//! (`pctools-cli explain <id>`) show the page.

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Topic {
    pub id: &'static str,
    pub title: &'static str,
    pub means: &'static str,
    pub found: &'static str,
    pub todo: &'static str,
}

const fn t(id: &'static str, title: &'static str, means: &'static str, found: &'static str, todo: &'static str) -> Topic {
    Topic {
        id,
        title,
        means,
        found,
        todo,
    }
}

pub const TOPICS: &[Topic] = &[
    // Health
    t(
        "health/low-space",
        "A drive is low on space",
        "Windows needs free room on the system drive for its page file, updates and temporary files. Below about 10% free, updates start failing and the PC slows down.",
        "PC Tools asks Windows for each drive's size and free space and compares them.",
        "Open Storage to see which folders and files take the most, and what Windows itself keeps. Maintenance clears caches and leftovers safely, with a preview first.",
    ),
    t(
        "health/disk-concern",
        "A disk reports a problem",
        "The disk itself says something is wrong: uncorrected read errors, high wear, overheating, or a failing health status. Disks often get worse quickly once this starts.",
        "From the disk's own counters, read through Windows' storage management (the same source as Get-StorageReliabilityCounter).",
        "Back up what matters on that disk first. Then check the cable for SATA disks, and plan a replacement if the errors or wear keep growing.",
    ),
    t(
        "health/restart-pending",
        "A restart is pending",
        "Updates or a program install finished their first part and need a restart to finish. Until then, some changes aren't applied and new updates may wait.",
        "Windows marks pending restarts in the registry (Component Based Servicing, Windows Update and pending file renames). PC Tools reads those marks.",
        "Restart when it suits you. The next start can take a little longer while updates finish.",
    ),
    t(
        "health/startup",
        "Many programs start with Windows",
        "Each program that starts with Windows adds to the start time and keeps running in the background, using memory and sometimes the network.",
        "PC Tools counts the enabled entries in the Run keys, the Startup folders and startup tasks, the same places Task Manager shows.",
        "Open Tweaks, Startup apps, and switch off what you don't need straight after signing in. It only stops them starting automatically; nothing is uninstalled.",
    ),
    t(
        "health/crashes",
        "The PC crashed or lost power",
        "Windows recorded blue screens or restarts without a clean shutdown. A few over a long time can be power cuts; several in a short time point at a driver, hardware or overheating.",
        "From the System event log: Kernel-Power 41 for unexpected restarts and BugCheck 1001 for blue screens.",
        "Open Diagnose, Crashes, to see each one and what the crash dumps point at.",
    ),
    t(
        "health/disk-errors",
        "The disk or file system logged errors",
        "Windows had trouble reading or writing a disk. Once can be a loose cable or a sudden power loss; repeated errors are an early sign of a failing disk.",
        "From disk, Ntfs and volmgr errors in the System event log.",
        "Back up first. Then run Repair's disk check, and look at the disk's health on the Health page.",
    ),
    // Security
    t(
        "security/antivirus",
        "Antivirus protection is off",
        "Without real-time protection, files are not checked as they arrive. Windows Defender turns itself off when another antivirus is installed, which is fine as long as that one is running.",
        "From Windows Security's own status (the SecurityCenter2 and Defender WMI classes).",
        "Open Windows Security and turn real-time protection on, or make sure your other antivirus is active. PC Tools reports security settings but never changes them.",
    ),
    t(
        "security/firewall",
        "The firewall is off",
        "The firewall blocks unsolicited connections from the network. With it off, any service listening on this PC is reachable from the network you're on.",
        "From the Windows Firewall profiles (domain, private, public).",
        "Turn it back on in Windows Security, Firewall and network protection.",
    ),
    t(
        "security/bitlocker",
        "The drive isn't encrypted",
        "Without BitLocker or device encryption, anyone who takes the disk out can read it. On a desktop at home this is often acceptable; on a laptop it matters more.",
        "From BitLocker's volume status in Windows.",
        "If the PC can leave the house, turn on BitLocker or device encryption and keep the recovery key somewhere safe, such as your Microsoft account or on paper.",
    ),
    t(
        "security/uac",
        "User Account Control is off or lowered",
        "UAC asks before programs make changes that need administrator rights. With it off, anything you run gets full control of the PC without asking.",
        "From the UAC policy values in the registry.",
        "Set it back to the default level in Control Panel, User Account Control settings.",
    ),
    t(
        "security/smartscreen",
        "SmartScreen is off",
        "SmartScreen warns before running downloaded programs that are unknown or known to be malicious.",
        "From the SmartScreen policy and Explorer settings in the registry.",
        "Turn it back on in Windows Security, App and browser control, Reputation-based protection.",
    ),
    // Crashes
    t(
        "crashes/driver",
        "A driver shows up in the crash dumps",
        "When Windows stops with a blue screen it writes a dump: what was running and which drivers were involved. A driver that appears in several dumps is the first suspect.",
        "PC Tools reads the minidumps in Windows\\Minidump: the stop code, where the processor stopped, and the drivers on the crashing thread's stack. Drivers that are part of Windows are told apart by their file's publisher.",
        "Update that driver from the device or PC maker's site. If the crashes started after an update of it, roll it back in Device Manager. A crash shows where things went wrong, which is usually but not always where they were made wrong.",
    ),
    t(
        "crashes/bluescreen",
        "Blue screen",
        "Windows stopped itself because continuing could damage data. The stop code says what kind of problem it detected.",
        "From BugCheck event 1001 in the System log, and the minidump it names.",
        "Look at what the dumps point at. Stop codes about memory mean testing the RAM; codes about drivers mean updating them.",
    ),
    t(
        "crashes/unexpected-restart",
        "Restart without a shutdown",
        "Windows started again without having shut down. A power cut, a hard freeze, overheating or a failing power supply all look like this, because nothing could be recorded in time.",
        "From Kernel-Power event 41 with no stop code.",
        "If it happens under load (games, video), check temperatures and the power supply. If it happens at random, check the power cable and socket.",
    ),
    t(
        "crashes/freeze",
        "The PC froze",
        "The power button was held to turn off a PC that stopped responding. Freezes leave no crash dump, which makes them harder to trace.",
        "From Kernel-Power event 41 with the power button timestamp set.",
        "Check disk health and hardware errors first; storage and graphics drivers are the other usual cause.",
    ),
    t(
        "crashes/hardware",
        "The hardware reported an error",
        "The processor, memory or a PCIe device reported an error to Windows. Corrected errors are fixed on the spot but repeated ones are a warning.",
        "From WHEA-Logger events in the System log.",
        "Remove any overclock (including XMP or EXPO memory profiles) and check temperatures. Errors that always name the same part point at that part.",
    ),
    t(
        "crashes/memory",
        "Blue screens that point at memory",
        "Stop codes such as MEMORY_MANAGEMENT (0x1A) and PAGE_FAULT_IN_NONPAGED_AREA (0x50) often come from faulty or unstable RAM, though a bad driver can cause them too.",
        "From the stop codes of recent blue screens.",
        "Run Windows Memory Diagnostic (mdsched.exe); it tests the RAM at the next restart. If memory is overclocked, try it at default speed first.",
    ),
    t(
        "crashes/app",
        "An app keeps crashing",
        "One program crashed or stopped responding several times. That is usually the program, not Windows.",
        "From Application Error 1000 and Application Hang 1002 in the Application log.",
        "Update or reinstall it. If it started after a recent update of the program, that update is the suspect.",
    ),
    // Start-up
    t(
        "boot/slow",
        "Slow starts",
        "Windows times every start: up to the desktop (firmware, drivers, services) and from the desktop until it's usable (startup apps). It also flags starts that took longer than its own usual.",
        "From the Diagnostics-Performance log (events 100 to 110), which needs administrator rights.",
        "Time after the desktop is startup apps: switch off what you don't need. Time before it is drivers, the disk or firmware: update drivers, and an SSD helps most.",
    ),
    t(
        "boot/startup-app",
        "An app slowed starts down",
        "Windows measured that this app made starts longer than usual.",
        "From Diagnostics-Performance events 101 to 103 and 109.",
        "Switch it off as a startup app in Tweaks if you don't need it right away, or update it.",
    ),
    // Sleep and battery
    t(
        "sleep/battery-wear",
        "Battery wear",
        "Batteries lose capacity with charge cycles and age. A battery at 70% of its design capacity runs for about 70% as long as it did new.",
        "From Windows' battery report (powercfg /batteryreport): the design capacity and the full charge capacity the battery reports now.",
        "Below about 80% it's worth planning a replacement. Keeping it between 20% and 80% and away from heat slows the wear.",
    ),
    t(
        "sleep/drain",
        "Battery used while asleep",
        "A sleeping laptop should use very little: under about 1.5% an hour in Modern Standby, and less in classic sleep. More means something keeps waking it or holding it partly awake.",
        "From the battery report's recent usage: the charge when each sleep on battery began and ended.",
        "Look at what woke the PC. In Modern Standby, apps that sync and network drivers are the usual causes; hibernating instead of sleeping overnight uses nothing.",
    ),
    t(
        "sleep/wake-timer",
        "A timer woke the PC",
        "Programs and scheduled tasks can ask Windows to wake the PC at a set time, often for updates or maintenance.",
        "From Power-Troubleshooter event 1 (wake source and timer owner) and powercfg /waketimers.",
        "Turn off \"Allow wake timers\" in the power plan's advanced settings, or the \"Wake the computer to run this task\" option of that task in Task Scheduler.",
    ),
    t(
        "sleep/wake-device",
        "A device woke the PC",
        "Mice, keyboards and network adapters can be allowed to wake the PC. A mouse moved by a bump or network traffic can do it without anyone there.",
        "From Power-Troubleshooter event 1 and the power driver's list of devices allowed to wake the PC.",
        "In Device Manager, open the device, Power Management, and untick \"Allow this device to wake the computer\".",
    ),
    t(
        "sleep/blocker",
        "Something keeps the PC awake",
        "Apps and drivers can ask Windows not to sleep or not to turn the screen off, for example while playing audio or video or copying files.",
        "From powercfg /requests, which needs administrator rights.",
        "Close or pause that app. If a driver keeps asking with nothing playing, update the driver.",
    ),
    // Stutter and crackle
    t(
        "latency/late-wakeups",
        "How late programs woke",
        "Sound, video and games have to be on time: Windows plays sound in 10 ms blocks, and a program held up longer than a block can miss it, so the sound clicks or crackles and frames stutter. While drivers handle a device, nothing else can run on that processor, so a slow driver holds up every program on it.",
        "For the length of the test, a program thread at the highest normal priority asks a high-resolution timer to wake it 1 ms later, again and again, and PC Tools notes how late each wake-up is. Sound threads can run at a higher priority than that, so a delay seen here doesn't always reach the sound. This is what a program experiences, not a measurement inside Windows' kernel, so it can't say which driver caused a delay.",
        "Usually a driver: update the Wi-Fi, Bluetooth, network, graphics and audio drivers from the PC's or the part's maker, and unplug USB devices one at a time while measuring again. Turning Wi-Fi or Bluetooth off for a test shows quickly whether they are the cause. A BIOS update sometimes helps too.",
    ),
    t(
        "latency/driver-time",
        "Time spent in drivers",
        "Drivers answer devices in two steps: a short interrupt handler and a deferred procedure call (DPC) that finishes the work. While either runs, no program can use that processor. Microsoft asks driver writers to keep each DPC under 0.1 ms and each interrupt handler under 0.025 ms.",
        "From Windows' \"% DPC Time\" and \"% Interrupt Time\" counters for every processor, in all processor groups, once a second. They give the share of each second, not how long a single call took, so they show which processor was busy and when, but not which driver.",
        "If the share is high in the same second programs were held up, a driver is the likely cause. Update network, Wi-Fi, Bluetooth, graphics, audio and storage drivers, and try with USB devices unplugged. LatencyMon or Windows Performance Analyzer can name the driver.",
    ),
    t(
        "latency/speed-limit",
        "The processor was held below full speed",
        "Windows can be told by the PC that the processor may not run at its rated speed, for example because it is too hot or a laptop is over its power budget. Everything then runs slower, and games stutter when the limit comes and goes.",
        "From Windows' \"% Performance Limit\" counter for every processor, once a second: the most the processor may give, against its rated speed. The power plan's maximum processor state is read as well, because it sets a limit of its own.",
        "Usually heat: clean the fans and vents, keep a laptop on a hard surface, and check the power mode in Settings, System, Power. On a laptop, use the charger. If it keeps happening on a cool desktop, look at the power limits in the BIOS.",
    ),
    t(
        "latency/power",
        "Power settings that slow the processor",
        "The power plan, energy saver and running on battery decide how fast the processor may run. Saving power is their job, so a slower processor is expected with them on.",
        "From the active power plan and its maximum and minimum processor state for the power source in use, and from Windows' power status (battery, charger, energy saver). Plans can hold a second maximum for processors with two kinds of cores (PROCTHROTTLEMAX1 in powercfg); PC Tools reads only the main setting.",
        "While playing or recording, use the Balanced or High performance plan with the maximum processor state at 100%, turn energy saver off and plug a laptop in.",
    ),
    t(
        "latency/firmware-limit",
        "The firmware limited the processor",
        "The PC's firmware (BIOS or UEFI) told Windows that the processor can't use part of its speed range, so it ran slower than it can. Windows writes this down when it happens. It is a possible cause of stutter, not proof: it can be from hours or days ago.",
        "From Kernel-Processor-Power event 37 in the System event log, over the last 7 days. It needs no administrator rights.",
        "Usually heat or a power limit, sometimes a change of power settings: clean the fans, check the power supply, and look for a power capping or power limit setting in the BIOS. A firmware update from the PC's or board's maker can help.",
    ),
    t(
        "latency/virtual-machine",
        "Measured in a virtual machine",
        "A virtual machine shares the processors of the PC it runs on. Its timings depend on everything else that PC does, and the processor speeds it reports aren't real.",
        "From the maker and model the virtual machine's firmware reports (Win32_ComputerSystem).",
        "Measure on the PC itself to judge its hardware and drivers.",
    ),
    t(
        "drivers/old",
        "An old driver",
        "Drivers get fixes long after a device is sold, and the newest version usually works best with current Windows. An old driver isn't proof of a problem, but it is the first thing to rule out.",
        "From the date on the driver Windows uses for the device (Win32_PnPSignedDriver). Only drivers from outside Windows count, and only once they are 5 years old.",
        "Get the current driver from the device's maker, or for a laptop from the PC's maker, and install it. Software, Drivers lists them all with their dates and can back them up first.",
    ),
    t(
        "guide/stutter",
        "Checking why games or video stutter",
        "Stutter usually means something holds the processor up for a moment, most often a driver, or slows it down: heat, the power plan, the battery. Memory that runs out, a nearly full or failing disk and old graphics drivers can add to it.",
        "From the 15-second stutter measurement on Diagnose, Stutter, when one was made, and from what PC Tools already read: memory, free space and disk health, startup apps and the graphics driver.",
        "Measure while the game or video stutters, then start with the findings marked likely. PC Tools can't see inside the game itself, its settings or its servers.",
    ),
    t(
        "guide/sound",
        "Checking why sound crackles or cuts out",
        "Windows plays sound in short blocks, and a program held up longer than a block misses it: the sound clicks or drops out. Drivers holding the processor up are the usual cause; a sound device with a problem or an old sound driver can be too.",
        "From the 15-second stutter measurement on Diagnose, Stutter, judged against the sound block sizes, and from the sound devices (Device Manager's sound, video and game controllers) and their drivers.",
        "Measure while the sound crackles, then start with the findings marked likely. PC Tools can't see the speakers or headphones, their cable or Bluetooth link, or the program playing the sound.",
    ),
    t(
        "guide/wifi-drops",
        "Checking why Wi-Fi drops",
        "Wi-Fi drops when the signal is too weak, when the channel is crowded, when power saving and the router don't agree, or when the adapter or its driver misbehaves. The router can drop it too, which PC Tools can't see.",
        "From Windows' Wi-Fi log (the last 7 days), the connection right now, the networks heard around you, the power plan's Wi-Fi setting, and the adapter's driver and state.",
        "Start with the findings marked likely. If nothing stands out, note when the drops happen (one room, on battery, after sleep) and check the router: restart it, update its firmware, and look at its own log.",
    ),
    // Updates
    t(
        "updates/failed",
        "An update failed to install",
        "Windows Update tried to install this update and gave up with an error code. It usually tries again on its own; repeated failures need a fix first.",
        "From WindowsUpdateClient event 20 in the System log, which records each failed installation with its error code.",
        "Follow what the error code says. If it keeps failing: Repair's system image repair, then clear downloaded updates in Maintenance, restart and check again.",
    ),
    t(
        "repair/system-files",
        "Checking Windows' own files",
        "Damaged system files can cause crashes and failing updates. DISM repairs the component store Windows installs from; SFC then checks the files in use against it.",
        "Suggested when crashes or update errors point at Windows' own files.",
        "Open Repair and run system image repair, then system file check. A restore point is made first.",
    ),
    // Windows and hardware
    t(
        "windows/support",
        "This Windows no longer gets security updates",
        "Each Windows version gets security updates for a fixed time: 24 months for Home and Pro, 36 for Enterprise and Education. After that, newly found holes stay open. Windows 10 22H2 gets them only through Extended Security Updates, free for home PCs until 12 October 2027.",
        "From the version and edition in the registry, compared with Microsoft's published end dates. For Windows 10, the last cumulative update that installed shows whether Extended Security Updates arrive.",
        "Open Windows Update in Settings and install the newer version it offers. If none is offered, the PC may not meet Windows 11's requirements; on Windows 10, enrol in Extended Security Updates there.",
    ),
    t(
        "windows/secure-boot",
        "Secure Boot certificates from 2011",
        "Secure Boot checks what starts before Windows against certificates in the firmware. Microsoft's 2011 certificates expired in June and October 2026. A PC without the 2023 ones keeps starting and updating, but gets no more fixes for the boot components.",
        "From Windows' own progress in the registry, and as administrator from the firmware's db and KEK lists, where PC Tools looks for the certificates by name.",
        "Install all Windows updates and restart twice: Windows adds the certificates itself. If it reports an error or nothing changes, install the latest firmware (BIOS/UEFI) update from the PC's or board's maker.",
    ),
    t(
        "windows/firmware",
        "How old the firmware is",
        "The firmware (BIOS or UEFI) starts the PC before Windows does. Makers release newer versions for new processors, security holes and bugs, usually for a few years after the model came out. An old version isn't a problem by itself.",
        "From the version and date the firmware gives Windows at every start. PC Tools doesn't look online whether a newer one exists.",
        "Look your model up on the maker's support page and read what the newer versions fix. Update if one fixes something you have or closes a security hole. Follow the maker's steps, keep a laptop plugged in, and never switch the PC off while it updates: that can leave it unable to start.",
    ),
    t(
        "windows/activation",
        "Windows isn't activated",
        "An unactivated Windows keeps working and keeps getting security updates, but shows a watermark and locks personalisation. A licence from the PC's maker is stored in the firmware and activates on its own once online.",
        "From Windows' licensing service, the same source as slmgr /dli.",
        "Open Settings, System, Activation. Run the troubleshooter there after a hardware change, or enter the product key you bought.",
    ),
    t(
        "devices/problem",
        "A device has a problem",
        "Device Manager marks a device with a yellow triangle when Windows couldn't start it or its driver. The code says why: 43 means the device reported a fault, 28 that it has no driver, 10 that it couldn't start.",
        "From the error code each device reports to Windows (Win32_PnPEntity's ConfigManagerErrorCode).",
        "Update the driver from the maker's site, or uninstall the device in Device Manager and restart so Windows sets it up again. For USB devices, try another port and cable.",
    ),
    t(
        "memory/errors",
        "Memory errors",
        "Faulty RAM causes random crashes, freezes and damaged files. Corrected errors were fixed by the hardware, but a growing number means a module is failing.",
        "From the Windows Memory Diagnostic's result in the System log, and from hardware-corrected memory errors (WHEA event 47) in the last 30 days.",
        "Run the Windows Memory Diagnostic (mdsched.exe) and let it restart the PC. If it finds errors, test one module at a time, and reset any memory overclock (XMP/EXPO) to see if the errors stop.",
    ),
    t(
        "memory/commit",
        "Memory nearly used up",
        "Windows promises memory to programs up to a limit: RAM plus the page file. Near that limit, programs fail to start or crash with out-of-memory errors.",
        "From Windows' memory status: memory committed against the commit limit.",
        "Close what you don't need, check Task Manager for a program that keeps growing, and let Windows manage the page file size.",
    ),
    t(
        "security/exclusions",
        "Defender exclusions",
        "An exclusion tells Microsoft Defender not to scan a folder, a file type or what a program opens. Malware often adds one for itself, or a whole drive.",
        "From Defender's exclusion lists in the registry, its own and the group policy one. Reading them needs administrator rights.",
        "Open Windows Security, Virus and threat protection, Manage settings, Exclusions, and remove any you didn't add. Then run a full scan.",
    ),
    t(
        "backup/readiness",
        "Backups",
        "A backup is what gets your files and Windows back after a dead drive, a bad update or ransomware. System Restore covers Windows settings and drivers, File History and OneDrive cover your files, and a BitLocker recovery key covers an encrypted drive that suddenly asks for it.",
        "From System Restore's settings and restore points, File History's setup for this account, where Desktop, Documents and Pictures live, and each BitLocker drive's protectors (as administrator).",
        "Turn on System Restore in System Protection (search \"restore point\"). Set up File History with an external drive, or OneDrive folder backup. For BitLocker, open aka.ms/myrecoverykey or Manage BitLocker and save the recovery key somewhere off this PC.",
    ),
    t(
        "windows/win11",
        "Can this PC take Windows 11?",
        "Windows 11 needs a processor from its list, TPM 2.0, UEFI with Secure Boot, 4 GB of memory and 64 GB of storage. A Windows 10 PC that can't upgrade gets security updates only through Extended Security Updates.",
        "From Windows' own compatibility appraiser in the registry, and PC Tools' look at the TPM, firmware, memory and system drive.",
        "If it can upgrade, Windows Update offers it for free. TPM and Secure Boot are often only switched off in the firmware (BIOS) settings. If the processor is the reason, the PC stays on Windows 10: enrol in Extended Security Updates in Windows Update.",
    ),
    // Network
    t(
        "network/bufferbloat",
        "Lag under load (bufferbloat)",
        "When the line is busy, an overfilled buffer in the router or modem makes every packet wait. Calls and games stutter while something downloads, even on a fast line.",
        "The speed test pings 1.1.1.1 while the line is idle and again while downloading and uploading, and grades how much the ping rises.",
        "If the router has SQM, Smart Queue or a QoS mode using fq_codel or CAKE, turn it on and set it to about 90% of your measured speeds.",
    ),
    t(
        "network/wifi-band",
        "On 2.4 GHz with 5 GHz available",
        "2.4 GHz reaches further but is slower and more crowded. The same network on 5 GHz is usually several times faster nearby.",
        "From the Wi-Fi connection and the networks heard around you.",
        "Forget the network and reconnect, or give the two bands different names on the router so you can pick 5 GHz.",
    ),
    t(
        "network/wifi-channel",
        "A crowded Wi-Fi channel",
        "Networks on the same or overlapping channels take turns, so a busy channel slows everyone on it.",
        "From the networks heard around you, weighted by signal strength and, on 2.4 GHz, by how much their channels overlap.",
        "Change the channel in the router's wireless settings to the quieter one suggested, or let the router pick automatically.",
    ),
    t(
        "network/wifi-signal",
        "A weak Wi-Fi signal",
        "The further the PC is from the router, and the more walls and floors in between, the weaker the signal. Below about -67 dBm calls and video start to suffer; below about -75 dBm the connection slows down a lot and can drop.",
        "From the Wi-Fi connection at the moment of the check, as Windows reports it (the WLAN API's signal strength). It changes as the PC or people move.",
        "Move closer to the router or remove what is in between, raise the router off the floor, or add a mesh point or repeater where the signal is weak.",
    ),
    t(
        "network/wifi-power",
        "Wi-Fi saves power",
        "The power plan has a \"Power Saving Mode\" for wireless adapters. When it saves power, the adapter sleeps briefly between transmissions. Microsoft notes that with routers that don't support this, the connection can drop or slow down. Windows' usual setting saves power on battery only.",
        "From the active power plan's Wireless Adapter Settings, Power Saving Mode, for plugged in and on battery (the same value powercfg shows).",
        "Open Power Options, Change plan settings, Change advanced power settings, Wireless Adapter Settings, Power Saving Mode, and set it to Maximum Performance for the power source the drops happen on.",
    ),
    t(
        "network/wifi-disconnects",
        "How often Wi-Fi disconnected",
        "Windows writes down each time the PC leaves a Wi-Fi network. Many in a short time confirm that the connection drops; the reason code shows whether they keep having the same reason.",
        "From WLAN AutoConfig event 8003 in the Microsoft-Windows-WLAN-AutoConfig/Operational log, by event number and reason code, never by the message text. Leaving a network when you switch networks or turn Wi-Fi off writes the same event, so they are counted too; disconnects while the PC slept or was in Modern Standby, or within a minute of either end, are set apart, by the times in Power-Troubleshooter event 1 (sleep) and Kernel-Power event 507 (standby). When the log reaches back less than 7 days, the count covers only the days it holds. Microsoft doesn't document the reason codes of this event, so PC Tools shows Windows' own words for them.",
        "Note when the drops happen: in one room, on battery, after sleep. \"netsh wlan show wlanreport\" in a terminal run as administrator makes Windows' own report with every event.",
    ),
    t(
        "network/dns-typos",
        "The DNS server redirects mistyped addresses",
        "Some providers' DNS servers answer for addresses that don't exist, sending typos to their own ad or search pages.",
        "PC Tools asks for a made-up name; a correct server says it doesn't exist.",
        "Use a public DNS server such as Cloudflare or Quad9 from the DNS settings on the Network page.",
    ),
    t(
        "network/isp-loss",
        "Packets lost beyond the router",
        "Your own network is fine but packets are lost on the way out. That is the line, the modem or the provider.",
        "PC Tools pings the router and the internet side by side, so loss on one but not the other shows where it starts.",
        "Restart the modem, check its cable, and if it keeps happening, report it to the provider with these numbers.",
    ),
    // Storage
    t(
        "storage/duplicates",
        "Identical files",
        "Two or more files with exactly the same bytes: a download saved twice, photos imported again, a backup copy left in place. Every copy past the first takes space for nothing.",
        "PC Tools lists the files of the same size, compares their first and last few KB, then reads the rest side by side and compares every byte, so a match is never a guess. Several names for one file (hard links) count as one file. Files only in OneDrive or another cloud aren't opened, so nothing is downloaded. Windows, Program Files and ProgramData are left out.",
        "Open a group and decide which copy to keep. PC Tools never deletes anything: show a copy in Explorer and remove it there if you don't need it. Leave copies inside a program's own folder alone; the program expects them.",
    ),
    // What Windows itself uses
    t(
        "windows-space/component-store",
        "Component store (WinSxS)",
        "Every Windows component and the older versions updates replaced. Explorer counts it twice: most of what it shows is the same files as System32.",
        "Measured with DISM /AnalyzeComponentStore, which gives the real size and what a cleanup could remove.",
        "Maintenance's component store cleanup removes superseded versions safely. Never delete files in WinSxS by hand.",
    ),
    t(
        "windows-space/hibernation",
        "Hibernation file",
        "hiberfil.sys holds memory while the PC hibernates, and Fast Startup uses it too.",
        "The file's size on the system drive.",
        "If you never hibernate, \"powercfg /hibernate off\" in an admin terminal removes it, but Fast Startup stops too. \"powercfg /h /type reduced\" keeps Fast Startup with a smaller file.",
    ),
    t(
        "windows-space/page-file",
        "Page file",
        "pagefile.sys is where Windows moves memory when RAM runs short, and where a blue screen writes its dump.",
        "The file's size on the system drive.",
        "Leave it to Windows. Shrinking or turning it off makes apps crash when memory runs out and stops crash dumps being written.",
    ),
    t(
        "windows-space/swap-file",
        "Swap file",
        "swapfile.sys holds suspended Store apps. It's usually small.",
        "The file's size on the system drive.",
        "Leave it; Windows sizes it.",
    ),
    t(
        "windows-space/restore-points",
        "Restore points",
        "Copies of system files and settings from before driver, update and app installs, so a bad change can be undone.",
        "From the shadow storage Windows keeps for the system drive (needs administrator rights).",
        "Keep them. If they take too much, lower the limit under System Protection, Configure (sysdm.cpl).",
    ),
    t(
        "windows-space/reserved-storage",
        "Reserved storage",
        "Space Windows keeps free so updates can install even when the drive is nearly full. Temporary files use it in the meantime.",
        "From fsutil storagereserve query (needs administrator rights).",
        "Leave it on. Turning it off gains a few GB but makes updates fail once the drive fills up.",
    ),
    t(
        "windows-space/old-windows",
        "Previous Windows (Windows.old)",
        "The previous version of Windows, kept after a feature update so you can go back within 10 days.",
        "The size of the Windows.old folder.",
        "After 10 days, Maintenance can remove it safely; Windows usually removes it itself later.",
    ),
    t(
        "windows-space/upgrade-leftovers",
        "Upgrade leftovers",
        "Setup files from a feature update ($Windows.~BT, $Windows.~WS) that weren't cleared away.",
        "The size of those folders.",
        "Maintenance removes them safely.",
    ),
    t(
        "windows-space/update-downloads",
        "Downloaded updates",
        "Update packages Windows Update downloaded; once installed they aren't needed.",
        "The size of SoftwareDistribution\\Download.",
        "Maintenance clears them, stopping Windows Update briefly while it does.",
    ),
    t(
        "windows-space/delivery-optimization",
        "Delivery Optimization cache",
        "Update pieces kept to share with other PCs on your network or the internet.",
        "The size of the Delivery Optimization cache.",
        "Maintenance clears it safely; Windows rebuilds it only as needed.",
    ),
    t(
        "windows-space/crash-dumps",
        "Crash dumps",
        "Memory written out when Windows or an app crashed, for working out why.",
        "The size of the minidumps, MEMORY.DMP and app crash dumps.",
        "Look at them on Diagnose first; then Maintenance can remove them.",
    ),
    // Old programs
    t(
        "program/needs",
        "What an old program needs to start",
        "Programs rely on parts of Windows and on shared runtimes that newer Windows leaves out: .NET Framework 3.5, DirectPlay, older Visual C++ and DirectX files. When one is missing, the program closes at once or shows an error about a file.",
        "PC Tools reads the program's own headers, which list the kind of Windows, the .NET version and the files it can't start without, and looks for each where Windows would. The program is never run.",
        "Open Classic Windows on the Software page to bring back .NET Framework 3.5 or DirectPlay, or install the runtime named in the finding. If nothing is missing, try the Compatibility tab in the program's Properties.",
    ),
    t(
        "program/missing-dll",
        "A file the program needs is missing",
        "Windows loads these files before the program's first instruction. If one can't be found, the program doesn't start at all.",
        "From the import table in the program's file, looked up in the program's folder, Windows' folders and the folders on the PATH.",
        "Install the package named in the finding from its maker's own site, or install the program again. Single DLL files from download sites are often the wrong version, and sometimes malware.",
    ),
    t(
        "program/wrong-kind",
        "The program is made for another kind of Windows",
        "64-bit Windows can't run 16-bit programs from the days of MS-DOS and Windows 3.x, 32-bit Windows can't run 64-bit ones, and only Windows on ARM runs programs made for ARM.",
        "From the type and processor written in the program's file.",
        "Look for a newer version of the program. DOSBox runs most MS-DOS games, and a virtual machine with an older Windows runs the rest.",
    ),
];

pub fn topic(id: &str) -> Option<&'static Topic> {
    TOPICS.iter().find(|t| t.id == id)
}

impl crate::health::Finding {
    /// The help topic for this finding.
    pub fn help(&self) -> &'static str {
        let m = self.message.to_ascii_lowercase();
        match self.area.as_str() {
            "Disk" if m.contains("free") => "health/low-space",
            "Disk" => "health/disk-concern",
            "Updates" => "health/restart-pending",
            "Security" if m.contains("defender doesn't scan") || m.contains("skips") => "security/exclusions",
            "Security" if m.contains("bitlocker") || m.contains("encrypt") => "security/bitlocker",
            "Security" if m.contains("firewall") => "security/firewall",
            "Security" if m.contains("smartscreen") => "security/smartscreen",
            "Security" if m.contains("uac") || m.contains("user account control") => "security/uac",
            "Security" => "security/antivirus",
            "Stability" if self.severity == crate::health::Severity::Critical => "health/crashes",
            "Stability" => "health/disk-errors",
            "Battery" => "sleep/battery-wear",
            "Windows" => "windows/support",
            "Windows 11" => "windows/win11",
            "Backup" => "backup/readiness",
            "Secure Boot" => "windows/secure-boot",
            "Activation" => "windows/activation",
            "Devices" => "devices/problem",
            "Memory" if m.contains("used up") => "memory/commit",
            "Memory" => "memory/errors",
            _ => "health/startup",
        }
    }
}

impl crate::crashes::Kind {
    pub fn help(self) -> &'static str {
        use crate::crashes::Kind;
        match self {
            Kind::BlueScreen => "crashes/bluescreen",
            Kind::Unexpected => "crashes/unexpected-restart",
            Kind::Frozen => "crashes/freeze",
            Kind::Hardware => "crashes/hardware",
            Kind::AppCrash | Kind::AppHang => "crashes/app",
        }
    }
}

impl crate::crashes::Lead {
    pub fn help(&self) -> &'static str {
        if self.title.contains("froze") {
            "crashes/freeze"
        } else {
            "crashes/driver"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_topic_is_complete_and_unique() {
        let mut ids: Vec<&str> = TOPICS.iter().map(|t| t.id).collect();
        ids.sort();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len(), "duplicate topic ids");
        for t in TOPICS {
            assert!(t.id.contains('/'), "{}", t.id);
            assert!(
                !t.title.is_empty() && t.means.len() > 40 && t.found.len() > 20 && t.todo.len() > 15,
                "{}",
                t.id
            );
            assert!(
                !t.means.contains('\u{2014}') && !t.todo.contains('\u{2014}'),
                "{} uses an em dash",
                t.id
            );
        }
    }

    /// Every id a finding can carry has a page.
    #[test]
    fn every_finding_points_at_a_page() {
        use crate::sleep::{SleepReport, Wake, WakeKind};
        for k in crate::winspace::Kind::ALL {
            assert!(topic(&k.help_id()).is_some(), "{}", k.help_id());
        }
        for kind in [
            crate::crashes::Kind::BlueScreen,
            crate::crashes::Kind::Unexpected,
            crate::crashes::Kind::Frozen,
            crate::crashes::Kind::Hardware,
            crate::crashes::Kind::AppCrash,
        ] {
            assert!(topic(kind.help()).is_some());
        }
        let wake = |kind, source: &str| Wake {
            slept: None,
            woke: None,
            kind,
            source: source.into(),
            timer: None,
        };
        let r = SleepReport {
            wakes: vec![wake(WakeKind::Timer, "t"), wake(WakeKind::Device, "m"), wake(WakeKind::Device, "m")],
            ..Default::default()
        };
        for f in r.findings() {
            assert!(topic(f.help).is_some(), "{}", f.help);
        }
        for go in [
            crate::guide::Go::Health,
            crate::guide::Go::Storage,
            crate::guide::Go::Maintenance,
            crate::guide::Go::Repair,
            crate::guide::Go::Software,
            crate::guide::Go::StartupApps,
            crate::guide::Go::Crashes,
            crate::guide::Go::Boot,
            crate::guide::Go::Sleep,
            crate::guide::Go::Stutter,
            crate::guide::Go::Network,
            crate::guide::Go::Drivers,
            crate::guide::Go::PowerOptions,
            crate::guide::Go::Classic,
        ] {
            assert!(
                topic(
                    crate::guide::Step {
                        severity: crate::sleep::Severity::Info,
                        title: String::new(),
                        detail: String::new(),
                        go: Some(go),
                        confidence: None,
                        help: ""
                    }
                    .help()
                )
                .is_some()
            );
        }
    }
}
