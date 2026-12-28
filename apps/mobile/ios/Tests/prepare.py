#!/usr/bin/env python3
"""Provision a fresh simulator only. No external login, remote shell or grant creation."""
import argparse
import json
import os
from pathlib import Path
import subprocess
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


def create(model):
    app = ROOT / "khor-ios/manual-simulator/KhorTerminal.app"
    if not (app / "KhorTerminal").is_file():
        raise RuntimeError("run apps/mobile/ios/build.sh simulator at workspace root")
    device = sim("create", "Khor-P45-" + uuid4().hex[:12], model)
    try:
        sim("bootstatus", device, "-b")
        sim("install", device, app)
        directory = support(device)
        directory.mkdir(parents=True, exist_ok=True)
        actor = peer("init", directory / "device")["id"]
        with (directory / "lab.json").open("x") as marker:
            json.dump(dict(sim=device, actor=actor), marker)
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
    if (directory / "mobile-selection.json").exists():
        raise RuntimeError("simulator already has a selection")
    peer("pair", store, args.node)
    # The provisioner never selects a replacement session on its own.
    with (directory / "mobile-selection.json").open("x") as target:
        json.dump(selection, target)
    print("Selection installed. Start with xcrun simctl launch", args.sim, BUNDLE)


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="command", required=True)
    new = sub.add_parser("create")
    new.add_argument("--model", default="iPhone 17e")
    pair = sub.add_parser("select")
    pair.add_argument("sim", type=lambda value: str(UUID(value)).upper())
    for name in ("node", "session", "generation", "bind", "hint"):
        pair.add_argument("--" + name, required=True)
    pair.add_argument("--write", action="store_true")
    pair.add_argument("--file", nargs=2, metavar=("RESOURCE", "GENERATION"))
    args = parser.parse_args()
    if args.command == "create":
        create(args.model)
    else:
        select(args)
