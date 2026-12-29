# Frozen ordinary-GUI confirmation-window candidate

Baseline ABBA receipt_schedule.py and its A/B meanings remain untouched.
This separate deterministic model is calibrated to ordinary session_view.rs:
relative initial delays 0/20/50/100ms, then first retry after 500ms. It excludes
service time and GUI callback/tick latency; it is not an observed hardware gain.

Candidate eligibility: initial ordinary-GUI query only, latest validated outcome
Waiting; at most two additional read-only original-number Receipt queries after
100ms each. Stop additions immediately on any outcome other than Waiting.
No Input replay, permission/protocol/disk changes, raw/mobile changes or visual
changes. Restore the original subsequent backoff boundary by subtracting actual
additional elapsed time; never postpone the existing retry because of additions.

Frozen deterministic gate: delivered between 171 and 370ms must be observed by
370ms (>=300ms improvement over idealized 670ms baseline), initial round maximum
6 Receipt requests versus baseline 4. Unknown network/Unconfirmed gets no added
queries. Later unresolved samples retain the baseline next boundary. Any future
real experiment must be a separately named candidate, retain failed samples and
report service/tick latency, total receipt count and original 8s experiment gate.
This source has no ordinary-GUI 8s total query cutoff; that experimental gate
must not be described as existing GUI behavior.

Run `python3 -B -m unittest discover -s tests/runtime -p test_gui_receipt_window.py`.
Rust integration checks remain remote coordinator work; no local compilation.

## Production-shared Rust entry

`session_view/receipt_query.rs::run` is now the actual scheduler called by the
ordinary GUI query worker. It accepts a clock, async timer and read-only receipt
closure; the same function is exercised by deterministic Rust tests, not a second
schedule implementation. On the authorized build machine run:

```
cargo test --offline --locked -p khor-desktop --bin khor-desktop session_view::receipt_query::tests
```

Tests exercise actual baseline four-query times, six-query ceiling, eligibility,
noninitial rounds, uncertainty/revocation/terminal outcomes, expiry after delayed
executor wake, and actual extra query service time deducted from 500ms backoff.
Discarded operations explicitly disable additions; existing callback epoch and
same-request checks remain outside this helper unchanged. Each receipt still
performs its existing authority recheck. An already-started synchronous receipt
call retains its existing call timeout; the helper cannot preempt it and does
not claim a stronger wall-clock bound.

Existing `receipt_publication.py` can freeze a real Host's durable publication,
but does not launch ordinary GUI or drive this scheduler. There is no verified
existing one-command 250ms GUI/lost-ack comparison. The deterministic Rust
entry supplies the shared production schedule proof; hardware GUI comparison
remains separate and must not be reported as passed from this entry. No GUI
or Rust compilation was run in the source-only checkout.

The module belongs to the macOS binary, not the library. Run on macOS and
require the output to show **2 tests passed**, never accept a zero-test result.
The parent supplies InputOutcome from khor_desktop::local_sessions.
