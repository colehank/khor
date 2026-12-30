#!/usr/bin/env python3
"""iOS-origin TaskRef -> independent real desktop window -> original Shell.

Only simulator mode accesses an exclusively created simulator. Phone mode never
accesses a device: its operator supplies a public identity and private checkpoints.
"""
import argparse
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import platform
import plistlib
import select
import signal
import subprocess
import sys
import time
from uuid import UUID, uuid4

sys.dont_write_bytecode = True
from device_handoff import Fixture, FixtureCleanup, actor_id, private_json, wait_for

REPO = Path(__file__).resolve().parents[2]
DESKTOP_DRIVER = REPO / "tests/desktop/task_context_gui.py"
BUNDLE = "dev.khor.rebuild.terminal"
MOBILE_LINE = "printf '%s' $$ > original-pid; printf X >> khor-qa-effect; printf 'KHOR_TASK_GUI_%s\\n' SYNTHETIC\r"
DESKTOP_LINE = "printf '%sX' $$ >> desktop-proof"
EVENTS = [("client", "provider", "identity"), ("provider", "client", "ready"),
          ("client", "provider", "observed"), ("provider", "client", "transferred"),
          ("client", "provider", "delivered"), ("provider", "client", "receipt_verified"),
          ("client", "provider", "revoke"), ("provider", "client", "revoked"),
          ("client", "provider", "cleared"), ("provider", "client", "verified"),
          ("client", "provider", "client_closed"), ("provider", "client", "provider_closed")]


def emit(event, **fields):
    print(json.dumps(dict(event=event, **fields)), flush=True)


def read_event(stream, expected, seconds=30):
    if not select.select([stream], [], [], seconds)[0]:
        raise TimeoutError("owned role deadline")
    line = stream.readline(16385)
    if line == "":
        raise EOFError("owned role closed its protocol stream")
    if len(line) > 16384:
        raise RuntimeError("oversized role event")
    value = json.loads(line)
    if not isinstance(value, dict) or value.get("event") != expected:
        raise RuntimeError("out of order role event")
    return value


class ProviderPreparationError(RuntimeError):
    def __init__(self, reason, exit_code):
        super().__init__("owned provider preparation failed")
        self.reason = reason if reason in {"closed_before_mobile_ready", "preparation_timeout", "invalid_preparation_event"} else "invalid_preparation_event"
        self.exit_code = exit_code if type(exit_code) is int else None


def provider_ready(process, seconds, *, clock=time.monotonic):
    end = clock() + seconds
    try:
        value = read_event(process.stdout, "mobile_ready", seconds=max(0, end - clock()))
        if set(value) != {"event"}:
            raise RuntimeError("unexpected provider preparation fields")
        if clock() >= end:
            raise TimeoutError("provider ready arrived after preparation deadline")
        return value
    except (EOFError, TimeoutError, ValueError, RuntimeError) as error:
        reason = ("closed_before_mobile_ready" if isinstance(error, EOFError) else
                  "preparation_timeout" if isinstance(error, TimeoutError) else "invalid_preparation_event")
        code = process.poll()
        if isinstance(error, EOFError) and code is None:
            # stdout EOF can race waitpid. Observe only this Popen, within the
            # remaining original preparation budget; never allocate another wait.
            try:
                code = process.wait(timeout=max(0, end - clock()))
            except subprocess.TimeoutExpired:
                pass
        raise ProviderPreparationError(reason, code) from None


def failure_report(error):
    if isinstance(error, ProviderPreparationError):
        return dict(event="failed", phase="provider_preparation", reason=error.reason, exit_code=error.exit_code)
    return dict(event="failed", kind=type(error).__name__)


def wait_checkpoint(path, *, failure=None, seconds=90):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if failure is not None and failure.exists():
            raise RuntimeError("iOS fixture failed")
        if path.is_file() and not path.is_symlink():
            return
        time.sleep(.05)
    raise TimeoutError("mobile checkpoint deadline")


def task_reference(value, node, store):
    if (not isinstance(value, dict) or set(value) != {"node", "store", "task"}
            or any(not FixtureCleanup._valid_id(v) for v in value.values())
            or value["node"] != node or value["store"] != store):
        raise RuntimeError("mobile TaskRef scope mismatch")
    return value


def check_single_session(fixture):
    names = sorted(path.name for path in (fixture.lab.root / "sessions").iterdir())
    if names != [fixture.session["id"]]:
        raise RuntimeError("unexpected additional session")


