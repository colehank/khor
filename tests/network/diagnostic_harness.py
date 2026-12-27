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
    # Do not copy id, remote addresses, or any future opaque identifiers.
    return {
        "kind": kind,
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
