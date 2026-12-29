#!/usr/bin/env python3
"""Narrow P2.1/P4.1 dependency exceptions; inspect the full unfiltered Cargo graph."""
from copy import deepcopy
from datetime import date
import json
import hashlib
import os
from pathlib import Path
import re
import subprocess
import sys
import terminal_policy
import vendor_policy
try:
    import tomllib
except ImportError:  # Python 3.8-3.10 development hosts; CI uses stdlib tomllib.
    import tomli as tomllib

ROOT = Path(__file__).resolve().parents[2]
REVIEW = json.loads((ROOT / "docs/architecture/evidence/p21/dependency-review.json").read_text())
DESKTOP_REVIEW = json.loads((ROOT / "docs/architecture/evidence/p41/dependency-review.json").read_text())
LICENSE_REVIEWS = REVIEW["licenses"] + DESKTOP_REVIEW["licenses"]
DORMANT_PARENTS = REVIEW["dormant_optional_parents"]


def require(condition, message):
    if not condition:
        raise ValueError(message)


def workspace_roots(graph, package_id):
    packages = {p["id"]: p for p in graph["packages"]}
    nodes = {n["id"]: n for n in graph["resolve"]["nodes"]}
    roots = set()
    for root in graph["workspace_members"]:
        pending, seen = [root], set()
        while pending:
            current = pending.pop()
            if current in seen:
                continue
            seen.add(current)
            if current == package_id:
                roots.add(packages[root]["name"])
            pending.extend(d["pkg"] for d in nodes[current]["deps"])
    return roots


def check_dormant_parent(graph, parent, node, dependency, row):
    # Cargo metadata retains this optional edge via weak feature forwarding.
    # This is not permission for an active non-Windows chrono dependency.
    candidates = [p for p in graph["packages"] if p["name"] == row["name"]]
    require(len(candidates) == 1 and parent["version"] == row["version"] and parent["source"] == row["source"], "dormant chrono parent source/version changed")
    require(dependency["name"] == row["alias"] and dependency["dep_kinds"] == row["edge_kinds"], "dormant chrono edge changed")
    declarations = [d for d in parent["dependencies"] if d["name"] == "chrono"]
    require(len(declarations) == 1, "dormant chrono declaration changed")
    declaration = declarations[0]
    require({key: declaration[key] for key in row["declaration"]} == row["declaration"], "chrono optional declaration changed")
    require(declaration["optional"] and not declaration["uses_default_features"], "chrono optional dependency became mandatory")
    require(sorted(node["features"]) == sorted(row["active_features"]), "dormant chrono feature set changed or activated")
    definitions = {name: parent["features"].get(name) for name in node["features"]}
    require(definitions == row["feature_definitions"], "dormant chrono feature definitions changed")
    alias = row["alias"]
    for values in definitions.values():
        require(not any(value in (alias, "dep:" + alias) or value.startswith(alias + "/") for value in values), "chrono optional feature activated")
    require(workspace_roots(graph, parent["id"]) == set(row["allowed_workspace_roots"]), "dormant chrono parent escaped reviewed roles")


