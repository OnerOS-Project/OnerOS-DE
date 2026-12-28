# Applications

**Status:** first versions of `oneros-files` and `oneros-logs`, on X11. A task manager and a calculator are designed, not written.

Each is its own process and is started like any other program: from the start menu, where they are "Pliki" and "Dzienniki", or the dock. The panel offers them when they are installed beside it. They have no desktop entries yet, so other desktops do not list them.

An application implements `App` from `oneros-ui`: it takes input and draws, and knows no display server. `oneros-x11` does the rest: window, keys, double clicks, clipboard, changes of the look. Nothing runs while nothing happens.

## File manager: `oneros-files [FOLDER]`

- Tabs, places, disks, list or grid, sorting by a click on a column, details with the start of a text file. Below 940 pixels there are no details, and the buttons for cutting and so on are in the menu of the right button.
- Changes in the shown folder appear by themselves (inotify).
- Copying, moving and deleting run in a thread of their own, with progress and "Przerwij". Closing the window meanwhile takes a second click.
- **Nothing is overwritten.** A name that is taken gets a number: `list (2).txt`.
- **Links are links.** What they point to is not copied, moved or deleted.
- **Deleting means the trash**, the one other desktops use too (FreeDesktop.org Trash 1.0). On another disk it goes into the trash of that disk; if that is not possible, it fails and nothing is deleted. For good, things are deleted only from the trash, after a question.
- An interrupted copy leaves no half files. A move to another disk deletes the original only after the copy is complete.
- Files open with `xdg-open`.
- The clipboard exchanges files and text with other applications (`text/uri-list`, `x-special/gnome-copied-files`).

| Keys | |
|---|---|
| Typing, Ctrl+F | Filter the folder; Escape ends it |
| Enter, Backspace | Open; folder above |
| Alt+Left, Alt+Right, Alt+Up | Back, forward, up |
| Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+A | Copy, cut, paste, select all |
| F2, Delete, F5, Ctrl+N | Rename, trash, read again, new folder |
| Ctrl+L, Ctrl+H | Type a path, hidden files |
| Ctrl+T, Ctrl+W, Ctrl+1 to 9 | New tab, close tab, go to a tab |

**Missing:** drag and drop, thumbnails, "Recent", mounting disks, permissions, the trash of other disks in the list, network places. Copies do not keep the owner, extended attributes, or holes in sparse files.

## Log viewer: `oneros-logs`

- **System:** the journal of systemd through `journalctl`: everything, the kernel, the programs of the user. Filters for warnings and errors apply to the whole boot, not only to what is loaded. Without systemd, the usual files in `/var/log`, if they can be read. Also the log of the X server.
- **Desktop:** the files of `oneros-session --log-dir`, one for each component; programs started by the window manager write to its log. Without `--log-dir`, the entries of our components in the journal.
- This boot or session, or the one before. New entries appear while "Na bieżąco" is on.
- The newest 2000 entries are loaded, up to 5000 are kept. The search looks only through these.
- It asks for no rights. If the user may not read the system journal, the viewer says so; the group `systemd-journal` allows it.

Logs can hold private data. Ctrl+C copies one entry; nothing is sent anywhere.

## Measured

x86_64, debug builds under Xvfb at 1280 by 800, idle: file manager 13.7 MB (PSS), log viewer 14.0 MB plus `journalctl` or `tail` while it follows. No CPU time is used while idle, over 10 seconds in the file manager and 6 in the log viewer.
