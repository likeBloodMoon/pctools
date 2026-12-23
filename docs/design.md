# Design

[← Back to the README](../README.md)

How PC Tools and its website should look, and why. A change to either follows this page, or changes this page first.

## Who it is for

Someone whose PC is misbehaving, and the friend or technician they asked for help. They want to know what is wrong, whether to believe it, and what a button will do. They don't want to be impressed.

The idea: **Windows says that something went wrong. PC Tools says what.** Its stop screen is the best known picture of a PC in trouble, and it tells you nothing. So we use its blue, and put the answer on it.

Every screen reads in this order:

1. **The verdict**, as a sentence, on a solid panel in the colour of its state.
2. **The evidence**, drawn from this PC's own data where it can be.
3. **What can be done**, with one main button at most.

Dials: energy 2 of 3, rhythm 2 of 3, motion 1 of 3. Motion draws a line once or answers a click. Nothing loops except a spinner.

## The app

| Choice | Reason |
|---|---|
| A verdict's panel is solid green, yellow, red or blue | You know how it stands from across the room. It is the loudest thing on a page, and there is one at most |
| The panel holds a picture made of this PC's data: a pulse over the last seven days with a beat for each crash, the route to the internet stop by stop, the drives to scale | It is interesting because it is about your PC. A picture that would look the same on every PC has no place here |
| Everything around the panel is quiet: no shadows, glows or gradients, boxes only around lists and around a plan you confirm | One loud thing at a time |
| Segoe UI, the user's own accent colour, light or dark as Windows is set, corners of 8 and 4 | It is a Windows program and should look like one |
| Words on buttons, no icon beside them. Icons in a row only for a state or the program's own icon | An icon that repeats the title is noise |
| A state is a word as well as a colour | Colour alone is missed by one man in twelve |
| The sidebar in three groups: Check, Change, Record | Reading and changing are the difference that matters most here |

## The website

| Choice | Reason |
|---|---|
| Stop-screen blue `#0A4FD0` from edge to edge at the top and the end | See the idea above |
| One mark: a yellow highlighter stroke `#FFD84A` over the evidence | It is how a technician marks the line that matters in a log. Used on evidence and on the value about to change, nowhere else |
| The top is something to use: pick your problem, read what PC Tools finds | That is what people arrive with. The answers are the app's own, exported from its sample PC by a test (`guided_checks_for_the_website`), never written for the page |
| A tweak to preview, apply and undo on the page | Undo is easier to believe once you have done it |
| Atkinson Hyperlegible Next, heavy for headlines, and its Mono for paths | Drawn by the Braille Institute so that similar letters can't be confused. `0x80070005` and `HKLM\Il1` have to be read exactly |
| Screenshots large, in the theme you are using, marked as sample data | A picture nobody can read proves nothing |

## The icon

The gauge with a pulse, white on the same flat blue, the pulse in the highlighter's yellow. No gradient.

## Words

Say what it does and what it doesn't. Numbers only when they can be checked in this repository. No "powerful", "seamless" or "smart".
