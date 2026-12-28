#!/usr/bin/env python3
"""Run OnerOS DE in a nested X session, isolated from the host desktop.

Usage: dev-run.py           open a window; logs go to this terminal, Ctrl-C ends it
       dev-run.py --sound   the same, and let it use and change the sound of this computer
       dev-run.py --check   headless self-test: start, crash recovery, clean stop

Build first; `make run` and `make test-run` do that.
"""
import contextlib
import os
import pathlib
import pwd
import re
import shutil
import signal
import subprocess
import sys
import time

sys.dont_write_bytecode = True
ROOT = pathlib.Path(__file__).resolve().parent.parent
os.chdir(ROOT)
os.environ["CLAUDE_PROJECT_DIR"] = str(ROOT)
sys.path.insert(0, str(ROOT / ".claude/mcp/oneros-nested"))
import server as nested  # noqa: E402

SESSION = [str(ROOT / "target/debug/oneros-session"), "dev/session.conf"]


def wait_for(condition, seconds=10):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = condition()
        if value:
            return value
        time.sleep(0.05)
    sys.exit(f"FAIL  timed out waiting for {condition.__name__}")


def host_sound():
    """The sound server of the desktop around, which only `--sound` lets in."""
    own = pathlib.Path(os.environ.get("XDG_RUNTIME_DIR", "/nonexistent"), "pulse/native")
    server = os.environ.get("PULSE_SERVER") or f"unix:{own}"
    if server == f"unix:{own}" and not own.is_socket():
        sys.exit(f"there is no sound server at {own}")
    return {"PULSE_SERVER": server}


