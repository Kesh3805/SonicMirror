# Prism: the interface design

Version 1 · 31 Dec 2026

Prism is the current design of the desktop interface. It replaces the visual direction of the
[Redesign Brief](REDESIGN_BRIEF.md) (warm paper, serif headings, one oxide accent, thin rules) and
sections 1 to 3 of the [Product Design Specification](PRODUCT_DESIGN_SPECIFICATION.md) where they
describe looks and the shell. The palette and typeface tables in the PRD are likewise historical. The specification still holds for behaviour, wording, honesty and
accessibility. `apps/desktop/src/design-system/tokens.css` is the source of truth for values.

## The idea

The interface is black and white. **Colour belongs to sound, and hue means pitch.** Red is the
lowest sound and violet the highest, on one scale everywhere: discs, spectrogram, keys. Nothing
else may use those colours, so any colour on screen can be read.

Every track is drawn from its own spectrogram as a disc, and that disc is how the track appears in
the library, on the map, in a comparison, and in the player.

## The disc

| Property | Meaning |
|---|---|
| Angle | Time, clockwise from twelve; one turn is the whole track |
| Distance from the hub | Pitch, low inside, high outside |
| Hue | The same pitch, so it is still legible at 40 px |
| Dot size | Energy at that time and pitch |
| Dots run together | This part has been played |

- The pitch axis is a square root from 0 Hz to 11 025 Hz, the highest frequency in the stored
  spectrogram. `prism.ts` holds the axis and the six colour stops; nothing else defines them.
- Energy maps a fixed range of −90 to −10 dB. It is not normalised per track: quiet tracks look
  quiet. Each of the 64 rings keeps the loudest band in it.
- The hub is empty because nothing is measured there. It holds a title, a distance, or a control.
- A track without a full analysis is a dotted ring. No disc is ever invented or estimated.
- The grain and the lighter peaks carry no data. They are finish.

All discs on a page are drawn by one WebGL canvas behind the content (`stage.ts`). The page lays
out empty boxes and the stage draws into them. Because discs belong to tracks and not to pages,
one that is still on screen after a change of page or order travels to its new place. Reduced
motion stops that travel; the disc under the needle still turns, because that is the position.
The dock floats above the pages and so has a small canvas of its own.

Without WebGL 2 the discs are missing, and every page still works: titles, tables, lanes,
measurements and controls never depend on them.

## Colour

- Light: white ground, black ink. Dark: black ground, white ink. Greys only for surfaces and
  secondary text.
- The strongest mark is solid ink: main action, selection, current place, playhead.
- A measured quantity that is not pitch uses the grey ramp `--sm-seq-0` to `--sm-seq-4`, so it
  cannot be mistaken for pitch.
- One exception: a level difference has a sign, which grey cannot show. The difference view under
  Compare uses a dull slate (A louder) and brown (B louder) that meet in the ground colour, with a
  legend in words.
- A and B are told apart by side and by a filled or hollow letter, never by colour.
- Blue is the focus ring and red-brown is failure. Both always come with a shape or words.
- `contrast.test.ts` checks the text and control pairs in both themes.

## Type

One family, Host Grotesk (variable, SIL Open Font License, bundled). Hierarchy comes from size and
weight: 64 px page titles, 88 px main figures, 28 px sections, 15 px text, 13 px labels, with tight
tracking on large sizes. Its digits have one width, so figures line up without a second typeface.
Labels are sentence case. There are no small labels above titles and no capitals for emphasis.

## Shape

Things you press are pills. Things that hold content are soft boxes with a 24 px radius, used only
where something floats or needs its own ground. Sections are separated by space, not lines.

## Pages

- **Dock.** Navigation and player float at the foot of the window. Below 1240 px the navigation
  shows icons with accessible names. Pages keep room for the dock at their end.
- **Overview.** One disc larger than the window: the track playing, or the newest one measured.
  The collection's figures stand beside it, then the latest additions.
- **Library.** Discs or a list. Tracks can be ordered by title, date, length, brightness or
  loudness; the value used is written under each title and unmeasured tracks come last. Albums,
  artists and collections show the discs of their tracks.
- **Track.** The disc is the instrument. A needle at three o'clock marks the moment being heard
  and ends in the play button. Press the disc to play from there, turn it to move through time,
  point at it to read time, frequency and level from the stored cell. It is a slider for the
  keyboard: arrows move 5 s, Page Up and Down 30 s, Home and End to the ends.
- **Atlas.** Discs lie exactly at their coordinates and overlap where tracks do; positions are
  never moved apart. Colouring by a measurement fades the discs and fills their hubs from the grey
  ramp; an unmeasured track has an empty hub.
- **Compare.** The halves of one disc: A on the left, B on the right, both from the top down on one
  time scale. While a pair plays, the half being heard stands out. A blind comparison shows no disc.
- **Spectrogram.** Frequency stays linear here. Hue is pitch and the level is how strongly it covers
  the ground, on a fixed −80 to 0 dB range, with a two-way legend.

## Sources

Principles were taken from [Gradient Archive](https://gradientarchive.com/) (dense grainy
gradients, pill controls) and from Polymet's public work (halftone, heavy grotesk type, flat
grounds). No artwork, code or text was copied.
