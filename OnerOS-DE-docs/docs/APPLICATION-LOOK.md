# Look of Applications

Programs that use GTK 3, GTK 4, libadwaita, Qt 5 or Qt 6 get the dark colours, the font and the accent of the shell. This describes what is implemented, on X11 only.

## How it works

`oneros-panel` generates the files when it starts and when the accent changes, in `~/.cache/oneros/toolkit`. `oneros-session` adds that directory to `XDG_DATA_DIRS` and `XDG_CONFIG_DIRS`, after all others, so files of the user or the system win. The rules are in `oneros-core/src/toolkit.rs`.

| Toolkit | How it learns the look | A new accent applies |
|---|---|---|
| GTK 3, GTK 4 | Theme `OnerOS-RRGGBB`, named through XSETTINGS by the panel | At once |
| libadwaita | `~/.config/gtk-4.0/gtk.css` | After a restart of the program |
| Qt 5, Qt 6 | `kdeglobals`, read by the theme `kde` that is built into Qt | After a restart of the program |

- libadwaita reads colours from nowhere else. The file is only written if there is none, begins with a line that marks it as ours, and is removed when the session ends. After a crash of the session manager it stays and would show in other desktops until the next OnerOS session ends.
- `QT_QPA_PLATFORMTHEME` is left alone if the user has set it. Otherwise `KDE_SESSION_VERSION` is set too, because Qt asks for it.
- If another program already provides XSETTINGS, the panel leaves it to that.
- Without a session, `oneros-panel` changes nothing.

## Limits

- Programs with their own look, such as Audacity 4, OBS or Electron applications, do not follow.
- There is only a dark look, and icons are those of the toolkit.
- Seen with GTK 3 (widget factory), libadwaita (GNOME Calculator) and Qt 6 (Designer). Not tried: Qt 5, and GTK 4 without libadwaita.
- Check marks in GTK 3 tables can keep the old accent until they are drawn again.