def check_graph(graph):
    packages = {p["id"]: p for p in graph["packages"]}
    chrono = [p for p in packages.values() if p["name"] == "chrono"]
    require(len(chrono) == 1 and chrono[0]["version"] == REVIEW["chrono"], "chrono changed: reassess/remove exception")
    chrono = chrono[0]
    require(chrono["source"] == "registry+https://github.com/rust-lang/crates.io-index", "chrono source changed")
    parents = {}
    dormant = set()
    for node in graph["resolve"]["nodes"]:
        for dependency in node["deps"]:
            if dependency["pkg"] != chrono["id"]:
                continue
            parent = packages[node["id"]]
            require(parent["source"] == chrono["source"], "chrono parent source changed")
            row = next((row for row in DORMANT_PARENTS if row["name"] == parent["name"]), None)
            if row is not None:
                check_dormant_parent(graph, parent, node, dependency, row)
                dormant.add(parent["name"])
                continue
            require(REVIEW["windows_parents"].get(parent["name"]) == parent["version"], "chrono parent version changed")
            parents[parent["name"]] = parent["version"]
            require(dependency["dep_kinds"], "missing chrono edge targets")
            for kind in dependency["dep_kinds"]:
                target = re.sub(r"\s+", "", kind["target"] or "")
                require(target == 'cfg(target_os="windows")', "chrono became reachable outside Windows")
    require(parents == REVIEW["windows_parents"], "chrono parent graph changed: reassess exception")
    require(dormant == {row["name"] for row in DORMANT_PARENTS}, "dormant chrono graph changed: reassess/remove review")
    for row in LICENSE_REVIEWS:
        found = [p for p in packages.values() if (p["name"], p["version"]) == (row["name"], row["version"])]
        require(len(found) == 1 and found[0]["source"] == chrono["source"], "reviewed license source/version changed")
        require(found[0]["license"] == row["declared_license"], "reviewed SPDX expression changed")


    # New desktop exceptions stay bound to their exact direct dependency paths.
    rows = DESKTOP_REVIEW["licenses"] + [DESKTOP_REVIEW["notification_adapter"], DESKTOP_REVIEW["unmaintained"]]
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


    # The informational font-parser exception may never enter another product role.
    reviewed = DESKTOP_REVIEW["unmaintained"]
    parser_candidates = [p for p in packages.values() if p["name"] == reviewed["name"]]
    require(len(parser_candidates) == 1, "ttf-parser must have exactly one reviewed version")
    parser = parser_candidates[0]
    require(parser["version"] == reviewed["version"] and parser["source"] == reviewed["source"], "ttf-parser version/source changed")
    nodes = {n["id"]: n for n in graph["resolve"]["nodes"]}
    reachable_roots = set()
    for root in graph["workspace_members"]:
        pending, seen = [root], set()
        while pending:
            current = pending.pop()
            if current in seen:
                continue
            seen.add(current)
            if current == parser["id"]:
                reachable_roots.add(packages[root]["name"])
            pending.extend(d["pkg"] for d in nodes[current]["deps"])
    require(reachable_roots == set(reviewed["allowed_workspace_roots"]), "ttf-parser escaped Desktop-only reachability")


def check_configuration():
    config = tomllib.loads((ROOT / "deny.toml").read_text())
    ignored = config["advisories"]["ignore"]
    require(len(ignored) == 2 and {row["id"] for row in ignored} == {REVIEW["advisory"], DESKTOP_REVIEW["unmaintained"]["advisory"]} and all(row.get("reason") for row in ignored), "advisory exception widened")
    require(config["advisories"]["yanked"] == "deny", "yanked checks weakened")
    require(config["advisories"].get("unmaintained", "all") == "all", "unmaintained scope weakened")
    require(set(config["licenses"]["allow"]) == {"Apache-2.0", "MIT", "Unicode-3.0"}, "global license allow widened")
    expected = {(r["name"], "=" + r["version"], tuple(r["allow"])) for r in LICENSE_REVIEWS}
    actual = {(r["name"], r["version"], tuple(r["allow"])) for r in config["licenses"]["exceptions"]}
    require(actual == expected and len(actual) == len(config["licenses"]["exceptions"]), "license exceptions widened")
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text())
    for row in LICENSE_REVIEWS + DORMANT_PARENTS + [DESKTOP_REVIEW["notification_adapter"], DESKTOP_REVIEW["unmaintained"]]:
        found = [p for p in lock["package"] if (p["name"], p["version"]) == (row["name"], row["version"])]
        require(len(found) == 1 and found[0]["checksum"] == row["checksum"], "reviewed archive checksum changed")
    cargo_home = Path(os.environ.get("CARGO_HOME", str(Path.home() / ".cargo")))
    for row in DORMANT_PARENTS:
        archives = list((cargo_home / "registry/cache").glob("*/" + row["name"] + "-" + row["version"] + ".crate"))
        require(any(hashlib.sha256(path.read_bytes()).hexdigest() == row["checksum"] for path in archives), "reviewed dormant parent archive missing or changed")
    if date.today() >= date.fromisoformat(DESKTOP_REVIEW["unmaintained"]["review_reminder"]):
        print("Review reminder: reassess Desktop ttf-parser unmaintained exception before distribution", file=sys.stderr)
    if date.today() >= date.fromisoformat(REVIEW["review_reminder"]):
        print("Review reminder: revisit Windows chrono dependency; scope remains enforced", file=sys.stderr)


