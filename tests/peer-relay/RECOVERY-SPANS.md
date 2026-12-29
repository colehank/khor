# Opt-in recovery timing, one unchanged business sample

Based on `0f271b725`. The Turing f22 evidence keeps two separate failures:

- #3: `business_recovery_failure` says deadline, read_unacknowledged, one silent
  probe and accepted path report. Node saw a carrier sentinel later, but no
  selected business Read. Those facts do not locate the slow authorization or
  prove any ACK. The result stays failed.
- #5: permission_deadline after read_response. The original Input reached Node
  and executed; no write may be resent. Existing diagnostics do not say when
  the complete reply became available or how much deadline remained for current permission.

The new observations change no protocol, IO admission, filesystem access,
permission result, exception, deadline, recovery retry or business dispatch.
They are not a performance fix. Candidate SetupDiagnostics is reused unchanged.
No identifiers, payload, filesystem path, credentials or RTT claim is added.

## Enable on an authorized build host

Build matching existing binaries with `peer-relay` and protocol's
`qa-input-trace` feature. Example Cargo member selection (not run on MacLab):

```
cargo build -p khor-cli -p khor-node -p khor-session-host -p khor-protocol \
  --features khor-cli/peer-relay,khor-protocol/qa-input-trace
cargo test -p khor-protocol --features qa-input-trace input_trace
cargo test -p khor-network --features peer-relay --lib recovery_spans::tests
```

Use the lab's existing aligned private Relay and UDP interposer artifacts. The
single-run entry calls the existing `fallback.py ... fallback` with its original
Read, confirmed original Input/Receipt, blackhole, 5s business gate and cleanup:

```
python3 -B tests/peer-relay/recovery_spans.py \
  --peer "$BIN/khor-peer" --node "$BIN/khor-node" \
  --host "$BIN/khor-session-host" --relay "$BIN/private-relay" \
  --interposer "$BIN/peer-relay-udp.so" --root "$NEW_PRIVATE_ROOT"
```

Each invocation creates its own six processes. It sets `KHOR_DIAG_TRACE=1`,
`KHOR_QA_INPUT_TRACE=1` and `KHOR_QA_RECOVERY_SPANS=1`. Owned stderr drains into
existing bounded LocalTrace pipes and is persisted after the run, not written
by observers to NFS during business timing. Raw fixture output remains private.
`result.json` exports only reviewed fixed fields; stdout has verdict booleans.
The old five samples are retained; never retry until green or replace their
verdicts with results from another diagnostic sample.

## Interpretation and limits

`qa_recovery_spans` records one network exchange's elapsed_us, reply_available_us,
final permission_begin_us / permission_end_us and fixed outcome. The reply
point is after existing transport decode/bookkeeping, before the Host permission
barrier; it is not a first-byte timestamp. Times are
relative to this exchange, not another process. Missing stages are JSON null.
`permission_deadline` with early reply_available_us implicates the final permission
barrier; a late reply_available_us shows prior budget consumption. Earlier recovery
permission checks remain in the existing callback trace. No summary claims an
unconfirmed write was delivered. `cancelled_or_early_exit` is deliberately not
misreported as a transport error. At 256 summaries/process the next record
marks incomplete once; later records are suppressed.

The existing qa_input stream adds Read only under the new opt-in. It records
initial authorization separately from reauthorization and marks queued -> actual
blocking work start -> identity read -> pairing record read -> actual work end
-> returned. Queue time includes semaphore admission and blocking scheduling;
identity/record spans include their existing implementation work. They are not
pure NFS syscall measurements. A timed-out running job retains its original
permit until it actually returns; late work-end is not permission success for
the cancelled request. Existing Input trace events remain unchanged unless the
new flag is explicitly enabled. Disabled feature macros still erase their
arguments. No extra diagnostic filesystem IO occurs by default.

QA input clocks are process-local; never subtract timestamps across processes
or directly from request-relative summary clocks. The narrow CLI issues one
foreground operation at a time; this entry does not claim arbitrary concurrent
request attribution. The stream retains its 256-event process cap. Reaching it,
a summary saturation marker, missing feature/events, truncation, malformed or
unknown fields means incomplete evidence and nonzero exit. A business failure
also exits nonzero even when its diagnostic record is complete. Original private
stderr remains available for the existing detailed failure/setup events.

Lightweight parser controls (no binaries/network):

```
python3 -B -m unittest discover -s tests/peer-relay -p recovery_spans_test.py
```

MacLab only parsed/formatted source and ran these controls. Rust type checks,
unit tests and the real sample remain the coordinator's independent validation.
