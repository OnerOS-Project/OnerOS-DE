# Development Workflow

## 1. Nested development session — P0

A developer must be able to run and test OnerOS DE inside a regular window without logging out of or replacing the host desktop session.

This is a P0 workflow requirement and must be considered from the beginning.

The nested session should allow testing of the desktop shell and background, compositor/window-management behavior to the extent supported by the nested backend, panel and dock, launcher and system surfaces, and test applications/window interactions.

It should support fast restart, accessible logs and isolation from host applications.

## 2. Possible implementation approaches

Depending on the chosen compositor and host capabilities:
- Nested Wayland backend.
- Nested X11 backend.
- Virtual or headless output for automated tests.
- Dedicated debug/development mode.

Do not assume one nested mode perfectly reproduces a real login session. Document differences and retain integration tests on real sessions when required.

## 3. Developer command

```sh
make run        # build, then open the desktop in a nested window
make test-run   # the same session headless, with a crash recovery test
```

`make run SOUND=1` also gives the nested session the sound server of your computer: programs in it can be heard, and its volume, outputs and mute are then those of your computer. Without it the volume there is only a preview. The keys for the volume reach it only in full screen, see below; before that they belong to your desktop.

`make run` starts `oneros-session` with `dev/session.conf` inside Xephyr. Logs appear in the terminal. Ctrl-C ends it with status 0. Closing the window also ends it, but after about 3 seconds and with status 1; see the known gaps in [SESSION.md](SESSION.md). Home, configuration, runtime directory and D-Bus are private to the run and deleted afterwards.

You see the wallpaper, panel, dock and start menu. The look is set in `dev/appearance.conf`: accent, Glass, wallpaper, window frames. What you choose in the settings lasts until the session ends; change the file to keep it. The start menu offers the applications of your system; they run inside the nested session, with an empty home directory that is deleted afterwards. To quit, right-click the desktop and choose "Quit", or log out from the start menu. Both end only the nested session. The nested session is X11 only.

The window never takes the keyboard and pointer away from your desktop: Xephyr runs with `-no-host-grab`, because its default does so on Ctrl+Shift. Some keys, such as Super and Alt+Tab, may be taken by your own desktop before they reach the window.

For all keys, turn on "Pełny ekran" in the settings of the nested session, on the page "Ekrany". The window then fills the monitor it is on, and every key goes to the nested session until you quit it, turn the switch off, or press Ctrl+Alt+Shift+F11, which works even when the nested desktop hangs. `oneros-nested` does this, a helper that `make run` starts on your desktop: it makes the window full screen, holds the keyboard with an X11 grab, and passes each key on through XTEST. If it ends for any reason, the X server gives the keyboard back. It asks for nothing else, and the switch is not there without it, so real sessions and tests never see it. Tried with our own window manager as the outer desktop; under a Wayland desktop the grab depends on what Xwayland is allowed to do and was not tried. The window can also be resized; the nested desktop follows.

## 4. Testing expectations

At minimum, test startup and clean shutdown, idle resource usage, window open/close/move/resize, focus and workspace changes, panel/dock restart, service disconnect and recovery, display changes and suspend/resume where supported, reduced-motion and effects-disabled modes, and nested session isolation.

## 5. Development safety

- Never terminate or manipulate the host desktop session as part of the normal development loop.
- Avoid tests that can close or disrupt host applications.
- Keep test configuration and runtime state separate from the user's real desktop configuration.
- Make destructive or host-level actions explicit and opt-in.
