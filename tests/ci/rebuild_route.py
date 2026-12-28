"""Exercise the actual inline control code offline, with no GitHub credentials."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import textwrap
import unittest

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = (ROOT / ".github/workflows/rebuild-quality.yml").read_text()
JOBS = dict(re.findall(r"^  ([\w-]+):\n(.*?)(?=^  [\w-]+:\n|\Z)", WORKFLOW.split("\njobs:\n")[1], re.M | re.S))
SHA = "f" * 40


class RoutingTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.env = {
            "GITHUB_REPOSITORY": "colehank/khor", "GITHUB_ACTOR_ID": "72941250",
            "GITHUB_TRIGGERING_ACTOR": "colehank", "GITHUB_EVENT_NAME": "pull_request",
            "GITHUB_REF": "refs/pull/7/merge", "GITHUB_RUN_ID": "123", "GITHUB_RUN_ATTEMPT": "2",
            "GITHUB_OUTPUT": str(self.root / "out"), "GITHUB_EVENT_PATH": str(self.root / "event"),
            "SOURCE_SHA": SHA, "RUN_ID": "456", "CONCLUSION": "success",
            "PATH": str(self.root) + os.pathsep + os.defpath,
        }

    def control(self, job, succeeds=True, **extra):
        (code,) = re.findall(r"python3 -I - <<'PY'\n(.*?)^          PY$", JOBS[job], re.M | re.S)
        run = subprocess.run([sys.executable, "-I", "-"], cwd=self.root, env={**self.env, **extra},
                             input=textwrap.dedent(code), text=True, capture_output=True)
        self.assertEqual(run.returncode == 0, succeeds, run.stderr)

    def test_owner_route_requires_all_identity_and_source_checks(self):
        def route(expected, *, author=72941250, fork=False, repo="colehank/khor", base="rebuild", **env):
            source = {"full_name": repo, "fork": fork}
            event = {"pull_request": {"user": {"id": author}, "base": {"ref": base},
                                      "head": {"repo": source}}}
            (self.root / "event").write_text(json.dumps(event))
            (self.root / "out").write_text("")
            self.control("changes", **env)
            self.assertEqual((self.root / "out").read_text(), "mac_route=" + expected + "\n")

        route("fleet")
        route("fleet", GITHUB_EVENT_NAME="push", GITHUB_REF="refs/heads/rebuild")
        for change in (dict(author=1), dict(fork=True), dict(repo="other/khor"), dict(base="main"),
                       dict(GITHUB_TRIGGERING_ACTOR="other"), dict(GITHUB_ACTOR_ID="1"),
                       dict(GITHUB_REPOSITORY="other/khor"), dict(GITHUB_EVENT_NAME="workflow_dispatch"),
                       dict(GITHUB_EVENT_NAME="push", GITHUB_REF="refs/heads/main")):
            with self.subTest(change=change):
                route("hosted", **change)

    def test_receipt_binds_single_mac_source_request_and_successful_steps(self):
        probe = self.root / "gh"
        probe.write_text('#!/bin/sh\n[ "$*" = "api repos/colehank/khor-build/actions/runs/456/jobs?per_page=100" ] || exit 1\ncat jobs\n')
        probe.chmod(0o700)
        passed = dict(status="completed", conclusion="success")
        steps = [dict(name=name, **passed) for name in
                 ("Verify signed rebuild source", "Check native ACP Runtime", "Check native macOS desktop")]
        mac = dict(name=f"Rebuild macOS 123-2 @{SHA}", labels=["khor-macos-arm64"], steps=steps, run_id=456, **passed)
        admit = dict(name="admit", run_id=456, **passed)
        skipped = dict(name="probe", run_id=456, status="completed", conclusion="skipped")

        def check(*jobs, succeeds=False, **env):
            (self.root / "jobs").write_text(json.dumps(dict(jobs=jobs, total_count=len(jobs))))
            self.control("signed_macos", succeeds, **env)

        check(admit, mac, skipped, succeeds=True)
        check(admit, mac, CONCLUSION="cancelled")
        check(admit, mac, RUN_ID="")
        check(admit, mac, SOURCE_SHA="e" * 40)
        check(admit, mac, GITHUB_RUN_ATTEMPT="3")
        check(admit, dict(mac, run_id=789))
        check(admit, dict(mac, labels=["macos-15"]))
        check(admit, dict(mac, conclusion="skipped"))
        check(admit, mac, mac)
        check(admit, dict(skipped, conclusion="success"))
        check(admit, mac, dict(skipped, conclusion="success"))
        check(mac)
        for index in range(len(steps)):
            for outcome in ("skipped", "failure", "cancelled"):
                broken = list(steps)
                broken[index] = dict(steps[index], conclusion=outcome)
                check(admit, dict(mac, steps=broken))

    def test_gate_allows_only_intentional_skips(self):
        needed = set(re.search(r"needs: \[(.*?)\]", JOBS["gate"])[1].split(", "))
        self.assertEqual(needed, JOBS.keys() - {"gate"})
        for route, inactive in (("fleet", "desktop"), ("hosted", "signed_macos")):
            results = {name: {"result": "success"} for name in needed}
            results["changes"]["outputs"] = dict(code="true", mac_route=route)
            results[inactive]["result"] = "skipped"
            self.control("gate", RESULTS=json.dumps(results))
            for name in needed:
                with self.subTest(route=route, job=name):
                    changed = {**results, name: dict(results[name], result="success" if name == inactive else "skipped")}
                    self.control("gate", False, RESULTS=json.dumps(changed))
            results["changes"]["outputs"]["code"] = "false"
            for name in needed - {"changes"}:
                results[name]["result"] = "skipped"
            self.control("gate", RESULTS=json.dumps(results))
            results["changes"]["result"] = "failure"
            self.control("gate", False, RESULTS=json.dumps(results))

    def test_shared_checks_use_the_configured_target_and_propagate_failures(self):
        # Dry run only. Both signed and hosted jobs execute these same scripts.
        for tool in ("rustup", "cargo", "python3"):
            command = self.root / tool
            command.write_text('#!/bin/sh\necho "$*" >> calls\n[ "$1" != "$FAIL_ON" ]\n')
            command.chmod(0o700)
        cases = (("hosted", {}), ("fleet", {"CARGO_TARGET_DIR": str(self.root / "warm target")}))
        for name, settings in cases:
            wd = self.root / name
            wd.mkdir()
            temp = wd / "runner"
            temp.mkdir()
            target = Path(settings.get("CARGO_TARGET_DIR", "target"))
            desktop = wd / target / "debug/khor-desktop"
            desktop.parent.mkdir(parents=True)
            desktop.write_text('#!/bin/sh\necho "$*" >> calls\nexit "$QA_EXIT"\n')
            desktop.chmod(0o700)

            def run(script, succeeds=True, **extra):
                env = {**self.env, **settings, "RUNNER_TEMP": str(temp), "QA_EXIT": "2", **extra}
                result = subprocess.run(["bash", str(ROOT / "tests/ci" / script)], cwd=wd, env=env,
                                        text=True, capture_output=True)
                self.assertEqual(result.returncode == 0, succeeds, result.stderr)

            run("native-runtime.sh")
            run("macos-desktop.sh")
            calls = (wd / "calls").read_text()
            for check in (f"tests/runtime/native.py {target}/debug/khor-node {target}/debug/khor-session-host",
                          "tests/runtime/cli_observation.py", "--no-default-features",
                          "tests/runtime/owned_process_test.py", f"tests/runtime/controller.py {target}/debug/khor-node {temp}/native-plain-target/debug/khor-session-host",
                          "clippy --locked -p khor-desktop --all-targets --all-features -- -D warnings",
                          "test --locked -p khor-desktop --all-features",
                          "--entry host", "--entry view", "--entry data", "--acceptance-report",
                          "--acceptance-commands", "-m py_compile"):
                self.assertIn(check, calls)
            temp = wd / "second-run"
            temp.mkdir()
            run("native-runtime.sh", False, FAIL_ON="clippy")
            run("macos-desktop.sh", False, QA_EXIT="0")

    def test_signer_executes_only_the_pinned_bridge(self):
        signed = JOBS["signed_macos"]
        self.assertEqual(signed.count("uses:"), 1)
        self.assertEqual(signed.count("run:"), 3)
        for marker in ("runs-on: ubuntu-24.04", "needs.changes.outputs.mac_route == 'fleet'",
                       "ref: 9b5fccad4e4e8a206f4c52f2c6a02a02d3b8a175",
                       "sparse-checkout: scripts/build_bridge.py", "persist-credentials: false",
                       "python3 -I scripts/build_bridge.py dispatch --kind probe --suite runtime --scope desktop --interaction-scope all",
                       "python3 -I scripts/build_bridge.py token"):
            self.assertIn(marker, signed)
        self.assertNotIn("continue-on-error", signed)
        self.assertNotIn("secrets.", WORKFLOW.replace(signed, ""))
        self.assertIn("needs.changes.outputs.mac_route == 'hosted'", JOBS["desktop"])
        self.assertIn("""'fleet' && '["ubuntu-24.04"]' || '["ubuntu-24.04","macos-15"]'""", JOBS["native_runtime"])
        self.assertIn("bash tests/ci/native-runtime.sh", JOBS["native_runtime"])
        self.assertIn("bash tests/ci/macos-desktop.sh", JOBS["desktop"])


if __name__ == "__main__":
    unittest.main()
