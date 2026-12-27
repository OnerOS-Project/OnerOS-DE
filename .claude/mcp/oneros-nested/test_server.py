#!/usr/bin/env python3
"""End-to-end test: python3 .claude/mcp/oneros-nested/test_server.py

Needs Xvfb and xterm. Never touches the host display. Pass a path to keep the
final screenshot.
"""
import base64
import json
import os
import pathlib
import subprocess
import sys
import time

server = subprocess.Popen([sys.executable, str(pathlib.Path(__file__).with_name("server.py"))],
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
next_id = 0


def rpc(method, **params):
    global next_id
    next_id += 1
    server.stdin.write(json.dumps({"jsonrpc": "2.0", "id": next_id, "method": method,
                                   "params": params}) + "\n")
    server.stdin.flush()
    return json.loads(server.stdout.readline())


def call(tool, /, ok=True, **args):
    result = rpc("tools/call", name=tool, arguments=args)["result"]
    assert bool(result.get("isError")) != ok, (tool, result)
    item = result["content"][0]
    if item["type"] == "image":
        return base64.b64decode(item["data"])
    try:
        return json.loads(item["text"])
    except ValueError:
        return item["text"]


assert rpc("initialize", protocolVersion="2025-06-18")["result"]["serverInfo"]
assert len(rpc("tools/list")["result"]["tools"]) == 10
assert "error" in rpc("nope")

call("screenshot", ok=False)  # no session yet
info = call("session_start", width=800, height=600)
state = pathlib.Path(info["state_dir"])
call("session_start", ok=False)

# Isolation: nothing of the host session leaks into programs.
env = call("run", argv=["env"], name="env")
assert env["exit_code"] == 0
seen = dict(l.split("=", 1) for l in (state / "logs/env.log").read_text().splitlines() if "=" in l)
assert seen["DISPLAY"] == info["display"] != os.environ.get("DISPLAY")
assert seen["HOME"].startswith(str(state)) and "WAYLAND_DISPLAY" not in seen
assert str(state) in seen["DBUS_SESSION_BUS_ADDRESS"]
call("run", ok=False, argv=["env"], name="env2", env={"HOME": "/"})
call("run", ok=False, argv=["/no/such/program"])

blank = call("screenshot")
assert blank.startswith(b"\x89PNG")
call("run", argv=["xterm", "-geometry", "80x24+40+30"], name="term", wait_ms=1500)
windows = call("session_status")["windows"]
assert any("XTerm" in w["class"] for w in windows), windows
call("pointer", action="click", x=200, y=150)
call("keyboard", text='echo "Shift_OK: $((40+2))" > "$HOME/typed"\n')
time.sleep(1)
assert (state / "home/typed").read_text() == "Shift_OK: 42\n"
shot = call("screenshot")
assert shot != blank
if len(sys.argv) > 1:
    pathlib.Path(sys.argv[1]).write_bytes(shot)
call("keyboard", ok=False, text="\u6f22")

usage = call("measure", seconds=1)
assert usage["total_pss_kib"] > 0 and any("xterm" in p["name"] for p in usage["processes"]), usage

assert call("terminate", name="term", kill=True)["exit_code"] == -9
call("run", argv=["sh", "-c", "setsid sleep 987 & exit 0"], name="detach")
assert "stopped; state removed" in call("session_stop")
assert not state.exists()

# Closing stdin must clean up too.
state = pathlib.Path(call("session_start")["state_dir"])
server.stdin.close()
assert server.wait(15) == 0 and not state.exists()
print("all checks passed; host display untouched")
