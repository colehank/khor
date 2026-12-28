#!/usr/bin/env python3
"""Contract tests for the sanitized P2/P3 network evidence harness."""

import json
import unittest

from diagnostic_harness import build_evidence


def line(**overrides):
    value = {
        "ok": True,
        "_network": {
            "relay_url": "https://relay.example.invalid/secret-token",
            "timing_ms": {
                "endpoint_ready": 1.0,
                "dial": 2.0,
                "response": 3.0,
                "first_response": 3.0,
                "overall": 4.0,
            },
            "after": {
                "local_addresses": ["192.0.2.7:1234"],
                "paths": [
                    {
                        "id": "secret-path-id",
                        "kind": "relay",
                        "selected": True,
                        "on_configured_relay": True,
                        "rtt_ms": 42.0,
                        "tx_datagrams": 3,
                        "rx_datagrams": 4,
                        "stream_frames_tx": 5,
                        "stream_frames_rx": 6,
                    }
                ],
                "route_evidence": {
                    "route_generation": 7,
                    "route_state": "fresh",
                    "selected_executor": "primary_endpoint",
                    "selected_egress": "configured_relay",
                    "fresh_redial_ms": 18,
                    "authenticated_reconnections": 1,
                },
            },
        },
    }
    value.update(overrides)
    return json.dumps(value)


class DiagnosticHarnessTests(unittest.TestCase):
    def test_normalizes_and_redacts_route_evidence(self):
        result = build_evidence([line()], "fixture")
        self.assertEqual(result["schema"], "khor.netlab.evidence/v1")
        self.assertFalse(result["real_device_verified"])
        sample = result["samples"][0]
        self.assertEqual(sample["route_evidence"]["route_generation"], 7)
        self.assertEqual(sample["route_evidence"]["selected_egress"], "configured_relay")
        self.assertEqual(sample["paths"][0]["kind"], "relay")
        encoded = json.dumps(result)
        self.assertNotIn("secret-path-id", encoded)
        self.assertNotIn("192.0.2.7", encoded)
        self.assertNotIn("secret-token", encoded)
        self.assertRegex(encoded, r'"path_fingerprint": "[0-9a-f]{32}"')
        self.assertEqual(
            result["route_contract"]["stale_to_fresh"],
            {"observed": False, "passed": False, "result": "not_recorded"},
        )

    def test_revoke_and_offline_are_not_claimed_without_annotations(self):
        result = build_evidence([line()], "fixture")
        for outcome in result["recovery_results"].values():
            self.assertFalse(outcome["observed"])
            self.assertFalse(outcome["passed"])
            self.assertEqual(outcome["result"], "not_recorded")

    def test_wrapper_annotations_are_preserved(self):
        result = build_evidence(
            [line(), json.dumps({"scenario": "offline", "passed": True, "result": "denied"})],
            "fixture",
        )
        self.assertEqual(result["recovery_results"]["offline"], {
            "observed": True,
            "passed": True,
            "result": "denied",
        })
        self.assertFalse(result["recovery_results"]["revoke"]["observed"])

    def test_missing_route_evidence_fails_closed(self):
        value = json.loads(line())
        del value["_network"]["after"]["route_evidence"]["route_generation"]
        with self.assertRaises(ValueError):
            build_evidence([json.dumps(value)], "fixture")

    def test_stale_route_requires_new_generation_and_path(self):
        stale = json.loads(line())
        stale["_network"]["after"]["route_evidence"].update(
            route_generation=8,
            route_state="stale",
        )
        fresh = json.loads(line())
        fresh["_network"]["after"]["route_evidence"].update(
            route_generation=9,
            route_state="fresh",
        )
        fresh["_network"]["after"]["paths"][0]["id"] = "fresh-path-id"
        result = build_evidence(
            [json.dumps(stale), json.dumps(fresh)],
            "fixture",
        )
        contract = result["route_contract"]["stale_to_fresh"]
        self.assertTrue(contract["observed"])
        self.assertTrue(contract["passed"])
        self.assertEqual(contract["result"], "fresh_generation_and_path_observed")
        self.assertNotEqual(
            contract["transitions"][0]["stale_path"],
            contract["transitions"][0]["fresh_path"],
        )
        encoded = json.dumps(result)
        self.assertNotIn("secret-path-id", encoded)
        self.assertNotIn("fresh-path-id", encoded)

    def test_stale_route_reuse_fails_closed(self):
        stale = json.loads(line())
        stale["_network"]["after"]["route_evidence"].update(
            route_generation=8,
            route_state="stale",
        )
        fresh = json.loads(line())
        fresh["_network"]["after"]["route_evidence"].update(
            route_generation=9,
            route_state="fresh",
        )
        result = build_evidence(
            [json.dumps(stale), json.dumps(fresh)],
            "fixture",
        )
        contract = result["route_contract"]["stale_to_fresh"]
        self.assertTrue(contract["observed"])
        self.assertFalse(contract["passed"])
        self.assertEqual(contract["result"], "stale_path_reused")

    def test_fixed_route_policy_rejects_silent_egress_fallback(self):
        expected = {
            "selected_executor": "primary_endpoint",
            "selected_egress": "configured_relay",
        }
        first = json.loads(line())
        first["_network"]["route_policy"] = expected
        second = json.loads(line())
        second["_network"]["route_policy"] = expected
        second["_network"]["after"]["route_evidence"]["selected_egress"] = "relay"
        result = build_evidence(
            [json.dumps(first), json.dumps(second)],
            "fixture",
        )
        contract = result["route_contract"]["fixed_route_policy"]
        self.assertTrue(contract["observed"])
        self.assertFalse(contract["passed"])
        self.assertEqual(contract["result"], "selected_route_did_not_match_policy")

    def test_fixed_route_policy_passes_when_every_sample_matches(self):
        expected = {
            "selected_executor": "primary_endpoint",
            "selected_egress": "configured_relay",
        }
        rows = []
        for _ in range(2):
            sample = json.loads(line())
            sample["_network"]["route_policy"] = expected
            rows.append(json.dumps(sample))
        result = build_evidence(rows, "fixture")
        contract = result["route_contract"]["fixed_route_policy"]
        self.assertTrue(contract["observed"])
        self.assertTrue(contract["passed"])
        self.assertEqual(contract["result"], "selected_route_matches_policy")


if __name__ == "__main__":
    unittest.main()
