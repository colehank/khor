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
