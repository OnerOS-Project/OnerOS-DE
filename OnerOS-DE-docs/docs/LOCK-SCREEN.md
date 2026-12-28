# Lock Screen

`oneros-lock` is a program of its own (D-031) that checks passwords through PAM with `nonstick` (D-032). It works on X11.

**Not done:** Wayland. **Not tried:** real sleep, several monitors, the actions on a real computer, and linking for other architectures than x86_64.

## Use

- **Super+L**, or "Zablokuj" in the start menu. `oneros-lock` can also be started by hand; it ends with status 0 once unlocked and 1 if it could not lock.
- **It needs `/etc/pam.d/oneros-lock`.** On NixOS: `security.pam.services.oneros-lock = {};`. Without the file it refuses to lock, because nobody could unlock.
- `--saver` starts the screensaver, which opens without a password. `--tell` writes `locked` to the standard output once nothing can be seen any more; whoever starts the lock before sleep waits for that.
- **In a nested session** the shell starts it with `--preview`: the password is `oneros`, shown on the screen, and actions do nothing. The program never decides this from its environment.

## What it does

| State | Shows | Goes on with |
|---|---|---|
| Locked | Wallpaper, large clock, date, a hint | Any key or a click |
| Password | Clock, user, password field, actions | Enter checks, Esc goes back |
| Wrong password | The same with a message, an icon and a red border | Typing |
| Screensaver | Black, with a dim clock that moves once a minute | Any key, a click or the pointer |

- **Keyboard layout:** a button without a border at the lower left opens a list beside it, in the style of the quick actions.
- **Another desktop environment:** off by default; "Zmiana środowiska na ekranie blokady" on the settings page "Blokada ekranu" (`lock-desktops = on`) adds a button at the lower right, beside the password. It opens a list of what is installed in `xsessions` and `wayland-sessions`. Choosing one asks "Zmienić środowisko na …?" and then once more "Na pewno zakończyć tę sesję?", each time with "Anuluj" chosen first; a double click does not answer both. A preview, as in a nested session, asks once. A running session cannot become another one, so after the right password this session ends, unsaved changes are lost, and the login screen offers the chosen desktop; there the password is needed once more. The card warns of the end. A wrong password changes nothing, and going back to the clock drops the choice.
- **Sleep, switch user, power off:** the icon grows in the centre, and a question follows, with "Anuluj" on the left and the name of the action on the right. Esc cancels.
- An action that the system does not offer is left out. Sleep and power off need `systemctl`, and switching the user needs LightDM (`dm-tool`). A preview shows all of them, without effect.
- Colours, accent, Glass and wallpaper come from `appearance.conf`. At 800 by 600 and without effects everything stays usable. Text and icons on the accent are dark (D-015).
- **Password field:** text can be selected and pasted, with the menu of all text fields, but not cut or copied. Something pasted cannot be made visible with the eye until the field has been emptied, because whoever stands before a locked screen could read the clipboard that way.
- After a minute without input, a typed password is dropped and the clock comes back; after another one, the screensaver.
- Nothing is animated while idle. The clock wakes once a minute.

## Construction on X11

One program with two lasting roles, each in its own process, and a short-lived one:

| Process | Does | Uses |
|---|---|---|
| Guard | Grabs keyboard and pointer, covers all monitors with one colour, keeps its window on top, passes input on, starts the other process again if it dies | `x11rb` only: no fonts, no pictures, no configuration |
| Face | Draws, takes the password | `oneros-draw`, `oneros-ui`, `oneros-x11` |
| Check | Asks PAM about one password, then ends | `nonstick` |

The guard starts the check and unlocks only if it ends with success. If the face crashes, the screen stays covered. XSecureLock uses the same separation for this reason.

- **The choice of a desktop** goes to the guard with each password, and only the guard acts on it, once the check has succeeded. It stores the choice through AccountsService (`busctl`, `SetXSession`, for the own user only), where LightDM and GDM look, then ends the session manager named by `--session`. If storing fails, nothing ends: the screen opens as usual and the log says why. SDDM and greetd do not read AccountsService. Tried: list, choice and hand-over in a preview, which stops there; the calls only against stand-ins. Not tried: a real change through a login screen.
- They talk over an inherited socket pair, not over X11, where other programs could take part (D-024). Each line is one message, with a limit on its length. The guard never waits for the face: one that stops reading is started again.
- A face that fails six times in a row is started again only by a key press.
- The guard owns the selection `_ONEROS_LOCK` as long as it lives. A second one ends at once, and the panel holds reminders back; they come within a minute after unlocking.
- PAM may block for seconds after a wrong password. The screen still reacts, because the check is a process of its own.
- The password is overwritten in our memory after each attempt and never logged. `nonstick` frees one copy without overwriting it; that copy goes when the check ends.
- **Inactivity:** the X server counts it (`IDLETIME` in the SYNC extension) and wakes the window manager once the time is over; nothing polls. The window manager then starts the guard, so until it is needed the lock screen uses no memory. The time is `lock-after` in minutes, 10 by default, `0` for never, and can be set in the settings under "Blokada ekranu". While the active window fills the screen, for example with a film, locking is put off and tried again every minute.

