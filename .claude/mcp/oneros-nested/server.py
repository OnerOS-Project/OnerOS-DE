#!/usr/bin/env python3
"""oneros-nested: MCP server driving an isolated nested X session for OnerOS DE.

Standard library only. Speaks MCP over stdio and the X11 protocol directly, so
no xdotool/scrot/ImageMagick is needed.

Host safety: programs run against a private X server (Xvfb or Xephyr) with their
own HOME, XDG dirs and D-Bus address. Only processes carrying this session's
marker in their environment are ever signalled. This is separation of state, not
a security sandbox: programs still run as the current user.
"""
import atexit
import base64
import json
import os
import secrets
import select
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time
import zlib

PROJECT = os.path.realpath(os.environ.get("CLAUDE_PROJECT_DIR") or os.getcwd())
MARKER = "ONEROS_NESTED_ID"
KEEP_ENV = ("PATH", "LANG", "LC_ALL", "TERM", "USER", "LOGNAME", "SHELL", "TZ",
            "LD_LIBRARY_PATH", "LIBGL_DRIVERS_PATH", "XKB_CONFIG_ROOT",
            "FONTCONFIG_FILE", "FONTCONFIG_PATH", "LOCALE_ARCHIVE")


class ToolError(Exception):
    pass


# --------------------------------------------------------------- X11 client

