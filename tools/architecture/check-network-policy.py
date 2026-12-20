#!/usr/bin/env python3
"""Narrow P2.1 dependency exceptions; inspect the full unfiltered Cargo graph."""
from copy import deepcopy
from datetime import date
import json
from pathlib import Path
import re
import subprocess
import sys
try:
    import tomllib
except ImportError:  # Python 3.8-3.10 development hosts; CI uses stdlib tomllib.
    import tomli as tomllib

ROOT = Path(__file__).resolve().parents[2]
REVIEW = json.loads((ROOT / "docs/architecture/evidence/p21/dependency-review.json").read_text())
DESKTOP_REVIEW = json.loads((ROOT / "docs/architecture/evidence/p41/dependency-review.json").read_text())
LICENSE_REVIEWS = REVIEW["licenses"] + DESKTOP_REVIEW["licenses"]


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_graph(graph):
    packages = {p["id"]: p for p in graph["packages"]}
    chrono = [p for p in packages.values() if p["name"] == "chrono"]
    require(len(chrono) == 1 and chrono[0]["version"] == REVIEW["chrono"], "chrono changed: reassess/remove exception")
    chrono = chrono[0]
    require(chrono["source"] == "registry+https://github.com/rust-lang/crates.io-index", "chrono source changed")
    parents = {}
    for node in graph["resolve"]["nodes"]:
        for dependency in node["deps"]:
            if dependency["pkg"] != chrono["id"]:
                continue
            parent = packages[node["id"]]
            require(parent["source"] == chrono["source"], "chrono parent source changed")
            require(REVIEW["windows_parents"].get(parent["name"]) == parent["version"], "chrono parent version changed")
            parents[parent["name"]] = parent["version"]
            require(dependency["dep_kinds"], "missing chrono edge targets")
            for kind in dependency["dep_kinds"]:
                target = re.sub(r"\s+", "", kind["target"] or "")
                require(target == 'cfg(target_os="windows")', "chrono became reachable outside Windows")
    require(parents == REVIEW["windows_parents"], "chrono parent graph changed: reassess exception")
    for row in LICENSE_REVIEWS:
        found = [p for p in packages.values() if (p["name"], p["version"]) == (row["name"], row["version"])]
        require(len(found) == 1 and found[0]["source"] == chrono["source"], "reviewed license source/version changed")
        require(found[0]["license"] == row["declared_license"], "reviewed SPDX expression changed")


    # New desktop exceptions stay bound to their exact direct dependency paths.
    rows = DESKTOP_REVIEW["licenses"] + [DESKTOP_REVIEW["notification_adapter"]]
    for row in rows:
        found = [p for p in packages.values() if (p["name"], p["version"]) == (row["name"], row["version"])]
        require(len(found) == 1 and found[0]["source"] == row["source"], "desktop reviewed source/version changed")
        package = found[0]
        require(package["license"] == row["declared_license"], "desktop SPDX expression changed")
        parents = []
        for node in graph["resolve"]["nodes"]:
            for dependency in node["deps"]:
                if dependency["pkg"] == package["id"]:
                    parent = packages[node["id"]]
                    parents.append({"name": parent["name"], "version": parent["version"], "source": parent["source"], "kinds": dependency["dep_kinds"]})
        require(sorted(parents, key=lambda p: (p["name"], p["version"])) == row["parents"], "desktop reviewed dependency path changed")


def check_configuration():
    config = tomllib.loads((ROOT / "deny.toml").read_text())
    ignored = config["advisories"]["ignore"]
    require(len(ignored) == 1 and ignored[0]["id"] == REVIEW["advisory"] and ignored[0].get("reason"), "advisory exception widened")
    require(config["advisories"]["yanked"] == "deny", "yanked checks weakened")
    require(config["advisories"].get("unmaintained", "all") == "all", "unmaintained scope weakened")
    require(set(config["licenses"]["allow"]) == {"Apache-2.0", "MIT", "Unicode-3.0"}, "global license allow widened")
    expected = {(r["name"], "=" + r["version"], tuple(r["allow"])) for r in LICENSE_REVIEWS}
    actual = {(r["name"], r["version"], tuple(r["allow"])) for r in config["licenses"]["exceptions"]}
    require(actual == expected and len(actual) == len(config["licenses"]["exceptions"]), "license exceptions widened")
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text())
    for row in LICENSE_REVIEWS + [DESKTOP_REVIEW["notification_adapter"]]:
        found = [p for p in lock["package"] if (p["name"], p["version"]) == (row["name"], row["version"])]
        require(len(found) == 1 and found[0]["checksum"] == row["checksum"], "reviewed archive checksum changed")
    # P2.1 intentionally has no Windows product entry. Removing these boundaries needs review.
    for relative, module in [("crates/network/src/lib.rs", "p2p"), ("crates/host/src/lib.rs", "peer")]:
        text = (ROOT / relative).read_text()
        require(f'#[cfg(all(feature = "p2p", unix))]\npub mod {module};' in text, "Windows product boundary changed")
    if date.today() >= date.fromisoformat(REVIEW["review_reminder"]):
        print("Review reminder: revisit Windows chrono dependency; scope remains enforced", file=sys.stderr)


def negative_controls(graph):
    # Product graph changes, not a synthetic version of the matching algorithm.
    for mutation in ("linux", "version", "new-parent", "parent-version", "desktop-source", "desktop-license", "desktop-parent"):
        bad = deepcopy(graph)
        chrono = next(p for p in bad["packages"] if p["name"] == "chrono")
        if mutation.startswith("desktop-"):
            package = next(p for p in bad["packages"] if p["name"] == "option-ext")
            if mutation == "desktop-source":
                package["source"] = "registry+https://unreviewed.invalid/index"
            elif mutation == "desktop-license":
                package["license"] = "GPL-3.0-only"
            else:
                next(p for p in bad["packages"] if p["name"] == "dirs-sys")["version"] = "99.0.0"
        elif mutation == "version":
            chrono["version"] = "99.0.0"
        elif mutation == "parent-version":
            next(p for p in bad["packages"] if p["name"] == "netwatch")["version"] = "99.0.0"
        else:
            edge = next(d for n in bad["resolve"]["nodes"] for d in n["deps"] if d["pkg"] == chrono["id"])
            if mutation == "linux":
                edge["dep_kinds"][0]["target"] = 'cfg(target_os = "linux")'
            else:
                node = next(n for n in bad["resolve"]["nodes"] if n["id"].startswith("path+") and n["deps"])
                node["deps"].append(deepcopy(edge))
        try:
            check_graph(bad)
        except ValueError:
            continue
        raise ValueError("negative control incorrectly accepted: " + mutation)


if __name__ == "__main__":
    check_configuration()
    graph = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--all-features", "--format-version", "1"], cwd=ROOT))
    check_graph(graph)
    negative_controls(graph)
    print("Network policy: exact license archives and Windows-only chrono scope verified; 7 negative controls rejected")
