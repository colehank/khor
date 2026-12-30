# Current G6 observation contracts and original business controls

Independent baseline: `441f53a82` (#169, #175 and #178 retained). Dynamic G1
remains in its separate tree; this work does not import it or enable optimization.

The old single-Relay fixture returns before any fault because it requires
`probe_hint(include_relays=true)` to be absent. Current production explicitly
permits a transport-only NativeAuto observation of the same configured single
origin. The existing normal Rust policy test
`single_native_auto_transport_probe_uses_only_the_authorized_origin` already
requires the exact target and single authorized hint. The fixture's None
assertion contradicts that contract; it is not evidence that a probe was sent.

The first isolated RED adds a collector acceptance/refusal control for the
current explicit contract. It still requires actual `probe_attempts=0`, and
separately refuses pool-only, strict RelayOnly and legacy automatic NativeAuto
qualification. The RED is a fixture contract defect, not a claim of newly found
production transport failure. Existing failing original business samples stay
RED; only actual original replies, unchanged identities/connections, single
original dispatch, original five-second budget and owned cleanup can pass.

Source-only RED command:

```sh
python3 -BS tests/network/single_relay_cause_test.py \
  SingleControls.test_native_auto_observation_qualification_is_not_an_actual_probe_or_pool_capability
```

Subsequent separate slices will retain the existing single/two-origin G6 cases,
add original business stability independently of those original gates, and
exercise stale-family/candidate source boundaries. No path admission, backoff,
permission, retry or deadline is relaxed. Broader IPv4/IPv6/NAT64, actual mobile
changes, physical NIC/TUN and Apple sending gates remain distinct requirements;
isolated loopback fixtures do not prove them.

## Single-origin fixture correction

The collector now requires NativeAuto transport observation qualification, and
independently requires pool-only, strict RelayOnly and legacy automatic
NativeAuto qualification to remain false. The real Rust fixture compares the
hint's original target and complete address set with exactly its configured
single origin. These are configuration-only checks; they perform no lookup or
transport probe. The real recovery snapshot must still report zero attempted
probes. No production code, path selection, retry, timeout or backoff is changed.

The pre-existing native policy unit and exact-scope collector negative controls
are independent gates. An old report lacking the new independent classifications
cannot masquerade as new-contract evidence. Merely changing the eligibility flag
cannot pass without original business replies, count/identity/connection checks,
fault evidence, original five-second gate, zero actual probes and real cleanup.

Source-only controls:

```sh
python3 -BS tests/network/single_relay_cause_test.py
python3 -BS tests/network/pool_sibling_observation_test.py
python3 -BS tests/network/pool_observation_test.py
```

Acceptance host only:

```sh
cargo test --locked --offline -p khor-network --features p2p --lib \
  single_native_auto_transport_probe_uses_only_the_authorized_origin -- --nocapture
cargo test --locked --offline -p khor-network --features p2p --lib --no-run
python3 -BS tests/network/single_relay_cause.py --suite single \
  --test-bin /absolute/path/to/same-source-network-test \
  --tcp-scope /absolute/path/to/existing-reviewed-tcp-scope.so \
  --root /absolute/path/to/new-private-evidence-directory
```

The cause suite preserves all four actual outcomes and exits nonzero if any
original gate remains red. The unsupported last-path-close control remains
unsupported/RED; a successful sibling never substitutes for the original primary
reply. This slice does not claim all cause controls or the distinct G6 switch
suite passed; independent execution is required.
