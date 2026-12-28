"""Exchange a marked-text commit with a fixed local shell over a real PTY.

Only the disposable simulator's sandbox is used for the host handoff. No
listener, credential, production transport or arbitrary command interpreter.
"""

import os
import pathlib
import pty
import select
import shutil
import subprocess
import sys
import time

SIM = sys.argv[1]
BUNDLE = "dev.khor.rebuild.terminal"


def simulator(*args):
    return subprocess.check_output(["xcrun", "simctl", *args], text=True, timeout=30).strip()


def read_until(fd, expected):
    data = bytearray()
    deadline = time.monotonic() + 5
    while expected not in data:
        if len(data) > 4096 or time.monotonic() >= deadline:
            raise RuntimeError("unexpected PTY output")
        if select.select([fd], [], [], 0.1)[0]:
            data.extend(os.read(fd, 4096))
    return bytes(data)


def put(root, name, data):
    staging = root / (name + ".tmp")
    staging.write_bytes(data)
    staging.replace(root / name)


def wait_for(root, name):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if (root / "result").exists():
            result = (root / "result").read_text()
            if result != "PASS" or name != "result":
                raise RuntimeError(result)
        if (root / name).exists():
            return (root / name).read_bytes()
        time.sleep(0.05)
    raise RuntimeError("simulator timeout waiting for " + name)


def main():
    root = pathlib.Path(simulator("get_app_container", SIM, BUNDLE, "data")) / "Documents"
    root.mkdir(exist_ok=True)
    master, slave = pty.openpty()
    command = r"""printf '\033[1mprompt\033[0m\r\n'; IFS= read -r word; printf 'received:%s\n' "$word" """
    try:
        with subprocess.Popen(["/bin/sh", "-c", command], stdin=slave, stdout=slave,
                              stderr=slave, env={"PATH": "/usr/bin:/bin"}) as shell:
            try:
                put(root, "prompt", read_until(master, b"prompt"))
                simulator("launch", SIM, BUNDLE)
                typed = wait_for(root, "typed")
                if typed != "你好\r".encode():
                    raise RuntimeError("unexpected IME commit")
                os.write(master, typed)
                put(root, "reply", read_until(master, "received:你好".encode()))
                if shell.wait(timeout=5) != 0 or wait_for(root, "result") != b"PASS":
                    raise RuntimeError("terminal smoke failed")
                evidence = pathlib.Path(sys.argv[2])
                evidence.mkdir(parents=True, exist_ok=True)
                snapshot = evidence / "terminal.png"
                shutil.copyfile(root / "terminal.png", snapshot)
                print("Terminal view:", snapshot)
                print("PASS: simulator UIKit IME → Rust gate → local shell PTY → Ghostty viewport")
                print("PASS: scroll, read-only, stale route, disconnect, revoke, replacement")
            finally:
                if shell.poll() is None:
                    shell.terminate()
    finally:
        os.close(master)
        os.close(slave)


if __name__ == "__main__":
    main()
