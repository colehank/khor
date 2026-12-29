#!/usr/bin/env python3
"""Provision a disposable simulator. Only an explicit start arms the Task test commands."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import time
from uuid import UUID, uuid4

BUNDLE = "dev.khor.rebuild.terminal"
ROOT = Path(os.environ.get("CARGO_TARGET_DIR", "target")).resolve()


def sim(*args):
    return subprocess.check_output(["xcrun", "simctl", *map(str, args)], text=True, timeout=180).strip()


def peer(*args):
    return json.loads(subprocess.check_output(
        [ROOT / "debug/khor-peer", *map(str, args)], text=True, timeout=30))


def support(device):
    data = Path(sim("get_app_container", device, BUNDLE, "data"))
    return data / "Library/Application Support"


def create(model, fixture):
    mode = "task-fixture" if fixture else "manual-simulator"
    app = ROOT / "khor-ios" / mode / "KhorTerminal.app"
    if not (app / "KhorTerminal").is_file():
        raise RuntimeError("build the requested simulator application first")
    device = sim("create", "Khor-P45-" + uuid4().hex[:12], model)
    try:
        sim("bootstatus", device, "-b")
        sim("install", device, app)
        directory = support(device)
        directory.mkdir(parents=True, exist_ok=True)
        actor = peer("init", directory / "device")["id"]
        with (directory / "lab.json").open("x") as marker:
            json.dump(dict(sim=device, actor=actor, fixture=fixture), marker)
        print(json.dumps(dict(sim=device, actor=actor)))
    except BaseException:
        subprocess.run(["xcrun", "simctl", "shutdown", device], check=False)
        sim("delete", device)
        raise


def select(args):
    directory = support(args.sim)
    marker = json.loads((directory / "lab.json").read_text())
    if marker["sim"].lower() != str(args.sim).lower() or marker["actor"] == args.node:
        raise RuntimeError("not a distinct disposable device")
    store = directory / "device"
    selection = dict(actor=marker["actor"], node=args.node, attachment=uuid4().hex,
                     session=args.session, generation=args.generation, write=args.write,
                     bind=args.bind, hint=args.hint)
    if args.file:
        selection["file"] = dict(resource=args.file[0], generation=args.file[1])
    single = directory / "mobile-selection.json"
    multiple = directory / "mobile-targets.json"
    existing = (json.loads(multiple.read_text()) if multiple.exists() else
                [json.loads(single.read_text())] if single.exists() else [])
    if marker.get("fixture") and (existing or not args.write or not args.file or args.file[0] != "document"):
        raise RuntimeError("fixture needs one fresh disposable writable terminal and document")
    if existing and not args.append:
        raise RuntimeError("simulator already has a selection, use --append for a different target")
    if len(existing) >= 64 or any(
        profile["actor"] != marker["actor"] or
        (profile["node"], profile["session"], profile["generation"]) ==
        (args.node, args.session, args.generation) for profile in existing
    ):
        raise RuntimeError("target must be distinct and belong to the same simulator")
    if not any(profile["node"] == args.node for profile in existing):
        peer("pair", store, args.node)
    if existing:
        temporary = directory / ("mobile-targets-" + uuid4().hex)
        with temporary.open("x") as target:
            json.dump(existing + [selection], target)
        temporary.replace(multiple)
    else:
        with single.open("x") as target:
            json.dump(selection, target)
    if marker.get("fixture"):
        print("Fixture target installed. Start with prepare.py start and explicit target confirmation.")
    else:
        print("Selection installed. Start with xcrun simctl launch", args.sim, BUNDLE)


def arm(directory, device, node, session):
    marker = json.loads((directory / "lab.json").read_text())
    profile = json.loads((directory / "mobile-selection.json").read_text())
    docs = directory.parent.parent / "Documents"
    if (not marker.get("fixture") or marker["sim"] != device or
            marker["actor"] != profile["actor"] or profile["node"] != node or
            profile["session"] != session or profile["actor"] == node or not profile["write"] or
            profile["file"]["resource"] != "document" or
            (directory / "fixture-used.json").exists() or
            (directory / "mobile-targets.json").exists() or
            (directory / "task-history-v1.json").exists() or
            any((docs / name).exists() for name in ("restart", "restarted", "revoke", "task-result"))):
        raise RuntimeError("requires a fresh simulator with the exact isolated lab target")
    nonce = uuid4().hex
    # Exclusive. Swift renames it to fixture-used before touching the remote Task.
    with (directory / "fixture-once.json").open("x") as approval:
        json.dump(dict(nonce=nonce, target=profile), approval)
    return nonce


def capture_screens(device, directory):
    # Only a newly-created Khor test simulator with a consumed one-shot
    # approval may request an image. No "booted" or physical-device selector.
    marker = json.loads((directory / "lab.json").read_text())
    booted = json.loads(sim("list", "devices", "booted", "-j"))["devices"]
    if not (marker.get("fixture") and marker["sim"] == device and
            support(device) == directory and any(
                row["udid"] == device and row["name"].startswith("Khor-P45-")
                for entries in booted.values() for row in entries)):
        raise RuntimeError("refusing to capture an unrelated simulator")
    docs = directory.parent.parent / "Documents"
    for name in ("tasks", "task-terminal", "task-file"):
        deadline = time.monotonic() + 90
        while not (docs / (name + ".ready")).exists():
            if (docs / "task-result").exists():
                # Only fixed failure taxonomy and bounded phase names are exposed.
                kind_file = docs / "task-failure-kind"
                kind = kind_file.read_text().strip() if kind_file.exists() else "unknown"
                if kind not in {"decode", "encode", "cancelled", "terminal", "fixture"}:
                    kind = "unknown"
                phase = "unknown"
                try:
                    candidate = json.loads((docs / "task-phase.json").read_text()).get("phase", "")
                    if candidate in {"reference controls", "profiles", "fixture authorization", "blank image rejection",
                                     "transient file control", "create", "bind", "terminal", "input", "withdraw",
                                     "recover missing reply", "file request", "file response", "background",
                                     "gateway restart", "reopen", "same shell", "expired file ready",
                                     "expired file request", "expired file response"}:
                        phase = candidate
                except (OSError, ValueError, AttributeError):
                    pass
                raise RuntimeError("fixture ended before " + name + "; phase=" + phase + "; failure=" + kind)
            if time.monotonic() >= deadline:
                raise RuntimeError("missing ready marker for " + name)
            time.sleep(0.05)
        target = docs / (name + ".png")
        if target.exists() or not (directory / "fixture-used.json").is_file():
            raise RuntimeError("missing exclusive screenshot approval")
        partial = docs / (name + ".partial.png")
        sim("io", device, "screenshot", partial)
        partial.replace(target)


def start(args):
    directory = support(args.sim)
    nonce = arm(directory, args.sim, args.confirm_node, args.confirm_session)
    sim("launch", args.sim, BUNDLE, "--task-fixture", nonce)
    capture_screens(args.sim, directory)
    print(json.dumps(dict(documents=str(directory.parent.parent / "Documents"))))


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="command", required=True)
    new = sub.add_parser("create")
    new.add_argument("--model", default="iPhone 17e")
    new.add_argument("--task-fixture", action="store_true")
    pair = sub.add_parser("select")
    pair.add_argument("sim", type=lambda value: str(UUID(value)).upper())
    for name in ("node", "session", "generation", "bind", "hint"):
        pair.add_argument("--" + name, required=True)
    pair.add_argument("--append", action="store_true")
    pair.add_argument("--write", action="store_true")
    pair.add_argument("--file", nargs=2, metavar=("RESOURCE", "GENERATION"))
    launch = sub.add_parser("start", help="Send fixed test commands to one disposable fixture PTY")
    launch.add_argument("sim", type=lambda value: str(UUID(value)).upper())
    launch.add_argument("--confirm-node", required=True)
    launch.add_argument("--confirm-session", required=True)
    args = parser.parse_args()
    if args.command == "create":
        create(args.model, args.task_fixture)
    elif args.command == "start":
        start(args)
    else:
        select(args)
