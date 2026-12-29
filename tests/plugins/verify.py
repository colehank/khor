#!/usr/bin/env python3
"""Deterministic P6 plugin and helper acceptance harness.

This is a local contract check. It reports exactly what it proves and keeps
real-device and OS-sandbox claims false instead of inferring them from tests.
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PLUGIN = ROOT / "plugins" / "markdown-export"
SOURCE = PLUGIN / "src" / "lib.rs"
MANIFEST = PLUGIN / "Cargo.toml"


def run(command: list[str]) -> dict[str, object]:
    result = subprocess.run(
        command,
        cwd=ROOT,
        text=True,
        capture_output=True,
        timeout=180,
    )
    record = {
        "command": " ".join(command),
        "returncode": result.returncode,
        "passed": result.returncode == 0,
    }
    if result.returncode:
        record["stdout_tail"] = result.stdout[-2000:]
        record["stderr_tail"] = result.stderr[-2000:]
    return record


def main() -> int:
    if not (ROOT / "Cargo.lock").is_file():
        raise SystemExit("run from a Khor checkout with Cargo.lock")

    # Keep this package a narrow implementation of the trusted text contract.
    # A package gaining direct process, filesystem, socket, or Khor network
    # access must go through a separately reviewed helper/Host boundary.
    source = SOURCE.read_text()
    forbidden = [
        "std::fs",
        "std::process",
        "std::net",
        "tokio::net",
        "iroh",
        "khor_network",
    ]
    violations = [name for name in forbidden if name in source]
    if violations:
        raise SystemExit(f"markdown plugin widened its direct boundary: {violations}")
    if "khor_runtime::TextPlugin" not in source:
        raise SystemExit("markdown plugin no longer uses the narrow text contract")

    commands = [
        ["cargo", "test", "--locked", "-p", "khor-markdown-export"],
        ["cargo", "test", "--locked", "-p", "khor-runtime", "--test", "helper_boundary"],
        ["cargo", "test", "--locked", "-p", "khor-runtime", "--test", "package_directory"],
        ["cargo", "test", "--locked", "-p", "khor-cli", "--test", "package"],
    ]
    if os.name == "posix":
        commands.append([sys.executable, "tests/plugins/markdown.py"])
    if sys.platform == "linux":
        # Host-independent refusal and executable pin checks only. The live
        # profile requires a provisioned builder and explicit process tests.
        commands.append(["cargo", "test", "--locked", "-p", "khor-runtime",
                         "--features", "linux-sandbox", "--lib", "sandbox"])
    checks = [run(command) for command in commands]
    failed = [check for check in checks if not check["passed"]]
    summary = {
        "passed": not failed,
        "checks": checks,
        "plugin": "markdown.export",
        "direct_boundary": "trusted text only",
        "real_device_verified": False,
        "os_sandbox_verified": False,
        "network_access_verified": False,
        "dynamic_loader_verified": False,
    }
    print(json.dumps(summary, indent=2, sort_keys=True))
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
