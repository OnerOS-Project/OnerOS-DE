# Wallpapers

Six wallpapers are in `assets/wallpapers/`. `oneros-wallpaper` shows them on X11; the [settings](PANEL-AND-DOCK.md) change them. Own pictures and colours cannot be chosen there yet.

The default is `lake-sunset`, and `graphite` in the Legacy profile (D-021).

## Supplied pictures

| File | Name in the interface | Brightness |
|---|---|---|
| `lake-sunset.svg` | Zachód nad jeziorem | Medium |
| `aurora.svg` | Zorza | Dark |
| `misty-forest.svg` | Mglisty las | Light |
| `dunes.svg` | Wydmy | Medium |
| `hills.svg` | Wzgórza | Dark |
| `graphite.svg` | Grafit | Dark, one colour |

They were drawn for this project, not taken from another source, and follow the project's licence once that is chosen. They are drawn as SVG at 1920 by 1200. The desktop uses the PNG files next to them, 960 and 1920 pixels wide, about 1.3 MB in all, and thumbnails that are built into the panel; `make wallpapers` renders them again after a change. `graphite` needs no file. Pictures from elsewhere need a licence that allows redistribution.

## Changing the wallpaper

In the settings, on the pages for appearance and wallpaper: a grid of thumbnails with names, the main accent, the style (Opaque or Glass, D-019) with the amount of Glass, the fit and a button to choose an own picture.

- A click applies the choice at once; there is no separate Apply button.
- The chosen item has an accent border, a check mark and bold text.
- Tab moves between groups, arrow keys within one.
- Fit: *Fill* crops the picture, *Fit* shows all of it on a plain background.
- If a picture cannot be read, the desktop falls back to one colour and says so in the settings.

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

## Implemented: `oneros-wallpaper`

`oneros-wallpaper [--appearance FILE] [--directory DIR]` reads the same settings as the panel, by default from `~/.config/oneros/appearance.conf`:

    wallpaper = lake-sunset
    fit = fill

`wallpaper` is the name of a supplied picture or the absolute path of a PNG file; `fit` is `fill` or `fit`. The program takes the smallest supplied size that covers a monitor, fits the picture to each monitor, and does it again when they change. If a picture cannot be read, it shows one colour and logs why. JPEG is not supported, nor is a different picture on each monitor.

It is a process of its own because decoding needs memory that this process can give back, and because a crash in a picture decoder must not take the panel along. It then sleeps until the resolution changes.

### Interface for glass

There is no compositing manager on X11 (D-016), so a surface cannot see through itself. `oneros-wallpaper` keeps the sharp picture in `_XROOTPMAP_ID`, as usual on X11, and a blurred one at a quarter of the width and height. The root window property `_ONEROS_WALLPAPER` holds six 32-bit numbers:

| Position | Meaning |
|---|---|
| 0 | Version, now 1. Readers ignore other versions. |
| 1 | Colour `0xRRGGBB` for where there is no picture |
| 2 | Blurred pixmap, or 0 |
| 3, 4 | Its width and height |
| 5 | Least opacity of glass in percent |

The least opacity comes from the brightest spot of the blurred picture, so that secondary text always reaches 4.5:1. Every change replaces the property. The pixmaps vanish if the program ends; readers must then use the colour.

## Cost

- The picture is drawn once at the size of the screen, and again only when the picture, fit or resolution changes. There are no animated wallpapers.
- At four bytes a pixel, a full-screen copy takes 1.8 MiB at 800 by 600 and 7.9 MiB at 1920 by 1080. This is calculated, not measured.
- A single colour needs no copy, which is why `graphite` suits the Legacy profile.
- Glass keeps one more copy, blurred, at a quarter of the width and height.
- Measured on x86_64, release build: the process keeps 0.6 MB (PSS) and did not wake up once in 20 seconds. The X server holds the pictures.

## Open points

- JPEG for own pictures, which needs another decoder.
- A different picture on each monitor.