- **Screensaver:** "Testuj" in the settings starts it at once. It is the guard without the lock. A key, a click or a movement of more than 8 pixels ends it. If the screen is locked meanwhile, by the longer time, a shortcut or sleep, the second `oneros-lock` sends the first one a message; that one becomes a lock in place, so the desktop never shows in between, and there is no way back without a password. A property on the cover, `_ONEROS_LOCK`, tells which of the two it is. `saver-after` is in minutes, 5 by default and `0` for never; `saver` is `clock`, `black` or `programs`. The last one starts a random program made for XScreenSaver, if any is installed, in a window above the face, with `-root` and `XSCREENSAVER_WINDOW`. It gets no input. Programs that load pictures from the network are left out.
- **Sleep:** logind announces it over D-Bus (`PrepareForSleep`), and a delay inhibitor makes it wait, 5 seconds by default. A thread in `oneros-session` holds that delay, starts `oneros-lock --tell`, and lets go once it answers or after 4 seconds. It never ends the session, whatever the bus does. Sleep cannot be refused this way: if locking fails, for example because a menu holds the keyboard, the computer sleeps unlocked, the log says so, and it is tried again after waking. `lock-on-sleep = off` turns it off. A nested session does not listen to the computer's logind.

### PAM

| Crate | Release | Licence | Finding |
|---|---|---|---|
| **`nonstick`** | 0.1.2, March 2026 | MIT | **Chosen (D-032).** Safe interface; besides `libc` and `bitflags` it brings three small crates of its own; no C headers, `bindgen` or C++ |
| `pam-client2` | 0.5.6, November 2026 | MPL-2.0 | Second choice: maintained, but a weaker fit for the licences used so far |
| `pam-client` | 0.5.0, July 2022 | MPL-2.0 | No release since |
| `pam` | 0.8.0, November 2023 | MIT or Apache-2.0 | Depends on an alpha version of `pam-sys` |

Tried on 2026-12-28 on x86_64 with Linux-PAM 1.7.3 and a stand-in for the account, outside this repository:

- A right password with Polish letters was accepted. A wrong one, an empty one, a refused account and a missing service were all rejected.
- The delay after a wrong password arrives as PAM asks for it.
- Memory did not grow over 500 failed attempts, with 3.1 MB resident.
- `cargo check` passes for i686, ARM64 and ARMHF. These were not linked or run.

`make test-nixos` locks the screen of a virtual machine with NixOS and unlocks it through `pam_unix`: a wrong password is refused, the right one accepted. PAM then writes "setuid failed" to the system log; that is harmless and comes from every locker that runs as the user. Not tried: the rules of other distributions. `nonstick` is young and little used, so its use stays behind a small interface of ours.

The kind of error says little: a module may report a wrong password as a system error. The lock screen therefore treats everything but success as a refusal.

The distribution must install `/etc/pam.d/oneros-lock`; on NixOS that is `security.pam.services`. Without it PAM falls back to `other`, which usually refuses everyone. The program therefore checks for the file first and refuses to lock, with a message, rather than shut the user out.

### Limits of X11

- If the guard itself dies, the screen is open. It stays small for that reason. The session manager could end the session in that case; whether it should is open.
- A program that holds a grab, such as an open menu or a game, prevents locking. The guard tries again for a moment, then reports the failure. Before sleep there is no time for more than that, so this can leave the screen open; see above.
- Switching to a text console, or ending the X server by a key, passes the lock by if the system allows it.
- Only the first two keyboard layouts can be used, because the core protocol gives no reliable access to the others.
- Programs can still ask the server which keys are down.

## Wayland

The compositor does the guard's work through `ext-session-lock-v1`: it hides everything first, and the session must stay locked if the program dies. Smithay 0.7 has a module for it (`wayland::session_lock`), untried here. The face can be kept; drawing, texts and PAM do not depend on X11.

## Order of work

1. ~~Guard and face, tried in the nested session, including killing the face.~~ Done; `make test-run` checks it.
2. ~~PAM.~~ Done, also with an account in a virtual machine.
3. Lock from the start menu and by a shortcut: done. After inactivity: done.
4. ~~Keyboard layouts and actions.~~ Done; actions untried on a real computer.
5. ~~Locking before sleep, and the screensaver.~~ Done; tried with a stand-in for logind, not with real sleep.

A nested session locks only its own window, so consoles, sleep and closing the lid need a real session.

## Open points

- What happens if the guard dies.
- Switching users needs a display manager, and each does it differently.
- Default times for the screensaver and the lock.
- Turning monitors off (DPMS), and sleep after inactivity.
- Fingerprints and other PAM questions beyond a password.
