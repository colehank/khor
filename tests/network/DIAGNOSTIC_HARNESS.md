# Khor network evidence harness

`diagnostic_harness.py` converts local `khor-peer --observe-network` JSONL into
one safe report for P2/P3 acceptance. It records the route generation and
state, selected executor and egress, selected path counters, response timing,
and the most recent fresh-redial duration. Endpoint IDs, socket addresses,
relay URLs, and credentials are dropped before the report is written. A path
identifier is represented only by a short, domain-separated SHA-256
fingerprint. That lets the report prove that a fresh dial selected a different
carrier without exposing the identifier.

The harness is deliberately an evidence formatter. It does not infer that a
loopback/netlab run represents an iPhone, WAN, or two physical computers. The
output always contains `real_device_verified: false` and keeps `offline` and
`revoke` as `not_recorded` until a wrapper records an observed result.

## Run against a CLI sample

Build the CLI, then capture one or more diagnostic responses. The CLI must be
started with `--observe-network` so each `_network.after` object includes
`route_evidence`.

```sh
cargo run -p khor-cli --bin khor-peer -- \
  --observe-network --network /path/to/network.json \
  probe /path/to/owner 127.0.0.1:0 PEER_ID PEER_IP:PORT \
  > /tmp/khor-network.jsonl

python3 tests/network/diagnostic_harness.py /tmp/khor-network.jsonl \
  --output /tmp/khor-network-evidence.json
```

For a revoke/offline lab, a netlab wrapper may append an annotation event after
the actual action. The annotation is never synthesized by this tool:

```json
{"scenario":"offline","passed":true,"result":"denied"}
```

Without that observed annotation the report remains `passed: false` and
`result: "not_recorded"`. This makes missing physical-device evidence visible
instead of turning a parser run into a false pass.

## Route transition contracts

The output contains `route_contract.stale_to_fresh`. It remains
`not_recorded` until a sample reports `route_state: "stale"` followed by a
sample reporting `route_state: "fresh"`. The contract passes only when the
route generation strictly increases and the selected path fingerprints differ.
If the old path is reused, or either identity is missing, it fails closed.

A netlab wrapper can also assert a fixed executor and egress by adding a
policy to every sample:

```json
{
  "_network": {
    "route_policy": {
      "selected_executor": "primary_endpoint",
      "selected_egress": "configured_relay"
    }
  }
}
```

The output contains `route_contract.fixed_route_policy`. A missing policy is
`not_recorded`; once supplied, every sample must carry the same policy and the
observed route must match it. A direct or alternate relay selected under a
fixed policy is reported as a failure rather than silently treated as a pass.

## Contract tests

```sh
PYTHONPATH=tests/network python3 -m unittest discover -s tests/network -p 'test_*.py'
```
