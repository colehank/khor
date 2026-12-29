"""Run the normal selection and task controllers against an isolated QUIC gateway."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import time

sys.dont_write_bytecode = True
from remote_smoke import BUNDLE, devices, simulator
from prepare import arm, capture_screens


def main(sim, binary, evidence):
    data = Path(simulator("get_app_container", sim, BUNDLE, "data"))
    support = data / "Library/Application Support"
    support.mkdir(parents=True, exist_ok=True)
    docs = data / "Documents"
    docs.mkdir(exist_ok=True)
    parent = Path.home() / "Khor/mobile-test"
    parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    fixture = devices(binary.resolve(), parent, support / "device", tasks=True,
                      payload=b"Khor mobile preview\n")
    with fixture as (launch, lab, session, permit, _, restart):
        permit()
        target = launch["selection"]
        with (support / "mobile-selection.json").open("x") as config:
            json.dump(target, config)
        with (support / "lab.json").open("x") as marker:
            json.dump(dict(sim=sim, actor=target["actor"], fixture=True), marker)
        try:
            arm(support, sim, target["node"], "wrong-session")
            raise AssertionError("must reject a different PTY")
        except RuntimeError:
            pass
        nonce = arm(support, sim, target["node"], target["session"])
        try:
            arm(support, sim, target["node"], target["session"])
            raise AssertionError("must reject a second launch")
        except FileExistsError:
            pass
        simulator("launch", sim, BUNDLE, "--task-fixture", nonce)
        try:
            capture_screens(sim, support)
            deadline = time.monotonic() + 75
            restarted = revoked = False
            while time.monotonic() < deadline:
                if (docs / "restart").exists() and not restarted:
                    restart()
                    restarted = True
                    (docs / "restarted").touch()
                if (docs / "revoke").exists() and not revoked:
                    permit(False)
                    revoked = True
                if (docs / "task-result").exists():
                    status = (docs / "task-result").read_text()
                    if status != "PASS":
                        raise RuntimeError(status)
                    break
                time.sleep(0.05)
            else:
                raise RuntimeError("missing simulator result")
            assert restarted and revoked
            phase = json.loads((docs / "task-phase.json").read_text())
            assert phase == dict(phase="complete", expired_file="denied", outcome="retired",
                                 binding="absent", link="revoked", preview="absent"), phase
            assert (lab.root / "task-output").read_bytes() == b"X"
            history = lab.call({"History": {"session": session["id"]}})
            assert history["session"]["shell_pid"] == session["shell_pid"]
            evidence.mkdir(parents=True, exist_ok=True)
            for name in ("tasks", "task-terminal", "task-file"):
                shutil.copyfile(docs / (name + ".png"), evidence / (name + ".png"))
            print(json.dumps(dict(simulator=True, route="authenticated loopback QUIC",
                                  task="selected, created, bound, reopened", gateway_restart=True,
                                  same_pid=True, one_input_effect=True, file_preview=True,
                                  revoked="cleared", file_after_restart=phase["expired_file"])))
        finally:
            if (docs / "task-failure-kind").exists():
                evidence.mkdir(parents=True, exist_ok=True)
                kind = (docs / "task-failure-kind").read_text().strip()
                if kind in {"decode", "encode", "cancelled", "terminal", "fixture"}:
                    (evidence / "task-failure-kind").write_text(kind)
            if (docs / "task-phase.json").exists():
                evidence.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(docs / "task-phase.json", evidence / "task-phase.json")
            subprocess.run(["xcrun", "simctl", "terminate", sim, BUNDLE], timeout=15, check=False)


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]))
