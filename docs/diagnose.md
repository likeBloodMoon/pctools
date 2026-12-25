# Diagnose

[← Back to the README](../README.md)

<img src="images/guided-check.png" alt="A guided check for Wi-Fi that keeps dropping" width="820">

Windows records far more about its own problems than it shows. The Diagnose page reads those records and puts them in one place, in plain words.

**Start here** begins with the problem you have and lists what it found, worst first, each with a button to where it is fixed: a slow start, crashes, a draining battery, failing updates, games or video that stutter, sound that crackles or cuts out, Wi-Fi that keeps dropping, and an old program or game that won't start. The last four lead with one line that counts what they found, and mark each finding as likely (measured now), possible (a setting or state that often causes it) or a lead (history):

- **Stutter** and **sound** build on the 15-second measurement below, reuse one made earlier in the session and say how old it is, or offer to make one; until then they show what PC Tools already knows. Stutter adds memory, free space and disk health, startup apps and graphics drivers at least five years old. Sound adds the sound devices Device Manager marks with a problem code and old sound drivers, and says when Windows lists no sound driver at all. A pending restart isn't counted for stutter, for want of evidence that it causes any; nor is the Game Bar's recording, because the Tweaks setting PC Tools reads doesn't say whether background recording is on. Whether the default sound device is Bluetooth or USB isn't read, for want of a simple documented way to tell; sound enhancements and exclusive mode aren't read either, because Windows keeps them in undocumented places.
- **Wi-Fi drops** counts the times Windows logged leaving a Wi-Fi network over 7 days (WLAN AutoConfig event 8003, by number, never by message text), or over as many days as the log goes back when that is less, and never calls a log that is off or empty a clean result. It sets apart those while the PC slept or was in Modern Standby, or within a minute of either end (Power-Troubleshooter event 1, Kernel-Power event 507), and names a reason code that most of them share with Windows' own words for it. It adds the signal and how busy the channel is right now, the power plan's power saving for wireless adapters on battery and plugged in, and the adapter's driver and problem code. When Windows hides the signal or nearby networks for want of location access, it says which and doesn't call the result clean. On a PC without Wi-Fi it says so and nothing else.

- **An old program or game won't start** reads the .exe you give it and never runs it. The file's own headers name the kind of Windows it is made for, the .NET version and the files Windows has to find before it starts. PC Tools looks for each where Windows would (the program's folder, Windows' folders, WinSxS and the PATH) and names the package a missing one comes in: Visual C++, DirectX, Visual Basic, or the program itself. It says when a program is 16-bit and can't run at all, and when .NET Framework 3.5 or DirectPlay is needed and missing, with a button to [bring it back](software.md#classic-windows). It can't see what a program asks for only once it runs, or copy protection that no longer works.

Each one also says what it can't see: the game itself, the speakers or headphones, the router. CLI: `check slow-start | crashes | battery | updates | stutter | sound | wifi-drops`, with `--seconds` for the measurement, and `check old-program --program game.exe`.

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

## Privacy

The Privacy tab answers two questions. It only reads, and nothing leaves the PC.

<img src="images/privacy.png" alt="The Privacy tab with the camera in use and four browser extensions" width="820">

**What used the camera, the microphone and the location?** Windows writes down each app's last use for your account, and PC Tools lists it, the latest first. An app that is using one right now is marked *In use*. Only the last time is recorded, not every time, and apps that go around Windows' permissions, as a program with administrator rights can, don't appear.

**What may your browser extensions do?** Every extension in Chrome, Edge, Brave, Vivaldi, Chromium, Opera and Firefox, in every profile of your account, with what it was given in plain words: read and change every website, read cookies or the history, see web requests, talk to a program on this PC and so on. Themes and the browser's own parts are left out. These come first:

| Marked | What it means |
|---|---|
| Not from the store | Loaded from a folder or file, past the browser's store and its checks. Normal if you develop extensions. |
| Added by a program | Another program put it there. Often a companion to that program, sometimes unwanted. |
| Forced by a policy | You can't remove it in the browser. Normal on a work or school PC, a warning sign on your own. |

A long list of permissions isn't a verdict: an ad blocker has to read every page to do its job. PC Tools doesn't remove extensions; the browser does that properly.

```powershell
pctools-cli privacy
```
