#!/usr/bin/env python3
"""Install a debug build into a temporary directory, start it there headless,
and remove it again. Changes nothing outside that directory."""
import os
import pathlib
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True
ROOT = pathlib.Path(__file__).resolve().parent.parent
os.chdir(ROOT)
os.environ["CLAUDE_PROJECT_DIR"] = str(ROOT)
sys.path.insert(0, str(ROOT / ".claude/mcp/oneros-nested"))
import server as nested  # noqa: E402

MARK = "# Installed by OnerOS DE."


def install(stage, *words, code=0):
    env = dict(os.environ, DESTDIR=str(stage), BUILT="target/debug")
    done = subprocess.run(["bash", "scripts/install.sh", *words], env=env,
                          stdin=subprocess.DEVNULL, capture_output=True, text=True)
    if done.returncode != code:
        sys.exit(f"FAIL  install.sh {words}: {done.returncode}\n{done.stdout}{done.stderr}")
    return done.stdout + done.stderr


def files(directory):
    return {str(p.relative_to(directory)) for p in directory.rglob("*") if not p.is_dir()}


def staged(tmp):
    stage = tmp / "stage"
    rules = stage / "etc/pam.d"
    rules.mkdir(parents=True)
    (rules / "common-auth").touch()
    install(stage, "--no-build", "--dry-run")
    assert files(stage) == {"etc/pam.d/common-auth"}, "a dry run changes nothing"
    install(stage, "--no-build", "--prefix", "/usr")
    there = files(stage)
    for name in ("usr/bin/oneros-start", "usr/bin/oneros-lock", "usr/share/oneros/session.conf", "usr/share/oneros/LICENSE",
                 "usr/share/oneros/wallpapers/dunes-960.png", "usr/share/xsessions/oneros.desktop"):
        assert name in there, name
    assert "usr/bin/oneros-nested" not in there
    for name in ("bin/oneros-start", "share/oneros/session.conf", "share/xsessions/oneros.desktop"):
        text = (stage / "usr" / name).read_text()
        assert "@" not in text.replace('"$@"', "") and "/usr/bin/oneros-" in text, name
        assert str(stage) not in text, name
    install(stage, "--no-build", "--prefix", "/usr")
    assert files(stage) == there, "installing again changes nothing"
    service = rules / "oneros-lock"
    text = service.read_text()
    assert MARK in text and "-account\n" in text or "system-auth" in text, text
    service.write_text("# mine\n")
    install(stage, "--no-build", "--prefix", "/usr")
    assert service.read_text() == "# mine\n"
    service.write_text(text)
    (stage / "usr/share/oneros/mine").touch()
    install(stage, "--uninstall", "--prefix", "/usr")
    assert files(stage) == {"etc/pam.d/common-auth", "usr/share/oneros/mine"}
    for words in (["--prefix", "relative"], ["--prefix", "/with space"], ["--prefix"]):
        install(stage, *words, code=1)
    install(stage, "--what", code=2)
    print("PASS  install.sh installs, installs again, keeps what is not ours, removes")


def started(tmp):
    subprocess.run(["make", "-s", "install", f"PREFIX={tmp}/usr", f"XSESSIONS={tmp}/x",
                    "BUILT=target/debug"], check=True)
    nested.t_start("headless", 1024, 768)
    try:
        env = dict(nested.session.env)
        proc = subprocess.Popen([f"{tmp}/usr/bin/oneros-start"], env=env, cwd="/",
                                stdin=subprocess.DEVNULL)
        logs = pathlib.Path(env["XDG_STATE_HOME"], "oneros/log")

        def ready():
            area = subprocess.run(["xprop", "-root", "_NET_WORKAREA"], env=env,
                                  capture_output=True, text=True).stdout
            return "= 0, 40, 1024, 670" in area and (logs / "oneros-session.log").exists()
        end = time.monotonic() + 15
        while not ready():
            assert time.monotonic() < end, "the installed session does not start"
            time.sleep(0.1)
        time.sleep(1)
        log = (logs / "oneros-session.log").read_text()
        assert "restarting" not in log and "cannot" not in log, log
        proc.terminate()
        assert proc.wait(10) == 0
    finally:
        nested.t_stop()
    print("PASS  the installed session starts from another directory and stops")


with tempfile.TemporaryDirectory() as directory:
    staged(pathlib.Path(directory))
    started(pathlib.Path(directory))