def self_test(proc, children, how):
    def terminal():
        # Not the title, which the shell in it changes.
        return next(([w[k] for k in ("id", "x", "y", "width", "height") if k in w]
                     for w in nested.t_status()["windows"]
                     if "terminal" in w["class"] and w["x"] > 0), None)

    def component(name):
        for p in children():
            # A child can end between the two steps.
            with contextlib.suppress(FileNotFoundError, ProcessLookupError):
                if pathlib.Path(f"/proc/{p}/comm").read_text().strip() == name:
                    return int(p)
        return None

    def window_manager():
        return component("oneros-wm")

    def panel_space():
        shown = subprocess.run(["xprop", "-root", "_NET_WORKAREA"], env=nested.session.env,
                               capture_output=True, text=True).stdout
        return "= 0, 40, 1024, 670" in shown

    wait_for(panel_space)
    before = wait_for(terminal)
    print("PASS  the session starts a window manager, a shell and a terminal")
    old = window_manager()
    os.kill(old, signal.SIGKILL)

    def new_window_manager():
        return window_manager() not in (None, old)
    wait_for(new_window_manager)
    time.sleep(0.5)

    def same_terminal():
        return terminal() == before
    wait_for(same_terminal)
    wait_for(panel_space)
    print("PASS  a killed window manager is restarted; the terminal stays in place")

    old_panel = component("oneros-panel")
    os.kill(old_panel, signal.SIGKILL)

    def new_panel():
        return component("oneros-panel") not in (None, old_panel)
    wait_for(new_panel)
    wait_for(panel_space)
    print("PASS  a killed panel is restarted")

    def notifications():
        name = "org.freedesktop.Notifications"
        answer = subprocess.run(["dbus-send", "--session", "--print-reply", f"--dest={name}",
                                 "/org/freedesktop/Notifications", f"{name}.GetServerInformation"],
                                env=nested.session.env, capture_output=True, text=True).stdout
        return "OnerOS" in answer
    wait_for(notifications)
    print("PASS  the new panel takes notifications")

    old_wallpaper = component("oneros-wallpape")  # The kernel keeps 15 characters.
    os.kill(old_wallpaper, signal.SIGKILL)

    def new_wallpaper():
        return component("oneros-wallpape") not in (None, old_wallpaper)
    wait_for(new_wallpaper)
    time.sleep(0.5)  # Its new picture closes an open menu.
    print("PASS  a killed wallpaper is restarted")

    def rescue():
        return component("oneros-rescue")
    wait_for(rescue)
    time.sleep(0.3)
    # Both hang, and may never answer again.
    hung = [window_manager(), component("oneros-panel")]
    for pid in hung:
        os.kill(pid, signal.SIGSTOP)
    nested.t_keyboard(keys="ctrl+alt+shift+end")

    def new_shell():
        now = [window_manager(), component("oneros-panel")]
        return None not in now and not set(now) & set(hung)
    wait_for(new_shell)
    time.sleep(0.5)
    wait_for(same_terminal)
    wait_for(panel_space)
    print("PASS  Ctrl+Alt+Shift+End replaces a shell that hangs; the terminal stays")

    def windows(name):
        return [w for w in nested.t_status()["windows"] if name in w["class"]]

    def dock():
        return next((w for w in windows("oneros-panel") if w["y"] > 600), None)

    def menu():
        return next((w for w in windows("oneros-panel") if w["height"] > 200), None)

    def menu_closed():
        return menu() is None

    def two_terminals():
        return len(windows("XTerm")) == 2
    def card():
        return next((w for w in windows("oneros-panel")
                     if (w["width"], w["height"]) == (240, 148)), None)

    def card_gone():
        return card() is None
    shown = wait_for(dock)
    nested.t_keyboard(keys="volumeup")
    place = wait_for(card)
    if (place["x"], place["y"]) != ((1024 - 240) // 2, (768 - 148) // 2):
        sys.exit(f"FAIL  the volume shows at {place}")
    wait_for(card_gone)
    print("PASS  a volume key shows a card in the middle of the screen, which goes by itself")
    launcher = (shown["x"] + 30, shown["y"] + 25)
    nested.t_pointer("click", *launcher)
    wait_for(menu)
    nested.t_pointer("click", 5, 400)
    wait_for(menu_closed)
    nested.t_pointer("click", *launcher)
    wait_for(menu)
    nested.t_keyboard(text="TERMIN\n")
    wait_for(menu_closed)
    wait_for(two_terminals)
    manager = window_manager()
    if not pathlib.Path(f"/proc/{manager}/task/{manager}/children").read_text():
        sys.exit("FAIL  the program does not belong to the window manager")
    print("PASS  the start menu opens, closes, and starts a program found by typing")

    if how == "start":
        lock_test(manager, launcher, lambda: wait_for(menu))

    nested.t_pointer("click", *launcher)
    place = wait_for(menu)
    right, bottom = place["x"] + place["width"], place["y"] + place["height"]
    if how == "start":
        # The account button, "Wyloguj" in its list, and the same as the answer.
        for x, y in ((72, 22), (60, 82), (50, 90)):
            nested.t_pointer("click", right - x, bottom - y)
    else:
        def desktop_menu():
            return next((w for w in windows("oneros-panel") if w["width"] == 250), None)
        # Also replaces the open start menu.
        nested.t_pointer("click", 60, 600, button=3)
        place = wait_for(desktop_menu)
        nested.t_pointer("click", place["x"] + 30, place["y"] + place["height"] - 20)
    if proc.wait(10) != 0 or children():
        sys.exit("FAIL  the session did not stop cleanly")
    print(f"PASS  quitting from the {how} menu stops the session cleanly")


def lock_test(manager, launcher, menu):
    """Lock from the start menu, and try to get past it."""
    def processes(parent):
        found = []
        for p in pathlib.Path(f"/proc/{parent}/task/{parent}/children").read_text().split():
            with contextlib.suppress(FileNotFoundError, ProcessLookupError):
                words = pathlib.Path(f"/proc/{p}/cmdline").read_text().split("\0")
                found.append((int(p), words))
        return found

    def guard():
        return next((p for p, words in processes(manager)
                     if words[0].endswith("oneros-lock")), None)

    def face():
        return next((p for p, words in processes(guard()) if "face" in words), None)

    def new_face():
        current = face()
        return current if current != old else None

    def unlocked():
        return guard() is None

    nested.t_pointer("click", *launcher)
    place = menu()
    right, bottom = place["x"] + place["width"], place["y"] + place["height"]
    # The account button, then the first row of its list.
    for x, y in ((72, 22), (60, 170)):
        nested.t_pointer("click", right - x, bottom - y)
    lock = wait_for(guard)
    old = wait_for(face)
    os.kill(old, signal.SIGKILL)
    wait_for(new_face)
    if guard() != lock:
        sys.exit("FAIL  the screen opened when the face of the lock died")
    nested.t_keyboard(text="wrong\n")
    time.sleep(1.5)
    if guard() != lock:
        sys.exit("FAIL  a wrong password opened the screen")
    # The password of a preview.
    nested.t_keyboard(text="oneros\n")
    wait_for(unlocked)
    print("PASS  the lock survives a crash of its face and a wrong password, then opens")


def main():
    check = sys.argv[1:] == ["--check"]
    sound = sys.argv[1:] == ["--sound"]
    if sys.argv[1:] and not check and not sound:
        sys.exit(__doc__)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    if check:
        # Once for each way to quit.
        return run("start") or run("desktop")
    return run(extra=host_sound() if sound else {})


def run(check=None, extra=None):
    if check:
        nested.t_start("headless", 1024, 768)
    else:
        nested.t_start("window", 1280, 800)
    tail = helper = None
    try:
        env = dict(nested.session.env) | (extra or {})
        # A copy, so that Personalization can change it without touching the original.
        settings = pathlib.Path(env["XDG_CONFIG_HOME"], "oneros")
        settings.mkdir()
        shutil.copy("dev/appearance.conf", settings)
        env["ONEROS_NESTED"] = "1"  # The desktop menu then offers to quit.
        # `nix develop` names a shell without line editing.
        env["SHELL"] = pwd.getpwuid(os.getuid()).pw_shell or "/bin/sh"
        if not check and "XDG_DATA_DIRS" in os.environ:
            # Offer the applications of the host. They run inside the nested
            # session, with its own empty home directory.
            env["XDG_DATA_DIRS"] = os.environ["XDG_DATA_DIRS"]
        if "ONEROS_QT_PLUGINS" in os.environ:
            env["QT_PLUGIN_PATH"] = os.environ["ONEROS_QT_PLUGINS"]
        if not check and "GDK_PIXBUF_MODULE_FILE" in os.environ:
            # NixOS: where GTK finds what draws SVG icons.
            env["GDK_PIXBUF_MODULE_FILE"] = os.environ["GDK_PIXBUF_MODULE_FILE"]
        if not check:
            # Runs on the host desktop: fills its screen when the settings of the
            # nested session ask for it, and passes the keys on meanwhile.
            helper = subprocess.Popen(
                [str(ROOT / "target/debug/oneros-nested"), f"oneros-nested-{nested.session.id}",
                 env["DISPLAY"], env["XAUTHORITY"]], stdin=subprocess.DEVNULL,
                start_new_session=True)
        logs = pathlib.Path(env["XDG_STATE_HOME"], "oneros", "log")
        proc = subprocess.Popen(SESSION[:1] + ["--log-dir", str(logs)] + SESSION[1:],
                                env=env, stdin=subprocess.DEVNULL)
        # The logs are files, so that the log viewer finds them. Show them here too.
        names = re.findall(r"^\[(.+)\]", pathlib.Path(SESSION[1]).read_text(), re.M)
        # Its own group: Ctrl-C must not end it before the last messages.
        tail = subprocess.Popen(["tail", "-q", "-n", "+1", "-F"]
                                + [str(logs / f"{name}.log") for name in names],
                                stderr=subprocess.DEVNULL, start_new_session=True)

        def children():
            path = pathlib.Path(f"/proc/{proc.pid}/task/{proc.pid}/children")
            return path.read_text().split() if path.exists() else []
        if check:
            self_test(proc, children, check)
            return 0
        while True:
            try:
                return proc.wait()
            except KeyboardInterrupt:
                pass  # The session got the same Ctrl-C and is stopping.
    finally:
        if helper:
            helper.terminate()  # The host gets its keyboard back at once.
            helper.wait()
        if tail:
            time.sleep(0.2)
            tail.terminate()
            tail.wait()
        nested.t_stop()


if __name__ == "__main__":
    sys.exit(main())
