"""Run the Android process guard against synthetic GitHub events, without ADB."""
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
ENTRY = ROOT / "apps/mobile/android/ci/hosted.py"
WORKFLOW = (ROOT / ".github/workflows/rebuild-android.yml").read_text()


class AndroidPolicy(unittest.TestCase):
    def check(self, accepted, *, repo="colehank/khor", fork=False, base="rebuild", **changes):
        head = {"repo": {"full_name": repo, "fork": fork}}
        with tempfile.TemporaryDirectory() as home:
            event = Path(home) / "event"
            event.write_text(json.dumps({"pull_request": {"base": {"ref": base}, "head": head}}))
            env = dict(KHOR_HOSTED_ENV="github-hosted", RUNNER_OS="Linux", RUNNER_ARCH="X64",
                       GITHUB_REPOSITORY="colehank/khor", GITHUB_EVENT_NAME="pull_request",
                       GITHUB_REF="refs/pull/42/merge", GITHUB_EVENT_PATH=str(event))
            outcome = subprocess.run([sys.executable, "-I", str(ENTRY)], env={**env, **changes},
                                     capture_output=True, text=True)
            self.assertEqual(outcome.returncode == 0, accepted, outcome.stderr)

    def test_pull_requests(self):
        self.check(True)
        for override in (dict(repo="other/khor"), dict(fork=True), dict(fork=None), dict(base="main"),
                         dict(GITHUB_REPOSITORY="other/khor"), dict(GITHUB_REF="refs/heads/rebuild"),
                         dict(GITHUB_EVENT_NAME="pull_request_target"), dict(RUNNER_OS="Windows"),
                         dict(KHOR_HOSTED_ENV="self-hosted"), dict(RUNNER_ARCH="ARM64")):
            with self.subTest(change=override):
                self.check(False, **override)

    def test_named_branches(self):
        for name in ("push", "workflow_dispatch"):
            for ref in ("refs/heads/rebuild", "refs/heads/main", "refs/tags/rebuild", "refs/pull/1/merge"):
                with self.subTest(name=name, ref=ref):
                    self.check(ref == "refs/heads/rebuild", GITHUB_EVENT_NAME=name, GITHUB_REF=ref)

    def test_first_boot_must_stabilize_before_one_bind(self):
        # Exercise the real gate with synthetic SDK replies only. The first
        # activity is replaced and the asset sequence advances once more.
        # The device setup replies are part of the real gate protocol too.
        source = (ROOT / "apps/mobile/android/ci/probe.sh").read_text()
        gate = source[source.index("await_assets() {"):source.index("await_phase swipe")]
        shell = r"""
set -euo pipefail
package=synthetic
tick=0
sleep() { tick=$((tick+1)); }
die() { exit 4; }
probe_summary() { :; }
timeout() { [[ "$*" == *wait-for-broadcast-barrier* ]]; }
adb() {
    case "$*" in
        *files/phase) echo waiting ;;
        *"getprop sys.boot_completed"|*"settings --user 0 get secure user_setup_complete"|*"settings get global device_provisioned") echo 1 ;;
        *files/ready) if (( tick < 3 )); then echo 1;else echo 2;fi ;;
        *files/assets) if (( tick < 4 ));then echo 4;else echo 5;fi ;;
        *"cmd overlay list"*)
            echo "[x] com.android.systemui:neutral"
            echo "[x] com.android.systemui:accent"
            if (( tick >= 2 && !missing ));then echo "[x] com.android.systemui:dynamic";fi ;;
        *"mv files/arm.tmp files/arm"*)
            [[ "$*" == *"printf %s 2 >"* ]] && echo "bind $tick" ;;
        *) exit 3 ;;
    esac
}
"""
        for missing in (0, 1):
            result = subprocess.run(["bash", "-c", shell + f"missing={missing}\n" + gate],
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 4 if missing else 0, result.stderr)
            self.assertEqual([line for line in result.stdout.splitlines() if line.startswith("bind")],
                             [] if missing else ["bind 6"])

    def test_workflow_is_hosted_only(self):
        self.assertEqual(re.findall(r"^ +runs-on: (.*)$", WORKFLOW, re.M), ["ubuntu-24.04"])
        self.assertIn("permissions:\n  contents: read\n\n", WORKFLOW)
        self.assertIn("persist-credentials: false", WORKFLOW)
        self.assertEqual(WORKFLOW.count("KHOR_SYSTEM_IME_QA: '1'"), 1)
        self.assertNotIn("pull_request_target", WORKFLOW)
        self.assertNotIn("secrets.", WORKFLOW)
        self.assertIn("github.event.pull_request.head.repo.full_name == github.repository", WORKFLOW)
        self.assertIn("github.event.pull_request.head.repo.fork == false", WORKFLOW)
        actions = re.findall(r"uses: (\S+)", WORKFLOW)
        self.assertTrue(actions)
        for action in actions:
            self.assertRegex(action, r"@[a-f0-9]{40}$")
        scopes = re.findall(r"    branches: \[rebuild\]\n    paths:\n((?:      - .*\n)+)", WORKFLOW)
        self.assertEqual(len(scopes), 2)
        self.assertEqual(*scopes)
        self.assertIn("apps/mobile/android/**", scopes[0])

    def test_creator_uses_ordinary_app_after_all_existing_gates(self):
        script = (ROOT / "apps/mobile/android/ci/emulator.sh").read_text()
        commands = [
            'timeout 2m python3 "$android/ci/system_ime.py"',
            'timeout 5m python3 "$android/ci/remote.py"',
            'timeout 4m python3 "$android/ci/workbench.py"',
            'timeout 6m python3 "$android/ci/workbench.py"',
            'timeout 4m python3 -BS "$android/ci/creator.py" --bins "$CARGO_TARGET_DIR/debug" '
            '--apk "$app/probe.apk" --root "$work/creator"',
        ]
        offsets = [script.index(command) for command in commands]
        self.assertEqual(offsets, sorted(offsets))
        self.assertEqual(script.count('"$android/ci/creator.py"'), 1)
        self.assertIn('--references-only', script)
        self.assertIn('"$api" == 36 && "$abi" == x86_64 && "$page" == 16384', script)
        self.assertEqual(re.findall(r"timeout-minutes: (\d+)", WORKFLOW), ['30'])
        remote = (ROOT / "apps/mobile/android/ci/remote.sh").read_text()
        self.assertIn('--no-default-features -p khor-cli -p khor-node -p khor-session-host --features khor-cli/tasks', remote)
        self.assertIn('-p khor-mobile-transport --features native', remote)
        for name in ('emulator.sh', 'remote.sh', 'terminal.sh', 'apk.sh'):
            self.assertNotIn('task-fixture', (ROOT / 'apps/mobile/android/ci' / name).read_text())


if __name__ == "__main__":
    unittest.main()
