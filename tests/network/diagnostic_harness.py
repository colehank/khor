#!/usr/bin/env python3
"""Normalize local Khor network observations into safe acceptance evidence.

The input is JSON lines emitted by ``khor-peer --observe-network`` (or by a
small netlab wrapper that adds ``scenario`` events).  The output deliberately
contains no endpoint ids, socket addresses, relay URLs, credentials, or path
ids.  It is suitable for attaching to an iPhone/two-computer test report while
still making the boundary explicit: this tool never claims that a loopback or
netlab run is a physical-device or WAN validation.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path
from typing import Any, Iterable


SCHEMA = "khor.netlab.evidence/v1"
REQUIRED_ROUTE_FIELDS = {
    "route_generation",
    "route_state",
    "selected_executor",
    "selected_egress",
    "fresh_redial_ms",
    "authenticated_reconnections",
}
ALLOWED_ROUTE_STATES = {"fresh", "stale", "unknown", "unmanaged"}
ALLOWED_EXECUTORS = {"primary_endpoint", "isolated_carrier", "peer_relay"}
ALLOWED_EGRESS = {"direct", "configured_relay", "relay", "peer_relay", "unknown"}
SCENARIOS = {"offline", "revoke"}


def _fingerprint(value: Any) -> str | None:
    """Return a stable, one-way fingerprint for an opaque path identifier."""
    if not isinstance(value, str) or not value:
        return None
    digest = hashlib.sha256(f"khor.path.v1\0{value}".encode("utf-8")).hexdigest()
    return digest[:32]


def _number(value: Any, name: str) -> int | float | None:
    if value is None:
        return None
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise ValueError(f"{name} must be a number or null")
    return value


def _route_evidence(value: Any) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise ValueError("_network.after.route_evidence is required")
    missing = REQUIRED_ROUTE_FIELDS - value.keys()
    if missing:
        raise ValueError(f"route evidence missing fields: {sorted(missing)}")
    generation = value["route_generation"]
    if generation is not None and (
        isinstance(generation, bool) or not isinstance(generation, int) or generation < 0
    ):
        raise ValueError("route_generation must be a non-negative integer or null")
    state = value["route_state"]
    executor = value["selected_executor"]
    egress = value["selected_egress"]
    if state not in ALLOWED_ROUTE_STATES:
        raise ValueError(f"unknown route_state: {state!r}")
    if executor not in ALLOWED_EXECUTORS:
        raise ValueError(f"unknown selected_executor: {executor!r}")
    if egress not in ALLOWED_EGRESS:
        raise ValueError(f"unknown selected_egress: {egress!r}")
    return {
        "route_generation": generation,
        "route_state": state,
        "selected_executor": executor,
        "selected_egress": egress,
        "fresh_redial_ms": _number(value["fresh_redial_ms"], "fresh_redial_ms"),
        "authenticated_reconnections": _number(
            value["authenticated_reconnections"], "authenticated_reconnections"
        ),
    }


def _path(value: Any) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise ValueError("network path must be an object")
    kind = value.get("kind")
    if kind not in {"ip", "relay", "peer_relay", "other"}:
        raise ValueError(f"unknown path kind: {kind!r}")
    # Keep only a one-way fingerprint for transition checks. Do not copy the
    # path id, remote addresses, or any future opaque identifiers.
    return {
        "kind": kind,
        "path_fingerprint": _fingerprint(value.get("id")),
        "selected": bool(value.get("selected", False)),
        "on_configured_relay": bool(value.get("on_configured_relay", False)),
        "rtt_ms": _number(value.get("rtt_ms"), "rtt_ms"),
        "tx_datagrams": _number(value.get("tx_datagrams"), "tx_datagrams"),
        "rx_datagrams": _number(value.get("rx_datagrams"), "rx_datagrams"),
        "stream_frames_tx": _number(
            value.get("stream_frames_tx"), "stream_frames_tx"
        ),
        "stream_frames_rx": _number(
            value.get("stream_frames_rx"), "stream_frames_rx"
        ),
    }


def _route_policy(value: Any) -> dict[str, str] | None:
    if value is None:
        return None
    if not isinstance(value, dict):
        raise ValueError("_network.route_policy must be an object")
    missing = {"selected_executor", "selected_egress"} - value.keys()
    if missing:
        raise ValueError(f"route policy missing fields: {sorted(missing)}")
    executor = value["selected_executor"]
    egress = value["selected_egress"]
    if executor not in ALLOWED_EXECUTORS:
        raise ValueError(f"unknown route policy executor: {executor!r}")
    if egress not in ALLOWED_EGRESS:
        raise ValueError(f"unknown route policy egress: {egress!r}")
    return {"selected_executor": executor, "selected_egress": egress}


def _sample(row: dict[str, Any], index: int) -> dict[str, Any]:
    network = row.get("_network")
    if not isinstance(network, dict):
        raise ValueError(f"sample {index} has no _network object")
    after = network.get("after")
    if not isinstance(after, dict):
        raise ValueError(f"sample {index} has no _network.after object")
    timing = network.get("timing_ms", {})
    if not isinstance(timing, dict):
        raise ValueError(f"sample {index} timing_ms must be an object")
    return {
        "index": index,
        "ok": bool(row.get("ok", False)),
        "response_ms": _number(network.get("timing_ms", {}).get("response"), "response_ms"),
        "timing_ms": {
            name: _number(timing.get(name), f"timing_ms.{name}")
            for name in ("endpoint_ready", "dial", "response", "first_response", "overall")
        },
        "route_evidence": _route_evidence(after.get("route_evidence")),
        "paths": [_path(path) for path in after.get("paths", [])],
        "route_policy": _route_policy(network.get("route_policy")),
    }


def _selected_path_fingerprint(sample: dict[str, Any]) -> str | None:
    selected = [path for path in sample["paths"] if path["selected"]]
    if len(selected) != 1:
        return None
    return selected[0]["path_fingerprint"]


def _contract(observed: bool, passed: bool, result: str, **details: Any) -> dict[str, Any]:
    return {"observed": observed, "passed": passed, "result": result, **details}


def _stale_to_fresh_contract(samples: list[dict[str, Any]]) -> dict[str, Any]:
    stale_indices = [
        index
        for index, sample in enumerate(samples)
        if sample["route_evidence"]["route_state"] == "stale"
    ]
    if not stale_indices:
        return _contract(False, False, "not_recorded")

    transitions: list[dict[str, Any]] = []
    for stale_index in stale_indices:
        stale = samples[stale_index]
        fresh_index = next(
            (
                index
                for index in range(stale_index + 1, len(samples))
                if samples[index]["route_evidence"]["route_state"] == "fresh"
            ),
            None,
        )
        if fresh_index is None:
            return _contract(
                True,
                False,
                "fresh_route_not_observed",
                stale_index=stale_index,
            )
        fresh = samples[fresh_index]
        stale_generation = stale["route_evidence"]["route_generation"]
        fresh_generation = fresh["route_evidence"]["route_generation"]
        if stale_generation is None or fresh_generation is None:
            return _contract(
                True,
                False,
                "route_generation_missing",
                stale_index=stale_index,
                fresh_index=fresh_index,
            )
        if fresh_generation <= stale_generation:
            return _contract(
                True,
                False,
                "route_generation_not_advanced",
                stale_index=stale_index,
                fresh_index=fresh_index,
                stale_generation=stale_generation,
                fresh_generation=fresh_generation,
            )
        stale_path = _selected_path_fingerprint(stale)
        fresh_path = _selected_path_fingerprint(fresh)
        if stale_path is None or fresh_path is None:
            return _contract(
                True,
                False,
                "selected_path_fingerprint_missing",
                stale_index=stale_index,
                fresh_index=fresh_index,
            )
        if stale_path == fresh_path:
            return _contract(
                True,
                False,
                "stale_path_reused",
                stale_index=stale_index,
                fresh_index=fresh_index,
            )
        transitions.append(
            {
                "stale_index": stale_index,
                "fresh_index": fresh_index,
                "stale_generation": stale_generation,
                "fresh_generation": fresh_generation,
                "stale_path": stale_path,
                "fresh_path": fresh_path,
            }
        )

    return _contract(
        True,
        True,
        "fresh_generation_and_path_observed",
        transitions=transitions,
    )

def _fixed_route_policy_contract(samples: list[dict[str, Any]]) -> dict[str, Any]:
    policies = [sample["route_policy"] for sample in samples if sample["route_policy"]]
    if not policies:
        return _contract(False, False, "not_recorded")
    expected = policies[0]
    if any(policy != expected for policy in policies[1:]):
        return _contract(True, False, "route_policy_changed", expected=expected)
    missing = [index for index, sample in enumerate(samples) if sample["route_policy"] is None]
    if missing:
        return _contract(
            True,
            False,
            "route_policy_missing",
            expected=expected,
            missing=missing,
        )
    mismatches = [
        index
        for index, sample in enumerate(samples)
        if sample["route_evidence"]["selected_executor"] != expected["selected_executor"]
        or sample["route_evidence"]["selected_egress"] != expected["selected_egress"]
    ]
    if mismatches:
        return _contract(
            True,
            False,
            "selected_route_did_not_match_policy",
            expected=expected,
            mismatches=mismatches,
        )
    return _contract(True, True, "selected_route_matches_policy", expected=expected)


def _route_contract(samples: list[dict[str, Any]]) -> dict[str, dict[str, Any]]:
    return {
        "stale_to_fresh": _stale_to_fresh_contract(samples),
        "fixed_route_policy": _fixed_route_policy_contract(samples),
    }


def _iter_rows(source: Iterable[str]) -> tuple[list[dict[str, Any]], dict[str, dict[str, Any]]]:
    samples: list[dict[str, Any]] = []
    outcomes: dict[str, dict[str, Any]] = {}
    for line_no, line in enumerate(source, 1):
        if not line.strip():
            continue
        try:
            row = json.loads(line)
        except json.JSONDecodeError as error:
            raise ValueError(f"line {line_no} is not JSON: {error.msg}") from error
        if not isinstance(row, dict):
            raise ValueError(f"line {line_no} must be a JSON object")
        scenario = row.get("scenario")
        if scenario in SCENARIOS:
            # Scenario annotations are produced by the netlab wrapper after
            # it performs the actual revoke/offline action. Missing or false
            # annotations remain explicit failures instead of becoming a pass.
            outcomes[scenario] = {
                "observed": True,
                "passed": bool(row.get("passed", False)),
                "result": str(row.get("result", "unspecified")),
            }
            continue
        samples.append(_sample(row, len(samples)))
    return samples, outcomes


def build_evidence(rows: Iterable[str], source: str) -> dict[str, Any]:
    samples, outcomes = _iter_rows(rows)
    if not samples:
        raise ValueError("at least one network sample is required")
    return {
        "schema": SCHEMA,
        "source": source,
        "real_device_verified": False,
        "scope": "local_cli_or_netlab_observations",
        "samples": samples,
        "route_contract": _route_contract(samples),
        "recovery_results": {
            name: outcomes.get(
                name,
                {
                    "observed": False,
                    "passed": False,
                    "result": "not_recorded",
                },
            )
            for name in sorted(SCENARIOS)
        },
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", help="JSONL path, or - for stdin")
    parser.add_argument("--output", type=Path, help="write evidence JSON to this path")
    args = parser.parse_args()
    try:
        if args.input == "-":
            result = build_evidence(sys.stdin, "stdin")
        else:
            source = str(Path(args.input).resolve())
            with Path(args.input).open(encoding="utf-8") as stream:
                result = build_evidence(stream, source)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    encoded = json.dumps(result, indent=2, sort_keys=True) + "\n"
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(encoded, encoding="utf-8")
    print(encoded, end="")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
