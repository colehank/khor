#!/usr/bin/env python3
"""Opt-in, non-skipping check for a provisioned Linux sandbox builder."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def main(default: Path, enabled: Path, fixture: Path):
    if sys.platform != "linux" or default.samefile(enabled):
        raise SystemExit("Pass distinct default and linux-sandbox CLI builds on Linux")
    with tempfile.TemporaryDirectory(prefix="khor-sandbox-") as name:
        root = Path(name).resolve()
        package = root / "package"
        package.mkdir()
        identity = "fixture.helper"
        manifest = dict(id=identity, version="1.0.0", api_version=1, capabilities=["helper.invoke"])
        helper = dict(package_id=identity, package_version="1.0.0", api_version=1, program="fixture",
                      args=["context"], permissions=[], timeout_ms=3000,
                      max_output_bytes=4096, max_memory_bytes=64 * 1024 * 1024)
        (package / "manifest.json").write_text(json.dumps(manifest))
        (package / "helper.json").write_text(json.dumps(helper))
        shutil.copy2(fixture, package / "fixture")

        def run(cli, *args, denied=None):
            result = subprocess.run([cli, "--root", "./catalog", *args], cwd=root,
                                    timeout=15, capture_output=True, text=True)
            if denied:
                if result.returncode == 0 or result.stdout or denied not in result.stderr:
                    raise RuntimeError(f"Expected refusal {denied}, got {result}")
                return
            result.check_returncode()
            return json.loads(result.stdout)

        run(default, "package", "install", "./package")
        call = ["helper", "run", identity, "{}"]
        for cli in (default, enabled):
            direct = run(cli, *call)["response"]["output"]
            if Path(direct["cwd"]) != root / "catalog" / identity:
                raise RuntimeError("trusted fixture lost its package directory")
        run(default, *call, "--allow", "--sandbox-required", denied="missing value for --allow")
        run(default, *call, "--root", "--sandbox-required", denied="--root requires a path")
        run(default, *call, "--sandbox-required", denied="SandboxUnavailable")
        isolated = run(enabled, *call, "--sandbox-required")["response"]["output"]
        if isolated["cwd"] != "/" or isolated["package"] != identity:
            raise RuntimeError("isolated fixture did not run in the expected root")
        run(default, "helper", "revoke", identity)
        run(enabled, *call, "--sandbox-required", denied="Revoked")
        run(enabled, "package", "uninstall", identity)
        print(json.dumps({"default_required": "denied", "isolated_json": "passed",
                          "revoked": "denied", "default_bytes": default.stat().st_size,
                          "enabled_bytes": enabled.stat().st_size}, sort_keys=True))


if __name__ == "__main__":
    if len(sys.argv) != 4:
        raise SystemExit("usage: linux_sandbox.py DEFAULT_CLI SANDBOX_CLI HELPER_FIXTURE")
    main(*(Path(arg).resolve(strict=True) for arg in sys.argv[1:]))
