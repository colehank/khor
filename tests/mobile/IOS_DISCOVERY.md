# Native iOS creator, offline Run and independent desktop discovery

This additive coordinator joins the existing native detached Task flow to the
unchanged #177 real GPUI discovery client. It does not add a product API, a
publication target, phone automation, signing mode or release configuration.
It neither creates a Task/Run on behalf of the mobile client nor accepts a
user-written result as evidence. This is a read-only desktop result handoff;
the separate original-Shell control-transfer gate remains required.

## Frozen build and original gates

Build only on the authorized acceptance host, in fresh artifact paths. Use
#177 plus the independently reviewed #174 cleanup integration when available;
this coordinator deliberately does not repeat that cleanup repair. Never build
or run product binaries on the source-only Mac.

```sh
cargo build --locked -p khor-cli -p khor-node -p khor-session-host -p khor-desktop \
  --features khor-cli/tasks,khor-desktop/qa,khor-desktop/task-results,khor-desktop/ghostty-vt
bash apps/mobile/ios/build.sh detached-fixture
```

Keep the existing detached successful/interrupted, creator, approval, TaskRef
terminal handoff, device, IME and TTL gates unchanged. In particular an
interrupted response is `needs_reconciliation`, not an approval-blocked Task.
This coordinator has no Prepare, ResolveReview or publication action. An empty
review/preview or a connection failure does not stand in for authorization
refusal. A result-pane run alone proves no terminal engine/IME migration.

## Automated Simulator and real GPUI window

Use an owned logged-in macOS acceptance session, a pinned installed Simulator
model and an absent short evidence root (at most 50 bytes). No SDK/runtime is
downloaded and no existing/booted UDID can be selected.

```sh
python3 -BS tests/mobile/ios_discovery.py simulator \
  --bins "$QA_BINS" \
  --sim-app "$QA_TARGET/khor-ios/detached-fixture/KhorTerminal.app" \
  --model "$PINNED_SIMULATOR_MODEL" --root "$NEW_SHORT_ROOT"
```

The coordinator exclusively creates a `Khor-P45-Discovery-*` Simulator, installs
once and uses the existing `DetachedTests.swift` one-shot inputs. The production
TaskListController creates/binds/starts the Task. The existing `exercise` waits
for its real native outcome and terminates that App before returning. The
controller does not write accepted.json, a receipt, native task journal, PASS
or a synthetic successful result into the App. Its native observations are
independently pinned to the actual Host's Task, Run, operation, revision and
original Shell. Test-input provisioning/pairing is the existing synthetic
fixture convention, not an onboarding or system-keyboard result.

While the same controlled GET is held, the live Host must confirm its original
working Run with no artifacts after App termination. Only then is the response
released. The two original artifacts and exact HTTP bytes are read back from
the real Task service; exactly one `/detached` request is required. The original
Shell's process identity and session record must remain unchanged.

The existing real desktop client then receives only execution-node route
metadata and uses its independent identity. Its original complete acceptance
sequence remains: authenticated empty page before sharing, one discovered row,
Context/current Run, explicit body refusal, separate body grant, preview across
five seconds, body withdrawal with progress retained, progress withdrawal,
restoration without revived body access, and creator revoke/re-pair with an
explicit progress refusal plus confirmed empty page. No Task JSON or Run ID is
passed to the desktop. No task goal/body/credential enters the public protocol.

Before creator revoke/re-pair, terminal authority is already withdrawn. The
same Simulator App reopens its unchanged journal through the original `lookup`
flow, requiring the original completed Task/Run/operation and artifact versions
without opening a new terminal. No second GET or input repairs a failed step.
The provider cannot issue Submit, Start, Bind, Revise, Reconcile, Prepare or an
approval through its owner-RPC helper; that helper has a fixed allowlist.

## Physical iPhone, ordinary signed App

The signed `a776c1d91` device-qa candidate can supply this ordinary creation,
one-GET, receipt recovery and original-artifact UI: its iOS/shared mobile product
sources equal `56f5cabad`. Record its actual build/signature separately from the
new #177 desktop/executor binaries. Do not describe these as one frozen binary
or a physical result until the whole run actually passes. No formal iOS or
TestFlight installation is touched by this tool.

Use a fresh owned independent App installation and an owned disposable executor
without secrets. Its Shell is a real UID Shell, **not a filesystem sandbox**.
No terminal command is needed in this scenario. The controller never installs,
launches, queries, types into or extracts storage/keys from a physical phone.
It uses only the public key copied by the operator. Explicitly choose the
already authorized HTTPS Relay on both ends; no default origin is supplied.
This composition currently requires strict Relay mode for the physical phone.

```sh
python3 -BS tests/mobile/ios_discovery.py phone \
  --bins "$QA_BINS" --root "$NEW_SHORT_ROOT" \
  --actor "$FRESH_PHONE_PUBLIC_ID" --relay-origin "$AUTHORIZED_HTTPS_ORIGIN"
```

Only the provider subdirectory `$NEW_SHORT_ROOT/p` contains manual checkpoints.
Create each empty file exclusively with owner-only permission; do not write
PASS, booleans, phase, receipts or outcome JSON. Such contents are rejected.

1. Read its private `phone-setup.json`. In the ordinary App select strict
   **公共中继**, verify the executor public ID, cancel the first preview once,
   then explicitly confirm pairing. Only then create `operator-paired`.