def next_request(offer):
    value = offer.get("offer")
    number = value.get("sequence") if isinstance(value, dict) else None
    if type(number) is not int or not 0 < number <= 2**64 - 1:
        raise RuntimeError("next original request is unavailable")
    return number


def desktop_receipt(lab, session, sequence):
    receipt = lab.receipt_delivered(session, sequence)
    if receipt != dict(generation=session["generation"],
                       digest=hashlib.sha256((DESKTOP_LINE + "\r").encode()).hexdigest(), state="delivered"):
        raise RuntimeError("desktop original receipt mismatch")
    return receipt


def transfer_writer(fixture, desktop, original_count, deny_old):
    fixture.run("khor-peer", "revoke-terminal", fixture.store, fixture.actor, fixture.session["id"])
    deny_old()
    if fixture.verify() != original_count or (fixture.lab.root / "forbidden-mobile-effect").exists():
        raise RuntimeError("withdrawn mobile writer produced an effect")
    fixture.run("khor-peer", "revoke-terminal", fixture.store, desktop, fixture.session["id"])
    fixture.run("khor-peer", "grant-terminal", fixture.store, fixture.lab.root, desktop, fixture.session["id"], "write")


def small_bytes(path):
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    with os.fdopen(descriptor, "rb") as source:
        value = source.read(1025)
    if len(value) > 1024:
        raise RuntimeError("oversized synthetic proof")
    return value


def actual_engine(path):
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    with os.fdopen(descriptor, "rb") as source:
        data = source.read(262145)
    if len(data) > 262144 or json.loads(data).get("terminal_engine") != "libghostty-vt":
        raise RuntimeError("actual desktop did not report libghostty-vt")


class Simulator:
    def __init__(self, app, model):
        self.app, self.model, self.device = app, model, None

    @staticmethod
    def call(*args, timeout=180):
        return subprocess.check_output(["xcrun", "simctl", *map(str, args)],
                                       timeout=timeout, text=True).strip()

    def start(self, fixture):
        self.device = str(UUID(self.call("create", "Khor-P45-Handoff-" + uuid4().hex[:12], self.model)))
        self.call("bootstatus", self.device, "-b")
        self.call("install", self.device, self.app)
        data = Path(self.call("get_app_container", self.device, BUNDLE, "data"))
        self.support, self.docs = data / "Library/Application Support", data / "Documents"
        for directory in (self.support, self.docs):
            directory.mkdir(parents=True, exist_ok=True)
            if any(directory.iterdir()):
                raise RuntimeError("simulator installation was not fresh")
        store = self.support / "device"
        actor = fixture.run("khor-route", "init", store)["id"]
        fixture.pair(actor)
        fixture.run("khor-route", "pair", store, fixture.node_id)
        fixture.grant()
        catalog = fixture.run("khor-route", "catalog", store, "127.0.0.1:0", fixture.node_id, fixture.hint)
        document = next(e for e in catalog["entries"] if e["kind"] == "file")
        target = dict(actor=actor, node=fixture.node_id, session=fixture.session["id"],
                      generation=fixture.session["generation"], attachment="ios-handoff", write=True,
                      bind="127.0.0.1:0", hint=fixture.hint,
                      file=dict(resource=document["resource"], generation=document["generation"]))
        private_json(self.support / "mobile-selection.json", target)
        nonce = uuid4().hex
        private_json(self.support / "handoff-once.json", dict(nonce=nonce, target=target))
        self.call("launch", self.device, BUNDLE, "--task-fixture", nonce)
        wait_checkpoint(self.docs / "handoff-ready", failure=self.docs / "handoff-failed")
        return json.loads((self.docs / "mobile-task.json").read_text())

    def old_writer_denied(self):
        (self.docs / "writer-revoked").touch(exist_ok=False)
        wait_checkpoint(self.docs / "old-writer-denied", failure=self.docs / "handoff-failed", seconds=20)
        if (self.docs / "old-writer-denied").read_text() != "PASS":
            raise RuntimeError("original iOS binding was not denied")

    def close(self):
        if self.device:
            try:
                self.call("shutdown", self.device, timeout=5)
            finally:
                self.call("delete", self.device, timeout=5)


