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

    def test_workflow_is_hosted_only(self):
        self.assertEqual(re.findall(r"^ +runs-on: (.*)$", WORKFLOW, re.M), ["ubuntu-24.04"])
        self.assertIn("permissions:\n  contents: read\n\n", WORKFLOW)
        self.assertIn("persist-credentials: false", WORKFLOW)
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


if __name__ == "__main__":
    unittest.main()
