"""Terminate the disposable simulator app while an independently observed GET is in flight."""
import hashlib
import json
from pathlib import Path
import sys
import time
from uuid import uuid4

sys.dont_write_bytecode = True
from remote_smoke import BUNDLE, devices, simulator
from detached import check_reader, resources


def exercise(sim, docs, selection, choice, phase, *, creator_target=None):
    nonce = uuid4().hex
    result = docs / "detached-result"
    result.unlink(missing_ok=True)
    with (docs / "detached-once.json").open("x") as gate:
        value = dict(nonce=nonce, selection=selection, route=choice, phase=phase)
        if creator_target is not None: value["creator_target"] = creator_target
        json.dump(value, gate)
    simulator("launch", sim, BUNDLE, "--detached-fixture", nonce)
    try:
        end = time.monotonic() + 100
        while time.monotonic() < end and not result.is_file():
            time.sleep(.04)
        assert result.is_file(), "fixture timeout"
        status = result.read_text()
        if status != "PASS":
            raise RuntimeError(status)
    finally:
        simulator("terminate", sim, BUNDLE)


def main(sim, binary, evidence, *, interrupted):
    booted = json.loads(simulator("list", "devices", "booted", "-j"))["devices"]
    if not any(row["udid"] == sim and row["name"].startswith("Khor-P45-")
               for entries in booted.values() for row in entries):
        raise RuntimeError("requires a disposable lab simulator")
    data = Path(simulator("get_app_container", sim, BUNDLE, "data"))
    support, docs = data / "Library/Application Support", data / "Documents"
    for path in [support, docs]:
        path.mkdir(parents=True, exist_ok=True)
        assert not any(path.iterdir()), "requires a fresh installation"
    parent = Path.home() / "Khor/mobile-test"
    parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with devices(binary.resolve(), parent, support / "device", tasks=True) as fixture:
        launch, _, _, permit, source, _ = fixture
        permit()
        selection = launch["selection"]
        with (support / "mobile-selection.json").open("x") as profile:
            json.dump(selection, profile)
        with resources(binary, source, selection, interrupted=interrupted) as (choice, entered, release, calls, reader, viewer):
            exercise(sim, docs, selection, choice, "submit")
            assert entered.wait(5)
            accepted = json.loads((docs / "accepted.json").read_text())
            check_reader(binary, source, selection, accepted, reader, viewer, release, interrupted=interrupted)
            permit(False)
            (support / "mobile-selection.json").unlink()
            exercise(sim, docs, selection, choice, "lookup-interrupted" if interrupted else "lookup")
            assert calls == ["/detached"]

            def digest(value):
                return hashlib.sha256(value.encode()).hexdigest()[:16]

            outcome = dict(simulator=True, actors=4, transport="authenticated loopback QUIC",
                           task=digest(accepted["task"]["task"]), executor=digest(selection["node"]),
                           generation=digest(selection["generation"]), run=digest(accepted["run"]),
                           operation=accepted["attempt"]["operation"], revision=2,
                           offline_progress="working", delivery_verified=not interrupted, viewer_write_denied=True,
                           phase="needs_reconciliation" if interrupted else "results_available",
                           body_revoked=not interrupted, progress_revoked=True, terminal_revoked=True,
                           recovered_by_original_request=True, gets=len(calls))
            evidence.mkdir(parents=True, exist_ok=True)
            name = "detached-blocked.json" if interrupted else "detached.json"
            (evidence / name).write_text(json.dumps(outcome) + "\n")
            print(json.dumps(outcome))


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]), interrupted=sys.argv[4] == "detached-blocked-test")
