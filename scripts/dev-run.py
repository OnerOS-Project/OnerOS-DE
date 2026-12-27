#!/usr/bin/env python3
"""Run OnerOS DE in a nested X session, isolated from the host desktop.

Usage: dev-run.py           open a window; logs go to this terminal, Ctrl-C ends it
       dev-run.py --check   headless self-test: start, crash recovery, clean stop

Build first; `make run` and `make test-run` do that.
"""
import os
import pathlib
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


def self_test(proc, children):
    def terminal():
        return next((w for w in nested.t_status()["windows"]
                     if "terminal" in w["class"] and w["x"] > 0), None)

    def component(name):
        return next((int(p) for p in children()
                     if pathlib.Path(f"/proc/{p}/comm").read_text().strip() == name), None)

    def window_manager():
        return component("oneros-wm")

    def panel_space():
        shown = subprocess.run(["xprop", "-root", "_NET_WORKAREA"], env=nested.session.env,
                               capture_output=True, text=True).stdout
        return "= 0, 40, 1024, 728" in shown

    wait_for(panel_space)
    before = wait_for(terminal)
    print("PASS  the session starts a window manager, a panel and a terminal")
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

    proc.send_signal(signal.SIGTERM)
    if proc.wait(10) != 0 or children():
        sys.exit("FAIL  the session did not stop cleanly")
    print("PASS  the session stops cleanly")


def main():
    check = sys.argv[1:] == ["--check"]
    if sys.argv[1:] and not check:
        sys.exit(__doc__)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    if check:
        nested.t_start("headless", 1024, 768)
    else:
        nested.t_start("window", 1280, 800)
    try:
        proc = subprocess.Popen(SESSION, env=nested.session.env, stdin=subprocess.DEVNULL)

        def children():
            path = pathlib.Path(f"/proc/{proc.pid}/task/{proc.pid}/children")
            return path.read_text().split() if path.exists() else []
        if check:
            self_test(proc, children)
            return 0
        while True:
            try:
                return proc.wait()
            except KeyboardInterrupt:
                pass  # The session got the same Ctrl-C and is stopping.
    finally:
        nested.t_stop()


if __name__ == "__main__":
    sys.exit(main())
