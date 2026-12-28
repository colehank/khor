"""The fsync interposer is loaded only by the fresh test Host."""
import json
from pathlib import Path
import time
from verify import wait_for, wire

CASES = ("highwater-pause", "reserve-pause", "highwater-error", "reserve-error",
         "reserve-release", "reserve-generation", "reserve-crash")


def check_reservation(lab, session, gate, mode):
    directory = lab.root / "sessions" / session["id"]
    record = directory / "session.json"
    snapshot = record.read_bytes()
    host = json.loads(snapshot)["endpoint"]
    entered, release = (Path(str(gate) + ext) for ext in (".entered", ".release"))
    effect = lab.root / "result"
    target = lab.target(session, request="1")
    payload = dict(target, bytes=list(b"printf X >> result\n"))
    controlled = mode == "reserve-release"
    if controlled:
        info = lab.call({"TerminalInfo": lab.target(session)})
        lease = lab.call({"AcquireController": lab.target(session, epoch=info["controller_epoch"],
                                                         controller="pending")})
        proof = dict(epoch=lease["epoch"], token="pending")
        command = {"InputControlled": dict(payload, proof=proof, intent="original")}
        query = {"ReceiptOffered": dict(target, intent="original")}
    else:
        command = {"Input": payload}
        query = {"Receipt": target}

    def pending(op):
        value = lab.call(op)
        assert (value["receipt"] if controlled else value)["state"] == "unknown"

    capacity = {"Read": lab.target(session, cursor=2**64-1)}
    pending(command)
    wait_for(entered.exists)
    start = time.monotonic()
    assert not lab.read(session)["exited"]
    read_ms = round(1000 * (time.monotonic() - start), 2)
    assert lab.call(capacity)["input_ready"] is False
    assert json.loads((directory / "input-highwater.json").read_text()) == 1
    assert not effect.exists()
    pending(query)
    pending(command)  # Same token must not run again or report completion.
    conflict = {name: dict(body, bytes=[65]) for name, body in command.items()}
    assert not wire(lab.endpoint(), conflict)["ok"]
    assert not wire(lab.endpoint(), {"Input": lab.target(session, request="2", bytes=[65])})["ok"]
    assert not (directory / "receipts" / "2").exists()

    if controlled:
        lab.call({"ReleaseController": lab.target(session, proof=proof)})
    if mode == "reserve-generation":
        record.write_text(json.dumps(dict(json.loads(snapshot), generation="replacement")))
    try:
        release.touch()
        if mode == "reserve-crash":
            wait_for(lambda: not Path("/proc", str(session["host_pid"])).exists())
            previous = lab.processes[-1]
            previous.terminate()
            previous.wait(timeout=5)
            lab.start()
            lab.ready()
            assert lab.call({"CreateReceipt": {"request": "create"}})["session"] == session
            pending(query)
            assert not effect.exists() and len(list((lab.root / "sessions").iterdir())) == 1
            return read_ms
        # Observe the original Host directly while a changed generation makes
        # Node correctly refuse the old identity. No authority is reissued.
        wait_for(lambda: wire(host, capacity)["value"]["input_ready"])
    finally:
        if mode == "reserve-generation":
            record.write_bytes(snapshot)
    if mode.endswith("-pause"):
        assert lab.call(query)["state"] == "delivered"
        assert lab.call(command)["state"] == "delivered"
        expected = b"XY"
    else:
        if mode.endswith("-error"):
            assert Path(str(gate) + ".failed").exists()
        pending(query)
        pending(command)
        expected = b"Y"
    assert lab.input(session, 2, "printf Y >> result; printf 'FINISHED\\n'\n")["state"] == "delivered"
    lab.until_text(session, "FINISHED\r\n")
    assert effect.read_bytes() == expected, "unexpected, missing or replayed input"
    assert json.loads((directory / "input-highwater.json").read_text()) == 2
    return read_ms
