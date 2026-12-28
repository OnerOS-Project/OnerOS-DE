# Look of Applications

Programs that use GTK 3, GTK 4, libadwaita, Qt 5 or Qt 6, and xterm, get the dark colours, the font and the accent of the shell. This describes what is implemented, on X11 only.

## How it works

`oneros-panel` generates the files when it starts and when the accent changes, in `~/.cache/oneros/toolkit`. `oneros-session` adds that directory to `XDG_DATA_DIRS` and `XDG_CONFIG_DIRS`, after all others, so files of the user or the system win. The rules are in `oneros-core/src/toolkit.rs`.

| Toolkit | How it learns the look | A new accent applies |
|---|---|---|
| GTK 3, GTK 4 | Theme `OnerOS-RRGGBB`, named through XSETTINGS by the panel | At once |
| libadwaita | `~/.config/gtk-4.0/gtk.css` | After a restart of the program |
| xterm | X resources in the file named by `XENVIRONMENT` | In new windows |
| Qt 5, Qt 6 | `kdeglobals`, read by the theme `kde` that is built into Qt | After a restart of the program |

- libadwaita reads colours from nowhere else. The file is only written if there is none, begins with a line that marks it as ours, and is removed when the session ends. After a crash of the session manager it stays and would show in other desktops until the next OnerOS session ends.
- `QT_QPA_PLATFORMTHEME` is left alone if the user has set it. Otherwise `KDE_SESSION_VERSION` is set too, because Qt asks for it.
- xterm gets a dark background, and the accent for the cursor, the selection and blue, which shells use for folders. This is left out if `XENVIRONMENT` is set, or if `~/.Xresources` or `~/.Xdefaults` mentions xterm. The session manager writes the file before it starts anything, so the first terminal has the colours too.
- If another program already provides XSETTINGS, the panel leaves it to that.
- Without a session, `oneros-panel` changes nothing.

## Text

- Applications get the font of the shell in 10.5 points, which is 14 pixels at 96 dots per inch. GTK 3 moves each letter to a whole pixel, and a size between two pixels, such as 10 points, squeezes the letters.
- XSETTINGS also asks for smooth text with slight hinting and without coloured edges (`Xft/*`).
- A program that asks for "Sans" gets what fontconfig names, not the font of the shell. The development shell maps it, and the fonts of GNOME that are missing there, to Roboto. A distribution has to do the same.

## Icons

- GTK, Qt and the shell use the icon theme that the user chose for GTK (`gtk-icon-theme-name` in `~/.config/gtk-3.0/settings.ini`), otherwise Papirus-Dark if it is installed. GTK learns its name through XSETTINGS, Qt through `kdeglobals`.
- Without Papirus, GTK uses its own icons and Qt asks for Breeze.
- Papirus consists of SVG files. GTK 3 draws them only with the `gdk-pixbuf` module of `librsvg`; without it, it shows its own icons.
- The development shell brings Papirus (about 250 MB, licence GPL-3.0), and `make run` uses it; it is not part of OnerOS DE.

## Shape

- Controls have a corner radius of 8, menu entries 6, menus 8 to 10, like the shell. The buttons of title bars drawn by GTK have the size of ours.
- Windows of GTK that draw their own title bar get the accent line and the smooth corners from the window manager, see [WINDOW-MANAGER.md](WINDOW-MANAGER.md). The theme removes the edge that GTK would draw itself.
- Qt gets its shape from a style plugin. Round controls need Breeze, built for the Qt version of the application or an older one and found through `QT_PLUGIN_PATH`. Without it, Qt uses its built-in Fusion, which has our colours but nearly square controls. The development shell brings Breeze for Qt 6 (about 280 MB with what it needs, licences GPL and LGPL), and `make run` uses it; it is not part of OnerOS DE. A style of our own would have to be written in C++, which the project excludes.

## Limits

- Other terminals keep the colours of their own profiles.
- Programs with their own look, such as Audacity 4, OBS or Electron applications, do not follow.
- There is only a dark look. A new icon theme applies when the panel starts.
- Seen with GTK 3 (widget factory), libadwaita (GNOME Calculator) and Qt 6 (Designer, with Fusion and with Breeze 6.7). Not tried: Qt 5, and GTK 4 without libadwaita.
- Check marks in GTK 3 tables can keep the old accent until they are drawn again.

## Default applications

The rules are in `oneros-core/src/mime.rs` and follow the freedesktop.org specifications: the kind of a file comes from its name (`globs2`), and from its first bytes only to tell text from other data; the application comes from `mimeapps.list` and the `MimeType` lines of the installed applications.

- "Aplikacje domyślne" in the settings offers the applications that can open web pages, e-mail, folders, text, pictures, music, films, PDF and archives, and the terminals.
- Choices are written to `~/.config/oneros-mimeapps.list`. `xdg-open`, GTK and Qt read that file before `mimeapps.list` when `XDG_CURRENT_DESKTOP` is `OnerOS`, which `oneros-session` sets. Choices made for other desktops stay as they are.
- The terminal is the first line of `~/.config/xdg-terminals.list`.
- At its start `oneros-session` writes `.desktop` files for our applications to `~/.cache/oneros/toolkit`, and makes our file manager the one for folders. That comes after the user's lists and before those of the system.

Tried in a nested session with two small programs in place of applications: the menu of the file manager, a double click, the settings page, `xdg-mime query default` and `xdg-open`. GTK and Qt applications that open files themselves were not tried.
