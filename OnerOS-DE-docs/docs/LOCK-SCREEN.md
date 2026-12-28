# Lock Screen

Design specification. **Nothing of this is implemented.** That it is a program of our own, X11 first, with PAM and the accepted design, is agreed (D-031). The construction is a proposal.

## What it does

| State | Shows | Goes on with |
|---|---|---|
| Locked | Wallpaper, large clock, date, a hint | Any key or a click |
| Password | Clock, user, password field, actions | Enter checks, Esc goes back |
| Wrong password | The same with a message, an icon and a red border | Typing |
| Screensaver | Black, with a dim clock that moves once a minute | Any key or a click |

- **Keyboard layout:** a button without a border at the lower left opens a list beside it, in the style of the quick actions.
- **Sleep, switch user, power off:** the icon grows in the centre, and a question follows, with "Anuluj" on the left and the name of the action on the right. Esc cancels.
- An action that the system does not offer is left out. A running session window (nested) never offers them.
- Colours, accent, Glass and wallpaper come from `appearance.conf`. At 800 by 600 and without effects everything stays usable. Text and icons on the accent are dark (D-015).
- Nothing is animated while idle. The clock wakes once a minute.

## Construction on X11

One program with two roles, each in its own process:

| Process | Does | Uses |
|---|---|---|
| Guard | Grabs keyboard and pointer, covers all monitors with one colour, keeps its window on top, passes input on, starts the other process again if it dies | `x11rb` only: no fonts, no pictures, no configuration |
| Face | Draws, holds the password, asks PAM | `oneros-draw`, `oneros-x11`, `nonstick` |

Only a message from the face that PAM has accepted the password makes the guard unlock. If the face crashes, the screen stays covered. XSecureLock uses the same separation for this reason.

- The two talk over an inherited socket pair, not over X11, where other programs could take part (D-024).
- PAM may block for seconds after a wrong password. It runs beside the drawing, so that the screen still reacts.
- The password is overwritten in memory after each attempt and never logged.
- **Idle:** the X server reports inactivity through the MIT-SCREEN-SAVER extension, without polling. The window manager, which always runs, would listen and start the guard. Until it is needed, the lock screen uses no memory.

### PAM

| Crate | Release | Licence | Finding |
|---|---|---|---|
| **`nonstick`** | 0.1.2, March 2026 | MIT | Proposed. Safe interface; besides `libc` and `bitflags` it brings three small crates of its own; no C headers, `bindgen` or C++ |
| `pam-client2` | 0.5.6, November 2026 | MPL-2.0 | Second choice: maintained, but a weaker fit for the licences used so far |
| `pam-client` | 0.5.0, July 2022 | MPL-2.0 | No release since |
| `pam` | 0.8.0, November 2023 | MIT or Apache-2.0 | Depends on an alpha version of `pam-sys` |

`nonstick` passes `cargo check` for x86_64 and i686 with our toolchain. Not tried: ARM64, ARMHF, linking, a real login. It is young and little used, so its use stays behind a small interface of ours.

The distribution must install `/etc/pam.d/oneros-lock`; on NixOS that is `security.pam.services`. Without it PAM falls back to `other`, which usually refuses everyone. The program therefore checks for the file first and refuses to lock, with a message, rather than shut the user out.

### Limits of X11

- If the guard itself dies, the screen is open. It stays small for that reason. The session manager could end the session in that case; whether it should is open.
- A program that holds a grab, such as an open menu or a game, prevents locking. The guard tries again for a moment, then reports the failure. Sleep must not start as if the screen were locked.
- Switching to a text console, or ending the X server by a key, passes the lock by if the system allows it.
- Programs can still ask the server which keys are down.

## Wayland

The compositor does the guard's work through `ext-session-lock-v1`: it hides everything first, and the session must stay locked if the program dies. Smithay 0.7 has a module for it (`wayland::session_lock`), untried here. The face can be kept; drawing, texts and PAM do not depend on X11.

## Order of work

1. Guard and face with a password from a test program instead of PAM, tried in the nested session, including killing the face.
2. PAM, tried on a real account.
3. Lock from the start menu and by a shortcut, then after inactivity.
4. Keyboard layouts and actions.
5. Locking before sleep, once the source of that event is decided.

A nested session locks only its own window, so consoles, sleep and closing the lid need a real session.

## Open points

- How to learn of coming sleep; see [DECISIONS.md](DECISIONS.md).
- What happens if the guard dies.
- Switching users needs a display manager, and each does it differently.
- Default times for the screensaver and the lock.
- Fingerprints and other PAM questions beyond a password.