def provider(args):
    fixture = Fixture(args.bins, args.root, listen=args.listen, origin=args.relay_origin)
    # Both the native Swift line and the ordinary phone Return use this exact
    # TaskRef command with CR, not the standalone fixture's shorter LF command.
    fixture.expected_input = MOBILE_LINE.encode()
    simulator = Simulator(args.sim_app, args.model) if args.sim_app else None
    serial = 0
    def rpc(action):
        nonlocal serial
        serial += 1
        path = fixture.root / f"task-check-{serial}.json"
        private_json(path, action)
        value = fixture.run("khor-task", "admin", fixture.store, path)
        if value.get("state") != "confirmed":
            raise RuntimeError("owned task action refused")
        return value["value"]
    try:
        fixture.start()
        if simulator:
            reference = simulator.start(fixture)
        else:
            fixture.pair(args.actor)
            private_json(args.root / "mobile-input.json", dict(command_once=MOBILE_LINE.rstrip("\r")))
            print("mobile_pair_checkpoint", file=sys.stderr, flush=True)
            wait_checkpoint(args.root / "operator-paired", seconds=900)
            fixture.grant()
            print("mobile_task_and_single_input_checkpoint", file=sys.stderr, flush=True)
            wait_checkpoint(args.root / "operator-ready", seconds=900)
            reference = FixtureCleanup._load(args.root / "mobile-task.json")
        generation = rpc({"op": "info"})["identity"]["generation"]
        task = task_reference(reference, fixture.node_id, generation)
        progress = rpc({"op": "inspect", "task": task})
        if progress["task"] != task or progress["revision"] != 1 or progress["latest_run"] is not None:
            raise RuntimeError("mobile original Task changed")
        count = fixture.verify()
        if simulator and count != 1:
            raise RuntimeError("simulator sent additional input")
        if small_bytes(fixture.lab.root / "original-pid") != str(fixture.session["shell_pid"]).encode():
            raise RuntimeError("mobile input did not reach the original Shell")
        check_single_session(fixture)
        records = fixture.lab.root / "sessions" / fixture.session["id"] / "receipts"
        originals = {path.name: path.read_bytes() for path in records.iterdir()}
        session_path = records.parent / "session.json"
        original_session = session_path.read_bytes()
        binding = dict(task=task, revision=1, node=fixture.node_id,
                       session=fixture.session["id"], generation=fixture.session["generation"])
        emit("mobile_ready")
        actor = actor_id(read_event(sys.stdin, "identity")["actor"])
        if actor in {fixture.actor, fixture.node_id}:
            raise RuntimeError("desktop identity is not independent")
        fixture.run("khor-peer", "pair", fixture.store, actor)
        fixture.run("khor-peer", "grant-terminal", fixture.store, fixture.lab.root, actor, fixture.session["id"], "read")
        rpc({"op": "progress_access", "task": task, "allowed": True})
        emit("ready", node=fixture.node_id, hint=fixture.hint, task=task, binding=binding)
        read_event(sys.stdin, "observed")
        if (fixture.lab.root / "desktop-proof").exists():
            raise RuntimeError("read-only desktop caused an effect")
        sequence = next_request(fixture.lab.call({"WriteOffer": fixture.lab.target(fixture.session)}))
        def denied():
            if simulator:
                simulator.old_writer_denied()
            else:
                print("mobile_old_writer_denial_checkpoint", file=sys.stderr, flush=True)
                wait_checkpoint(args.root / "operator-old-writer-denied", seconds=20)
        transfer_writer(fixture, actor, count, denied)
        emit("transferred")
        read_event(sys.stdin, "delivered")
        expected = (str(fixture.session["shell_pid"]) + "X").encode()
        wait_for(lambda: small_bytes(fixture.lab.root / "desktop-proof") == expected)
        receipt = desktop_receipt(fixture.lab, fixture.session, sequence)
        fixture.expected_input = MOBILE_LINE.encode() + (DESKTOP_LINE + "\r").encode()
        if fixture.verify() != count + 1:
            raise RuntimeError("unexpected additional desktop input")
        emit("receipt_verified")
        read_event(sys.stdin, "revoke")
        fixture.run("khor-peer", "revoke-terminal", fixture.store, actor, fixture.session["id"])
        emit("revoked")
        read_event(sys.stdin, "cleared")
        if small_bytes(fixture.lab.root / "desktop-proof") != expected:
            raise RuntimeError("revoked desktop changed the original effect")
        if desktop_receipt(fixture.lab, fixture.session, sequence) != receipt:
            raise RuntimeError("original desktop receipt changed after withdrawal")
        if session_path.read_bytes() != original_session or any((records / name).read_bytes() != value for name, value in originals.items()):
            raise RuntimeError("original authority or receipt was changed")
        check_single_session(fixture)
        private_json(args.root / "result.json", dict(passed=True, task_origin="ios_simulator" if simulator else "iphone_operator",
            task_ref_without_run=True, same_shell=True, no_second_session=True,
            mobile_original_receipts=count, desktop_original_receipt=True, old_writer_denied=True,
            real_keyboard="unmeasured", clipboard_transfer="unmeasured"))
        emit("verified")
        read_event(sys.stdin, "client_closed")
    finally:
        signal.alarm(0)
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        try:
            fixture.close()
        finally:
            if simulator:
                simulator.close()
    emit("provider_closed")


