# Khor network evidence harness

`diagnostic_harness.py` converts local `khor-peer --observe-network` JSONL into
one safe report for P2/P3 acceptance. It records the route generation and
state, selected executor and egress, selected path counters, response timing,
and the most recent fresh-redial duration. Endpoint IDs, path IDs, socket
addresses, relay URLs, and credentials are dropped before the report is
written.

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

## Contract tests

```sh
python3 -m unittest tests/network/test_diagnostic_harness.py
```