def check_client_boundary(sources, default):
    # ADR 0018 permits an explicit Windows Task client only. Runtime refusal
    # tests complement these source guards in the native Windows job.
    require({"khor-cli", "khor-network", "khor-host"} <= default, "missing default CLI graph")
    require(default.isdisjoint({"iroh", "netwatch", "wmi", "chrono", "khor-protocol"}),
            "Windows default CLI unexpectedly activates private network dependencies")
    for role, module in [("network", "p2p"), ("host", "peer")]:
        gate = f'#[cfg(all(feature = "p2p", any(unix, windows)))]\npub mod {module};'
        require(gate in sources[role] and sources[role].count(f"pub mod {module};") == 1,
                f"{role} p2p feature/platform boundary changed")
    require(re.search(r'pub async fn serve\([^{]+\{\s*if cfg!\(windows\) \{\s*'
                      r'return error\("Windows peer is client-only"\);\s*\}', sources["serve"]),
            "Windows Host must refuse before accepting connections")
    peer = re.search(r'#\[cfg\(windows\)\]\nfn main\(\) [^{]+\{(.*?)\n\}', sources["peer"], re.S)
    require(peer and peer[1].count("=>") == 3 and ".serve(" not in peer[1]
            and '[op, data] if matches!(op.as_str(), "init" | "id") =>' in peer[1]
            and '[op, data, id] if matches!(op.as_str(), "pair" | "revoke") =>' in peer[1]
            and '_ => return Err(' in peer[1], "Windows peer commands escaped identity-only scope")
    task = sources["task"]
    compact = lambda text: re.sub(r"\s+", "", text)
    guard = '#[cfg(windows)]if!task_result::windows_command(&args){returnErr('
    task_code = compact(task)
    require(guard in task_code and task_code.index(guard) < task_code.index("lethost=PeerHost::open(data)?")
            and '#[cfg(unix)]\n    if args[0] == "serve"' in task
            and "#[cfg(windows)]\n    let action = TaskAction::terminal_file(" in task,
            "Windows task commands escaped terminal client scope")
    # ADR 0018 approves result as read-only Run/Body, not an arbitrary action
    # file. Check the actual shared predicate, not its former inline spelling.
    result = sources["task_result"]
    command = re.search(r"#\[cfg\(any\(windows,\s*test\)\)\]\s*pub\(super\)\s+fn windows_command\(args:\s*&\[String\]\)\s*->\s*bool\s*\{(.*?)\n\}", result, re.S)
    expected = """matches!(
        (args.first().map(String::as_str), args.len()),
        (Some("terminal"), 8) | (Some("call"), 6) | (Some("result"), 7..=8)
    )"""
    require(command and compact(command[1]) == compact(expected),
            "Windows command whitelist or argument counts widened")
    require('#[cfg(any(unix, windows))]\nmod task_result;' in task
            and compact('if args[0] == "result" { println!("{}", task_result::read(&host, &args).await?); return Ok(()); }') in task_code
            and sorted(re.findall(r"TaskAction::([A-Za-z_]+)", result)) == ["Body", "Run"]
            and ".serve(" not in result,
            "Windows result escaped read-only Run/Body client scope")
    require('#[cfg(not(unix))]\nfn main() {\n    eprintln!("khor-route requires a Unix peer store");'
            '\n    std::process::exit(1);\n}' in sources["route"], "Windows route is not disabled")


