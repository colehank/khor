# iOS-created TaskRef to the original Shell in a real desktop window

This composes the validated single-target [device fixture](DEVICE_HANDOFF.md)
with the existing [desktop Context GUI client](../desktop/TASK_CONTEXT_GUI.md).
There is one Node, one SessionHost, one original Shell and two independent
consumer identities. The controller never submits/binds a Task, starts a Run
or sends mobile Input. The Task must have been created and bound by iOS.
Only the initial fixture Create and the existing desktop's single explicit
LineInput submission are allowed. No installed Khor application/store is used.

## Build on the acceptance host

Use one frozen source revision and new artifact/evidence paths. These commands
are for the authorized build/desktop host, never the source-only checkout:

```sh
export CARGO_TARGET_DIR="$QA_ROOT/target"
cargo build --locked -p khor-cli -p khor-node -p khor-session-host -p khor-desktop \
  --features khor-cli/tasks,khor-desktop/qa,khor-desktop/task-results,khor-desktop/ghostty-vt
bash apps/mobile/ios/build.sh task-handoff-fixture
```

`task-handoff-fixture` builds/signs only an independent simulator artifact at
`$CARGO_TARGET_DIR/khor-ios/task-handoff-fixture/KhorTerminal.app`. It neither
boots nor installs on any device. It adds a simulator-only branch to the
existing test entry. Normal device/device-qa/simulator App sources and the
original task-test flow are unchanged. The actual desktop report must say
`libghostty-vt`; requested features alone are insufficient.

## One-command automated Simulator + real macOS window

Run in the owned, logged-in Mac acceptance session, without another test taking
focus, and with an absent evidence directory. The model must be one of the
already installed, pinned Simulator device types; no runtime is downloaded:

```sh
python3 -B tests/mobile/taskref_handoff.py simulator \
  --bins "$CARGO_TARGET_DIR/debug" \
  --sim-app "$CARGO_TARGET_DIR/khor-ios/task-handoff-fixture/KhorTerminal.app" \
  --model "$PINNED_SIMULATOR_MODEL" --root "$NEW_EVIDENCE/ios-taskref-01"
```

The driver exclusively creates a new `Khor-P45-Handoff-*` UDID and fresh
installation. There is no `booted`, existing-UDID or physical-device selector.
The synthetic Simulator identity/profile is provisioned using the existing
fixture convention; this is not a new onboarding/pair-confirmation test.
`enroll-test` remains independently required for that UI boundary.

1. Swift uses the production TaskListController to choose the synthetic target,
   create a Task, bind the existing Shell and open it. One synthetic input writes
   the Shell PID and one `X`, then prints the existing GUI fixture marker. The
   marker is split in the command, so an echoed command cannot satisfy it.
   Before either provider branch starts, its own Fixture pins this exact
   `MOBILE_LINE` plus CR contract. It does not inherit the standalone device
   fixture's shorter command/LF contract, mutate that default, or accept an
   alternate newline after failure. Original ordered receipt/digest, one-effect,
   permission and deadline checks remain unchanged.
2. The production reference formatter exports only `{node,store,task}`, without
   a Run, binding, grant or command. The provider pins its executor/current Store,
   confirms revision 1/no Run and the original Host/Shell/receipts. It creates no
   replacement Task or session to make the test pass.
3. The existing real GPUI client creates its independent identity. Only then is
   it paired and granted terminal read plus separate Task progress visibility.
   The real window must render the marker, reject control/send while read-only,
   and capture its owned observing image. No effect may have occurred.
4. Provider revokes the iOS writer. The original Swift terminal refreshes until
   authority/display is retired; an old-binding send must be rejected locally.
   The provider confirms unchanged receipt count and no forbidden side effect.
   Only after that proof does it withdraw the desktop read grant and explicitly
   grant desktop write. The GUI explicitly selects control and sends its fixed
   line once. No authorization is conveyed by the TaskRef.
5. The executor's real current highwater supplies the desktop request number.
   The provider queries only that original receipt, requiring exact generation,
   SHA-256 of the GUI line+CR and delivered state, plus original PID+one X.
   Only after that real desktop receipt and effect match does its declared
   complete input stream include both the mobile line and desktop line+CR.
   The mobile-only checks before transfer are not extended early, and an invalid
   desktop receipt cannot extend the contract. The original receipt verifier
   still requires the complete ordered original stream without extra keys.
   Neither mobile sequence 100 nor desktop sequence 2 is assumed. Mobile's
   initial receipt bytes and session record must remain unchanged.
6. Withdrawing desktop control must clear the real window's Context/viewport/
   command controller. Later GUI attempts cannot send or restore it. There is
   still exactly one original session; the GUI's local Runtime has none.

This is real iOS Simulator + QUIC + PTY + GPUI acceptance, not two physical
devices, physical network roaming, system IME or clipboard transfer. Synthetic
Swift input is named as such. The shared CLI/receipt and desktop GUI negative
controls remain strict, and failed/missing stages fail the run.

## Shortest physical iPhone procedure, same provider/client protocol

