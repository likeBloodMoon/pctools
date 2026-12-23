# Software

[← Back to the README](../README.md)

The Software page has five tabs. Each one lists what it found, shows a plan when you press Preview, and changes nothing until you press the plan's own button.

**Windows Update** asks the Windows Update Agent, the same service Settings uses, for what is waiting. Each update shows its KB number, its severity for security updates, the most it downloads, and whether it may need a restart. Waiting updates are ticked and optional ones (often drivers) are not. Installing needs administrator rights and installs only what you ticked. Each row opens downwards into its details: the Microsoft article for each KB, when it was published, what kind of update it is, whether it is already downloaded, Microsoft's description, and what Windows Update's own history says about it on this PC. That history lists each earlier try with its date, its result, who started it (Windows Update, Defender or PC Tools) and, for a failure, the error code in plain words. So an update that has failed three times says so, and why, before you try it a fourth time. The page also shows when the last update went in, whether a restart is still needed, and a pause you set in Settings. That pause is left alone, like every other Windows Update setting.

Each app update opens into what winget knows about the new version (publisher, licence, release notes with a link to the full ones) and when PC Tools updated it before.

**App updates** come from winget, Windows' own package manager, so each app updates silently with its own installer. winget prints its list as a table that cuts long ids short. PC Tools reads that table by position in any display language, then fills in shortened ids from `winget export` when only one id fits. An app whose id is still unclear is listed but can't be ticked; update it from the app itself.

<img src="images/uninstall.png" alt="The Uninstall tab with what a removed program left behind" width="820">

**Uninstall** lists every installed program, desktop and Store, with its size, when it was installed and when you last opened it. Show only the large ones, the ones you haven't opened for six months, or the ones that are gone and still listed. Tick one or several and press Preview uninstall: the plan names the exact command for each.

1. PC Tools runs the program's own uninstaller, without a window where its installer has a documented switch for that, and with its own window otherwise. It never guesses a switch.
2. It waits for everything that uninstaller starts, since many hand over to a second program and end at once. Then it checks that the program is really gone from Windows' list. "Stop waiting" moves on from one that hangs, without closing it.
3. It looks for what is left: folders, shortcuts, registry keys, startup entries, right-click menu entries, services, scheduled tasks and firewall rules. Each find says why it was matched:

| Label | Means | Ticked |
|---|---|---|
| Certain | It is the program's registered folder, or it points into that folder | Yes, unless it holds documents |
| Likely | It has the program's exact name | No, look at it first |
| Shared | Another installed program uses it too | Can't be moved |

What you tick goes to **quarantine**, not to the bin: the files move to a folder of PC Tools' own on the same drive, and registry entries are saved to a file first. The bottom of the tab lists every quarantine with Put back and Delete, and Undo in History puts one back too. PC Tools never empties quarantine by itself, so the space is only free once you delete it. Services, scheduled tasks and firewall rules are listed so you know about them, and are not moved.

The uninstall itself can't be undone; you would install the program again. A restore point first is a tick box in the plan.

- **A program that isn't in the list**: give its folder or its .exe at the bottom of the tab. Nothing is run; you get the same list of what belongs to it.
- **Microsoft Edge** can be removed, although its installer refuses in most countries. PC Tools closes it, tries its own uninstaller briefly, and otherwise moves the browser's folder and registrations to quarantine. WebView2, which other apps need, stays, and so does Edge's updater, so Windows may bring Edge back with a later update.
- **What stays**: parts of Windows, the Store, App Installer, Windows Security and the other apps on the never list below, programs whose installer marked them as not removable, and programs another account installed for itself.

[What quarantine never touches.](safety.md#quarantine)

**Drivers** lists every driver with its provider, version, date and signer, third-party ones first and old ones marked. It backs up the third-party drivers and restores a backup through Windows' own pnputil, after a restore point.

**Built-in apps** lists the preinstalled apps on PC Tools' list that are installed for you, each with what you lose without it:

| Group | Apps |
|---|---|
| AI and Bing | Copilot, Microsoft Bing, News, Weather |
| Microsoft 365 and Teams | Microsoft 365 (Office) hub, Teams, Outlook (new), To Do, Clipchamp, Power Automate |
| Games | Xbox, Game Bar, Solitaire & Casual Games |
| Help and tips | Tips, Get Help, Feedback Hub, Quick Assist |
| Others | Phone Link, Maps, Films & TV, People, Sticky Notes, Family Safety, Dev Home, Cortana, Sound Recorder, Clock, LinkedIn, Spotify |

Apps are removed for your account only, without administrator rights, the way Settings' own Uninstall does it. Each one can come back from the Microsoft Store, and the page keeps a **Get it back** button that opens its Store page. A second list wins over the first: the Store, App Installer (which winget needs), Windows Security, Terminal, Notepad, Calculator, Photos, Paint, the Snipping Tool, the shell and every framework package are never removed, and a test keeps the two lists apart.
