"""Fresh disposable simulator to an actual Node and Task gateway, without a profile."""
import json
from pathlib import Path
import subprocess
import sys
import time
from uuid import uuid4

sys.dont_write_bytecode = True
from remote_smoke import BUNDLE, devices, simulator
from transport import run


def main(sim, binary, evidence):
    booted = json.loads(simulator("list", "devices", "booted", "-j"))["devices"]
    if not any(row["udid"] == sim and row["name"].startswith("Khor-P45-")
               for entries in booted.values() for row in entries):
        raise RuntimeError("requires a disposable lab simulator")
    data = Path(simulator("get_app_container", sim, BUNDLE, "data"))
    support = data / "Library/Application Support"
    docs = data / "Documents"
    docs.mkdir(exist_ok=True)
    if any(docs.iterdir()) or (support.exists() and any(support.iterdir())):
        raise RuntimeError("requires a fresh installation")
    parent = Path.home() / "Khor/mobile-test"
    parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with devices(binary.resolve(), parent, tasks=True, payload=b"Khor enrolled preview\n") as fixture:
        launch, lab, session, _, source, _ = fixture
        peer, executor = binary / "khor-peer", source.parent / "b"
        nonce = uuid4().hex
        (docs / "lab-once").write_text(nonce)
        simulator("launch", sim, BUNDLE, "--enroll-fixture", nonce)
        try:
            actor = None
            granted = captured = withdrawn = False
            deadline = time.monotonic() + 100
            while time.monotonic() < deadline:
                if not actor and (docs / "actor").is_file():
                    actor = (docs / "actor").read_text()
                    assert actor and actor != launch["selection"]["actor"]
                    run(peer, "pair", executor, actor)
                    hint = {k: launch["selection"][k] for k in ("node", "bind", "hint")}
                    scratch = docs / "peer.tmp"
                    scratch.write_text(json.dumps(hint))
                    scratch.replace(docs / "peer.json")
                if not granted and (docs / "grant").is_file():
                    run(peer, "grant-terminal", executor, lab.root, actor, session["id"], "write")
                    run(peer, "grant-resource", executor, "file", "document", actor, 60000)
                    granted = True
                    (docs / "granted").touch()
                if not captured and (docs / "picker.ready").is_file():
                    evidence.mkdir(parents=True, exist_ok=True)
                    simulator("io", sim, "screenshot", evidence / "device-picker.png")
                    captured = True
                    (docs / "captured").touch()
                if not withdrawn and (docs / "withdraw").is_file():
                    run(peer, "revoke-terminal", executor, actor, session["id"])
                    withdrawn = True
                if (docs / "enrollment-result").is_file():
                    result = (docs / "enrollment-result").read_text()
                    if result != "PASS":
                        raise RuntimeError(result)
                    break
                time.sleep(0.05)
            else:
                raise RuntimeError("no enrollment result")
            assert granted and captured and withdrawn
            assert all(not (support / name).exists() for name in ("mobile-selection.json", "mobile-targets.json"))
            print(json.dumps(dict(simulator=True, profile=False, cancelled_preview=True, confirmed=True,
                                  no_implicit_grant=True, real_task=True, terminal=True,
                                  file_preview=True, revoke_cleared=True, paired_device_removed=True)))
        finally:
            subprocess.run(["xcrun", "simctl", "terminate", sim, BUNDLE], timeout=15, check=False)


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]))