def check_windows_client():
    sources = {role: (ROOT / path).read_text() for role, path in {
        "host": "crates/host/src/lib.rs", "network": "crates/network/src/lib.rs",
        "serve": "crates/host/src/peer.rs", "peer": "apps/cli/src/peer.rs",
        "task": "apps/cli/src/task.rs", "task_result": "apps/cli/src/task_result.rs",
        "route": "apps/cli/src/route.rs",
    }.items()}
    output = subprocess.check_output(["cargo", "tree", "--locked", "--offline", "--target",
        "x86_64-pc-windows-msvc", "-p", "khor-cli", "--edges", "normal",
        "--prefix", "none", "--format", "{p}"], cwd=ROOT, text=True)
    default = {line.split()[0] for line in output.splitlines() if line.strip()}
    check_client_boundary(sources, default)
    for role, old, new in (
        ("host", 'feature = "p2p"', 'feature = "tasks"'),
        ("network", 'all(feature = "p2p", any(unix, windows))', 'any(unix, windows)'),
        ("serve", "if cfg!(windows)", "if cfg!(unix)"),
        ("peer", '[op, data, id] if matches!(op.as_str(), "pair" | "revoke") =>',
         '[op, data, id] if matches!(op.as_str(), "pair" | "revoke" | "serve") =>'),
        ("task", 'if !task_result::windows_command(&args)', 'if false'),
        ("task_result", 'Some("call")', 'Some("call" | "serve")'),
        ("task_result", '(Some("terminal"), 8)', '(Some("terminal"), 7..=8)'),
        ("task_result", '(Some("call"), 6)', '(Some("call"), 6..=8)'),
        ("task_result", '(Some("result"), 7..=8)', '(Some("result"), 6..=9)'),
        ("task_result", '(Some("result"), 7..=8)', '(Some("result"), 7..=8) | (_, _)'),
        ("task_result", '#[cfg(any(windows, test))]', '#[cfg(test)]'),
        ("task_result", 'TaskAction::Run {', 'TaskAction::Start {'),
        ("task_result", 'TaskAction::Body {', 'TaskAction::Session {'),
        ("task", '#[cfg(unix)]\n    if args[0] == "serve"', 'if args[0] == "serve"'),
        ("task", "TaskAction::terminal_file(", "TaskAction::from_file("),
        ("route", "std::process::exit(1);", "std::process::exit(0);"),
        ("default", "", "iroh"), ("default", "", "chrono"),
    ):
        bad = sources.copy()
        if role != "default":
            require(old in sources[role], f"Windows negative control anchor missing: {role}")
            bad[role] = sources[role].replace(old, new, 1)
        try:
            check_client_boundary(bad, default | {new} if role == "default" else default)
        except ValueError:
            continue
        raise ValueError(f"Windows client negative control accepted: {role} {new}")


