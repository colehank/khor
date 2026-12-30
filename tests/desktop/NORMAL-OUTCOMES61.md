# Ordinary two-window original-Shell outcome evidence

Baseline `63db6e2387761d7b6d47587d77d06e27b8274ba5`. This is an opt-in macOS
owned-window slice. Existing sessions/raw aggregate fixtures combine ordinary
checks with other scenarios, so they are not invoked here. The new narrow driver
reuses `verify.Lab`, its original Receipt and output APIs, `soak.effects`,
ordinary QA window input/refresh controls and ordinary workspace close. It adds
no product behavior, proxy, modified record, artificial service delay, saturation,
fault or transport setting. There is no global input, user data or external site.

## Authorized GUI machine

Use the already built same-source `qa,ghostty-vt,browser` release desktop plus
matching Node/Host binaries in a canonical absolute directory. No rebuild is
performed by this driver. Select an absent short private root on the authorized
machine and a normal logged-in GUI session. Never attach an existing session or
reuse a user's root. The driver creates one isolated HOME/scratch/Runtime and
only its own two app processes; an environment allowlist excludes startup hooks.

```sh
python3 -BS tests/desktop/normal_outcomes.py \
  --bins "$QA_BINS" --root "$NEW_PRIVATE_RUN"
python3 -BS tests/desktop/check_normal_outcomes.py \
  --result "$NEW_PRIVATE_RUN/result.json" \
  --events "$NEW_PRIVATE_RUN/window-events.json"
```

The supplied build must accept the existing QA command/report switches. Missing
capability or native startup remains a failure. No compiled test or hidden new
switch is needed. These commands have not been run on the source host.

## Work and interpretation

Two actual workbench windows (wide/narrow) open the same new real interactive
/bin/sh. Four explicit sequential inputs alternate between the two native input
handlers, with ordinary per-window refresh before each. Every input appends one
number/original Shell PID row and prints its corresponding original-PID marker.
The other window's draft must remain unchanged. Both windows must observe the
actual output cursor; command echo alone cannot satisfy the original-PID marker.

After the second input, both windows retain a synthetic draft while the owned
Node is normally terminated and restarted, as in the existing soak lifecycle.
The original Host/Shell and Session remain. History must still report that exact
session; the original two desktop PIDs and drafts remain. Inputs three and four
continue through those same windows and original Shell. No window, Host or Shell
is replaced for recovery. Finally both workspaces close normally; failed-run
termination is not a normal-close witness. Existing FixtureCleanup ends the
single registered session and retains its report.

Each send records the ready offer's original sequence before one command
consumption. The desktop uses InputOffered, with that sequence as request plus its original
random intent. Following the existing device_handoff receipt pattern, the driver
reads only the exact numbered original receipt in its own fixture using
FixtureCleanup directory/file validation. It requires intent_bound schema and
matching generation/digest, then retains the original intent for ReceiptOffered.
Missing records wait inside the unchanged observation allowance; malformed or
legacy records never trigger another query family or input. The original public
reply must match request, intent, generation and input digest before delivered
is accepted. Disk state alone never confirms delivery. No Input is issued by
the Python driver and no send is retried. Exact ordered Shell rows separately establish
actual effects; delivered alone does not mean command execution completed.
There is no concurrent input race, new intent retry or automatic queue replay.

The ordinary observation wait is the existing desktop fixture's 20 seconds.
It is not a product timeout measurement or a raised product I/O/confirmation
budget. Late observations cannot make that wait pass. Failed/partial results
remain failed and cleanup runs. The raw result preserves observed Receipt state
transitions and whether pending remained after the initial send. A matching
Receipt state unknown is distinguished from a temporarily unavailable query.
The window report does not export the literal notice or pending intent, so a
pending/not-sending snapshot is recorded only as that observation, not proof of
specific rendered wording or a product deadline miss. Rapid transitions between
reports may not be seen. Receipt coverage is `receipt_unknown=observed` only when an original, fully
matched public ReceiptOffered reply actually contained unknown; otherwise it is
`not_observed`. UI pending/not-sending rows are counted separately as
`ui_pending_snapshots`, never promoted into Receipt coverage. A later delivered
result never removes the earlier raw Receipt state transitions. This run
does not deliberately obtain an unknown or replace the existing timeout controls.

