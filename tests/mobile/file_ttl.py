#!/usr/bin/env python3
"""One unmodified file grant naturally expires while its original Shell stays usable."""
import argparse
from copy import deepcopy
import json
import os
from pathlib import Path
import signal
import sys
import time
from uuid import UUID, uuid4

sys.dont_write_bytecode = True
from device_handoff import Bridge, Fixture, FixtureCleanup, Request, private_json, wait_for

TTL_MS = 15000
BEFORE = b"printf X >> khor-qa-effect; printf '%s' $$ > original-pid; printf 'TTL_%s\\n' BEFORE\r"
AFTER = b"printf Y >> ttl-after-effect; printf 'TTL_%s\\n' AFTER\r"
BODY = b"Khor isolated device QA\n"
PHASE = "setup"
FAILED_PHASE = None


def mark(phase):
    global PHASE
    PHASE = phase
    print(json.dumps(dict(scope="natural-file-ttl", stage=phase)), flush=True)


def identity(path):
    info = path.lstat()
    if path.is_symlink() or not path.is_file():
        raise RuntimeError("fixture file is not regular")
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns


def publication(fixture):
    record = FixtureCleanup._load(fixture.store / "catalog.json")
    if record.get("node") != fixture.node_id:
        raise RuntimeError("publication owner changed")
    entries = [p for p in record["publications"] if p["kind"] == "file" and p["id"] == "qa-document"]
    if len(entries) != 1 or entries[0]["source"] != str((fixture.root / "synthetic.txt").resolve()):
        raise RuntimeError("synthetic file publication changed")
    return record, entries[0]


def clock_consistent(origin, *, wall=time.time, clock=time.monotonic):
    # Stricter than the catalog's 250ms backward-clock rejection tolerance.
    # Capture before service startup, so a clock refusal cannot masquerade as TTL.
    if abs((wall() * 1000 - origin[0]) - (clock() - origin[1]) * 1000) > 100:
        raise RuntimeError("clock discontinuity is not natural expiry")


class GrantSnapshot:
    def __init__(self, fixture):
        clock_consistent(fixture.ttl_clock)
        self.record, entry = publication(fixture)
        grants = [grant for grant in entry["grants"] if grant["subject"] == fixture.actor]
        if (len(grants) != 1 or len(entry["grants"]) != 1
                or grants[0]["gateway"] != self.record["gateway"]):
            raise RuntimeError("file grant is not unique in the original epoch")
        self.grant = grants[0]
        if (set(self.grant) != {"subject", "admission", "gateway", "issued_ms", "until_ms", "id"}
                or any(type(self.grant[key]) is not int or self.grant[key] < 0 for key in ("issued_ms", "until_ms"))
                or self.grant["until_ms"] - self.grant["issued_ms"] != TTL_MS
                or not FixtureCleanup._valid_id(self.grant["id"])
                or not FixtureCleanup._valid_id(self.grant["admission"])):
            raise RuntimeError("file grant lifetime or identity mismatch")
        self.catalog_identity = identity(fixture.store / "catalog.json")
        self.source_identity = identity(fixture.root / "synthetic.txt")
        self.session_bytes = (fixture.lab.root / "sessions" / fixture.session["id"] / "session.json").read_bytes()
        self.processes = tuple(fixture.lab.processes) + (fixture.gateway,)

    def unchanged(self, fixture):
        clock_consistent(fixture.ttl_clock)
        record, _ = publication(fixture)
        session = fixture.lab.root / "sessions" / fixture.session["id"] / "session.json"
        if (record != self.record or identity(fixture.store / "catalog.json") != self.catalog_identity
                or identity(fixture.root / "synthetic.txt") != self.source_identity
                or session.read_bytes() != self.session_bytes
                or any(process.poll() is not None for process in self.processes)):
            raise RuntimeError("file, grant, gateway or original session changed")


def issue_once(fixture):
    _, entry = publication(fixture)
    if entry["grants"]:
        raise RuntimeError("file was already granted")
    before_ms = int(time.time() * 1000)
    fixture.run("khor-peer", "grant-resource", fixture.store, "file", "qa-document", fixture.actor, TTL_MS)
    snapshot = GrantSnapshot(fixture)
    if not before_ms <= snapshot.grant["issued_ms"] <= int(time.time() * 1000) < snapshot.grant["until_ms"]:
        raise RuntimeError("file grant was not observed in its live interval")
    return snapshot


def wait_expiry(grant, *, wall=time.time, clock=time.monotonic, pause=time.sleep):
    """Observe the existing deadline; clock jumps and stalled clocks are not expiry."""
    wall_start, mono_start = wall() * 1000, clock()
    remaining_ms = grant["until_ms"] - wall_start
    if remaining_ms <= 0:
        raise RuntimeError("baseline file read was not before expiry")
    mono_until = mono_start + remaining_ms / 1000
    while True:
        now_wall, now_mono = wall() * 1000, clock()
        if abs((now_wall - wall_start) - (now_mono - mono_start) * 1000) > 100:
            raise RuntimeError("clock discontinuity is not natural expiry")
        if now_wall >= grant["until_ms"] and now_mono >= mono_until:
            return round((now_mono - mono_start) * 1000)
        if now_mono >= mono_until + 8:
            raise TimeoutError("natural expiry was not reached")
        pause(.05)