2. Select the original granted Shell, create and bind a synthetic Task. Do not
   type the older device fixture's command. Use the normal **复制任务引用**
   action, intentionally transfer its Task-only JSON to private
   `mobile-task.json` (0600), then create `operator-task-ready`. It is a locator,
   not permission or a claimed result. The live Host independently requires
   revision 1, no Run and this exact original Shell binding before Start.
3. Wait for `operator_start_once_then_offline` in provider.stderr. The private
   `phone-get.json` records the sole authorized route and `/detached` path.
   Refresh authorized routes in the ordinary App, choose it, confirm Start once,
   wait for its original acceptance and actually take the phone offline while
   keeping its identity/pairing. Create `operator-offline` only after that actual
   transition. The fixed `operator_offline_budget` record shows the remaining
   original hold from actual target entry, not a fresh twelve seconds. This
   must fit that original response hold below. Do not repeat
   Start, send terminal input, revoke/re-pair to simulate offline or manufacture
   the native acceptance file. A missed window is a failed run.
4. Keep the phone absent through independent desktop discovery and the first
   original Run/body-refusal check. Only when provider.stderr says
   `operator_recovery_available`, restore the same phone's connection and
   explicitly inspect **原任务进度** through its unchanged
   journal. Require the original completed Run and artifact versions with no
   terminal grant. Use its normal copy action to intentionally transfer its
   two-line Task JSON + Run locator to private `phone-recovered-locator.txt`
   (0600), then create the empty `operator-recovered` checkpoint. The controller
   pins the locator to the unchanged live original Run; a different Run fails.
   Begin immediately at that earlier notice: recovery/copy can overlap the
   remaining independent desktop policy checks. Those checks temporarily withdraw
   progress; a refused phone read may only be explicitly refreshed after progress
   is restored, never restarted as a new operation. If not already completed,
   this observation/transfer must still finish within the existing final 20 s
   manual coordination and desktop's unchanged 30 s peer wait. Prepare the intentional transfer method
   beforehand; Universal Clipboard is local-only and must not be assumed or
   enabled. An impractical/missed transfer is a failure, never a longer limit.
5. The owner now revoke/re-pairs the creator. The real desktop must clear and
   receive a newly confirmed empty page plus explicit progress refusal; old
   authorization must not revive. Close the phone view yourself. Only owned
   fixture processes and the original session are cleaned up.

Phone offline/recovery/copy/keyboard actions are **operator-attested**, not
verified hardware events. A matching exported locator is not proof that an
operator used the UI. Reports keep these separate from server facts and actual
GPUI assertions; `physical_devices_verified` stays false. This does not claim
unattended iPhone testing, measured hardware input latency, real packet/path
migration, Chinese IME, energy, full approval chain or publication. It is a
coordinated physical procedure with explicit observation limits, not a fake
Simulator result relabeled as phone. Full P4.5/QA.2 still needs its original
independently instrumented device gates.

## Roles, bounds, evidence and cleanup

`provider` is also a separate role for an owned Linux/macOS executor; use the
same phone arguments and a fresh root directly (without `/p` nesting). Start
the unchanged `tests/desktop/task_discovery_gui.py client` on the logged-in Mac,
with its own explicit matching relay policy. Wait for provider `mobile_ready`,
then forward only the original driver's `EVENTS` JSON lines between the owned
roles in order. This script does not SSH, alter any network/device/system
configuration or select a public Relay. Provider alone cannot establish that
its peer was a genuine GPUI client: both independent roles/results are required.

The hold remains **12 seconds from the original target entry**, with no reset
and no retry. The same route/exit grants last **120 seconds**, issued once.
The existing Swift exercise/native waits, 10 s completion read, desktop 20 s UI
waits, 30 s role waits and five-second display/request proofs are unchanged.
A 15-minute provider/human lease is an outer ownership bound, not extra business
time. Timeout, uncertainty, missing native observation, unknown or absent
cleanup is failure. First failure stages are fixed metadata, never exception
text, paths, identities, task references, payloads or authorization material.

Only exit 0, final provider_closed, both passed role results and
`fixture-cleanup.json` with `confirmed=1, ended=1, failures=[]` complete the run.
The aggregate result is written only after these checks, not from operator
files. Original `FixtureCleanup` ownership and process cleanup remain unchanged.
Simulator shutdown/delete occurs after original-session cleanup, including
failure. Hard kill/power loss cannot run finally: retain the original root,
stop only the controller-owned gateway through its supervisor, then use the
existing `device_handoff.py cleanup --bin ... --root ...` on the provider root;
never create a replacement run there or discard incomplete cleanup.

Keep all raw stores, private locators, role logs, native observations and raw
synthetic-window images private. Fixed summaries export counts/booleans/mode
and explicitly separate manual actions. No new actual device, window or product
run was performed by the source-only implementation.

```sh
python3 -BS -m unittest discover -s tests/mobile -p 'test_*.py'
python3 -B tests/desktop/task_discovery_gui_test.py
python3 -B tests/desktop/task_context_gui_test.py
python3 -BS tests/mobile/ios_discovery.py --help
```


The early phone-recovery notice is a scheduling aid, not a new product action
or extra acceptance time. It is emitted only after the existing desktop role
confirmed its original Context/current Run and an explicit body refusal. No
locator, grant or extra command is sent to that desktop. All original event
order, proof deadlines and final creator-repair assertions remain unchanged.
