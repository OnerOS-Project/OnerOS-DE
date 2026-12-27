#!/usr/bin/env python3
"""Check the pass criteria of the prototypes in a nested headless session.

Usage: check.py x1|w1|p1|panel BINARY_DIR [SCREENSHOT_DIR]
Needs Xvfb, xterm, xprop, foot and Roboto, all in the project's Nix shell.
p1 and panel also need a debug build of oneros-wm, and wait for the next full minute.
"""
import base64
import pathlib
import re
import subprocess
import sys
import time

sys.dont_write_bytecode = True
ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / ".claude/mcp/oneros-nested"))
import server as nested  # noqa: E402

which, bindir = sys.argv[1], pathlib.Path(sys.argv[2]).resolve()
shots = pathlib.Path(sys.argv[3]) if len(sys.argv) > 3 else None
failures = 0


def check(name, ok, detail=""):
    global failures
    failures += not ok
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {detail}", flush=True)


def shot(name):
    if shots:
        data = nested.t_screenshot()[0]["data"]
        (shots / f"{which}-{name}.png").write_bytes(base64.b64decode(data))


def wait_for(condition, seconds=5):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = condition()
        if value:
            return value
        time.sleep(0.05)
    return condition()


def usage(pid, seconds):
    rows = nested.t_measure(seconds)
    row = next((p for p in rows["processes"] if p["pid"] == pid), None)
    return row, rows["cpu_resolution_percent"]


def report_idle(name, pid, seconds=10):
    row, resolution = usage(pid, seconds)
    check(name, bool(row) and row["cpu_percent"] <= resolution,
          f"cpu {row and row['cpu_percent']}% (resolution {resolution}%), "
          f"pss {row and row['pss_kib'] / 1024:.1f} MB")


def wakeups(pid, seconds=5):
    """Voluntary context switches: how often an idle process woke up."""
    def read():
        text = pathlib.Path(f"/proc/{pid}/status").read_text()
        return int(re.search(r"^voluntary_ctxt_switches:\s+(\d+)", text, re.M)[1])
    before = read()
    time.sleep(seconds)
    return read() - before


def typed(name):
    path = pathlib.Path(nested.session.dir) / "home" / name
    return wait_for(lambda: path.exists() and path.read_text())


