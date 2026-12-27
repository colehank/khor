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


if __name__ == "__main__":
    unittest.main()
