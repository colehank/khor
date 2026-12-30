#!/usr/bin/env python3
"""Owned synthetic phone fixture; no device access and no phone Input dispatch."""
import argparse
import hashlib
import ipaddress
import itertools
import json
import os
from pathlib import Path
import re
import selectors
import signal
import stat
import subprocess
import sys
import time
from urllib.parse import urlsplit

sys.dont_write_bytecode = True
from transport import Bridge, Request, Lab, wire, wait_for
from fixture_cleanup import FixtureCleanup, require_cleanup

if not __debug__:
    raise RuntimeError("acceptance requires assertions")

COMMAND = "printf X >> khor-qa-effect\n"
SPEC_REQUEST = "device-qa-shell"
CURRENT_STAGE = "setup"
FAILED_STAGE = None


def actor_id(value):
    if not re.fullmatch(r"[0-9a-f]{64}", value):
        raise ValueError("expected a synthetic device public key")
    return value


def relay_origin(value):
    url = urlsplit(value)
    if (url.scheme != "https" or not url.hostname or url.username is not None
            or url.password is not None or url.query or url.fragment
            or url.path not in ("", "/") or len(value) > 280
            or not re.fullmatch(r"https://[A-Za-z0-9.\-:\[\]]+/?", value)):
        raise ValueError("expected an explicit HTTPS origin")
    if value.rstrip("/").endswith(":"):
        raise ValueError("expected an explicit HTTPS origin")
    # Validate malformed/non-numeric/out-of-range ports before any process starts.
    _ = url.port
    return value


def private_json(path, value):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "w") as output:
        json.dump(value, output)
        output.write("\n")


def spec_for(root):
    return dict(request=SPEC_REQUEST, cwd=str(root / "runtime"), program="/bin/sh", args=["-i"])


def check_effect(root):
    path = root / "runtime" / "khor-qa-effect"
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    with os.fdopen(fd, "rb") as source:
        info = os.fstat(source.fileno())
        if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid()
                or source.read(3) != b"X"):
            raise RuntimeError("original input effect is missing or duplicated")


class InputContractMismatch(RuntimeError):
    """Fixed category only; never contains observed input or a digest."""


def verify_declared_input(chunks, expected):
    """Match only known synthetic bytes; never recover or export typed input.

    The pump may split/coalesce the declared command, so compare each ordered
    digest with a contiguous nonempty partition of that exact bounded value.
    """
    if (not isinstance(expected, bytes) or not 1 <= len(expected) <= 1024
            or not chunks or len(chunks) > len(expected)
            or [number for number, _ in chunks] != list(range(1, len(chunks) + 1))):
        raise InputContractMismatch("declared synthetic input mismatch")
    reachable = {0}
    for _, digest in chunks:
        reachable = {end for start in reachable for end in range(start + 1, len(expected) + 1)
                     if hashlib.sha256(expected[start:end]).hexdigest() == digest}
        if not reachable:
            raise InputContractMismatch("declared synthetic input mismatch")
    if len(expected) not in reachable:
        raise InputContractMismatch("declared synthetic input mismatch")


