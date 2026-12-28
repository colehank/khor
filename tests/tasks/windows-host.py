#!/usr/bin/env python3
"""Unix execution half of windows-client.ps1. Only public IDs / test commands on stdin/stdout."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import selectors
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "runtime"))
from verify import Lab, wait_for
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "routing"))
from egress import run


def receive(stream, timeout):
    with selectors.DefaultSelector() as poll:
        poll.register(stream, selectors.EVENT_READ)
        assert poll.select(timeout), "test control timed out"
    data = stream.readline(2049)
    assert data.endswith("\n") and len(data) <= 2048, "missing or invalid test control"
    return json.loads(data)


def send(**values):
    print(json.dumps(values, separators=(",", ":")), flush=True)


def host_finished(directory):
    # End replies before the standalone Host publishes retained PTY output.
    # Wait for its final record and actual ownership release before removing the lab.
    if not (directory / "final.json").is_file():
        return False
    with (directory / "host.lock").open("r+b") as owner:
        fcntl.flock(owner, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return True


def verify(root, binaries, relay):
    node, host, task, peer = [binaries / ("khor-" + n) for n in ("node", "session-host", "task", "peer")]
    identities = receive(sys.stdin, 60)
    primary, other = identities["client"], identities["other"]
    assert primary != other
    data, config = root / "provider", root / "network.json"
    config.write_text(json.dumps({"mode": "relay_only", "relay_url": relay}))
    bid = run(peer, "init", data)["id"]
    for identity in [primary, other]:
        run(peer, "pair", data, identity)
    run(task, "init", data)
    lab = Lab(root / "runtime", node, host)
    gateway = None
    try:
        lab.start()
        lab.ready()
        session = lab.create("win-client", args=["-i"])
        for identity, mode in [(primary, "write"), (other, "read")]:
            run(peer, "grant-terminal", data, lab.root, identity, session["id"], mode)
        gateway = subprocess.Popen(
            [task, "--network", config, "serve", data, "relay", lab.root],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, text=True)
        assert receive(gateway.stdout, 20)["id"] == bid
        send(node=bid, session=session["id"], generation=session["generation"], shell_pid=session["shell_pid"])
        assert receive(sys.stdin, 150) == {"step": "revoke"}
        marker = lab.root / "task-artifact"
        wait_for(lambda: marker.read_bytes() == b"X")
        run(peer, "revoke-terminal", data, primary, session["id"])
        send(step="revoked")
        assert receive(sys.stdin, 45) == {"step": "readonly"}
        run(peer, "grant-terminal", data, lab.root, primary, session["id"], "read")
        send(step="readonly")
        assert receive(sys.stdin, 90) == {"step": "finish"}
        assert marker.read_bytes() == b"X", "duplicate input or input accepted after revocation"
        return session["shell_pid"]
    finally:
        if gateway:
            gateway.terminate()
            gateway.wait(timeout=10)
        lab.cleanup()
        for item in lab.sessions:
            wait_for(lambda: host_finished(lab.root / "sessions" / item["id"]))


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Do not run acceptance with -O")
    parser = argparse.ArgumentParser()
    for option in ("parent", "bin"):
        parser.add_argument("--" + option, type=Path, required=True)
    parser.add_argument("--relay", required=True)
    args = parser.parse_args()
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="win-client-", dir=args.parent.resolve()) as work:
        pid = verify(Path(work), args.bin.resolve(), args.relay)
    send(passed=True, shell_pid=pid, inputs_once=1)
