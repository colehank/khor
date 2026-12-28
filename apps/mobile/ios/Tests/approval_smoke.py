"""Exercise the real iOS reviewer on a separate device identity using loopback QUIC."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from uuid import uuid4

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[4] / "tests/tasks"))
from approval import verify
from remote_smoke import BUNDLE, simulator
from egress import run


def main(sim, binary, evidence):
    booted = json.loads(simulator("list", "devices", "booted", "-j"))["devices"]
    if not any(row["udid"] == sim and row["name"].startswith("Khor-P45-")
               for entries in booted.values() for row in entries):
        raise RuntimeError("requires a disposable lab simulator")
    data = Path(simulator("get_app_container", sim, BUNDLE, "data"))
    support, docs = data / "Library/Application Support", data / "Documents"
    docs.mkdir(exist_ok=True)
    if any(docs.iterdir()) or (support.exists() and any(support.iterdir())):
        raise RuntimeError("requires a fresh installation")
    route = binary / "khor-route"

    def review(home, node, hint, ok, prepare):
        manifest = prepare("independent-approver")["id"]
        nonce = uuid4().hex
        (docs / "lab-once").write_text(nonce)
        simulator("launch", sim, BUNDLE, "--approval-fixture", nonce)
        result = docs / "approval-result"

        def wait(marker):
            deadline = time.monotonic() + 25
            while not (docs / marker).is_file():
                if result.is_file():
                    raise RuntimeError(result.read_text())
                if time.monotonic() >= deadline:
                    raise RuntimeError("waiting for " + marker)
                time.sleep(.05)

        try:
            wait("actor")
            actor = (docs / "actor").read_text()
            assert len(actor) == 64 and actor != node
            run(route, "pair", home, actor)
            scope = dict(device=actor, manifest=manifest)

            def grant(seconds):
                ok(dict(scope, op="grant_approver", ttl_seconds=seconds), True)

            def request():
                return ok(dict(scope, op="request_approval"), True)["request"]

            def status(rid):
                return ok(dict(scope, op="review_status", request=rid), True)

            grant(90)
            temporary = docs / "route.tmp"
            temporary.write_text(json.dumps(dict(node=node, bind="127.0.0.1:0", hint=hint)))
            temporary.replace(docs / "peer.json")
            wait("empty")
            original = request()
            (docs / "requested").touch()
            wait("pending")
            assert status(original)["outcome"]["state"] == "pending"
            evidence.mkdir(parents=True, exist_ok=True)
            simulator("io", sim, "screenshot", evidence / "approval.png")
            (docs / "captured").touch()
            wait("declined")
            assert status(original)["outcome"] == {"state": "declined"}
            grant(0)
            grant(90)
            fresh = request()
            assert fresh != original
            (docs / "reissued").touch()
            wait("approved")
            outcome = status(fresh)
            assert outcome["applicable"] and outcome["outcome"]["state"] == "approved"
            assert ok(dict(op="approval", decision=outcome["outcome"]["decision"]), True)["applicable"]
            grant(0)
            (docs / "revoked").touch()
            wait("approval-result")
            if result.read_text() != "PASS":
                raise RuntimeError(result.read_text())
            print(json.dumps(dict(simulator=True, independent_reviewer=True, no_implicit_grants=True,
                                  initial_role_empty=True, decline=True, stale_confirm_blocked=True,
                                  approval_checked_by_owner=True, revoke_cleared=True, published=0)))
        finally:
            subprocess.run(["xcrun", "simctl", "terminate", sim, BUNDLE], timeout=15, check=False)

    parent = Path.home() / "Khor/m"
    parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=parent) as disposable:
        verify(route, binary / "khor-task", disposable, inspect_inbox=review)


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]).resolve(), Path(sys.argv[3]))