def verify_receipts(lab, session, expected_input=None):
    """Read the original receipt contract in this fixture, never emit or replay it."""
    directory = lab.root / "sessions" / session["id"] / "receipts"
    for path in (lab.root, lab.root / "sessions", directory.parent, directory):
        FixtureCleanup._directory(path)
    deadline = time.monotonic() + 8
    paths = list(itertools.islice(directory.iterdir(), 1025))
    if not paths or len(paths) > 1024:
        raise RuntimeError("missing or excessive original receipts")
    for path in paths:
        if not re.fullmatch(r"[1-9][0-9]{0,19}", path.name) or int(path.name) > 2**64 - 1:
            raise RuntimeError("invalid original receipt number")
    paths.sort(key=lambda path: int(path.name))
    chunks = []
    for path in paths:
        if time.monotonic() >= deadline:
            raise TimeoutError("original receipt observation deadline")
        if not re.fullmatch(r"[1-9][0-9]{0,19}", path.name):
            raise RuntimeError("invalid original receipt number")
        record = FixtureCleanup._load(path)
        base = {"generation", "digest", "state"}
        if (not isinstance(record, dict) or record.get("generation") != session["generation"]
                or not isinstance(record.get("digest"), str)
                or not re.fullmatch(r"[0-9a-f]{64}", record["digest"])):
            raise RuntimeError("original receipt identity mismatch")
        target = lab.target(session, request=path.name)
        if set(record) == base and record["state"] == "delivered":
            # The ordinary mobile gateway forwards Action::Input as Op::Input.
            # Its original numbered receipt has no offered intent binding.
            query, expected = {"Receipt": target}, record
        elif set(record) == base | {"offered"} and record["state"] == "intent_bound":
            binding = record["offered"]
            if (not isinstance(binding, dict) or set(binding) != {"intent", "state"}
                    or not FixtureCleanup._valid_id(binding["intent"])
                    or binding["state"] != "delivered"):
                raise RuntimeError("original intent is not confirmed")
            query = {"ReceiptOffered": dict(target, intent=binding["intent"])}
            expected = dict(request=path.name, intent=binding["intent"], receipt=dict(
                generation=session["generation"], digest=record["digest"], state="delivered"))
        else:
            # In particular, never downgrade malformed/unknown offered metadata
            # into a legacy query and never treat unknown as delivered.
            raise RuntimeError("original receipt is not confirmed")
        reply = wire(lab.endpoint(), query, deadline=deadline)
        if reply != dict(ok=True, value=expected):
            raise RuntimeError("original receipt binding mismatch")
        if time.monotonic() >= deadline:
            raise TimeoutError("original receipt observation deadline")
        chunks.append((int(path.name), record["digest"]))
    if expected_input is not None:
        verify_declared_input(chunks, expected_input)
    if time.monotonic() >= deadline:
        raise TimeoutError("original receipt observation deadline")
    return len(paths)


