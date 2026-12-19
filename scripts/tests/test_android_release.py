"""Reject Android upgrades with the wrong identity, signing key or candidate."""
import copy
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from android_release import CERTIFICATE_SHA256, validate_build, verify_signer, version_code
from release_candidate import CURRENT_PLATFORMS, SCHEMA2_PLATFORMS, platforms


class AndroidReleaseTests(unittest.TestCase):
    def test_sdk37_real_tool_output(self):
        for name in ("apksigner-sdk37.txt", "apksigner-sdk37-v2.txt"):
            report = (Path(__file__).parent / "fixtures" / name).read_text()
            with self.subTest(name=name):
                self.assertEqual(verify_signer(report, CERTIFICATE_SHA256), {CERTIFICATE_SHA256})

    def test_actual_apksigner_numbered_and_sdk_range_output(self):
        digest = CERTIFICATE_SHA256
        for report in [f"Signer #1 certificate SHA-256 digest: {digest}\n",
                       f"Signer (minSdkVersion=24, maxSdkVersion=32) certificate SHA-256 digest: {digest}\n"
                       f"Signer (minSdkVersion=33, maxSdkVersion=2147483647) certificate SHA-256 digest: {digest}\n",
                       f"V2 Signer: certificate SHA-256 digest: {digest}\n",
                       f"Signer #1 certificate SHA-256 digest: {digest.upper()}\n"]:
            self.assertEqual(verify_signer(report, digest), {digest})

    def test_source_stamp_cannot_replace_app_signers_and_mixed_keys_fail(self):
        digest = CERTIFICATE_SHA256
        wrong = "0" * 64
        for report in ["", f"Source Stamp Signer certificate SHA-256 digest: {digest}\n",
                       f"Signer #1 certificate SHA-256 digest: {wrong}\n",
                       f"Signer #1 certificate SHA-256 digest: {digest}\nSigner #2 certificate SHA-256 digest: {wrong}\n",
                       f"Signer (minSdkVersion=24, maxSdkVersion=32) certificate SHA-256 digest: {wrong}\n"
                       f"Signer (minSdkVersion=33, maxSdkVersion=2147483647) certificate SHA-256 digest: {digest}\n",
                       f"V3.0 Signer: certificate SHA-256 digest: {digest}\nUnexpected Signer: certificate SHA-256 digest: {wrong}\n"]:
            with self.subTest(report=report), self.assertRaises(ValueError):
                verify_signer(report, digest)

    def test_version_codes_order_rcs_patches_and_minor_versions(self):
        tags = ["v0.2.0-rc.47", "v0.2.0-rc.48", "v0.2.1-rc.1", "v0.3.0-rc.1"]
        codes = [version_code(tag)[1] for tag in tags]
        self.assertEqual(codes, sorted(set(codes)))
        self.assertEqual(version_code(tags[0]), ("0.2.0", 2_000_094))
        for invalid in ["v0.2.0", "android-v0.2.0-rc.47", "v00.2.0-rc.47", "v0.2.0-rc.0",
                        "v0.2.0-rc.5000", "v0.100.0-rc.1", "v22.0.0-rc.1", "v0.2.0-rc.1\n"]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                version_code(invalid)

    def test_new_rcs_require_android_and_legacy_manifests_still_validate(self):
        legacy = dict(schema=2, artifacts=dict.fromkeys(SCHEMA2_PLATFORMS))
        self.assertEqual(platforms(legacy), SCHEMA2_PLATFORMS)
        current = dict(schema=3, artifacts=dict.fromkeys(CURRENT_PLATFORMS))
        self.assertEqual(platforms(current), CURRENT_PLATFORMS)
        del current["artifacts"]["khor-android-arm64-app"]
        with self.assertRaisesRegex(ValueError, "Incomplete platform"):
            platforms(current)
        legacy["artifacts"]["khor-android-arm64-app"] = None
        with self.assertRaises(ValueError):
            platforms(legacy)

    def test_signer_debug_status_and_source_must_belong_to_this_candidate(self):
        record = dict(tag="v0.2.0-rc.47", source_sha="a" * 40, run_id="42")
        build = dict(schema=1, tag=record["tag"], source_sha=record["source_sha"], version="0.2.0",
                     version_code=2_000_094, run_id="42", frontend_run_id="42",
                     package="io.github.colehank.khor", abi="arm64-v8a", min_sdk=24,
                     certificate_sha256=CERTIFICATE_SHA256, debuggable=False)
        self.assertEqual(validate_build(record, build), build)
        for name, value in [("certificate_sha256", "0" * 64), ("debuggable", True),
                            ("version_code", 2000), ("source_sha", "b" * 40),
                            ("frontend_run_id", "41"), ("run_id", "43"),
                            ("abi", "x86_64"), ("package", "io.github.colehank.khor.debug")]:
            changed = copy.deepcopy(build)
            changed[name] = value
            with self.subTest(field=name), self.assertRaises(ValueError):
                validate_build(record, changed)


if __name__ == "__main__":
    unittest.main()
