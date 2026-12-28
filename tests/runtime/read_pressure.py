#!/usr/bin/env python3
"""Linux regression for repeated session-directory creation under NFS pressure.

Only the new Node process in this private lab is traced. The live Host and
PTY are created first, without instrumentation, and retained across restart.
"""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import threading
import time

from verify import Lab, wait_for, wire


def trace(directory, log):
    return ["strace", "-f", "-qq", "-o", str(log), "-P", str(directory),
            "-e", "trace=%file", "-e", "inject=mkdir,mkdirat:delay_enter=750ms"]


def main(node, host, root):
    os.umask(0o077)
    root.mkdir(mode=0o700)
    os.environ.update(HOME=str(root), ENV="/dev/null", HISTFILE="/dev/null")
    # Check that this version of strace actually delays an existing-directory
    # mkdir before using its absence as evidence. Never attach to another PID.
    started = time.monotonic()
    control = subprocess.run([*trace(root, root / "control.log"), "mkdir", str(root)],
                             capture_output=True, timeout=5)
    assert control.returncode != 0 and time.monotonic() - started >= .7
    assert any(("mkdir(" in line or "mkdirat(" in line) and "EEXIST" in line
               for line in (root / "control.log").read_text().splitlines())

    lab = Lab(root / "node", node, host)
    try:
        original = lab.start()
        lab.ready()
        create = wire(lab.endpoint(), {"Create": dict(request="read-load", cwd=str(lab.root),
                                                     program="/bin/sh", args=["-i"])})
        if create["ok"]:
            shell = create["value"]
        else:
            assert create["value"]["state"] == "unknown", create
            shell = wait_for(lambda: lab.call({"CreateReceipt": {"request": "read-load"}}).get("session"))
        lab.sessions.append(shell)
        original.terminate()
        original.wait(timeout=5)
        directory = lab.root / "sessions" / shell["id"]
        log = root / "directory.log"
        wrapper = root / "traced-node"
        args = [*trace(directory, log), "-D", lab.node]
        wrapper.write_text('#!/bin/sh\nexec ' + shlex.join(args) + ' "$@"\n')
        wrapper.chmod(0o700)
        current = lab.start(binary=str(wrapper))
        lab.ready()
        endpoint = lab.endpoint()
        assert endpoint["pid"] == current.pid, "the tracer must leave the Node as our direct child"
        group = threading.Barrier(9)

        def read():
            group.wait(timeout=5)
            started = time.monotonic()
            reply = wire(endpoint, {"Read": lab.target(shell, cursor=0)})
            if reply["ok"]:
                assert not reply["value"]["exited"] and "bytes" in reply["value"]
            return reply["ok"], round(1000 * (time.monotonic() - started), 1)

        with ThreadPoolExecutor(max_workers=8) as pool:
            pending = [pool.submit(read) for _ in range(8)]
            group.wait(timeout=5)
            result = lab.input(shell, 1, "printf X >> effects; printf 'READY\\n'\n")
            reads = [future.result(timeout=5) for future in pending]
        assert result["state"] == "delivered"
        wait_for(lambda: (lab.root / "effects").read_bytes() == b"X")
        lab.until_text(shell, "READY\r\n")
        assert lab.call({"History": {"session": shell["id"]}})["session"] == shell
        assert (lab.root / "effects").read_bytes() == b"X"
        lines = log.read_text().splitlines()
        assert lines, "expected directory metadata checks by the traced Node"
        creates = sum("mkdir(" in line or "mkdirat(" in line for line in lines)
        print(json.dumps({"mkdir_calls": creates, "read_ok": sum(ok for ok, _ in reads),
                          "read_ms": sorted(ms for _, ms in reads), "input_once": True}), flush=True)
        assert not creates, "existing session lookup attempted directory creation"
        assert all(ok for ok, _ in reads), "one or more concurrent reads failed"
    finally:
        lab.cleanup()


if __name__ == "__main__":
    assert __debug__
    if len(sys.argv) != 4:
        raise SystemExit("usage: read_pressure.py NODE SESSION_HOST NEW_PRIVATE_ROOT")
    main(*(Path(arg).resolve() for arg in sys.argv[1:]))