Use the existing normally signed device-qa GUI on a fresh owned iPhone and an
owned disposable executor environment without personal secrets. The real Shell
is not a filesystem sandbox. Generate the phone's own identity, then start on
the logged-in Mac that will show the independent desktop QA window:

```sh
python3 -B tests/mobile/taskref_handoff.py phone \
  --bins "$QA_BINS" --root "$NEW_EVIDENCE/phone-taskref-01" \
  --actor "$SYNTHETIC_PHONE_PUBLIC_ID" --relay-origin "$AUTHORIZED_HTTPS_ORIGIN"
```

Use **公共中继**, exactly that explicit authorized origin. For a controlled
reachable LAN, replace `--relay-origin` with `--listen "$LAB_INTERFACE_IP"` and
use **直连**. Automated Simulator mode cannot contact a public Relay. No mode
installs an APK/App, changes settings or accesses a physical device.

All operator files below belong only to this newly created provider directory
`$NEW_EVIDENCE/phone-taskref-01/provider`:

1. Read private `phone-setup.json`, verify the real executor ID in the ordinary
   App, cancel once, then explicitly confirm pairing. Exclusively create the
   empty `operator-paired` file. Only then are this Shell/file grants issued.
2. Select that Shell, create/bind/open a Task. Type the private `mobile-input.json`
   command **once** using the actual keyboard, followed by Return, and wait for
   its original acknowledgement. Use the normal **复制任务引用** action without a
   Run. Intentionally transfer that JSON to private `mobile-task.json` (0600),
   then exclusively create `operator-ready`. The phone clipboard is local-only
   with 60s expiry; do not assume or enable Universal Clipboard. The controller
   cannot observe this copy/keyboard action and does not report it as automated.
   Return is the App's ordinary CR commit; do not type a literal backslash-r or
   backslash-n or press a second Return. Ordinary standalone phone controls
   already declare their own short command+CR; headless controls retain their
   separate LF contract. None is normalized into another after a failure.
3. The desktop automatically opens in read-only mode. After public `observed`,
   the provider revokes the phone. Confirm the actual phone is retired/rejected
   and cannot send on the old binding; do not resend the original command.
   Within the existing 20s coordination window exclusively create
   `operator-old-writer-denied`. This physical UI observation is operator-attested,
   unlike the Swift automated rejection check. Desktop control is granted only
   after that checkpoint and unchanged executor evidence.
4. The desktop then runs the same explicit-control/original-receipt/revoke test
   and closes its owned window. Provider ends the original Shell. Close the
   phone view yourself; the script never sends it a device command.

## Evidence, bounds and recovery

Only exit 0, final `provider_closed`, both role results with `passed=true` and
provider `fixture-cleanup.json` with `confirmed=1, ended=1, failures=[]` are a pass.
The provider's 15-minute total lease includes human steps; setup/role coordination
bounds do not reset any product request, 5s/8s or handoff deadline. Swift's real
UI waits stay 20s; the administrative wait for a cold desktop is separately 90s.
No command is retried after an uncertain outcome. It is a failure, not permission
to extend the deadline, create another Task/Shell or repeat Input.

If the owned provider fails before `mobile_ready` (including a failed Simulator
installation after `bootstatus -b`), the parent reports fixed
`phase: provider_preparation`, a reason (`closed_before_mobile_ready`,
`preparation_timeout` or `invalid_preparation_event`) and its observed exit code.
No ready marker, even with exit 0, is failure. An unobserved exit remains null;
it is never invented as success. A stdout-EOF/waitpid race can use only the
remaining original preparation deadline. Private stderr, install errors,
protocol contents, paths and identifiers are not copied to the public report.
There is no retry, replacement Simulator or longer setup timeout.

The provider ends the original session before shutting down/deleting its own
Simulator, including on failure/SIGINT/SIGTERM. Parent reaps only owned child
handles. Hard kill/power loss still requires the original-root cleanup command
from DEVICE_HANDOFF.md using the provider root; never discard an unclean root.
No broad process/device cleanup is performed. Keep role stderr, stores,
TaskRefs and raw reports private. Export only fixed outcomes/counts/timings and
owned synthetic-window images. No real phone, simulator or desktop run was made
on the source-only host when adding this increment.

Lightweight controls (no binaries/devices/network):

```sh
python3 -BS -m unittest discover -s tests/mobile -p 'test_*handoff.py'
python3 -BS -m unittest discover -s tests/mobile -p test_ios_fixture_wiring.py
python3 -BS tests/runtime/fixture_cleanup_test.py
python3 -B tests/desktop/task_context_gui_test.py
bash -n apps/mobile/ios/build.sh
```

Natural file TTL, approval, detached execution and physical roaming are separate
scenarios. This entry starts none of their auxiliary HTTP/exit resources.
The union also contains [FILE_TTL.md](FILE_TTL.md). Its separate build mode
includes only FileTtlTests.swift; the handoff mode includes its own test files.
Normal device/simulator modes include neither test macro nor fixture source.
The wiring controls execute only build.sh's actual configuration preamble with
directory creation stubbed; no compiler, SDK, device or build command runs.
