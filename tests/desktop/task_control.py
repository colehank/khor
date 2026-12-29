"""Owned loopback identities and a fresh PTY for receipt_client::shell::live."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "routing"))
from terminal import Lab, act, receive, wait_for
from egress import run, serve


def verify(root, bins):
    lab = Lab(root / "runtime", bins / "khor-node", bins / "khor-session-host")
    peer, tasks = bins / "khor-peer", bins / "khor-task"
    owner, creator, desktop = (root / f for f in ("owner", "creator", "desktop"))
    active = []
    try:
        lab.start()
        lab.ready()
        node, a, b = (run(peer, "init", p)["id"] for p in (owner, creator, desktop))
        for actor, subject in ((creator, a), (desktop, b)):
            run(peer, "pair", actor, node)
            run(peer, "pair", owner, subject)
        run(tasks, "init", owner)
        try:
            host, address = serve(tasks, owner, root, runtime=lab.root)
        except (ValueError, AssertionError) as exc:
            error = (root / "owner.log").read_text()
            reason = next((s for s in ("transport_bind", "timed out", "WouldBlock", "path too long")
                           if s in error), "unclassified")
            raise RuntimeError(f"private task owner startup failed ({reason})") from exc
        active.append(host)

        def rpc(action, admin=False):
            path = root / "action.json"
            path.write_text(json.dumps(action))
            path.chmod(0o600)
            args = ("admin", owner) if admin else ("call", creator, "127.0.0.1:0", node, address)
            reply = run(tasks, *args, path)
            assert reply["state"] == "confirmed"
            return reply["value"]

        store = rpc({"op": "info"})["identity"]["generation"]
        task = rpc({"op": "submit", "store": store, "request": "desktop-control",
                    "definition": {"goal": "private fixture", "criteria": ["one input"],
                                   "execution": {"node": node, "capability": "terminal"}}})["progress"]["task"]
        shell = lab.create("desktop-control", args=["-i"])
        session = shell["id"]
        run(peer, "grant-terminal", owner, lab.root, a, session, "write")
        run(peer, "grant-terminal", owner, lab.root, b, session, "read")
        rpc({"op": "bind_session", "binding": {"task": task, "revision": 1, "node": node,
             "session": session, "generation": shell["generation"]}})
        rpc({"op": "progress_access", "task": task, "allowed": True}, admin=True)
        cli = subprocess.Popen([str(tasks), "terminal", str(creator), "127.0.0.1:0", node, address,
                                json.dumps(task), "original", "write"], stdin=subprocess.PIPE,
                               stdout=subprocess.PIPE, text=True)
        active.append(cli)
        assert receive(cli)["ok"]
        line = b"printf '%s' $$ > original-pid\n"
        assert act(cli, {"op": "input", "request": "1", "bytes": list(line)})["ok"]
        pid = lab.root / "original-pid"
        wait_for(lambda: pid.read_text() == str(shell["shell_pid"]))
        print(json.dumps({"identity": str(desktop), "node": node, "address": address, "task": task}), flush=True)
        if sys.stdin.readline().strip() != "transfer":
            return
        run(peer, "revoke-terminal", owner, a, session)
        run(peer, "revoke-terminal", owner, b, session)
        run(peer, "grant-terminal", owner, lab.root, b, session, "write")
        print("transferred", flush=True)
        if sys.stdin.readline().strip() != "revoke":
            return
        artifact = lab.root / "desktop-proof"
        want = str(shell["shell_pid"]) + "X"
        wait_for(lambda: artifact.read_text() == want)
        run(peer, "revoke-terminal", owner, b, session)
        print("revoked", flush=True)
        if sys.stdin.readline().strip() != "end":
            return
        assert artifact.read_text() == want
        print("original-once", flush=True)
    finally:
        for child in active:
            if child.poll() is None:
                child.terminate()
        for child in active:
            child.wait(timeout=10)
        lab.cleanup()


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("use Python without -O")
    with tempfile.TemporaryDirectory(prefix="dt-") as base:
        verify(Path(base), Path(os.environ["KHOR_TASK_TEST_BINS"]).resolve(strict=True))
