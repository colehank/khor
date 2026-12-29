# QA receipt schedule experiment

Source-only helper; no product policy changes. Run on the authorized Linux NFS
lab, with the same trace-enabled Node and Host binaries for every sample:

```
KHOR_QA_INPUT_TRACE=1 python3 -B tests/runtime/receipt_schedule.py \
  --node /absolute/bin/khor-node --host /absolute/bin/khor-session-host \
  --root /nfs/private/fresh-schedule --blocks 20
```

Root must not exist; its parent must be the selected NFS mount. The script does
not mount, configure, discover or contact external systems. Plan.json fixes ABBA
before any experiment and fingerprints both binaries. Each sample has a fresh
Node, Host and interactive synthetic PTY under that root. Existing Lab owns
creation/receipt reconciliation/End cleanup. Only test-created resources are
ended. No installed runtime is contacted.

A uses the existing write_receipt.py polling pattern: immediate original Receipt
followed by a 20ms pause after each unresolved Receipt, single flight. B copies
the desktop session_view.rs query_pending schedule: initial waits 0/20/50/100ms,
then 500ms/1s/2s/4s/8s capped backoff (query_round increments before computing
250ms * 2^round). This is schedule-only comparison using the same legacy Input
and Receipt protocol in both groups; it does not claim to execute desktop's
ReceiptOffered authority checks. Both run identical bad-cookie and wrong-generation
read controls, one Input, eight concurrent Reads, and exact one-line effect.
No Input retransmission occurs. The original 8s verdict remains red after late
confirmation. Up to 16s additional original-number Receipt queries classify a
late result. Each output keeps raw confirmation duration and request counts.

Host trace is inherited into Node's in-memory stderr pipe and continuously drained
by a thread. Only the closed QA operation/event vocabulary is exported after
cleanup; arbitrary lines are dropped and mark incomplete. Stage durations require
exactly one matching begin/end and otherwise stay null. No missing stage becomes
zero. At >=256 observed lines the combined stream is conservatively incomplete
because each process has a silent 256-event cap and records contain no PID;
per-process exhaustion cannot reliably be disentangled. A nonterminating drain,
invalid/oversize records, missing stages or memory cap also marks incomplete.
Fresh processes reset budgets but heavy A polling may still saturate; preserve
that result. Do not interpret missing traces as fast I/O. Trace-disabled binaries
produce incomplete evidence, not an inferred pass.

Results are written only between samples, not during measured writes. Python
thread scheduling and trace stderr syscalls remain observer effects. CPU/NFS
load must be held comparable externally. This experiment retains red samples
and does not itself assert statistical causality or alter the 8s product gate.

Synthetic checks (no processes/PTY/NFS required):
`python3 -B -m unittest discover -s tests/runtime -p test_receipt_schedule.py`.

## Verdict and retained failures

Every planned sample is retained even if its owned cleanup fails. Cleanup errors
are fixed category labels; exception messages and paths are never exported.
Per-request transport failures have a locked `request_errors` counter, distinct
from the locked attempted-request counts. Timeout, connection, permission,
storage-full, storage-I/O, stale-storage and other fixed categories remain
separate; late reconciliation errors remain in `failures`. Late success never
clears an original red result. Counts include attempted measured/late Input,
Receipt and eight Read calls; setup/create and two permission controls are outside
those counters, identically in A and B.

After cleanup, the Linux harness waits for all three explicit owned Node/Host/PTY
PIDs to disappear and then rereads the effects file. Only exactly `one` plus one
newline passes this final check. Missing processes at setup, cleanup exceptions,
missing effects, trace gaps/saturation and unconfirmed stops fail acceptance.
`summary.json` independently totals recorded/planned, accepted, red, incomplete
trace and request counts. Exit is **1** for any unaccepted or missing sample;
only a fully accepted batch exits 0. Raw results remain in results.jsonl for
independent recomputation. Trace incompleteness is a failed evidence gate even
when the business operation finished within 8 seconds.
