# Motion in the desktop app

Motion here confirms an action, shows where something came from or went, or
makes waiting feel alive. It is never decoration. Everything is quick (most
under 250ms), calm (no bounce, no glow) and interruptible: a spring is
retargeted rather than restarted, so pressing again or toggling back mid-way
carries on from where things are.

Every timing, curve, spring and distance lives in `src/ui/motion.rs`. A
component never invents its own number.

## The switch

`motion::ENABLED` turns all motion off at build time. At run time
`motion::init` honours the system's own setting (Reduce motion on a Mac,
animations off on a GNOME-style desktop) or `KUNAI_REDUCE_MOTION=1`, by
setting GPUI's `reduce_motion`. GPUI's own `with_animation` and `with_spring`
then render their end state and stop asking for frames; the hand-driven
transitions (the conversation's arrivals, the diff card fold, the Settings
dock, the quick panel's mode change) go through `motion::progress`, which does
the same. The spinners keep turning, since a frozen spinner reads as a hang.

## Cost

An animation asks for frames only while it moves. GPUI's animation elements
stop by themselves when they settle; a hand-driven one asks for the next frame
only while `motion::progress` returns `Some`. A one-off moment is keyed by the
change it shows (a counter, an instant), so it plays once and never again,
including when the element is re-rendered later. Nothing here loops: the only
repeating animations are the spinners and the "breathe" of something waiting,
which existed before and only run while something is actually working.

## Moments

P1 built, P2 worth building next, P3 only with care. "Care" marks the ones
that could tip into too much.

| Moment | Trigger | What moves | Timing | Why | P |
|---|---|---|---|---|---|
| Sent message lifts into place | Send | the bubble rises 14px and fades in | SETTLE 240ms, ease-out | it came from the composer just below; the longer travel says so | P1 built |
| Send press | pointer down on Send/Stop | the fill insets to 0.97, the glyph to 0.86 | spring PRESS | the click is felt before anything else happens | P1 built |
| Send turns into Stop, and back | a turn starts or ends | the new glyph grows from 0.6 | spring TOGGLE | the change is seen rather than swapped | P1 built |
| Reply streaming | each token batch | nothing per token; a new row rises 6px once | SETTLE | a cadence, not a typewriter; text that moves per token is unreadable | P1 (kept) |
| Turn finishing | footer arrives | the footer row rises 6px and fades | SETTLE | a soft full stop under the reply | P1 (kept) |
| Permission ask arrives | ask pending | the card rises 6px and fades | SETTLE | it arrives rather than appears | P1 (kept) |
| Ask answered, folding to a record | Allow / Deny / answers | the card's height springs closed into a one-line record | spring TOGGLE | shows where the question went; needs the record row first | P2, care |
| Allow / Deny / every button press | pointer down | fill dims to 0.82 for as long as it is held | instant, a style | a press that does nothing visible reads as a missed click | P1 built |
| Copy tick | Copy clicked | the tick grows from 0.55 | QUICK 160ms, ease-out | confirms the copy in place | P1 built (footer, diff card, sheet, settings) |
| Sidebar: session finishes | Running becomes Idle | a green tick pops in, holds, then the dot fades back | tick QUICK, holds NOTICE 1.4s, dot SETTLE | "done" said once, then quiet | P1 built |
| Sidebar: needs you | state becomes AwaitingPermission | the bell swells to 1.16 once and settles | PULSE 560ms, sin^2 | one "look here", then rest; never a loop | P1 built, care |
| Sidebar: new session | a row not seen before (after first paint) | slides 8px from the left and fades | SETTLE | where it came from; the first paint never animates | P1 built |
| Sidebar: fold and unfold | heading clicked | the caret turns a quarter; unfolded rows come down 6px from the heading | caret spring TOGGLE, rows SETTLE | the caret is interruptible; rows say they came from the heading | P1 built |
| Sidebar: pin and unpin | menu action | the row moves between sections: fade out, arrive in place | SETTLE | where it went; needs a shared row identity across sections | P2 |
| Folded rail hover | pointer over an icon | the square's fill deepens | instant | already a hover style | P3 |
| Sidebar open and close | Ctrl+\\ | the page reflows | none | the conversation list remeasures every row on each width change; a width spring here costs frames on the heaviest view | P3, care |
| Tabs and session switch | another session opened | the log fades in | QUICK, opacity only | one place giving way to another; nothing remeasured | P1 built |
| Settings dock | Ctrl+, | slides in from the right as the page narrows | DOCK 280ms | existing | (kept) |
| Toasts | raised | drop in 6px from above; a self-dismissing one fades out over its last moment; the hairline burns down | SETTLE in and out, DWELL 3.6s | a message that vanishes without warning reads as a glitch | P1 built |
| Quick panel | open, Enter | settles in; the selection glides; Enter slides the detail in | existing | existing | (kept) |
| Menus and popovers | opened | fade, travelling 4px from their anchor: down from a button above, up for a card standing on its anchor | QUICK | points back at what opened it | P1 built |
| Dialogs and their scrim | opened | the scrim dims in; the dialog settles 6px from above | QUICK / SETTLE | dimming that snaps is a flash | P1 built |
| Tooltips | hover, after GPUI's 500ms delay | fade in | QUICK | a tooltip that pops after a delay startles | P1 built |
| Hover | pointer over | colour only, instant | none | GPUI hover styles cannot transition; instant is honest | (kept) |
| Context meter | context grows | the fill glides to its value | spring FILL | inside the composer, which another change owns now | P2 |
| Agents pill numbers | count changes | digits roll a few pixels | QUICK | numbers that jump read as glitches | P3, care |
| Usage meters | first shown, value changes | fill grows from empty, glides to a new reading | spring FILL | a measurement arriving; never overshoots | P1 built (quota bars, sidebar footer) |
| Empty states | first shown | fade in | SCENE | arrives with the log fade | P1 (via the log fade) |
| Move kunai into this app | a step completes | the tick pops in where the spinner was | QUICK | the step finishing is the news | P1 built |
| New session's first paint | session opened | the log fades in | QUICK | no blank flash | P1 built |
| Error shake | a refused action | a 3px horizontal shake | 200ms | tempting and too much; a toast already says it | rejected |

## Not here on purpose

- Hover transitions: GPUI's hover is a style, not an animation, and making it
  one means a stateful element per button.
- Anything per token while a reply streams: moving text cannot be read.
- Any loop on "needs you": one pulse, then rest. The sidebar already says it
  in words and colour.
