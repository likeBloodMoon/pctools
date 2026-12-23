# Design

[← Back to the README](../README.md)

How PC Tools and its website should look, and why. A change to either follows this page, or changes this page first.

## Who it is for

Someone whose PC is misbehaving, and the friend or technician they asked for help. They want to know what is wrong, whether to believe it, and what a button will do. They don't want to be impressed.

So the model is a **service report**, the sheet a good repair shop hands back with the machine: what was found, how we know, what was done. Every screen reads in that order.

1. **The finding**, as a sentence. It is the largest thing on the screen.
2. **The evidence**, with its source: an event log, a crash dump, a registry value, a measurement.
3. **What can be done**, with one main button at most.

Dials: energy 1 of 3, rhythm 2 of 3, motion 1 of 3. Motion only shows that something changed place or is still running.

## The app

It is a Windows program and should look like one.

| Choice | Reason |
|---|---|
| Segoe UI, the user's own accent colour, light or dark as Windows is set | It belongs to the PC it runs on, not to us |
| Corners of 8 for cards and 4 for controls | Windows 11's own values |
| No shadows, glows or gradients | Nothing on a page floats above the rest; only menus and dialogs do |
| Boxes only around lists and around a plan you confirm | A box means "these belong together" |
| Words on buttons, no icon beside them | "Undo" needs no picture |
| Icons in a row only for a state (critical, warning, fine) or the program's own icon | An icon that repeats the title is noise |
| Green, amber and red only for a state, always with a word | Colour alone is missed by one man in twelve |
| The accent only on the main button, links, focus and what is selected | So the next step is easy to find |
| The sidebar in three groups: Check, Change, Record | Reading and changing are the difference that matters most here |

## The website

It is the same report, printed.

| Choice | Reason |
|---|---|
| Atkinson Hyperlegible Next, and its Mono for paths and codes | Drawn by the Braille Institute so that similar letters can't be confused. `0x80070005` and `HKLM\Il1` have to be read exactly |
| Black ink on white, or the reverse; blue for links only | The evidence should stand out, not the page |
| One mark: a highlighter stroke over the evidence | It is how a technician marks the line that matters in a log. Used on evidence and nowhere else |
| A narrow column of labels beside a wide column of text | A form's layout: scan the left, read the right |
| The home page starts from symptoms | That is what people arrive with |
| Few screenshots, large, in the theme you are using, marked as sample data | A picture nobody can read proves nothing |

## Words

Say what it does and what it doesn't. Numbers only when they can be checked in this repository. No "powerful", "seamless" or "smart".