def original_receipts(fixture):
    directory = fixture.lab.root / "sessions" / fixture.session["id"] / "receipts"
    return {path.name: path.read_bytes() for path in directory.iterdir()}


def verify_after(fixture, snapshot, original, count):
    snapshot.unchanged(fixture)
    if fixture.verify() != count + 1:
        raise RuntimeError("planned new input or its receipt was not unique")
    if (fixture.lab.root / "ttl-after-effect").read_bytes() != b"Y":
        raise RuntimeError("terminal did not stay writable exactly once")
    current = original_receipts(fixture)
    if any(current.get(name) != value for name, value in original.items()):
        raise RuntimeError("original input receipt changed")
    if sorted(path.name for path in (fixture.lab.root / "sessions").iterdir()) != [fixture.session["id"]]:
        raise RuntimeError("a second session appeared")


def terminal_grant(fixture, actor, store):
    fixture.pair(actor)
    fixture.run("khor-route", "pair", store, fixture.node_id)
    # File authorization is deliberately absent until issue_once.
    fixture.run("khor-peer", "grant-terminal", fixture.store, fixture.lab.root, actor, fixture.session["id"], "write")
    _, entry = publication(fixture)
    return dict(actor=actor, node=fixture.node_id, session=fixture.session["id"],
                generation=fixture.session["generation"], attachment="natural-file-ttl", write=True,
                bind="127.0.0.1:0", hint=fixture.hint,
                file=dict(resource="qa-document", generation=entry["generation"]))


def bound_terminal_launch(launch, binding, task):
    selected = launch["selection"]
    if (selected.get("task") is not None or not isinstance(task, dict)
            or set(task) != {"node", "store", "task"} or not isinstance(binding, dict)
            or set(binding) != {"task", "revision", "node", "session", "generation"}
            or binding["task"] != task or task["node"] != selected["node"]
            or type(binding["revision"]) is not int or binding["revision"] != 1
            or any(binding[key] != selected[key] for key in ("node", "session", "generation"))):
        raise RuntimeError("terminal binding is not the exact original Task and Shell")
    # Task queries reject selection.task. Keep their original envelope intact;
    # only the terminal Open receives its own exact, immutable binding copy.
    terminal = deepcopy(launch)
    terminal["selection"]["task"] = deepcopy(binding)
    return terminal


def headless(fixture):
    bridge = Bridge(fixture.binary)
    store = fixture.root / "client"
    actor = fixture.run("khor-route", "init", store)["id"]
    selection = terminal_grant(fixture, actor, store)
    launch = dict(version=1, store=str(store), network=False, selection=selection)
    def task(op, **fields):
        reply = bridge.task(Request.packet(dict(launch=launch, action=dict(op=op, **fields))))
        if reply.code != 0:
            raise RuntimeError("Task operation failed")
        return json.loads(bytes(reply.data[:reply.length]))
    info = task("info")
    created = task("submit", store=info["store"], request="natural-file-ttl", goal="Synthetic natural expiry")
    bound = task("bind", task=created["task"], revision=created["revision"])
    terminal_launch = bound_terminal_launch(launch, bound["binding"], created["task"])
    view = bridge.open(Request.packet(terminal_launch))
    if view.code != 0:
        raise RuntimeError("original terminal attach failed")
    try:
        mark("ungranted-file")
        bridge.act(view, "file", offset=0, expected=-9)
        original = bridge.act(view, "input", bytes=list(BEFORE))
        wait_for(lambda: bridge.act(view, "receipt", request=original["request"])["delivered"])
        wait_for(lambda: (fixture.lab.root / "original-pid").read_text() == str(fixture.session["shell_pid"]))
        count = fixture.verify()
        receipts = original_receipts(fixture)
        mark("before-expiry")
        snapshot = issue_once(fixture)
        before = bridge.act(view, "file", offset=0)["value"]
        if (bytes(before["bytes"]) != BODY or not before["eof"] or before["node"] != fixture.node_id
                or before["resource"] != "qa-document" or before["generation"] != selection["file"]["generation"]):
            raise RuntimeError("original file did not read before expiry")
        snapshot.unchanged(fixture)
        mark("wait-natural-expiry")
        waited = wait_expiry(snapshot.grant)
        snapshot.unchanged(fixture)
        mark("expired-file-denied")
        bridge.act(view, "file", offset=0, expected=-9)
        bridge.act(view, "read", cursor=0)
        mark("task-after-expiry")
        if task("inspect", task=created["task"]) != bound:
            raise RuntimeError("file expiry changed the Task")
        mark("terminal-after-expiry")
        after = bridge.act(view, "input", bytes=list(AFTER))
        wait_for(lambda: bridge.act(view, "receipt", request=after["request"])["delivered"])
        wait_for(lambda: (fixture.lab.root / "ttl-after-effect").read_bytes() == b"Y")
        verify_after(fixture, snapshot, receipts, count)
        return waited
    finally:
        if bridge.close(view.handle) != 0:
            raise RuntimeError("terminal handle did not close")


