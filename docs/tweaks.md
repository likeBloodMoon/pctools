# Tweaks

[← Back to the README](../README.md)

<img src="images/tweaks.png" alt="The Tweaks page with one tweak opened" width="820">

The Tweaks page has three tabs.

**Settings** lists 68 Windows settings as switches, in ten groups: privacy, ads and suggestions, AI features, File Explorer, the right-click menu, taskbar and Start, sound and Bluetooth, gaming and input, look and feel, and system. Pick a group or type a word to shorten the list. Each one shows what is set on this PC right now: Applied, Not applied, or Partly applied (some of its values are set and some aren't). Previewing needs no administrator rights; only Apply does. Flipping one opens a preview of every registry value it would change, from what it is now to what it would be, and nothing is written until you press Apply.

A few examples:

| Group | Tweaks |
|---|---|
| Privacy | Advertising ID, tailored experiences, only required diagnostic data, activity history, typing and handwriting data, online speech, location |
| Ads and suggestions | Suggested apps and tips in Start, tips and tricks, suggestions in Settings, "finish setting up" screens, lock screen tips, OneDrive ads in Explorer, Bing results in Windows search |
| AI features | Recall, Click to Do, AI in Notepad and Paint, Widgets |
| File Explorer | File extensions, hidden files, the full right-click menu, open to This PC, hide Gallery and Home, compact view, the same layout for every folder, no "- Shortcut" in new shortcuts, details while copying |
| Right-click menu | Add Copy to folder, Move to folder and Open Command Prompt here; hide Ask Copilot, Edit with Notepad, Paint and Clipchamp, Cast to Device and Give access to; no Store search for unknown files |
| Taskbar and Start | Icons on the left, Task View button, search as an icon, "End task" on right-click, hide Recommended (Pro and up), battery percentage, never combine buttons, seconds on the clock |
| Sound and Bluetooth | Bluetooth absolute volume, full volume during calls, the startup sound |
| Gaming and input | Background game recording, mouse acceleration, the Sticky Keys pop-up, Print Screen copies the screen |
| Look and feel | Dark mode, transparency, the startup app delay, snap layouts on the maximize button, wallpaper quality, a clear sign-in screen |
| System | Fast Startup, long file paths, detailed blue screens, verbose startup messages, Windows Photo Viewer, classic Notepad under Open with |

Reverting a tweak puts back exactly what was there before PC Tools first applied it. That includes deleting values and keys that didn't exist before, so an undo leaves no trace. A key PC Tools created is removed only once it is empty, so an entry another program has put there since stays. The earlier values are saved in `%LOCALAPPDATA%\PCTools\tweaks-backup.json`. If a tweak was applied some other way, there is nothing saved to go back to, and reverting it writes Windows' defaults instead; the preview says which of the two will happen. Every value is read back after it is written, because Windows sometimes ignores a write without reporting an error.

Some things are left out on purpose:

- Anything that weakens security: Defender, SmartScreen, the firewall, UAC, BitLocker and Windows Update. A test fails the build if a tweak ever touches them.
- Settings Windows now protects, such as the Widgets taskbar button, which the UserChoice Protection Driver blocks. Widgets are switched off through Microsoft's supported policy instead, which newer builds of Windows 11 guard as well. PC Tools then says so and changes nothing.
- Microsoft's old "Turn off Windows Copilot" policy, which Microsoft has deprecated and newer builds ignore. The Copilot app itself can be removed on the Software page.
- Edge policies, which make Edge say it is "managed by your organization".
- "Take ownership" in the right-click menu. It changes who owns a file and what may be done with it, and nothing records what was there before, so there is no way back.

**Startup apps** switches apps on and off the way Task Manager does: the entry and the app stay in place, so Task Manager shows the same state and either tool can switch it back. RunOnce entries can't be switched, because Windows runs them once and removes them itself.

**Services** lists 12 optional services, such as telemetry, error reporting, search indexing, SysMain, the print spooler, Xbox services and Fax. Each one says what it does and what stops working without it. You can disable one or set it to start only when needed, after a preview. The first change saves the original setting in `services-backup.json`, and **Restore** puts it back. Nothing outside this list can be changed, and a second list of services that are never touched (security, updates, networking, sign-in, audio and the core of Windows) is checked as well.
