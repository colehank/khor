# TaskRef-only original-terminal GUI acceptance

The existing `task_control.py` fixture plus the ignored Rust test
`receipt_client::shell::live::independent_reader_explicitly_takes_over_once_and_loses_only_the_terminal`
checks real PTY ownership, receipts and revocation through the Viewer model.
It does not create a GPUI window. The historical taskui04 exit.py creates real
windows but opens a Run ID and covers artifact reading, not terminal control.
Neither alone is the complete TaskRef-only real-window acceptance.

This new driver composes the same real services with one owned GPUI window.
The small new actions and boolean reports are under the existing desktop `qa`
feature only. Control uses the production select_terminal handler; text goes
through the production LineInput and submit handler. Normal visibility,
revision, binding, authorization, one-line validation and receipt checks remain.
The fixed marker boolean never exports terminal text. No layout, production
transport or authorization implementation is changed.

## Build elsewhere, then run independently

Use aligned `khor-desktop` (feature `qa`), `khor-peer`, `khor-task`, `khor-node`
and `khor-session-host` binaries from this commit. Preserve the project's normal
terminal engine feature selection. This checkout is source-only; no build or
real-device acceptance was performed when adding the driver.

On a logged-in macOS desktop, using new private evidence paths:

```sh
python3 -B tests/desktop/task_context_gui.py local --bins /explicit/qa-bins --root /short/new-evidence
```

This default uses loopback and three distinct device identities: provider,
original controller and GUI client. It is real GPUI/PTY acceptance with synthetic
content, not proof that multiple physical devices were used. It starts no SSH,
global input, clipboard access, screen recording, or installed Khor process.
Render captures contain only this owned window. Do not run alongside another
GUI acceptance that changes focus; existing foreground checks remain enforced.

The driver exclusively creates its root with 0700/umask 077; an existing path
fails. All profiles and sessions are synthetic and scoped beneath that root.
It keeps evidence and private fixture metadata for the coordinator; do not
publish raw Runtime files or private identity stores. It stops owned services,
ends the original session and closes only the identified owned window. No
unmatched process is signalled. On interruption, SIGTERM unwinds role cleanup.

## Independent provider/client roles, including explicit Relay

Run the provider on Linux/macOS with the four CLI/service binaries and the
client on a logged-in Mac with desktop and peer binaries:

```sh
python3 -B tests/desktop/task_context_gui.py provider --bins /provider/bins --root /short/new-provider --network /explicit/provider-relay.json
python3 -B tests/desktop/task_context_gui.py client --bins /client/bins --root /short/new-client --network /explicit/client-relay.json
```

Use only an explicitly authorized test Relay and existing valid project network
policy schema. Each machine supplies its own policy path; both must select the
same intended Relay. The scripts do not fetch or invent a Relay, copy keys, or
reuse the provider identity on the client. Relay mode requires the provider's
ready addresses to be empty and uses relay bind/hint on both sides. Without
`--network`, the address must be loopback; use that mode only on one machine.
The GUI uses the ordinary receipt network policy validation.

A coordinator relays exactly one JSON line at each stage, unmodified, from
stdout to the other role's stdin. Both stdout streams are protocol-only and
stderr streams are diagnostics. Use actively drained pipes and retain stderr.
The following is the complete order (the local mode implements it directly):

| Sender | Receiver | Event |
| --- | --- | --- |
| client | provider | identity |
| provider | client | ready |
| client | provider | observed |
| provider | client | transferred |
| client | provider | delivered |
| provider | client | receipt_verified |
| client | provider | revoke |
| provider | client | revoked |
| client | provider | cleared |
| provider | client | verified |
| client | provider | client_closed |
| provider | client | provider_closed |

`identity` carries the independent public actor. `ready` carries only public
TaskRef/session binding and a routing hint. No cookie, grant proof, key, input
buffer or arbitrary executable is exchanged. Use a trusted private test
coordination channel; the scripts intentionally do not connect machines or
modify SSH configuration. A missing/misordered event fails within 30 seconds.
Existing Viewer live waits are bounded at 20 seconds; these do not extend any
product request/lease deadline. No retry sends the GUI input again.

## Assertions and evidence

1. Provider submits a Task but starts no Run; Context latest_run must be null.
   It binds exactly one existing interactive shell, grants the third identity
   read-only access, and prints the fixed synthetic marker through the original
   controller. The original shell writes its own PID to a fixture file.
2. GUI receives only the TaskRef locator, not a Run ID or binding locator.
   It selects the currently authorized Context row. No creator plan is visible.
   The terminal grid contains the marker, renders to observing.png, and read-only
   attempts cannot take control or submit the command. Provider checks no effect
   file exists and executor highwater still offers request 2.
3. Provider explicitly revokes the original controller and changes the GUI's
   grant to write. GUI closes/reopens read-only first, then explicitly selects
   control. One LineInput submission appends the original PID and one X.
4. GUI waits for delivered, which requires its internal ledger to validate
   generation and digest. Provider independently queries the executor's original
   request 2 receipt, checks delivered/generation/exact SHA-256 of the submitted
   line plus CR, and checks the effect bytes are exactly original PID + X.
5. Terminal grant revocation must clear the Context session, grid, command
   entity and controller. Post-revocation attempts cannot restore or submit.
   Provider verifies the original effect/receipt/record are unchanged, and the
   Runtime has only the original session. GUI local Runtime must have no session.

Client evidence: states.jsonl (QA booleans), observing.png, delivered.png,
revoked.png, window stderr/stdout and result.json. Provider evidence: result.json,
owned service stderr and private synthetic Runtime. Local mode adds a combined
result.json. Only both roles exiting zero with passed results constitute a pass.
An old QA binary missing these actions/fields must fail, not skip assertions.

## Source-only checks and remaining acceptance

`python3 -B tests/desktop/task_context_gui_test.py` exercises owned-PID cleanup
with synthetic snapshots, including missing/zombie, exiting argv, unrelated
replacement and persistent ambiguity. No real subprocess/signal/window occurs.
Python syntax/help, source formatting and diff checks also pass locally.

Coordinator still needs aligned Rust build/lint, the real macOS local run, and
an independent cross-machine run if claiming physical-device coverage. Existing
Viewer/ledger tests should continue to pass unchanged. Historical evidence under
taskui04 and task-terminal-fbd089d97 is read-only and not modified by this driver.
