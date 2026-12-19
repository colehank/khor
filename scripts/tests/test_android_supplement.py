"""An Android companion must inherit the original RC source and frontend."""
import copy
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from android_release import CERTIFICATE_SHA256, version_code
from android_supplement import validate_product
from release_manifest import digest, files
from test_tag_release import candidate_at


class AndroidCompanionTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        base = Path(self.temporary.name)
        self.candidate, _ = candidate_at(base)
        self.root = base / "android-product"
        self.root.mkdir()
        apk = self.root / "khor-android-arm64.apk"
        apk.write_bytes(b"APK bytes validated by the signed build job")
        (self.root / (apk.name + ".sha256")).write_text(digest(apk) + "  " + apk.name + "\n")
        self.build = dict(schema=1, tag=self.candidate["tag"], source_sha=self.candidate["source_sha"],
                          version=self.candidate["version"], version_code=version_code(self.candidate["tag"])[1],
                          package="io.github.colehank.khor", abi="arm64-v8a", min_sdk=24, debuggable=False,
                          certificate_sha256=CERTIFICATE_SHA256, run_id="43", frontend_run_id="42")
        self.refresh()

    def refresh(self):
        (self.root / "android-build.json").write_text(json.dumps(self.build))
        receipt = dict(schema=1, kind="khor-android-arm64-app", run_id="43",
                       source_sha=self.candidate["source_sha"], version=self.candidate["version"],
                       ui_revision=self.candidate["artifacts"]["ios-archive"]["ui_revision"], files=files(self.root))
        (self.root / "receipt.json").write_text(json.dumps(receipt))

    def test_companion_uses_original_frontend_with_its_own_verified_build_run(self):
        receipt, build = validate_product(self.root, self.candidate, "43")
        self.assertEqual(receipt["run_id"], "43")
        self.assertEqual(build["frontend_run_id"], self.candidate["run_id"])
        with self.assertRaises(ValueError):
            validate_product(self.root, self.candidate, "44")

    def test_same_version_cannot_hide_different_source_frontend_or_certificate(self):
        original = copy.deepcopy(self.build)
        for field, value in [("source_sha", "b" * 40), ("frontend_run_id", "41"),
                             ("certificate_sha256", "0" * 64), ("debuggable", True), ("version_code", 1)]:
            self.build = {**original, field: value}
            self.refresh()
            with self.subTest(field=field), self.assertRaises(ValueError):
                validate_product(self.root, self.candidate, "43")
