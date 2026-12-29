# Logo

The mark is the segno (𝄋), the sign that *dal segno* sends a player back to: an S, a slash and two
dots. The blue slash is the one accent.

## Construction

- Every curve is one circle, of radius 43 to the centre of the line: both halves of the S and the
  bowls of all the letters.
- Lines are 22 thick, the slash included. The S is one and a half times that, 33, and so are the
  dots across.
- Every cut and slant runs at 45°: the ends of the S, the slash, the tails, and the bar of the e.
- The slash is as long as the S is wide along that direction, so its ends line up with the corners
  of the S.
- Beside the name, the centre of the sign is level with the centre of the o.
- Gaps between letters hold the same area of white, not the same distance.

| | Ink | Slash |
| --- | --- | --- |
| Light | `#1b1d21` | `#1f5fbf` |
| Dark | `#e8eaed` | `#7fb0ff` |

These are `--fg` and `--accent` of the Web UI.

## Files

| File | Use |
| --- | --- |
| `logo.svg`, `logo-dark.svg` | The logo on a light and on a dark background, as in the README. |
| `../../web/src/lib/Logo.svelte` | The same drawing in the Web UI's header, in the theme's colours. |
| `../../web/public/favicon.svg` | The mark alone for 32 px and below: heavier slash, dots further out. It follows the browser's theme. |
| `favicon-tile.svg` | That mark on a dark tile. `favicon.ico` is made from it, at 16, 32 and 48 px, for browsers that take no SVG and so cannot follow the theme. |
| `app-icon.svg` | The mark on a full square, inside the zone a round mask keeps. `apple-touch-icon.png` (180 px), `icon-192.png` and `icon-512.png` are made from it. |

A change to a drawing goes into each file that repeats it, and the images in `web/public/` are then
rendered again at the sizes above.