`window-events.json` and `result.json` are private synthetic evidence, with
process/session/request identities and digests but no user material. Raw QA
command/report files and logs stay private. The independent checker recomputes
expected input digests, original receipt/effect counts, same identities, window
and Node transitions, draft/output assertions, cleanup and the separate Receipt/UI observations. It
prints fixed counts and boundaries only. This is record consistency plus the
native driver's observations, not an independent live process inspection.

## Explicitly separate coverage

Ordinary access withdrawal already has `task_context_gui.py` and the original
records-withdrawal scenario. It must not be replaced by chmod, record editing,
ending a Shell or merely handing back a controller. Task Context requires the
separate `task-results` capability and is accepted independently. This driver's
`access_revocation` remains `separate_existing_task_results_acceptance_not_covered`.
No claim is made for authority loss, client-restart persistence, induced timeout,
whole QA.1 completion or paused investigations.

## Pure controls

```sh
python3 -BS tests/desktop/test_normal_outcomes.py
```

Twenty-one controls use synthetic in-memory records only. They cover complete normal
observations with unknown not observed; changed Shell; duplicate dispatch; wrong
receipt; delivered without an effect witness; failed observation; forced close;
fabricated unknown/pending; unchanged Node; retained natural unknown before later
delivery; and refusal to promote the separate withdrawal scope. No process,
window, network, sampler, signal or real wait is used. Native acceptance remains
pending.


## First native trial and API correction

The first `4829b244b` ordinary trial remains failed. Input 1 advanced both actual
window cursors from 16 to 109, advanced ready sequence 1 to 2 and cleared the
sender's pending/draft; one Shell effect row was reported. The fixture queried
legacy Receipt, so it observed query_unavailable and timed out. This did not
establish an unknown product result or a replay. The accepted UI operation was
InputOffered; InputRecord explicitly requires its original intent for reading.
The request number inference matched prepare_input; the query family was wrong.

The correction changes only the QA lookup to the original intent-bound public
ReceiptOffered contract. Its raw envelope and original query are retained in the
private operation evidence; the offline checker matches them exactly and rejects
legacy fallback. Request/intent mismatch, wrong generation/digest and malformed
original metadata cannot pass. Two added method controls were first red, then
green; sixteen controls pass. Input is never issued again and the earlier trial
is not reclassified. Native revalidation is still required with a fresh root.


## Receipt state, UI snapshots and nonempty handoff proof

The `29631004f` native run completed four single Shell effects and one Node
handoff. None of its four Receipt observations contained unknown. Three
operations had transient UI pending/not-sending snapshots. The former combined
unknown_coverage label was incorrect; these snapshots establish neither a
product timeout nor that the user saw an unknown-result notice. Preserve that
run as ordinary success evidence, not real unknown-response coverage.

Schema 2 removes the combined label and redundant per-operation booleans.
The summary separately reports receipt_unknown and ui_pending_snapshots.
Each operation retains its actual Receipt envelope/state transitions, actual
Shell effect count and ui_settled_within_window. Delivery to PTY, command effects
and UI settlement are separate observations, not interchangeable completion.

The earlier handoff event stream retained only one pair of nonempty draft counts
because before/after identical snapshots were deduplicated. It cannot supply the
new explicit two-sided witness. The driver now waits for both known 24-byte
synthetic drafts before stopping Node. After the new Node answers Ping and exact
History, each original window consumes a fresh ordinary refresh command. Separate
handoff_before_stop and handoff_after_ready phases retain their nonempty counts
and command serials. The verifier requires two positive equal draft counts,
fresh after-ready command acknowledgments, both phase witnesses and the same
window/session/Host/Shell identities. Two empty drafts, missing after-ready
samples and stale serials fail. Old results are not rewritten or silently
upgraded to schema 2. A fresh native run is required for this stronger witness.
