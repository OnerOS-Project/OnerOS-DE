# Applications

**Status:** first versions of `oneros-files`, `oneros-logs` and `oneros-tasks`, on X11. A calculator is designed, not written.

Each is its own process and is started like any other program: from the start menu, where they are "Pliki", "Dzienniki" and "Menedżer zadań", or the dock. The panel offers them when they are installed beside it. They have no desktop entries yet, so other desktops do not list them.

An application implements `App` from `oneros-ui`: it takes input and draws, and knows no display server. `oneros-x11` does the rest: window, keys, double clicks, clipboard, changes of the look. Nothing runs while nothing happens.

**Glass:** with this style all our windows, also settings and calendar, show the blurred wallpaper below them. Nothing composites, so windows behind are not seen, and a moved window gets its new background once it has rested for 0.12 s. An idle window costs nothing more. Glass of windows is tinted a little more than that of the panel, which keeps secondary text at a contrast of 4.5 on every wallpaper. Title bars are not glass.

**Text fields** work the same in all our applications, in the start menu, Finder, settings, calendar and in the questions for a name: a click sets the cursor, dragging, Shift or a double click selects. The right button, or the main one held for 0.55 s, opens a menu: "Wytnij", "Kopiuj", "Wklej", "Zaznacz wszystko". Ctrl+X, Ctrl+C, Ctrl+V and Ctrl+A do the same. In lists with a filter, Ctrl+A and Delete are for the text while typing and for the list after an arrow key or a click there; in the task manager as soon as a process is chosen. The fields for passwords, on the lock screen and in `oneros-agent`, have the same selection and menu, but "Wytnij" and "Kopiuj" are always muted: a password can be pasted, not taken out. Dots do not show where words end, so Ctrl with an arrow goes to the end. The password never moves in memory and is overwritten afterwards; the clipboard itself keeps what was copied there. The common part is `Fields` in `oneros-ui`.

## File manager: `oneros-files [FOLDER]`

