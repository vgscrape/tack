# Tack design

**Subject:** sticky notes on a Windows 11 desktop, a replacement for Windows Sticky Notes.
**One job:** get a thought down in two seconds and keep it in sight until it's done.
**Brief:** "a better version, a bunch of features, about 15 style types." Then one more, from a reference picture: Frutiger Aero glass.

## Decisions

- **Each style is a piece of real stationery,** not a colour swap: its own paper, ruling, edge, ink and hand. Windows Sticky Notes offers seven tints of one note; Tack's styles come from the desk drawer, so each one should be recognisable from across the room.
- **The chrome stays out of the way.** Controls and the notes list speak Windows 11 (Segoe UI Variable Text, 4px step) and use each style's own ink for icons, so the paper carries all the character. Header controls appear on hover; the format bar only while you're typing.
- **One icon set:** hand-drawn inline SVG on a 16px grid, 1.5px stroke, round caps. Icons only on controls, never as decoration.
- **Windows:** each note is its own frameless, transparent window with a 14px margin for its shadow (transparent windows get no OS shadow). Paper sizes are stored, the margin is added on top. Notes snap to screen edges and to each other with an 8px gap when dragged within 10px.
- **Header:** 30px. All five controls sit in one group on the right (new, style, keep on top, menu, close), so each style's left side is free for its own printing: the tag's hole, the tape, the folder's cut. Double-click the header to roll the note up to it; a rolled note shows its first line.
- **Images:** drop image files on a note or paste one with Ctrl+V. They sit full width above the text, on top of the paper's ruling like a print taped to the page. Tack copies each into `images/` beside `notes.json` (upright, long side at most 2048px, photos kept as JPEG), so moving or deleting the original changes nothing. Double-click opens one in the default viewer; hover shows its remove button. Files no note or backup uses are deleted at launch.
- **Save as Word document** (note menu): a .docx with the images first, then the text with its formatting, checkboxes, bullets and links, in the paper's font. Ink and paper colours stay behind so a dark pad prints legibly. Images fit 6 × 4 inches, so a landscape and a portrait share a page.
- **Spell check:** uses Windows' own spell checker (`ISpellChecker`) for the user's locale, with no bundled dictionary. Misspelled and repeated words get a wavy red underline (skipped for URLs, inline markup markers, checklist prefixes, locked notes and the word currently being typed). Right-clicking a marked word offers corrections, Add to dictionary (saved to the Windows user dictionary) and Ignore; the toggle lives in the note and tray menus.
- **Motion:** none on open. A reminder shakes its note twice (two 6° swings, 420ms). Fade-when-idle is a 200ms opacity change to 45%.

## Chrome tokens (notes list, menus)

| Token | Light | Dark | Role |
|---|---|---|---|
| `--bg` | `#f4f3ef` | `#1d1e21` | window |
| `--ink` | `#1c1c1a` | `#ecebe6` | text |
| `--mute` | `#6d6b66` | `#9b9a95` | meta, counts |
| `--line` | `#00000014` | `#ffffff17` | rules between rows |
| `--tack` | `#c8412c` | `#ef6a52` | primary button, focus ring, reminder bell. The red of a thumbtack head, the only colour the chrome owns. |

Type: Segoe UI Variable Text 400 for body, Segoe UI Variable Display 700 at 22px for the list's title. Smallest text 11px, so the scale runs 11 → 22.

## The sixteen styles

Faces are all Windows 11 system fonts, so nothing is bundled.

| Style | Paper | Ink and face | What makes it that thing |
|---|---|---|---|
| Sticky | yellow `#fff185` (or mint, sky, rose, orange, lilac; their dark pads black, forest, navy, wine, rust, plum; or any colour mixed in the picker) | `#2b2a26` Segoe UI Variable 15/22, or white gel pen `#efece3` on dark paper, whichever has more contrast | glossy adhesive band across the top, lifted bottom corners. The only style that takes any colour: the others' colours are part of what the stationery is. |
| Index card | `#fdfdfb` | `#23262b` Ink Free 17/24 | blue rules every line, red rule under the header |
| Legal pad | `#fbf2a3` | blue-black `#1f2a44` Segoe Print 14/24 | maroon gummed binding as the header, double red margin |
| Engineering pad | `#eef3dd` | pencil `#2f3a2a` Bahnschrift 14.5/24 | green 12px grid, heavier every fifth line |
| Kraft tag | `#c79f6c` with fibres | `#3a2614` Bahnschrift condensed 16/22 | chamfered left end, punched hole with a reinforcement ring |
| Receipt | thermal `#fbfbf7` | `#3d3d3d` Consolas 13.5/20 | the note's own date and time printed at the top, torn zigzag bottom |
| Chalkboard | slate `#27352f` | chalk `#eeeee4` Ink Free 17/24 | wooden frame, chalk dust |
| Blueprint | `#1f4f8f` | `#eaf2ff` Bahnschrift light 14.5/24 | white grid, drawing border inset 6px |
| Terminal | `#0b110c` | phosphor `#7dfc9b` Consolas 14/20 | glow, scanlines, curved-tube vignette |
| File folder | manila `#ecd28f` | `#2b2620` Courier New 14.5/22 | the header is the folder's tab, cut on the right |
| Washi tape | `#fffdf7` | `#33302c` Segoe Print 14/24 | striped tape stuck across the top-left corner |
| Napkin | `#fdfcf8` | ballpoint `#2142a8` Ink Free 17/23 | embossed dot border, fold creases |
| Phone message | pink `#f8cdd3` | `#26324f` Segoe Print 14/24 | "While you were out" printed in red, with the note's date and time in its fields |
| Carbon copy | `#1b2132` | carbon blue `#b8c4ea` Sitka Text 15/23 | the dark style; slightly smudged ink |
| Tracing paper | translucent `#f6f7f4bd` | graphite `#4a4d52` Segoe UI Variable 15/22 | the desktop shows through; drafting tape on the top corners |
| Aero glass | translucent glass in aqua, lime, orange, sky, grape or leaf | `#12304a` with a white halo, Segoe UI Variable 15/22 | Vista-era gloss: a curved shine across the top, a bright rim, water bubbles, and each tint's own motif (wave, lime slice, orange slice, horizon and sparkle, grapes, leaf). No Windows logo: that's Microsoft's mark. |

Ruled styles size their rules from the line height, so text sits on the lines at every text size.

## The one thing you remember

The style picker shows the real papers, not swatches of colour. It is a 4×4 grid: sixteen styles.