def x1():
    wm = str(bindir / "x1-x11-wm")
    pid = nested.t_run([wm], name="wm1")["pid"]
    check("starts", "ready" in nested.t_logs("wm1"))
    second = nested.t_run([wm], name="rival", wait_ms=2000)
    check("refuses to run beside another window manager", second["exit_code"] == 1)

    for n, color in ((1, "#202040"), (2, "#204020")):
        nested.t_run(["xterm", "-name", f"term{n}", "-bg", color, "-fg", "white",
                      "-geometry", "50x12"], name=f"term{n}", wait_ms=800)

    def term(n):
        return next((w for w in nested.t_status()["windows"]
                     if f"term{n}" in w["class"]), None)

    def center(w):
        return {"x": w["x"] + w["width"] // 2, "y": w["y"] + w["height"] // 2}

    def root(prop):
        return subprocess.run(["xprop", "-root", prop], env=nested.session.env,
                              capture_output=True, text=True).stdout.strip()

    one, two = term(1), term(2)
    check("manages windows", bool(one and two) and (one["x"], one["y"]) != (0, 0))
    check("lists clients", root("_NET_CLIENT_LIST").count("0x") == 2)
    shot("two-windows")

    nested.t_pointer("click", one["x"] + 5, one["y"] + 60)
    wait_for(lambda: one["id"] in root("_NET_ACTIVE_WINDOW"))
    check("click focuses", one["id"] in root("_NET_ACTIVE_WINDOW"))
    nested.t_keyboard("echo focused > $HOME/focus\n")
    check("focused window gets keys", typed("focus") == "focused\n")

    # Title bar is 24 px high and the border is 4 px wide.
    nested.t_pointer("drag", one["x"] + 40, one["y"] - 12, one["x"] + 340, one["y"] + 188)
    time.sleep(0.3)
    moved = term(1)
    check("title bar drag moves", (moved["x"] - one["x"], moved["y"] - one["y"]) == (300, 200),
          f"{one['x'], one['y']} -> {moved['x'], moved['y']}")
    corner = (moved["x"] + moved["width"] + 1, moved["y"] + moved["height"] + 1)
    nested.t_pointer("drag", *corner, corner[0] + 90, corner[1] + 60)
    time.sleep(0.3)
    sized = term(1)
    check("corner drag resizes", (sized["width"] - moved["width"],
                                  sized["height"] - moved["height"]) == (90, 60))
    shot("moved")
    report_idle("idle", pid)
    count = wakeups(pid)
    check("idle wakeups", count == 0, f"{count} in 5 s")

    before = (term(1), term(2))
    nested.t_terminate("wm1", kill=True)
    time.sleep(0.5)
    alive = all(nested.session.apps[f"term{n}"].poll() is None for n in (1, 2))
    check("applications survive SIGKILL of the window manager", alive)
    nested.t_run([wm], name="wm2", wait_ms=1000)
    check("restarted manager adopts both", "adopted 2" in nested.t_logs("wm2"))
    after = (term(1), term(2))
    keys = ("id", "x", "y", "width", "height")
    check("same windows, position and size",
          all(a and b and [a[k] for k in keys] == [b[k] for k in keys]
              for a, b in zip(before, after)))
    nested.t_pointer("click", **center(after[0]))
    nested.t_keyboard("echo back > $HOME/after\n")
    check("application still usable", typed("after") == "back\n")
    shot("after-restart")

    w = term(1)
    nested.t_pointer("click", w["x"] + w["width"] - 8, w["y"] - 12)
    check("close button closes", wait_for(
        lambda: nested.session.apps["term1"].poll() is not None and term(1) is None))
    check("manager still running", nested.session.apps["wm2"].poll() is None)


def w1():
    # No EGL vendor and no DRI: OpenGL cannot be used even by accident.
    no_gl = {"__EGL_VENDOR_LIBRARY_FILENAMES": "/dev/null", "LIBGL_DRIVERS_PATH": "/dev/null"}
    pid = nested.t_run([str(bindir / "w1-smithay-pixman")], name="w1", env=no_gl,
                       wait_ms=1000)["pid"]
    ready = re.search(r"ready on (\S+)", nested.t_logs("w1"))
    check("starts without EGL", bool(ready), nested.t_logs("w1")[-300:] if not ready else "")
    if not ready:
        return
    maps = pathlib.Path(f"/proc/{pid}/maps").read_text()
    check("no OpenGL library loaded", not re.search(r"lib(EGL|GL|GLES|gallium)", maps))
    empty, _ = usage(pid, 1)
    blank = nested.t_screenshot()[0]["data"]

    client = {**no_gl, "WAYLAND_DISPLAY": ready[1]}
    nested.t_run(["foot"], name="foot", env=client, wait_ms=1500)
    check("foot runs", nested.session.apps["foot"].poll() is None)
    check("foot is visible", nested.t_screenshot()[0]["data"] != blank)
    nested.t_pointer("click", 200, 200)
    nested.t_keyboard("echo 'Hi_THERE aabb 100' > $HOME/typed; seq 1 400\n")
    check("keyboard input arrives intact", typed("typed") == "Hi_THERE aabb 100\n")
    # Held for 1 s: once at once, then 25 per second after 400 ms, so about 16.
    nested.t_keyboard("echo ")
    x = nested.session.x
    code = x.key_for(ord("z"))[0]
    x.fake(2, code)
    x.sync()
    time.sleep(1)
    x.fake(3, code)
    x.sync()
    nested.t_keyboard(" > $HOME/held\n")
    held = (typed("held") or "").strip()
    check("held key repeats once per step", set(held) == {"z"} and 10 <= len(held) <= 20,
          f"{len(held)} characters")
    time.sleep(0.5)
    shot("foot")

    # foot's cursor does not blink by default, so nothing should move now.
    report_idle("idle with a client", pid)
    count = wakeups(pid)
    check("idle wakeups", count == 0, f"{count} in 5 s")
    print(f"INFO  memory without clients: {empty['pss_kib'] / 1024:.1f} MB")

    nested.t_run(["foot", "sh", "-c", "while :; do seq 1 200; done"], name="busy",
                 env=client, wait_ms=1000)
    row, _ = usage(pid, 5)
    print(f"INFO  constant scrolling: cpu {row['cpu_percent']}%, "
          f"pss {row['pss_kib'] / 1024:.1f} MB")
    shot("two-clients")
    nested.t_terminate("busy", kill=True)
    time.sleep(0.5)
    check("survives a killed client", nested.session.apps["w1"].poll() is None)
    count = wakeups(pid)
    check("goes idle again", count == 0, f"{count} wakeups in 5 s")
    nested.t_keyboard("echo again > $HOME/again\n")
    check("focus returns to the remaining client", typed("again") == "again\n")


def panel():
    p1("oneros-panel", "oneros-panel", height=670)  # The dock needs 58.


def p1(program="p1-panel", prefix="p1", height=728):
    def root(prop):
        return subprocess.run(["xprop", "-root", prop], env=nested.session.env,
                              capture_output=True, text=True).stdout.strip()

    def pixels():
        return nested.t_screenshot()[0]["data"]

    nested.t_run([str(ROOT / "target/debug/oneros-wm")], name="wm")
    # Started right after a full minute, so that the clock leaves time to test.
    if time.time() % 60 > 40:
        time.sleep(60 - time.time() % 60)
    panel = str(bindir / program)
    started = time.monotonic()
    pid = nested.t_run([panel], name="p1", wait_ms=0)["pid"]
    ready = wait_for(lambda: re.search(prefix + r": ready.*", nested.t_logs("p1")))
    check("starts", bool(ready), ready[0] if ready else nested.t_logs("p1"))
    print(f"INFO  start until ready: at most {(time.monotonic() - started) * 1000:.0f} ms")
    check("uses Roboto", "font Roboto" in ready[0])
    maps = pathlib.Path(f"/proc/{pid}/maps").read_text()
    check("no OpenGL library loaded", not re.search(r"lib(EGL|GL|GLES|gallium)", maps))
    check("reserves its height", wait_for(lambda: f"0, 40, 1024, {height}" in root("_NET_WORKAREA")))

    empty = pixels()
    nested.t_run(["xterm"], name="term", wait_ms=800)
    nested.t_pointer("click", 8 + 28 + 14, 20)
    check("a click switches the workspace",
          bool(wait_for(lambda: root("_NET_CURRENT_DESKTOP").endswith("= 1"))))
    time.sleep(0.3)
    check("the panel shows it", pixels() != empty)
    shot("workspace-2")
    nested.t_pointer("click", 8 + 14, 20)
    check("and back", bool(wait_for(lambda: root("_NET_CURRENT_DESKTOP").endswith("= 0"))))
    time.sleep(0.3)
    shot("panel")

    before = pixels()
    row, _ = usage(pid, 1)
    print(f"INFO  memory: pss {row['pss_kib'] / 1024:.1f} MB")
    rest = 60 - time.time() % 60
    if rest > 3:
        count = wakeups(pid, min(5, rest - 2))
        check("no wakeups within a minute", count == 0, f"{count}")
    count = wakeups(pid, 60 - time.time() % 60 + 1)
    check("one wakeup when the minute changes", count == 1, f"{count}")
    check("the clock changed", pixels() != before)
    nested.t_terminate("term", kill=True)
    check("panel still running", nested.session.apps["p1"].poll() is None)


nested.t_start("headless", 1024, 768)
try:
    {"x1": x1, "w1": w1, "p1": p1, "panel": panel}[which]()
finally:
    for app in list(nested.session.apps):
        if app in ("w1", "wm1", "wm2", "p1"):
            log = nested.t_logs(app, 8)
            print(f"--- {app} log\n{log}")
    print(nested.t_stop())
sys.exit(bool(failures))
