#!/usr/bin/env python3
"""Exercise the real khor-peer CLI in a fresh owner-only directory; no installed data."""
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import time

binary = Path(sys.argv[1]).resolve()
root = Path(sys.argv[2]).resolve()
root.mkdir(mode=0o700)  # Never reuse a previous test's credentials or results.
os.umask(0o077)
children = []
buffers = {}
events = []


def record(name):
    events.append({"name": name, "passed": True})


def run(*args, success=True):
    result = subprocess.run([str(binary), *map(str, args)], capture_output=True, timeout=20)
    if (result.returncode == 0) != success:
        raise RuntimeError(f"unexpected exit for {args[0]}: {result.returncode}: {result.stderr.decode()}")
    return [json.loads(line) for line in result.stdout.splitlines()]


def launch(*args, stdin=None):
    stderr = (root / f"process-{len(children)}.stderr").open("wb")
    process = subprocess.Popen([str(binary), *map(str, args)], stdin=stdin, stdout=subprocess.PIPE, stderr=stderr)
    stderr.close()
    children.append(process)
    buffers[process.pid] = b""
    return process


def output(process, within=15):
    deadline = time.monotonic() + within
    while b"\n" not in buffers[process.pid]:
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not select.select([process.stdout], [], [], remaining)[0]:
            raise TimeoutError("missing CLI result")
        data = os.read(process.stdout.fileno(), 4096)
        if not data:
            raise RuntimeError(f"CLI closed without expected result ({process.wait(timeout=10)})")
        buffers[process.pid] += data
    line, buffers[process.pid] = buffers[process.pid].split(b"\n", 1)
    return json.loads(line)


def stop(process):
    if process.poll() is None:
        process.send_signal(signal.SIGINT)
        process.wait(timeout=15)


def server(data):
    process = launch("serve", data, "127.0.0.1:0")
    ready = output(process)
    assert ready["mode"] == "direct-private" and len(ready["addresses"]) == 1
    return process, ready


started = time.monotonic()
try:
    a, b, c = (root / name for name in ("a", "b", "c"))
    aid, bid, cid = (run("init", path)[0]["id"] for path in (a, b, c))
    assert run("id", a)[0]["id"] == aid
    assert run("init", a)[0]["id"] == aid
    record("stable_identity_across_cli_restart")
    run("pair", a, bid)
    run("pair", b, aid)
    run("pair", c, bid)
    serving, ready = server(b)
    address = ready["addresses"][0]
    assert ready["id"] == bid
    run("probe", c, "127.0.0.1:0", bid, address, success=False)
    record("unpaired_device_has_no_status")
    run("pair", a, cid)
    run("probe", a, "127.0.0.1:0", cid, address, success=False)
    record("wrong_expected_identity_fails_tls")
    reply = run("probe", a, "127.0.0.1:0", bid, address)[0]["reply"]
    assert reply["node"] == bid and reply["subject"] == aid
    record("authenticated_principal_is_transport_identity")
    repeated = launch("probe", a, "127.0.0.1:0", bid, address, 2, 5000)
    assert output(repeated)["ok"]
    run("revoke", b, aid)
    assert repeated.wait(timeout=15) != 0
    assert not buffers[repeated.pid].strip() and not repeated.stdout.read().strip()
    run("probe", a, "127.0.0.1:0", bid, address, success=False)
    record("revocation_denies_old_connection_and_new_connection")
    run("pair", b, aid)
    run("revoke", a, bid)
    run("probe", a, "127.0.0.1:0", bid, address, success=False)
    run("pair", a, bid)
    record("outbound_target_also_requires_pairing")
    hints = launch("probe-hints", a, "127.0.0.1:0", bid, stdin=subprocess.PIPE)
    hints.stdin.write((address + "\n").encode())
    hints.stdin.flush()
    assert output(hints)["reply"]["node"] == bid
    stop(serving)
    occupant = launch("serve", c, address)
    assert output(occupant)["id"] == cid
    hints.stdin.write((address + "\n").encode())
    hints.stdin.flush()
    assert output(hints)["ok"] is False
    serving, moved = server(b)
    assert moved["id"] == bid and moved["addresses"][0] != address
    hints.stdin.write((moved["addresses"][0] + "\n").encode())
    hints.stdin.flush()
    assert output(hints)["reply"]["node"] == bid
    hints.stdin.close()
    assert hints.wait(timeout=15) != 0  # Retain the explicit wrong-identity failure.
    record("same_endpoint_first_new_hint_succeeds_after_wrong_identity_takes_old_address")
    stop(occupant)
    # Recover from an offline obsolete hint without restarting the caller process.
    hints = launch("probe-hints", a, "127.0.0.1:0", bid, stdin=subprocess.PIPE)
    for hint, expected in [(address, False), (moved["addresses"][0], True)]:
        hints.stdin.write((hint + "\n").encode())
        hints.stdin.flush()
        assert output(hints)["ok"] is expected
    hints.stdin.close()
    assert hints.wait(timeout=15) != 0
    record("failed_old_hint_can_be_followed_by_new_hint_with_failure_exit_retained")
    # A FIFO must be rejected without waiting for a writer, and init must not replace it.
    key = c / "identity.key"
    saved = key.read_bytes()
    key.unlink()
    os.mkfifo(key, 0o600)
    before = time.monotonic()
    run("id", c, success=False)
    run("init", c, success=False)
    assert time.monotonic() - before < 3
    key.unlink()
    run("init", c, success=False)
    key.write_bytes(saved)
    assert run("id", c)[0]["id"] == cid
    record("fifo_and_missing_private_key_fail_closed_without_rotation")
    stop(serving)
    summary = {"passed": True, "events": events, "elapsed_seconds": round(time.monotonic() - started, 3),
               "scope": "fresh isolated loopback processes; not two physical devices or WAN"}
    (root / "result.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary))
finally:
    for child in children:
        if child.poll() is None:
            child.kill()
            child.wait(timeout=10)
