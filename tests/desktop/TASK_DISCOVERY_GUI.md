# Authorized discovery with an offline synthetic creator

This driver uses real `khor-task`/`khor-route` processes and a real owned GPUI
window. Its four device identities are synthetic: creator, execution node,
fixed HTTP exit, and desktop reader. Four identities do not imply four
physical machines. The extra exit is required by the existing HTTP execution
route boundary; the fixture does not bypass it or grant an arbitrary URL.

Build aligned binaries elsewhere: `khor-desktop` with `qa` and `task-results`,
`khor-peer`, `khor-route`, `khor-task` with task support. The existing
`task_context_gui.Window` supplies the private app/profile, command protocol,
window-only captures and owned-PID cleanup. No global keyboard/mouse events,
clipboard reads, SSH, installed profile, system proxy or system volume changes
are used. Keep this run isolated from other GUI acceptance changing focus.

On a logged-in macOS desktop, choose a new private short evidence directory:

```sh
python3 -B tests/desktop/task_discovery_gui.py local --bins /explicit/aligned-bins --root /short/new-run
```

All paths and identities are new under that directory (0700 / umask 077).
Roots longer than 55 bytes are rejected before creation because the execution
node uses a private Unix socket. Preserve evidence privately; identity stores,
action files and raw response references must not be published.

## Separate roles

A coordinator may instead run `provider` on Linux/macOS and `client` on a
logged-in Mac, using the same arguments with distinct new roots. Add
`--network /explicit/private-relay.json` on each side only for an already
authorized isolated Relay. Each machine uses its own explicit policy; Relay
mode requires no advertised direct address. Without a policy this fixture
requires loopback and is a single-machine synthetic test. It never discovers
or provisions a public Relay.

Relay JSON lines from each role's stdout to the other role's stdin in the
exact order declared by `EVENTS` in the driver. Stderr is diagnostic. Local
mode performs this forwarding directly. Every stage has the existing bounded
30-second coordination wait; GUI state waits retain 20 seconds and product
proof/request deadlines remain unchanged. The client `identity` event carries
only its public actor; provider `ready` carries only execution-node identity,
routing hint and `creator_offline: true`. A Task, Run, binding, locator or
credential in that ready payload fails the pure handoff validation.

## What a zero exit proves

1. Each creator RPC is an independent CLI process and has exited before the
   provider releases the controlled HTTP response. The creator has real pair,
   route and exit authorization. It performs one Submit and one Start; the
   creator is never called again after Start exits. This models client process
   departure, not iOS background behavior or network-airplane-mode testing.
2. The completed Task begins creator-only. The paired desktop discovers no
   Task until the owner explicitly shares progress. The desktop then discovers
   exactly one Task, selects its row, and reads `Context`. No copied Task JSON
   or Run ID enters any GUI command. The QA-only `current_run` action selects
   the latest Run already returned in the live Context, then uses the existing
   editable-field lookup handler; it does not accept an external identifier.
3. The reader has no private goal/criteria plan and no terminal control.
   Its visible Run has two artifacts, but explicit body preview initially
   fails while progress remains readable. A separate exact-version body grant
   enables preview. The preview stays visible for six seconds through normal
   proof checks, crossing the original five-second deadline without changing
   that deadline or re-reading/re-executing the underlying HTTP operation.
4. Body policy withdrawal clears preview while Run progress remains. An
   explicit preview click cannot restore it. Progress withdrawal separately
   clears current progress and discovery. Re-sharing progress restores the
   same Task and Run, but cannot resurrect the old body grant.
5. Revoke/re-pair of the creator omits its old Task from discovery and denies
   the old live Run. Neither discovery nor explicit preview recreates work.
   Provider independently checks every artifact's original Task/Run reference,
   compares the final owner-read Run to its original summary, and asserts
   exactly one `/controlled` GET. No local desktop session is created.

Only both roles exiting zero plus their passed `result.json` files are a
pass. The local summary is fixed booleans/counts, including
`physical_devices_verified: false`. Client evidence also includes states.jsonl
and synthetic-only granted/revoked window images. Failure is not a pass or a
skip; an old QA binary missing the actions/fields fails. No real-window run
was performed in the source-only checkout when adding this driver.

## iPhone offline follow-up

The existing native iPhone fixture is `tests/mobile/taskref_handoff.py`, with
its own device ownership, provisioning, cleanup and explicit Task binding.
It currently exercises a terminal Task without an HTTP Run, so this synthetic
HTTP fixture cannot stand in for it or prove mobile background behavior.

