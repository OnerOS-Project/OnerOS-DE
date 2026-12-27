# Wallpapers

Six wallpapers are in `assets/wallpapers/`. **Nothing in the desktop shows them yet**; the behaviour below is a proposal.

## Supplied pictures

| File | Name in the interface | Brightness |
|---|---|---|
| `lake-sunset.svg` | Zachód nad jeziorem | Medium |
| `aurora.svg` | Zorza | Dark |
| `misty-forest.svg` | Mglisty las | Light |
| `dunes.svg` | Wydmy | Medium |
| `hills.svg` | Wzgórza | Dark |
| `graphite.svg` | Grafit | Dark, one colour |

They were drawn for this project, not taken from another source, and follow the project's licence once that is chosen. They are SVG at 1920 by 1200, so they can be drawn sharply at any size. Pictures from elsewhere need a licence that allows redistribution.

## Changing the wallpaper

In Settings, under Personalization: a grid of thumbnails with names, the main accent, the style (Opaque or Glass, D-019) with the amount of Glass, the fit and a button to choose an own picture.

- A click applies the choice at once; there is no separate Apply button.
- The chosen item has an accent border, a check mark and bold text.
- Tab moves between groups, arrow keys within one.
- Fit: *Fill* crops the picture, *Fit* shows all of it on a plain background.
- If a picture cannot be read, the desktop falls back to one colour and says so in Personalization.

## Main accent

| Name | Colour | Contrast with dark text |
|---|---|---|
| Zielony (default) | `#47b895` | 7.24:1 |
| Niebieski | `#60a5fa` | 6.98:1 |
| Fioletowy | `#a78bfa` | 6.52:1 |
| Różowy | `#f472b6` | 6.70:1 |
| Czerwony | `#f87171` | 6.42:1 |
| Bursztynowy | `#f59e0b` | 8.27:1 |

An own colour can be picked as well. Text on the accent is always `#181818`, so a colour that is too dark is lightened until it reaches 4.5:1, and the interface says so. The accent changes panel, dock, action center and window borders at once. It does not change the wallpaper.

The colours other than green are proposals. Red as an accent may be mistaken for a warning, so warnings must also carry an icon and text.

## Cost

- The picture is drawn once at the size of the screen, and again only when the picture, fit or resolution changes. There are no animated wallpapers.
- At four bytes a pixel, a full-screen copy takes 1.8 MiB at 800 by 600 and 7.9 MiB at 1920 by 1080. This is calculated, not measured.
- A single colour needs no copy, which is why `graphite` suits the Legacy profile.
- Glass keeps one more copy, blurred and at a quarter of the size.

## Open points

- The default. Proposal: `lake-sunset`, and `graphite` in the Legacy profile.
- Whether to draw SVG on the user's computer, which needs a library such as `resvg`, or to supply ready pictures in a few sizes. Own pictures need decoders for PNG and JPEG in either case.
- Which process draws the wallpaper.
- A different picture on each monitor.