- **Six layouts:** list, details (kind, rights, owner), compact, grid, tiles, large icons. They are offered below their button when the pointer rests on it for a quarter of a second, or after a click.
- **Pinned folders** have a part of their own in the side bar: "Przypnij do paska" in the menu of a folder, or of free space for the folder that is shown.
- **Drives that are not mounted** are listed from what udev knows, with nothing running for it. A click mounts one with `udisksctl` (UDisks 2) and goes there; removable disks can be let go in their menu. Swap, EFI, recovery and hidden partitions are left out. Where the rules of the system want a password, [`oneros-agent`](SESSION.md#asking-for-a-password) asks for it; a nested session does not ask, and mounting fails with a message.
- Hidden files are paler in every layout, also their icons.
- Layout, hidden files, details and pinned folders are kept in `~/.config/oneros/files.conf`.
- Tabs, sorting by a click on a column, details with the start of a text file. Below 940 pixels there are no details, and the buttons for cutting and so on are in the menu of the right button.
- Changes in the shown folder appear by themselves (inotify).
- Copying, moving and deleting run in a thread of their own, with progress and "Przerwij". Closing the window meanwhile takes a second click.
- **Nothing is overwritten.** A name that is taken gets a number: `list (2).txt`.
- **Links are links.** What they point to is not copied, moved or deleted.
- **Deleting means the trash**, the one other desktops use too (FreeDesktop.org Trash 1.0). On another disk it goes into the trash of that disk; if that is not possible, it fails and nothing is deleted. Both the trash and deleting for good ask first; for good, things are deleted only from the trash, and there Enter means no.
- An interrupted copy leaves no half files. A move to another disk deletes the original only after the copy is complete.
- **Thumbnails** of JPEG, PNG, WebP and GIF pictures, in rows, tiles and details. Up to three threads load what is seen first, then the next page, and end when nothing is left. They are kept in `~/.cache/thumbnails`, where other desktops find them too (FreeDesktop.org Thumbnail Managing Standard). Photos are decoded at up to an eighth of their size and turned as the camera was held; PNG pictures are read row by row. Damaged pictures and those over 24 megapixels (400 for JPEG and PNG) keep their icon.
- Files open with the application chosen for their kind ([APPLICATION-LOOK.md](APPLICATION-LOOK.md#default-applications)), or with `xdg-open` if none is known. "Otwórz w innej aplikacji" in the menu of a file or folder lists the others with their icons; it is there only if there are others, and for several files only if they are of one kind.
- A click beside the names in the path makes it a field: arrows, Home, End and Ctrl+arrows move the cursor, Shift or dragging selects, a double click selects all, Ctrl+C, Ctrl+X and Ctrl+V work inside. The question for a name works the same; when renaming, the ending is not selected, but can be changed too.
- The clipboard exchanges files and text with other applications (`text/uri-list`, `x-special/gnome-copied-files`, `application/x-kde-cutselection`). Tried in both directions with Nemo and `xclip`, not with a KDE program. Pasted text goes into the field that is being typed into, otherwise into a new file. What was copied is gone once the window it came from is closed; texts over 200 kB are not taken over.

| Keys | |
|---|---|
| Typing, Ctrl+F | Filter the folder; Escape ends it |
| Enter, Backspace | Open; folder above |
| Alt+Left, Alt+Right, Alt+Up | Back, forward, up |
| Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+A | Copy, cut, paste, select all |
| F2, Delete, F5, Ctrl+N | Rename, trash, read again, new folder |
| Ctrl+L, Ctrl+H | Type another path, hidden files |
| Ctrl+T, Ctrl+W, Ctrl+1 to 9 | New tab, close tab, go to a tab |

**Missing:** drag and drop, thumbnails of SVG pictures, videos and documents, "Recent", encrypted disks, changing permissions, the trash of other disks in the list, network places. Copies do not keep the owner, extended attributes, or holes in sparse files.

## Log viewer: `oneros-logs`

- **System:** the journal of systemd through `journalctl`: everything, the kernel, the programs of the user. Filters for warnings and errors apply to the whole boot, not only to what is loaded. Without systemd, the usual files in `/var/log`, if they can be read. Also the log of the X server.
- **Desktop:** the files of `oneros-session --log-dir`, one for each component; programs started by the window manager write to its log. Without `--log-dir`, the entries of our components in the journal. A line without a time, as other programs write them, shows that of the line before.
- This boot or session, or the one before. New entries appear while "Na bieżąco" is on.
- The newest 2000 entries are loaded, up to 5000 are kept. The search looks only through these.
- It asks for no rights. If the user may not read the system journal, the viewer says so; the group `systemd-journal` allows it.

Logs can hold private data. Ctrl+C copies one entry; nothing is sent anywhere.

## Task manager: `oneros-tasks`

- The edges between columns can be dragged: one column gets what its neighbour loses, and the names have the rest. Over an edge the pointer turns into a double arrow. A double click on an edge brings all of them back. Widths are kept in `tasks.conf`, apart for the advanced view.
- **Aplikacje** are processes with a window, found through `_NET_WM_PID`. Their numbers include the processes they started. **Wszystkie procesy** and **Drzewo** show everything but the threads of the kernel. "Zaawansowane" adds state, nice, unit of systemd, the place in the kernel where a process waits, and priority.
- **Zasoby** has a chart of the last minute for processor, memory, disk and network. Only real disks and network devices count, so nothing is counted twice.
- "Procesor" is the share of all processors together. "Pamięć" is what only this process uses (resident minus shared). Disk use of other users' processes is unknown, shown as "–".
- **Zakończ** asks an application to close its windows, so it can still offer to save; a process without a window gets SIGTERM. **Wymuś** sends SIGKILL. Both ask first, and the start time is compared, so that a new process with the same number is never hit.
- **Locked** are processes of other users, and those the session needs: our own session, window manager, panel, wallpaper and lock, the X server, systemd and D-Bus. In a session inside a window, everything outside that session is locked, because it belongs to the host.
- It reads `/proc` every 2 seconds, or 1, 5 or 10 after a click on "Odświeżanie", and not at all while its window is minimized or on another workspace.

| Keys | |
|---|---|
| Typing | Filter by name or number; Escape ends it |
| Left, Right | Close, open a branch of the tree |
| Delete, Shift+Delete | End, force |
| Ctrl+C, F5 | Copy the number, read now |

## Measured

Thumbnails, x86_64, release build: a folder with 40 photos of 12 megapixels took 2.4 seconds of processor time in all, the first page was there 0.25 seconds after the start, and later starts took 0.05 seconds. The window then used 10 to 20 MB (PSS).

x86_64, debug builds under Xvfb at 1280 by 800, idle: file manager 13.7 MB (PSS), log viewer 14.0 MB plus `journalctl` or `tail` while it follows. No CPU time is used while idle, over 10 seconds in the file manager and 6 in the log viewer.

The task manager, x86_64, release build, open at 1280 by 800 with about 640 processes in the system: 0.9 % of one core over 30 seconds and 12.2 MB (PSS). It was 2.1 % before it read only what had changed and sent only the changed parts of its window. Behind another window, minimized or on another workspace it neither reads nor draws: no CPU time in 12 seconds.