def negative_controls(graph):
    # Product graph changes, not a synthetic version of the matching algorithm.
    for mutation in ("linux", "version", "new-parent", "parent-version", "dormant-active", "dormant-required", "dormant-strong-forward", "dormant-source", "dormant-version", "dormant-second-version", "dormant-role", "desktop-source", "desktop-license", "desktop-parent", "ttf-version", "ttf-source", "ttf-parent", "ttf-new-headless", "ttf-new-core", "ttf-new-sessionhost", "ttf-second-version"):
        bad = deepcopy(graph)
        chrono = next(p for p in bad["packages"] if p["name"] == "chrono")
        if mutation.startswith("dormant-"):
            package = next(p for p in bad["packages"] if p["name"] == "serde_with")
            node = next(n for n in bad["resolve"]["nodes"] if n["id"] == package["id"])
            if mutation == "dormant-active":
                node["features"].append("chrono_0_4")
            elif mutation == "dormant-required":
                next(d for d in package["dependencies"] if d["name"] == "chrono")["optional"] = False
            elif mutation == "dormant-strong-forward":
                package["features"]["std"].append("chrono_0_4/std")
            elif mutation == "dormant-source":
                package["source"] = "registry+https://unreviewed.invalid/index"
            elif mutation == "dormant-version":
                package["version"] = "99.0.0"
            elif mutation == "dormant-second-version":
                duplicate = deepcopy(package)
                duplicate["id"] += "-duplicate"
                duplicate["version"] = "0.0.0"
                bad["packages"].append(duplicate)
            else:
                root = next(p for p in bad["packages"] if p["name"] == "khor-runtime")
                next(n for n in bad["resolve"]["nodes"] if n["id"] == root["id"])["deps"].append({"name": "serde_with", "pkg": package["id"], "dep_kinds": [{"kind": None, "target": None}]})
        elif mutation.startswith("ttf-"):
            parser = next(p for p in bad["packages"] if p["name"] == "ttf-parser")
            if mutation == "ttf-second-version":
                duplicate = deepcopy(parser)
                duplicate["version"] = "0.24.1"
                duplicate["id"] = parser["id"].rsplit("@", 1)[0] + "@0.24.1"
                bad["packages"].append(duplicate)
                bad["resolve"]["nodes"].append({"id": duplicate["id"], "deps": [], "dependencies": [], "features": []})
            elif mutation == "ttf-version":
                parser["version"] = "99.0.0"
            elif mutation == "ttf-source":
                parser["source"] = "registry+https://unreviewed.invalid/index"
            elif mutation == "ttf-parent":
                edge = next(d for n in bad["resolve"]["nodes"] for d in n["deps"] if d["pkg"] == parser["id"])
                edge["dep_kinds"] = [{"kind": None, "target": "cfg(target_os = \"unknown\")"}]
            else:
                role = {"ttf-new-headless": "khor-host", "ttf-new-core": "khor-runtime", "ttf-new-sessionhost": "khor-session-host"}[mutation]
                root = next(p for p in bad["packages"] if p["name"] == role)
                # Reach through an existing parser parent so direct-parent checks remain valid.
                fontdb = next(p for p in bad["packages"] if p["name"] == "fontdb")
                node = next(n for n in bad["resolve"]["nodes"] if n["id"] == root["id"])
                node["deps"].append({"name": "fontdb", "pkg": fontdb["id"], "dep_kinds": [{"kind": None, "target": None}]})
        elif mutation.startswith("desktop-"):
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


def check_resolved_reverse():
    # Check Cargo's actual target/feature interpretation as well as its raw
    # metadata representation. No compiler or product process is started.
    for target in ("x86_64-unknown-linux-gnu", "aarch64-apple-darwin", "x86_64-pc-windows-msvc"):
        output = subprocess.check_output(["cargo", "tree", "--locked", "--offline", "--all-features", "--target", target, "-i", "chrono", "--depth", "1", "--prefix", "none", "--format", "{p}"], cwd=ROOT, text=True)
        actual = sorted(line.strip() for line in output.splitlines() if line.strip())
        expected = sorted(["chrono v" + REVIEW["chrono"], *[name + " v" + version for name, version in REVIEW["windows_parents"].items()]]) if target.endswith("windows-msvc") else []
        require(actual == expected, "actual chrono reverse graph escaped Windows-only parents: " + target)


if __name__ == "__main__":
    check_configuration()
    graph = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--all-features", "--format-version", "1"], cwd=ROOT))
    check_graph(graph)
    negative_controls(graph)
    check_resolved_reverse()
    check_windows_client()
    terminal_policy.check_graph(graph)
    vendor_policy.check_graph(graph)
    vendor_policy.check_configuration()
    vendor_policy.negative_controls(graph)
    terminal_policy.negative_controls(graph)
    print("Dependency policy: exact archives, opt-in Windows client, Windows-only chrono and Desktop-only font parser verified; original, terminal and upstream vendor negative controls rejected")