class X11:
    """The small part of the X11 protocol needed to observe and drive a screen."""

    def __init__(self, display, cookie):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.settimeout(10)
        self.sock.connect(f"/tmp/.X11-unix/X{display}")
        name = b"MIT-MAGIC-COOKIE-1"
        self.sock.sendall(struct.pack("<BxHHHH2x", 0x6C, 11, 0, len(name), len(cookie))
                          + self._pad(name) + self._pad(cookie))
        head = self._recv(8)
        body = self._recv(struct.unpack_from("<H", head, 6)[0] * 4)
        if head[0] != 1:
            raise ToolError(f"X server refused the connection: {body[:head[1]]!r}")
        vendor_len = struct.unpack_from("<H", body, 16)[0]
        self.min_kc, self.max_kc = body[26], body[27]
        screen = 32 + (vendor_len + 3) // 4 * 4 + 8 * body[21]
        self.root = struct.unpack_from("<I", body, screen)[0]
        self.width, self.height = struct.unpack_from("<HH", body, screen + 20)
        self.atoms = {}
        ext = self._call(98, 0, struct.pack("<H2x", 5) + self._pad(b"XTEST"))
        if not ext[8]:
            raise ToolError("nested X server has no XTEST extension")
        self.xtest = ext[9]
        self.keymap = None

    @staticmethod
    def _pad(data):
        return data + b"\0" * (-len(data) % 4)

    def _recv(self, count):
        out = bytearray()
        while len(out) < count:
            chunk = self.sock.recv(min(count - len(out), 1 << 20))
            if not chunk:
                raise ToolError("nested X server closed the connection")
            out += chunk
        return bytes(out)

    def _send(self, opcode, data, body=b""):
        self.sock.sendall(struct.pack("<BBH", opcode, data, 1 + len(body) // 4) + body)

    def _reply(self):
        while True:
            head = self._recv(32)
            if head[0] == 0:
                raise ToolError(f"X11 error {head[1]} (request {head[10]})")
            if head[0] == 1:
                return head + self._recv(struct.unpack_from("<I", head, 4)[0] * 4)

    def _call(self, opcode, data, body=b""):
        self._send(opcode, data, body)
        return self._reply()

    def sync(self):
        self._call(43, 0)

    def geometry(self, win):
        r = self._call(14, 0, struct.pack("<I", win))
        return struct.unpack_from("<hhHH", r, 12)

    def screenshot(self):
        self.width, self.height = self.geometry(self.root)[2:]
        r = self._call(73, 2, struct.pack("<IhhHHI", self.root, 0, 0,
                                          self.width, self.height, 0xFFFFFFFF))
        px = r[32:]
        count = self.width * self.height
        if len(px) < count * 4:
            raise ToolError("unsupported pixel format; expected 32 bits per pixel")
        rgb = bytearray(count * 3)
        rgb[0::3], rgb[1::3], rgb[2::3] = (px[i:count * 4:4] for i in (2, 1, 0))
        row = self.width * 3
        raw = b"".join(b"\0" + rgb[y * row:(y + 1) * row] for y in range(self.height))

        def chunk(kind, data):
            return (struct.pack(">I", len(data)) + kind + data
                    + struct.pack(">I", zlib.crc32(kind + data)))
        return (b"\x89PNG\r\n\x1a\n"
                + chunk(b"IHDR", struct.pack(">IIBBBBB", self.width, self.height, 8, 2, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b""))

    def fake(self, kind, detail=0, x=0, y=0):
        self._send(self.xtest, 2, struct.pack("<BB2xII8xhh8x", kind, detail, 0,
                                              self.root if kind == 6 else 0, x, y))

    def move(self, x, y):
        self.fake(6, 0, x, y)

    def key_for(self, keysym):
        if self.keymap is None:
            r = self._call(101, 0, struct.pack("<BB2x", self.min_kc,
                                               self.max_kc - self.min_kc + 1))
            per = r[1]
            syms = struct.unpack_from(f"<{(len(r) - 32) // 4}I", r, 32)
            self.keymap = {}
            for level in range(min(per, 2)):
                for i in range(0, len(syms), per):
                    if syms[i + level]:
                        self.keymap.setdefault(syms[i + level],
                                               (self.min_kc + i // per, level == 1))
        if keysym not in self.keymap:
            raise ToolError(f"keysym {keysym:#x} is not on the nested keyboard layout")
        return self.keymap[keysym]

    def press(self, keysym, modifiers=()):
        code, shift = self.key_for(keysym)
        held = [self.key_for(m)[0] for m in modifiers]
        shift_code = self.key_for(0xFFE1)[0]
        if shift and shift_code not in held:
            held.append(shift_code)
        for c in held:
            self.fake(2, c)
        self.fake(2, code)
        self.fake(3, code)
        for c in reversed(held):
            self.fake(3, c)

    def atom(self, name):
        if name not in self.atoms:
            raw = name.encode()
            r = self._call(16, 0, struct.pack("<H2x", len(raw)) + self._pad(raw))
            self.atoms[name] = struct.unpack_from("<I", r, 8)[0]
        return self.atoms[name]

    def prop(self, win, name):
        r = self._call(20, 0, struct.pack("<IIIII", win, self.atom(name), 0, 0, 256))
        return r[32:32 + struct.unpack_from("<I", r, 16)[0] * (r[1] // 8)]

    def windows(self, limit=200):
        """Mapped windows that carry a title or class, bottom to top."""
        out = []

        def walk(win, depth):
            r = self._call(15, 0, struct.pack("<I", win))
            for child in struct.unpack_from(f"<{struct.unpack_from('<H', r, 16)[0]}I", r, 32):
                if len(out) >= limit:
                    return
                try:
                    if self._call(3, 0, struct.pack("<I", child))[26] != 2:
                        continue
                    title = self.prop(child, "_NET_WM_NAME") or self.prop(child, "WM_NAME")
                    cls = self.prop(child, "WM_CLASS")
                    if title or cls:
                        _, _, w, h = self.geometry(child)
                        t = self._call(40, 0, struct.pack("<IIhh", child, self.root, 0, 0))
                        x, y = struct.unpack_from("<hh", t, 12)
                        out.append({"id": hex(child), "title": title.decode("utf-8", "replace"),
                                    "class": [c.decode("utf-8", "replace")
                                              for c in cls.split(b"\0") if c],
                                    "x": x, "y": y, "width": w, "height": h})
                    if depth < 4:
                        walk(child, depth + 1)
                except ToolError as exc:
                    if not str(exc).startswith("X11 error"):  # window vanished mid-walk
                        raise
        walk(self.root, 0)
        return out


KEYS = {"return": 0xFF0D, "enter": 0xFF0D, "escape": 0xFF1B, "esc": 0xFF1B, "tab": 0xFF09,
        "backspace": 0xFF08, "delete": 0xFFFF, "space": 0x20, "home": 0xFF50, "left": 0xFF51,
        "up": 0xFF52, "right": 0xFF53, "down": 0xFF54, "pageup": 0xFF55, "pagedown": 0xFF56,
        "end": 0xFF57, "insert": 0xFF63, "menu": 0xFF67, "print": 0xFF61,
        "shift": 0xFFE1, "ctrl": 0xFFE3, "control": 0xFFE3, "alt": 0xFFE9, "super": 0xFFEB,
        "volumeup": 0x1008FF13, "volumedown": 0x1008FF11, "mute": 0x1008FF12,
        "brightnessup": 0x1008FF02, "brightnessdown": 0x1008FF03,
        **{f"f{n}": 0xFFBD + n for n in range(1, 13)}}


def keysym(name):
    if name.lower() in KEYS:
        return KEYS[name.lower()]
    if len(name) != 1:
        raise ToolError(f"unknown key {name!r}; known names: {', '.join(sorted(KEYS))}")
    cp = ord(name)
    return cp if cp < 0x100 else 0x1000000 + cp


# ------------------------------------------------------------------ session

class Session:
    def __init__(self, mode, width, height):
        binary = shutil.which("Xephyr" if mode == "window" else "Xvfb")
        if not binary:
            raise ToolError(f"{'Xephyr' if mode == 'window' else 'Xvfb'} is not on PATH")
        if mode == "window" and not os.environ.get("DISPLAY"):
            raise ToolError("window mode needs a host DISPLAY; use mode=headless")
        self.mode, self.id, self.apps = mode, secrets.token_hex(8), {}
        self.x = self.server = None
        self.dir = tempfile.mkdtemp(prefix="oneros-nested-")
        try:
            self._start(binary, width, height)
        except BaseException:
            self.stop()
            raise

    def _start(self, binary, width, height):
        for sub in ("home", "run", "config", "cache", "data", "state", "logs"):
            os.mkdir(f"{self.dir}/{sub}", 0o700)
        cookie = secrets.token_bytes(16)
        auth = f"{self.dir}/Xauthority"

        def field(data):
            return struct.pack(">H", len(data)) + data
        with open(auth, "wb") as f:  # FamilyWild, any display number
            f.write(b"\xff\xff" + field(b"") + field(b"")
                    + field(b"MIT-MAGIC-COOKIE-1") + field(cookie))

        self.env = {k: os.environ[k] for k in KEEP_ENV if k in os.environ}
        self.env.update({
            MARKER: self.id, "HOME": f"{self.dir}/home", "XAUTHORITY": auth,
            "XDG_RUNTIME_DIR": f"{self.dir}/run", "XDG_CONFIG_HOME": f"{self.dir}/config",
            "XDG_CACHE_HOME": f"{self.dir}/cache", "XDG_DATA_HOME": f"{self.dir}/data",
            "XDG_STATE_HOME": f"{self.dir}/state", "XDG_SESSION_TYPE": "x11",
            "XDG_CURRENT_DESKTOP": "OnerOS",
            # Never fall back to the host bus, even if no private bus starts.
            "DBUS_SESSION_BUS_ADDRESS": f"unix:path={self.dir}/run/bus"})

        # The server gets host env (Xephyr needs the host display) plus the marker.
        args = [binary, "-auth", auth, "-nolisten", "tcp", "-noreset"]
        if self.mode == "window":
            # By default Ctrl+Shift takes the keyboard and pointer away from the
            # whole host desktop until it is pressed again.
            # The name is how `oneros-nested` finds the window; the display follows
            # its size.
            args += ["-screen", f"{width}x{height}", "-title", "OnerOS DE (nested)",
                     "-name", f"oneros-nested-{self.id}", "-resizeable", "-no-host-grab"]
        else:
            args += ["-screen", "0", f"{width}x{height}x24"]
        rfd, wfd = os.pipe()
        try:
            with open(f"{self.dir}/logs/xserver.log", "wb") as log:
                self.server = subprocess.Popen(
                    args + ["-displayfd", str(wfd)], pass_fds=(wfd,), stdin=subprocess.DEVNULL,
                    stdout=log, stderr=log, start_new_session=True,
                    env={**os.environ, MARKER: self.id})
            os.close(wfd)
            wfd = -1
            number, deadline = b"", time.monotonic() + 15
            while not number.endswith(b"\n"):
                ready = select.select([rfd], [], [], max(0, deadline - time.monotonic()))[0]
                data = os.read(rfd, 32) if ready else b""
                if not data:
                    raise ToolError("nested X server did not start:\n" + self.log("xserver"))
                number += data
        finally:
            os.close(rfd)
            if wfd >= 0:
                os.close(wfd)
        self.display = int(number)
        self.env["DISPLAY"] = f":{self.display}"
        self.x = X11(self.display, cookie)
        if shutil.which("dbus-daemon"):
            self.spawn("dbus", ["dbus-daemon", "--session", "--nofork", "--nopidfile",
                                f"--address=unix:path={self.dir}/run/bus"], PROJECT)

    def spawn(self, name, argv, cwd, extra=None):
        with open(f"{self.dir}/logs/{name}.log", "ab") as log:
            try:
                proc = subprocess.Popen(argv, cwd=cwd, env={**self.env, **(extra or {})},
                                        stdin=subprocess.DEVNULL, stdout=log, stderr=log,
                                        start_new_session=True)
            except OSError as exc:
                raise ToolError(f"cannot start {argv[0]}: {exc}") from exc
        self.apps[name] = proc
        return proc

    def log(self, name, lines=60):
        try:
            with open(f"{self.dir}/logs/{name}.log", "rb") as f:
                f.seek(max(0, os.fstat(f.fileno()).st_size - 65536))
                return "\n".join(f.read().decode("utf-8", "replace").splitlines()[-lines:])
        except FileNotFoundError:
            raise ToolError(f"no log named {name!r}") from None

    def pids(self):
        """Every live process started inside this session, including detached ones."""
        want, found = f"{MARKER}={self.id}".encode(), []
        for entry in os.listdir("/proc"):
            if entry.isdigit():
                try:
                    with open(f"/proc/{entry}/environ", "rb") as f:
                        if want in f.read().split(b"\0"):
                            found.append(int(entry))
                except OSError:
                    pass
        return found

    def stop(self):
        if self.x:
            self.x.sock.close()
        for sig, wait in ((signal.SIGTERM, 3), (signal.SIGKILL, 2)):
            for pid in self.pids():
                try:
                    os.kill(pid, sig)
                except OSError:
                    pass
            deadline = time.monotonic() + wait
            while time.monotonic() < deadline:
                for proc in [self.server, *self.apps.values()]:
                    if proc:
                        proc.poll()
                if not self.pids():
                    break
                time.sleep(0.05)
        left = self.pids()
        shutil.rmtree(self.dir, ignore_errors=True)
        return left


session = None


def current():
    if session is None:
        raise ToolError("no nested session; call session_start first")
    if session.server.poll() is not None:
        raise ToolError(f"nested X server exited with {session.server.returncode}:\n"
                        + session.log("xserver") + "\nCall session_stop, then session_start.")
    return session


def cpu_ticks(pid):
    with open(f"/proc/{pid}/stat", "rb") as f:
        fields = f.read().rsplit(b")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


def pss_kib(pid):
    with open(f"/proc/{pid}/smaps_rollup") as f:
        return next(int(line.split()[1]) for line in f if line.startswith("Pss:"))


# -------------------------------------------------------------------- tools

def t_start(mode="headless", width=1024, height=768):
    global session
    if session:
        raise ToolError("a session is already running; call session_stop first")
    if mode not in ("headless", "window"):
        raise ToolError("mode must be headless or window")
    if not (160 <= width <= 7680 and 120 <= height <= 4320):
        raise ToolError("size out of range")
    session = Session(mode, width, height)
    return {"display": f":{session.display}", "mode": mode, "size": [width, height],
            "state_dir": session.dir}


def t_stop():
    global session
    if not session:
        return "no session was running"
    left, session = session.stop(), None
    return f"stopped, but these pids survived: {left}" if left else "stopped; state removed"


def t_status():
    if not session:
        return {"running": False}
    s = current()
    return {"running": True, "mode": s.mode, "display": f":{s.display}",
            "processes": {n: {"pid": p.pid, "exit_code": p.poll()} for n, p in s.apps.items()},
            "windows": s.x.windows()}


def t_run(argv, name=None, cwd=None, env=None, wait_ms=500):
    s = current()
    if not argv or not all(isinstance(a, str) for a in argv):
        raise ToolError("argv must be a non-empty list of strings")
    name = name or os.path.basename(argv[0])
    if not name.replace("-", "").replace("_", "").replace(".", "").isalnum():
        raise ToolError("name may contain only letters, digits, '-', '_' and '.'")
    if name == "xserver" or (name in s.apps and s.apps[name].poll() is None):
        raise ToolError(f"{name!r} is already in use; pick another name or terminate it")
    blocked = set(env or {}) & (set(s.env) - {"PATH", "LD_LIBRARY_PATH"})
    if blocked:
        raise ToolError(f"these variables keep the session isolated: {sorted(blocked)}")
    proc = s.spawn(name, argv, os.path.join(PROJECT, cwd or ""), env)
    try:
        proc.wait(min(max(wait_ms, 0), 60000) / 1000)
    except subprocess.TimeoutExpired:
        pass
    return {"name": name, "pid": proc.pid, "exit_code": proc.poll(), "log": s.log(name, 20)}


def t_terminate(name, kill=False):
    s = current()
    if name not in s.apps:
        raise ToolError(f"no process named {name!r}")
    proc = s.apps[name]
    if proc.poll() is None:
        proc.send_signal(signal.SIGKILL if kill else signal.SIGTERM)
        try:
            proc.wait(5)
        except subprocess.TimeoutExpired:
            raise ToolError(f"{name} ignored SIGTERM for 5 s; retry with kill=true") from None
    return {"name": name, "exit_code": proc.returncode}


def t_screenshot():
    return [{"type": "image", "mimeType": "image/png",
             "data": base64.b64encode(current().x.screenshot()).decode()}]


def t_pointer(action, x, y, to_x=None, to_y=None, button=1):
    c = current().x
    if action not in ("move", "click", "double_click", "drag"):
        raise ToolError("unknown action")
    if action == "drag" and (to_x is None or to_y is None):
        raise ToolError("drag needs to_x and to_y")
    c.move(x, y)
    if action == "drag":
        c.fake(4, button)
        for i in range(1, 11):
            c.move(x + (to_x - x) * i // 10, y + (to_y - y) * i // 10)
            c.sync()
            time.sleep(0.016)
        c.fake(5, button)
    elif action != "move":
        for _ in range(2 if action == "double_click" else 1):
            c.fake(4, button)
            c.fake(5, button)
    c.sync()
    return "ok"


def t_keyboard(text=None, keys=None):
    if (text is None) == (keys is None):
        raise ToolError("give either text or keys")
    c = current().x
    if text is not None:
        syms = [0xFF0D if ch == "\n" else 0xFF09 if ch == "\t" else keysym(ch) for ch in text]
        for sym in syms:  # check everything first, so text is never half typed
            c.key_for(sym)
        for sym in syms:
            c.press(sym)
    else:
        *mods, last = [keysym(k) for k in keys.split("+")]
        c.press(last, mods)
    c.sync()
    return "ok"


def t_logs(name, lines=60):
    return current().log(name, max(1, min(lines, 500))) or "(empty)"


def t_measure(seconds=5):
    s = current()
    seconds = max(1, min(seconds, 60))
    skip = {s.server.pid} | ({s.apps["dbus"].pid} if "dbus" in s.apps else set())

    def sample():
        out = {}
        for pid in s.pids():
            if pid not in skip:
                try:
                    out[pid] = cpu_ticks(pid)
                except OSError:
                    pass
        return out
    before, t0 = sample(), time.monotonic()
    time.sleep(seconds)
    after, elapsed = sample(), time.monotonic() - t0
    hz, rows = os.sysconf("SC_CLK_TCK"), []
    for pid, ticks in after.items():
        try:
            with open(f"/proc/{pid}/comm") as f:
                comm = f.read().strip()
            rows.append({"pid": pid, "name": comm, "pss_kib": pss_kib(pid), "cpu_percent":
                         round((ticks - before.get(pid, 0)) / hz / elapsed * 100, 2)})
        except (OSError, StopIteration):
            pass
    return {"seconds": round(elapsed, 2), "processes": rows,
            "total_pss_kib": sum(r["pss_kib"] for r in rows),
            "total_cpu_percent": round(sum(r["cpu_percent"] for r in rows), 2),
            "cpu_resolution_percent": round(100 / hz / elapsed, 2),
            "started_or_exited_during_sample": sorted(set(before) ^ set(after)),
            "note": "X server and private D-Bus excluded; 100% = one core"}


def spec(fn, description, props=None, required=(), read_only=False):
    return fn, {"name": fn.__name__, "description": description,
                "annotations": {"readOnlyHint": read_only, "openWorldHint": False},
                "inputSchema": {"type": "object", "properties": props or {},
                                "required": list(required), "additionalProperties": False}}


INT, STR = {"type": "integer"}, {"type": "string"}
TOOLS = {
    "session_start": spec(t_start, "Start an isolated nested X session with private HOME, XDG "
                          "dirs and D-Bus. headless (Xvfb) is invisible to the user; window "
                          "(Xephyr) opens a window on their desktop. One session at a time.",
                          {"mode": {"type": "string", "enum": ["headless", "window"]},
                           "width": INT, "height": INT}),
    "session_stop": spec(t_stop, "Stop the nested session, every process in it, and delete its "
                         "state and logs. Read any logs you need first."),
    "session_status": spec(t_status, "Processes with exit codes, and mapped windows with titles "
                           "and geometry.", read_only=True),
    "run": spec(t_run, "Start a program inside the nested session and return early output. Build "
                "beforehand with Bash: HOME here is empty, so cargo will not find its toolchain.",
                {"argv": {"type": "array", "items": STR,
                          "description": "Program and arguments; not a shell string"},
                 "name": {**STR, "description": "Handle for logs and terminate"},
                 "cwd": {**STR, "description": "Relative to the project root"},
                 "env": {"type": "object", "additionalProperties": STR},
                 "wait_ms": {**INT, "description": "How long to wait for exit or first output"}},
                ["argv"]),
    "terminate": spec(t_terminate, "Stop one named program: SIGTERM, or SIGKILL with kill=true to "
                      "simulate a crash.", {"name": STR, "kill": {"type": "boolean"}}, ["name"]),
    "screenshot": spec(t_screenshot, "PNG of the nested screen.", read_only=True),
    "pointer": spec(t_pointer, "Move, click, double-click or drag at screen coordinates.",
                    {"action": {"type": "string",
                                "enum": ["move", "click", "double_click", "drag"]},
                     "x": INT, "y": INT, "to_x": INT, "to_y": INT,
                     "button": {**INT, "minimum": 1, "maximum": 5}}, ["action", "x", "y"]),
    "keyboard": spec(t_keyboard, "Type text, or press one combination such as super+d.",
                     {"text": STR, "keys": STR}),
    "logs": spec(t_logs, "Tail a program's output by name; xserver and dbus also exist.",
                 {"name": STR, "lines": INT}, ["name"], read_only=True),
    "measure": spec(t_measure, "Sample CPU and memory (PSS) of the programs in the session. For "
                    "idle cost, send no input while it runs.", {"seconds": INT}, read_only=True),
}
for _name, (_fn, _schema) in TOOLS.items():
    _schema["name"] = _name


def handle(method, params):
    if method == "initialize":
        return {"protocolVersion": params.get("protocolVersion", "2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "oneros-nested", "version": "0.1.0"}}
    if method == "ping":
        return {}
    if method == "tools/list":
        return {"tools": [schema for _, schema in TOOLS.values()]}
    if method == "tools/call":
        try:
            if params.get("name") not in TOOLS:
                raise ToolError(f"unknown tool {params.get('name')!r}")
            out = TOOLS[params["name"]][0](**(params.get("arguments") or {}))
            if not isinstance(out, list):
                out = [{"type": "text", "text": out if isinstance(out, str)
                        else json.dumps(out, indent=1, ensure_ascii=False)}]
            return {"content": out}
        except (ToolError, TypeError, ValueError, OSError, struct.error) as exc:
            return {"isError": True,
                    "content": [{"type": "text", "text": f"{type(exc).__name__}: {exc}"}]}
    return None


def main():
    atexit.register(t_stop)
    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, lambda *_: sys.exit(0))
    for line in sys.stdin:
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if not isinstance(msg, dict) or "id" not in msg or "method" not in msg:
            continue
        result = handle(msg["method"], msg.get("params") or {})
        reply = {"jsonrpc": "2.0", "id": msg["id"]}
        if result is None:
            reply["error"] = {"code": -32601, "message": "method not found"}
        else:
            reply["result"] = result
        print(json.dumps(reply), flush=True)


if __name__ == "__main__":
    main()