class Fixture:
    def __init__(self, binary, root, *, listen="127.0.0.1", origin=None):
        self.binary, self.root = binary, root
        self.listen, self.origin = str(ipaddress.ip_address(listen)), origin
        if ipaddress.ip_address(self.listen).is_unspecified:
            raise ValueError("choose a concrete lab interface")
        if origin:
            relay_origin(origin)
        self.gateway = None
        self.lab = None
        self.cleanup_owner = None
        self.session = None
        self.actor = None
        self.expected_input = COMMAND.encode()
        self.report = {"verified": [], "operator_attested": [], "physical_network": "unverified"}

    def run(self, name, *args):
        result = subprocess.run([str(self.binary / name), *map(str, args)],
                                env=self.env, capture_output=True, timeout=15)
        if result.returncode or len(result.stdout) > 262144:
            raise RuntimeError("fixture CLI refused")
        return json.loads(result.stdout)

    def start(self):
        self.root.mkdir(mode=0o700)  # Never adopt an existing directory/store.
        for name in ("home", "tmp"):
            (self.root / name).mkdir(mode=0o700)
        self.env = dict(HOME=str(self.root / "home"), TMPDIR=str(self.root / "tmp"),
                        PATH="/usr/bin:/bin:/usr/sbin:/sbin", LANG="C.UTF-8")
        self.lab = Lab(self.root / "runtime", self.binary / "khor-node", self.binary / "khor-session-host")
        self.cleanup_owner = FixtureCleanup(self.lab.root, self.lab.node, self.lab.host, anchor=self.root)
        self.lab.fixture_cleanup = self.cleanup_owner
        self.cleanup_owner.register(spec_for(self.root))  # Before even an uncertain Create.
        stamp = FixtureCleanup._directory(self.root)
        private_json(self.root / "owner.json", dict(identity=list(stamp), spec=spec_for(self.root)))
        node = subprocess.Popen([self.lab.node, "serve", str(self.lab.root), self.lab.host],
                                env=self.env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.lab.processes.append(node)
        self.lab.ready()
        self.session = self.lab.write({"Create": spec_for(self.root)})
        self.store = self.root / "executor"
        self.node_id = self.run("khor-route", "init", self.store)["id"]
        self.run("khor-task", "init", self.store)
        source = self.root / "synthetic.txt"
        fd = os.open(source, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "wb") as output:
            output.write(b"Khor isolated device QA\n")
        self.run("khor-peer", "publish-resource", self.store, "file", "qa-document", source)
        options = []
        bind = f"[{self.listen}]:0" if ":" in self.listen else self.listen + ":0"
        if self.origin:
            config = self.root / "network.json"
            private_json(config, dict(mode="relay_only", relay_url=self.origin))
            options, bind = ["--network", str(config)], "relay"
        self.gateway = subprocess.Popen([str(self.binary / "khor-task"), *options,
                                        "serve", str(self.store), bind, str(self.lab.root)],
                                       env=self.env, stdout=subprocess.PIPE,
                                       stderr=subprocess.DEVNULL, text=True)
        with selectors.DefaultSelector() as ready:
            ready.register(self.gateway.stdout, selectors.EVENT_READ)
            if not ready.select(10):
                raise TimeoutError("fixture gateway startup")
            line = self.gateway.stdout.readline(8193)
        value = json.loads(line)
        if (value["id"] != self.node_id or not isinstance(value["addresses"], list)
                or (not self.origin and not value["addresses"])
                or (self.origin and value["addresses"])):
            raise RuntimeError("fixture gateway identity mismatch")
        self.hint = "relay" if self.origin else value["addresses"][0]

    def pair(self, actor):
        self.actor = actor_id(actor)
        if self.actor == self.node_id:
            raise ValueError("phone and executor must be independent")
        self.run("khor-route", "pair", self.store, self.actor)
        private_json(self.root / "phone-setup.json", dict(
            executor=self.node_id, origin=self.origin, hint=self.hint,
            mode="public-relay-only" if self.origin else "direct",
            session=self.session["id"], generation=self.session["generation"],
            command_once=COMMAND.rstrip("\n"), resource="qa-document"))

    def grant(self):
        self.run("khor-peer", "grant-terminal", self.store, self.lab.root,
                 self.actor, self.session["id"], "write")
        self.run("khor-peer", "grant-resource", self.store, "file", "qa-document", self.actor, 600000)

    def revoke(self):
        self.run("khor-peer", "revoke-terminal", self.store, self.actor, self.session["id"])
        self.run("khor-peer", "grant-resource", self.store, "file", "qa-document", self.actor, 0)

    def verify(self):
        check_effect(self.root)
        try:
            count = verify_receipts(self.lab, self.session, expected_input=self.expected_input)
        except InputContractMismatch:
            self.report["input_contract_verified"] = False
            raise
        self.report["input_contract_verified"] = True
        current = self.lab.call({"History": {"session": self.session["id"]}})["session"]
        if any(current[key] != self.session[key] for key in ("id", "generation", "shell_pid", "host_pid")):
            raise RuntimeError("original Shell changed")
        return count

    def close(self):
        try:
            if self.gateway is not None:
                self.gateway.terminate()
                try:
                    self.gateway.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    self.gateway.kill()
                    self.gateway.wait(timeout=4)
        finally:
            if self.cleanup_owner is not None:
                result = self.cleanup_owner.cleanup()
                self.cleanup_owner.publish(result, self.root / "fixture-cleanup.json")
                # Reap only our actual Popen handles; never signal a rediscovered PID.
                for process in self.lab.processes:
                    try:
                        process.wait(timeout=4)
                    except subprocess.TimeoutExpired:
                        process.terminate()
                        try:
                            process.wait(timeout=4)
                        except subprocess.TimeoutExpired:
                            process.kill()
                            process.wait(timeout=4)
                require_cleanup(result)
                if self.session is not None and (result["confirmed"] != 1 or result["ended"] != 1):
                    raise RuntimeError("original session cleanup not confirmed")


def stage(name):
    global CURRENT_STAGE
    CURRENT_STAGE = name
    print(json.dumps(dict(stage=name)), flush=True)


def confirm(word):
    stage(word)
    if input().strip() != word:
        raise RuntimeError("operator cancelled or wrong stage")


def phone(fixture, actor):
    # Ordinary TerminalInput commits Return as CR; the headless ABI below uses
    # its explicitly declared LF command. Never silently try another contract.
    fixture.expected_input = COMMAND.replace("\n", "\r").encode()
    fixture.report["input_contract"] = "declared_typed_command_cr"
    fixture.pair(actor)
    confirm("paired")  # Real app preview/cancel/confirm; no CLI client impersonation.
    fixture.report["operator_attested"].append("app_pair_confirmed")
    fixture.grant()
    confirm("input")
    count = fixture.verify()
    fixture.report["verified"] += ["one_shell_effect", "original_receipts", "exact_declared_input", "same_shell"]
    fixture.report["receipt_count"] = count
    fixture.report["input_latency"] = "unmeasured_manual_checkpoint"
    confirm("roamed")
    if fixture.verify() != count:
        raise RuntimeError("unexpected new input during recovery")
    fixture.report["operator_attested"] += ["physical_switch", "foreground_output_recovered"]
    fixture.report["physical_network"] = "operator_attested_not_instrumented"
    fixture.revoke()
    confirm("denied")
    fixture.report["operator_attested"].append("app_binding_retired_and_preview_cleared_or_denied")
    if fixture.verify() != count:
        raise RuntimeError("unexpected new input after withdrawal")


def headless(fixture):
    """Actual ABI/QUIC/PTY control, explicitly not a phone or physical roam result."""
    fixture.report["input_contract"] = "declared_headless_command_lf"
    bridge = Bridge(fixture.binary)
    stage("headless_pair")
    store = fixture.root / "headless-client"
    def directory(op, expected=0, **fields):
        if fixture.actor:
            fields.setdefault("actor", fixture.actor)
        envelope = dict(version=1, store=str(store), action=dict(op=op, **fields))
        result = bridge.directory(Request.packet(envelope))
        assert result.code == expected
        return json.loads(bytes(result.data[:result.length])) if not expected else None
    actor = directory("initialize")["actor"]
    fixture.pair(actor)
    args = dict(node=fixture.node_id, bind="127.0.0.1:0", hint=fixture.hint)
    directory("catalog", -1, **args)
    proposal = directory("preview", **args)["proposal"]
    directory("cancel", node=fixture.node_id, proposal=proposal)
    directory("confirm", -1, node=fixture.node_id, proposal=proposal)
    proposal = directory("preview", **args)["proposal"]
    assert directory("confirm", node=fixture.node_id, proposal=proposal)["paired"]
    assert directory("catalog", **args)["entries"] == []
    stage("headless_task_and_input")
    fixture.grant()
    entries = directory("catalog", **args)["entries"]
    shell = next(entry for entry in entries if entry["capability"] == "input")
    document = next(entry for entry in entries if entry["kind"] == "file")
    selection = dict(actor=actor, node=fixture.node_id, session=shell["resource"],
                     generation=shell["generation"], attachment="headless-qa", write=True,
                     bind=args["bind"], hint=fixture.hint,
                     file=dict(resource=document["resource"], generation=document["generation"]))
    launch = dict(version=1, store=str(store), network=False, selection=selection)
    def task(op, **fields):
        result = bridge.task(Request.packet(dict(launch=launch, action=dict(op=op, **fields))))
        assert result.code == 0
        return json.loads(bytes(result.data[:result.length]))
    task_store = task("info")["store"]
    created = task("submit", store=task_store, request="headless-task", goal="Synthetic device QA")
    assert task("lookup", store=task_store, request="headless-task") == created
    bound = task("bind", task=created["task"], revision=created["revision"])
    assert bound["binding"]["session"] == fixture.session["id"]
    launch["selection"]["task"] = bound["binding"]
    view = bridge.open(Request.packet(launch))
    assert view.code == 0
    try:
        chunk = bridge.act(view, "file", offset=0)["value"]
        assert bytes(chunk["bytes"]) == b"Khor isolated device QA\n"
        original = bridge.act(view, "input", bytes=list(COMMAND.encode()))
        wait_for(lambda: bridge.act(view, "receipt", request=original["request"])["delivered"])
        fixture.verify()
        stage("headless_suspend_resume")
        bridge.act(view, "suspend")
        bridge.act(view, "reconnect", bind=args["bind"], hint=fixture.hint)
        bridge.act(view, "read", cursor=0)
        fixture.verify()
        stage("headless_revoke")
        fixture.revoke()
        bridge.act(view, "input", bytes=list(b"must-not-run\n"), expected=-5)
        bridge.act(view, "file", offset=0, expected=-1)
        fixture.verify()
    finally:
        assert bridge.close(view.handle) == 0
    fixture.report["verified"] = ["actual_abi_quic_pty", "cancelled_pair_denied", "pair_without_grants_empty", "task_bound",
                                  "file", "original_receipt", "exact_declared_input", "one_shell_effect", "same_shell",
                                  "synthetic_suspend_resume", "revoked_input_denied", "revoked_file_denied"]


def recover(binary, root):
    saved = FixtureCleanup._load(root / "owner.json")
    if saved != dict(identity=list(FixtureCleanup._directory(root)), spec=spec_for(root)):
        raise RuntimeError("fixture ownership mismatch")
    owner = FixtureCleanup(root / "runtime", binary / "khor-node", binary / "khor-session-host", anchor=root)
    owner.register(spec_for(root))
    result = owner.cleanup()
    owner.publish(result, root / "fixture-cleanup-recovery.json")
    require_cleanup(result)
    stage("cleanup_confirmed")


def main():
    global FAILED_STAGE
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("phone", "headless", "cleanup"))
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--root", type=Path, required=True, help="new private directory, retained as evidence")
    parser.add_argument("--actor", help="fresh phone-generated public key; never a private key")
    parser.add_argument("--listen", default="127.0.0.1", help="concrete owned lab interface for direct mode")
    # Validate after argparse: its type-error formatter echoes rejected raw input.
    parser.add_argument("--relay-origin", help="explicit authorized HTTPS relay; strict only")
    args = parser.parse_args()
    binary, root = args.bin.absolute(), args.root.absolute()
    if args.mode == "cleanup":
        return recover(binary, root)
    if args.mode == "phone":
        actor_id(args.actor or "")
        if not args.relay_origin and ipaddress.ip_address(args.listen).is_loopback:
            parser.error("phone requires a concrete reachable lab interface or explicit HTTPS relay")
    elif args.relay_origin or args.listen != "127.0.0.1":
        parser.error("headless controls use owned loopback only")
    fixture = Fixture(binary, root, listen=args.listen, origin=args.relay_origin)
    def interrupted(_signal, _frame):
        raise RuntimeError("fixture interrupted")
    for number in (signal.SIGTERM, signal.SIGINT, signal.SIGALRM):
        signal.signal(number, interrupted)
    signal.alarm(900)  # Includes human pauses. Does not change any business deadline.
    try:
        fixture.start()
        phone(fixture, args.actor) if args.mode == "phone" else headless(fixture)
        private_json(root / "result.json", fixture.report)
    except Exception:
        FAILED_STAGE = CURRENT_STAGE
        raise
    finally:
        signal.alarm(0)
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        stage("cleanup")
        fixture.close()
    stage("scenario_and_cleanup_complete")


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        # Fixed public tag; no raw CLI errors, identifiers, payloads or credentials.
        kind = type(error).__name__
        print(json.dumps(dict(stage="failed_check_private_fixture_and_cleanup",
                              during=FAILED_STAGE or CURRENT_STAGE,
                              error=kind if kind in {"RuntimeError", "InputContractMismatch", "AssertionError", "TimeoutError",
                                                    "OSError", "ValueError", "FileExistsError",
                                                    "FileNotFoundError", "EOFError"} else "other")), flush=True)
        sys.exit(1)