def simulator(fixture, device):
    sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "apps/mobile/ios/Tests"))
    from remote_smoke import BUNDLE, simulator as sim
    device = str(UUID(device)).upper()
    booted = json.loads(sim("list", "devices", "booted", "-j"))["devices"]
    if not any(row["udid"].upper() == device and row["name"].startswith("Khor-P45-")
               for rows in booted.values() for row in rows):
        raise RuntimeError("requires the explicit disposable simulator")
    data = Path(sim("get_app_container", device, BUNDLE, "data"))
    support, docs = data / "Library/Application Support", data / "Documents"
    for path in (support, docs):
        path.mkdir(parents=True, exist_ok=True)
        if any(path.iterdir()):
            raise RuntimeError("requires a fresh simulator installation")
    store = support / "device"
    actor = fixture.run("khor-route", "init", store)["id"]
    target = terminal_grant(fixture, actor, store)
    private_json(support / "mobile-selection.json", target)
    nonce = uuid4().hex
    private_json(support / "file-ttl-once.json", dict(nonce=nonce, target=target))
    def wait_marker(name, seconds=20):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if (docs / "file-ttl-failed").exists():
                phase = (docs / "file-ttl-failed").read_text()
                if phase in {"authorization", "task", "ungranted-file", "original-input", "before-expiry",
                             "natural-expiry", "terminal-after-expiry", "task-after-expiry",
                             "ungranted-file-request", "ungranted-file-response", "ungranted-file-dismiss",
                             "before-expiry-request", "before-expiry-response", "before-expiry-dismiss",
                             "natural-expiry-request", "natural-expiry-response", "natural-expiry-dismiss"}:
                    mark("ios-failed-" + phase)
                raise RuntimeError("iOS expiry fixture failed")
            if (docs / name).is_file(): return
            time.sleep(.05)
        raise TimeoutError("iOS expiry checkpoint deadline")
    try:
        sim("launch", device, BUNDLE, "--file-ttl-fixture", nonce)
        mark("ios-original-terminal")
        # Several individually bounded UI/RPC setup steps precede this marker.
        # This administrative bound does not reset a product operation budget.
        wait_marker("terminal-ready", seconds=90)
        count = fixture.verify()
        if count != 1 or (fixture.lab.root / "original-pid").read_text() != str(fixture.session["shell_pid"]):
            raise RuntimeError("iOS original input was not unique")
        receipts = original_receipts(fixture)
        mark("before-expiry")
        snapshot = issue_once(fixture)
        (docs / "grant-issued").touch(exist_ok=False)
        wait_marker("before-complete")
        snapshot.unchanged(fixture)
        mark("wait-natural-expiry")
        waited = wait_expiry(snapshot.grant)
        snapshot.unchanged(fixture)
        (docs / "after-expiry").touch(exist_ok=False)
        mark("ios-expired-file-denied")
        wait_marker("file-ttl-result")
        if (docs / "file-ttl-result").read_text() != "PASS":
            raise RuntimeError("iOS file denial was not verified")
        verify_after(fixture, snapshot, receipts, count)
        return waited
    finally:
        sim("terminate", device, BUNDLE)


def main():
    global FAILED_PHASE
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("headless", "simulator"))
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--sim")
    args = parser.parse_args()
    if not __debug__: parser.error("requires assertions")
    if (args.mode == "simulator") != bool(args.sim):
        parser.error("only simulator mode requires an explicit new test UDID")
    if args.sim:
        args.sim = str(UUID(args.sim)).upper()
    fixture = Fixture(args.bin.absolute(), args.root.absolute())
    fixture.ttl_clock = time.time() * 1000, time.monotonic()
    def interrupted(*_): raise RuntimeError("fixture interrupted")
    for number in (signal.SIGTERM, signal.SIGINT, signal.SIGALRM):
        signal.signal(number, interrupted)
    signal.alarm(180)
    try:
        fixture.start()
        waited = simulator(fixture, args.sim) if args.mode == "simulator" else headless(fixture)
        private_json(fixture.root / "result.json", dict(passed=True, mode=args.mode,
            natural_file_expiry=True, unchanged_file_and_grant=True, ttl_ms=TTL_MS, wait_ms=waited,
            exact_file_denied=True, same_shell=True, original_receipt_unchanged=True,
            task_still_usable=True, terminal_read_write_after_expiry=True, sessions=1))
    except Exception:
        FAILED_PHASE = PHASE
        raise
    finally:
        signal.alarm(0)
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        mark("cleanup")
        fixture.close()
    mark("scenario_and_cleanup_complete")


if __name__ == "__main__":
    try: main()
    except Exception as error:
        print(json.dumps(dict(scope="natural-file-ttl", passed=False, stage=FAILED_PHASE or PHASE, failure=type(error).__name__)), flush=True)
        sys.exit(1)
