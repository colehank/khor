"""Provision the disposable simulator identity and verify real remote operations."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import time

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[4] / "tests/mobile"))
from transport import devices

BUNDLE = "dev.khor.rebuild.terminal"


def simulator(*args):
    return subprocess.check_output(["xcrun", "simctl", *args], text=True, timeout=30).strip()


def main(sim, binary, evidence):
    data = Path(simulator("get_app_container", sim, BUNDLE, "data"))
    support = data / "Library/Application Support"
    support.mkdir(parents=True, exist_ok=True)
    docs = data / "Documents"
    docs.mkdir(exist_ok=True)
    parent = Path.home() / "Khor/mobile-test"
    parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with devices(binary.resolve(), parent, support / "device") as (launch, lab, session, permit, _):
        permit()
        # The device creates its own key inside this disposable application
        # container. The profile contains no credential and grants no access.
        profile = support / "mobile-selection.json"
        with profile.open("x") as config:
            json.dump(launch["selection"], config)
        simulator("launch", sim, BUNDLE)
        try:
            deadline = time.monotonic() + 50
            revoked = False
            while time.monotonic() < deadline:
                if (docs / "revoke").exists() and not revoked:
                    permit(False)
                    revoked = True
                if (docs / "remote-result").exists():
                    status = (docs / "remote-result").read_text()
                    if status != "PASS":
                        raise RuntimeError(status)
                    break
                time.sleep(0.05)
            else:
                raise RuntimeError("no simulator result")
            assert revoked
            assert (lab.root / "side-effect").read_bytes() == b"X"
            history = lab.call({"History": {"session": session["id"]}})
            assert history["session"]["shell_pid"] == session["shell_pid"]
            evidence.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(docs / "remote.png", evidence / "remote.png")
            print(json.dumps(dict(simulator=True, transport="authenticated loopback QUIC",
                                  file_bytes=20480, lifecycle_callback=True,
                                  path_callback=True, same_pid=True, input_side_effects=1,
                                  revoked="cleared", snapshot=str(evidence / "remote.png"))))
        finally:
            subprocess.run(["xcrun", "simctl", "terminate", sim, BUNDLE], timeout=15, check=False)


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]))
