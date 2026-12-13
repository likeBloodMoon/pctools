# Software

[← Back to the README](../README.md)

The Software page has three tabs. Each one lists what it found, shows a plan when you press Preview, and changes nothing until you press the plan's own button.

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
