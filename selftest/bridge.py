#!/usr/bin/env python3
"""Checks the program's side of the browser bridge.

Starts the program the way a browser does — as a native messaging host — and
reads what it answers. Nothing is left running and no window is opened: the
test holds the same lock an open window would hold.

    python selftest/bridge.py
"""

import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

APP = Path(__file__).resolve().parent.parent
EXE = APP / "target" / "debug" / "internetgrabber.exe"
HOME = Path(tempfile.gettempdir()) / "internetgrabber-bridge-test"
CHROME = "chrome-extension://fihmmpnjnjdpbifindpljjkgdlmlbeef/"
FIREFOX = "internetgrabber@extension.local"

passed, failures = 0, []


def check(name, ok, detail=""):
    global passed
    if ok:
        passed += 1
        print(f"  ok   {name}")
    else:
        failures.append(name)
        print(f"  FAIL {name}" + (f" - {detail}" if detail else ""))


def frame(obj):
    body = json.dumps(obj).encode()
    return struct.pack("<I", len(body)) + body


def talk(args, payloads, timeout=25):
    """Starts the program as a browser's host and reads its answers."""
    env = dict(os.environ, INTERNETGRABBER_HOME=str(HOME))
    data = b"".join(frame(p) for p in payloads)
    started = time.time()
    proc = subprocess.run(
        [str(EXE), *args], input=data, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env, timeout=timeout
    )
    answers, buf, i = [], proc.stdout, 0
    while i + 4 <= len(buf):
        (size,) = struct.unpack("<I", buf[i : i + 4])
        i += 4
        answers.append(json.loads(buf[i : i + size].decode()))
        i += size
    return answers, proc, time.time() - started


def hold_open():
    """Takes the lock an open window takes, so no window is started."""
    import msvcrt

    f = open(HOME / "open.lock", "ab")
    f.write(b"x")
    f.flush()
    f.seek(0)
    msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
    return f


def main():
    if not EXE.exists():
        sys.exit(f"build the program first: {EXE}")
    shutil.rmtree(HOME, ignore_errors=True)
    HOME.mkdir(parents=True)
    held = hold_open()
    try:
        print("Chrome asking who is there")
        answers, proc, took = talk([CHROME, "--parent-window=0"], [{"type": "hello"}])
        check("answers at all", len(answers) == 1, proc.stderr.decode()[:200])
        check("says it is the program", answers and answers[0].get("ok") is True)
        check("tells the file types it wants", isinstance(answers and answers[0].get("types"), str) and answers[0]["types"])
        check("tells its version", answers and answers[0].get("version") == "0.3.0", answers and answers[0].get("version"))
        check("exits straight away", proc.returncode == 0 and took < 10, f"{took:.1f}s rc={proc.returncode}")

        print("Chrome handing over a link")
        link = {
            "url": "https://example.org/files/album.zip",
            "name": "album.zip",
            "referer": "https://example.org/page",
            "cookie": "sid=abc",
        }
        answers, _, _ = talk([CHROME], [{"type": "add", "links": [link], "user_agent": "sim/1.0"}])
        check("accepts it", answers and answers[0].get("ok") is True, answers)
        left = sorted((HOME / "incoming").glob("*.json"))
        check("leaves it for the window", len(left) == 1, left)
        if left:
            got = json.loads(left[0].read_text())
            check("with the address", got["links"][0]["url"] == link["url"])
            check("with the cookies the browser knew", got["links"][0]["cookie"] == "sid=abc")
            check("with the browser's name", got["user_agent"] == "sim/1.0")
        check("marks this browser as connected", (HOME / "chromium.seen").exists())

        print("Chrome handing over something that is not a web address")
        answers, _, _ = talk([CHROME], [{"type": "add", "links": [{"url": "file:///etc/passwd"}]}])
        check("refuses it", answers and answers[0].get("ok") is False, answers)
        check("leaves nothing behind", len(list((HOME / "incoming").glob("*.json"))) == 1)

        print("Chrome sending nonsense")
        answers, _, _ = talk([CHROME], [{"type": "launch-missiles"}])
        check("refuses it", answers and answers[0].get("ok") is False, answers)
        answers, _, _ = talk([CHROME], ["not json at all"])
        check("survives a broken message", answers and answers[0].get("ok") is False, answers)

        print("Firefox asking who is there")
        answers, _, _ = talk([r"C:\host-firefox.json", FIREFOX], [{"type": "hello"}])
        check("answers as well", answers and answers[0].get("ok") is True, answers)
        check("marks Firefox as connected", (HOME / "firefox.seen").exists())

        print("something else pretending to be a browser")
        answers, _, _ = talk([r"C:\host-firefox.json", "evil@example.com"], [{"type": "hello"}])
        check("is not answered", answers == [], answers)
        answers, _, _ = talk(["chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"], [{"type": "hello"}])
        check("another extension is not answered", answers == [], answers)
    finally:
        held.close()

    print(f"\n{passed} passed, {len(failures)} failed")
    if failures:
        print("\n".join(f"FAILED: {f}" for f in failures))
        sys.exit(1)


main()
