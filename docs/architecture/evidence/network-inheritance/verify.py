#!/usr/bin/env python3
"""Read-only fixed-snapshot audit; --write creates static evidence, no build/network."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[4]
HISTORY = "609cf5c1c67d31243ef29f1996e8580a05d3581c"
HERE = Path(__file__).resolve().parent
PACKAGES = ("iroh", "noq-proto", "noq-udp", "iroh-mdns-address-lookup")
EXTRA = """crates/net/src/endpoint.rs
crates/net/src/configuration.rs
crates/net/src/carry.rs
crates/net/tests/carry.rs
crates/net/tests/congestion.rs
crates/net/tests/network_policy.rs
crates/net/tests/pkarr.rs
crates/net/tests/qad_home.rs
crates/node/src/link.rs
crates/node/src/tunnel.rs
crates/node/src/wires.rs
crates/node/src/storage_io.rs
crates/node/src/link_storage_isolation_tests.rs
crates/node/src/directory_timing.rs
crates/node/src/link/dial_budget/relay_no_ack.rs
crates/node/src/link/dial_budget/admission.rs
crates/node/src/link/dial_budget/initial_custom.rs
crates/node/src/link/dial_budget/cached_quotas.rs
crates/node/src/link/dial_budget/peer_contact.rs
crates/node/tests/resume.rs
crates/node/tests/early.rs
crates/cli/tests/relay_https.rs
crates/cli/tests/netlab.rs
crates/cli/tests/netlab/relay/borrow.rs
scripts/netlab.sh
scripts/netlab-first-action.py
scripts/netlab-first-action-streams.py
scripts/netlab-idle-action-guard.py
scripts/netlab-observer.py
scripts/tests/test_netlab_first_action.py
scripts/tests/test_netlab_first_action_streams.py
scripts/tests/test_netlab_idle_action_guard.py
scripts/tests/test_netlab_observer.py
docs/NETLAB.md
docs/net-optimization/STATE.md
docs/net-optimization/PLAN.md
docs/net-optimization/ACCEPTANCE.md
docs/net-optimization/PATCH-REVIEW.md
docs/net-optimization/DNS-NAT64.md
docs/net-optimization/COEXISTENCE-DECISION.md
docs/net-optimization/COST.md""".splitlines()


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def source(path):
    return git("show", f"{HISTORY}:{path}")


def generate():
    manifest_bytes = (ROOT / "docs/research/patches.json").read_bytes()
    manifest = json.loads(manifest_bytes)
    inventory = []
    paths = set(EXTRA)
    for row in manifest["rows"]:
        if row["crate"] not in (*PACKAGES, "patchbay"):
            continue
        files = []
        for change in row["changes"]:
            path = f'vendor/{row["crate"]}/{change["path"]}'
            digest = hashlib.sha256(source(path)).hexdigest()
            assert digest == change["khor_sha256"], path
            files.append({"path": path, "sha256": digest})
            paths.add(path)
        inventory.append({"crate": row["crate"], "base": row["base"],
                          "candidate": row["candidate"], "changed_files": files})
    sections = []
    for package in PACKAGES:
        path = f"vendor/{package}/KHOR.md"
        paths.add(path)
        headings = [{"line": n, "heading": line} for n, line in
                    enumerate(source(path).decode().splitlines(), 1)
                    if line.startswith("### ")]
        sections.append({"path": path, "sections": headings})
    # Index the test functions as names and fixed lines, not copied implementations.
    tests = []
    audit_text = (ROOT / "docs/architecture/network-inheritance.md").read_text()
    references = []
    for path in sorted(paths):
        data = source(path)
        references.append({"path": path, "blob": git("rev-parse", f"{HISTORY}:{path}").decode().strip(),
                           "sha256": hashlib.sha256(data).hexdigest()})
        if path.endswith(".rs"):
            pending = False
            for n, line in enumerate(data.decode().splitlines(), 1):
                if re.search(r"^\s*#\[(?:tokio::)?test(?:\(|\])", line):
                    pending = True
                match = re.search(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)\s*(?:<[^>]*>)?\(", line)
                if match:
                    if pending and (match[1] in audit_text or path == "crates/node/src/link/dial_budget/relay_no_ack.rs"):
                        tests.append({"path": path, "line": n, "test": match[1]})
                    pending = False
    return {"schema": 1, "scope": "static-source-only; test existence is not execution",
            "history": HISTORY, "rebuild_base": "c5c31ebdf",
            "research_snapshot": manifest["khor"], "manifest_sha256": hashlib.sha256(manifest_bytes).hexdigest(),
            "upstream_archive_check": "Four network candidate archives SHA-256 verified in memory 2026-12-19; no runtime/compatibility claim. patchbay archive not fetched this run.",
            "packages": inventory, "khor_sections": sections, "references": references, "test_index": tests}


def check_links():
    text = (ROOT / "docs/architecture/network-inheritance.md").read_text()
    links = re.findall(r"\]\(([^)]+)\)", text)
    for link in links:
        if link.startswith("https://github.com/colehank/khor/blob/"):
            suffix = link.split("/blob/", 1)[1]
            commit, path = suffix.split("/", 1)
            git("cat-file", "-e", f"{commit}:{path.split('#')[0]}")
        elif not link.startswith("https://"):
            assert (ROOT / "docs/architecture" / link.split("#")[0]).exists(), link


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("run without -O: assertions are part of the static verification")
    assert sys.argv[1:] in (["--write"], ["--check"]), "use --write or --check"
    result = generate()
    output = HERE / "snapshot.json"
    if sys.argv[1] == "--write":
        output.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
    else:
        assert json.loads(output.read_text()) == result, "static evidence drift"
        check_links()
    print(f"Static evidence OK: {len(result['references'])} paths, {len(result['test_index'])} test symbols; no tests executed")
