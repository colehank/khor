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
consumption. Read-only Receipt queries use only that original sequence; no Input
is issued by the Python driver and no send is retried. Matching generation and
input digest establish delivered. Exact ordered Shell rows separately establish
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
reports may not be seen. No observed unknown is explicitly `not_observed`;
a later delivered result never erases the earlier observation flags. This run
does not deliberately obtain an unknown or replace the existing timeout controls.

`window-events.json` and `result.json` are private synthetic evidence, with
process/session/request identities and digests but no user material. Raw QA
command/report files and logs stay private. The independent checker recomputes
expected input digests, original receipt/effect counts, same identities, window
and Node transitions, draft/output assertions, cleanup and unknown flags. It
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

Twelve controls use synthetic in-memory records only. They cover complete normal
observations with unknown not observed; changed Shell; duplicate dispatch; wrong
receipt; delivered without an effect witness; failed observation; forced close;
fabricated unknown/pending; unchanged Node; retained natural unknown before later
delivery; and refusal to promote the separate withdrawal scope. No process,
window, network, sampler, signal or real wait is used. Native acceptance remains
pending.