def local(args):
    args.root.mkdir(mode=0o700)
    children = {}
    def launch(role, command):
        fd = os.open(args.root / (role + ".stderr"), os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "w") as log:
            process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, text=True)
        children[role] = process
        return process
    try:
        command = [sys.executable, "-B", str(Path(__file__).resolve()), "provider", "--bins", str(args.bins),
                   "--root", str(args.root / "provider"), "--listen", args.listen, "--model", args.model]
        if args.sim_app:
            command += ["--sim-app", str(args.sim_app)]
        else:
            command += ["--actor", args.actor]
        if args.relay_origin:
            command += ["--relay-origin", args.relay_origin]
        owner = launch("provider", command)
        provider_ready(owner, seconds=900 if args.mode == "phone" else 300)
        emit("mobile_ready")
        command = [sys.executable, "-B", str(DESKTOP_DRIVER), "client", "--bins", str(args.bins),
                   "--root", str(args.root / "client")]
        if args.relay_origin:
            command += ["--network", str(args.root / "provider/network.json")]
        launch("client", command)
        for sender, receiver, expected in EVENTS:
            value = read_event(children[sender].stdout, expected)
            if expected == "observed":
                actual_engine(args.root / "client/report.json")
            children[receiver].stdin.write(json.dumps(value) + "\n")
            children[receiver].stdin.flush()
            emit(expected)
        if any(child.wait(timeout=15) != 0 for child in children.values()):
            raise RuntimeError("owned role failed")
        private_json(args.root / "result.json", dict(passed=True, ios_created_task=True,
                     real_desktop_window=True, terminal_engine="libghostty-vt"))
    finally:
        for child in children.values():
            if child.poll() is None:
                child.terminate()
        for child in children.values():
            try:
                child.wait(timeout=30)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait(timeout=5)
                raise RuntimeError("owned role cleanup deadline")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("simulator", "phone", "provider"))
    parser.add_argument("--bins", type=Path, required=True)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--sim-app", type=Path)
    parser.add_argument("--model", default="iPhone 17e")
    parser.add_argument("--actor")
    parser.add_argument("--listen", default="127.0.0.1")
    parser.add_argument("--relay-origin")
    args = parser.parse_args()
    if not __debug__:
        parser.error("requires assertions")
    args.bins, args.root = args.bins.absolute(), args.root.absolute()
    if args.mode == "simulator" and not args.sim_app:
        parser.error("simulator requires its explicit test-only app")
    if args.sim_app:
        if args.mode == "phone" or args.relay_origin or args.listen != "127.0.0.1":
            parser.error("automated simulator mode uses owned loopback only")
        args.sim_app = args.sim_app.absolute()
        with (args.sim_app / "Info.plist").open("rb") as source:
            if plistlib.load(source).get("CFBundleIdentifier") != BUNDLE:
                raise RuntimeError("unexpected simulator test package")
    else:
        actor_id(args.actor or "")
        if not args.relay_origin and ipaddress.ip_address(args.listen).is_loopback:
            parser.error("phone requires a concrete reachable lab interface or explicit HTTPS relay")
    if args.mode != "provider" and platform.system() != "Darwin":
        parser.error("local real desktop client requires logged-in macOS")
    def interrupted(*_):
        raise RuntimeError("owned fixture interrupted")
    signal.signal(signal.SIGTERM, interrupted)
    signal.signal(signal.SIGINT, interrupted)
    signal.signal(signal.SIGALRM, interrupted)
    if args.mode == "provider":
        signal.alarm(900)
    provider(args) if args.mode == "provider" else local(args)


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        print(json.dumps(failure_report(error)), file=sys.stderr, flush=True)
        sys.exit(1)