For a coordinated physical iPhone acceptance, keep that fixture's actual
phone pairing and original Submit/terminal Task; wait for the execution node
receipt, then explicitly take the phone offline. Keep its identity and pairing
intact: offline is different from revoke/re-pair. Give the independent desktop
reader only the execution node route and its own pairing. On the execution
node, explicitly share that original Task's progress. On the desktop use
**发现授权任务**, select the original row, and inspect its current Context;
use the existing separately granted terminal-read flow if applicable. No
TaskRef/Run handoff should be entered in the desktop field. The independent
provider's private original reference is evidence for comparison, not GUI
input. Reconnect the same phone and verify it still resolves the same original
Task. Record physical device/OS/build IDs, actual offline transition, route,
original task comparison and independent desktop observations separately.

A task without a Run has no artifact preview or Run acceptance to assert.
Use this script for artifact policy evidence and the native phone fixture for
phone lifecycle/terminal evidence; claim the combined physical scenario only
after it has actually run. Extending the native coordinator to automate the
new discovery route remains a separate fixture integration, not a result of
this synthetic run.

## Source-only checks

```sh
python3 -B tests/desktop/task_discovery_gui_test.py
python3 -B tests/desktop/task_context_gui_test.py
python3 -B tests/desktop/task_discovery_gui.py --help
```

The pure tests reject copied locators/credentials, non-offline creators and
unintended routes. Existing cleanup tests cover only owned-PID signalling.
Neither test suite launches a window or proves transport interoperability.

### Positive evidence and negative controls

An empty row count alone is never a pass. The QA report's
`discovery_confirmed` must show an authenticated, validated page whose original
issue-time proof is still valid, with no pending discovery. Denied, malformed,
timed-out, cancelled or expired discovery has no confirmed page. Initial deny
and hidden checkpoints require this confirmed empty response.

Likewise preview absence alone is never evidence of a refusal. `body_denied`
is set only by an actual `Failure::Denied` result; beginning another explicit
preview resets it. `progress_denied` records the independent progress refusal.
The driver requires these flags alongside retained/completed progress or
cleared progress as appropriate. Neither timeout, missing payload nor display
expiry can satisfy the refusal checkpoints. The report exports only these
booleans, no credentials, references, body bytes or raw errors. Pure Python
negative controls reject missing/false proof fields, pending operations and
wrong phases; Rust model tests distinguish explicit refusal from timeout and
check expiry/reset of the proof observation. These checks are not substitutes
for running the real services and window.

The desktop now uses the same Task transport through a restricted `read_task`
observation entry point. Only explicit application `denied` replies with the
expected `NotVisible` shape establish denial. HTTP503/HTTP errors, transport
timeout, malformed JSON, malformed denial and request mismatch remain unknown.
The historical `task` client method keeps its original behavior. The existing
Host receipt-exchange test covers these real authenticated HTTP exchanges,
including a delayed response crossing the unchanged request deadline.

### Refusal scopes and independent proofs

The real d1 run exposed a product invalidation error: a new confirmed empty
Discovery page arrived while the original Run was still within its earlier
proof. When the independent Run query then returned an explicit refusal,
Viewer cleared the entire pane, including that newer valid page. The two
independent proofs could never be observed together. The confirmed-page guard
was correct and remains required.

A Task refusal now closes its original Task/terminal/body view and removes
that exact Task from a visible discovery page. Other entries keep only their
original issue-time deadline. A locally filtered page is not server-confirmed,
even if filtering left it empty. Pending replies issued before the refusal
are discarded; they cannot restore a withdrawn row. A new post-refusal metadata
read may confirm the remaining page, within its original acceptance budget.
An already confirmed page which did not contain that Task remains valid until
its own original deadline. Identity/pairing/policy changes, edits and hiding
still clear the whole associated view. Task follow-window expiry does not
cancel an independently active discovery list.

The final creator revoke/re-pair checkpoint requires both a genuinely
confirmed empty page and an explicit progress refusal, alongside no Run or
preview. No bool guard, deadline or negative control is removed. New model
controls cover both response orders, sole-row/local-empty distinction,
unrelated authorized rows, stale in-flight replies and global authority loss.


### Additive native iOS coordinator

[IOS_DISCOVERY.md](../mobile/IOS_DISCOVERY.md) now provides a separate native
creator coordinator reusing this exact desktop client and its original proof,
refusal, withdrawal and re-pair assertions. The original CLI-creator fixture
above remains unchanged. The new entry has its own actual-run/cleanup gates;
its Simulator and operator-attested physical-phone scopes are explicit and
never inferred from the synthetic results documented here.
