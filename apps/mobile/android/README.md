# Android terminal adapter

The native View draws the sparse frames produced by the shared Rust mobile
ABI. Kotlin and Java hosts can both use this package. The small Java and
C surfaces use platform APIs directly, without a second parser or a Java
runtime dependency. Only an authenticated host can supply a binding and a
bounded input sink. App backgrounding clears the frame, retires the IME
and pauses the existing authority. A foreground callback cannot restore
control. The host must revalidate the returned binding and explicitly
supply the new access level. A replacement or revocation clears the old
subscription. The current PTY protocol has no separate resize or response
channel, so neither is forwarded as input.

## Isolated test

The Android workflow runs on an ephemeral Ubuntu 24.04 GitHub runner
for Android and shared mobile changes pushed to `rebuild` or proposed in a
same-repository PR targeting `rebuild`. Fork PRs are excluded. The workflow
has read-only access to contents and no self-hosted job. Run its guard tests
locally with `python3 -I tests/ci/rebuild_android.py`. This checks event
routing only, without touching an SDK, emulator or attached device.

To repeat a run on the same commit use
`gh run rerun RUN_ID --repo colehank/khor`. If the workflow is also present
on GitHub's default branch, a fresh run can be requested with
`gh workflow run rebuild-android.yml --ref rebuild --repo colehank/khor`.
A dispatch on any other ref fails the guard.

It uses the installed API 36 SDK and NDK r29. The native minimum API remains
24. The runner must already hold the SDK licenses required by the emulator
and its x86_64 API 36 image. Missing packages may be installed with stdin
closed. A missing license stops the job. No workstation profile is used.

The Ghostty Rust dependency has no Android entry in its built-in Zig map.
The workflow reads the version and digests in that crate's GHOSTTY.lock,
builds its exact VT source with the upstream Android NDK target and links
through GHOSTTY_VT_LIB_DIR. This scalar x86_64 test build does not require
a separate C++ runtime. CI checks ELF segment and APK alignment, then
requires a booted 16 KiB page-size emulator.

The manifest and activity in test/ exist only for this disposable APK.
The package is test-only, has no network permission and is signed with an
ephemeral test key discarded before installation. The probe supplies
synthetic input to Android's InputConnection, checks that a composing edit
commits exactly once, draws a frame, and checks that an ADB swipe changes
the rendered viewport. The harness sends Home, returns to the same activity,
rejects stale callbacks, explicitly restores read-only access and revokes it.
On a fresh system the launcher can be focused before overlay resources
finish changing. Android 16 marks this as
[CONFIG_ASSETS_PATHS](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android16-release/core/java/android/content/pm/ActivityInfo.java#1083)
even if dimensions and orientation are unchanged. This image uses the
[SystemUI palettes](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android16-release/packages/SystemUI/src/com/android/systemui/theme/ThemeOverlayController.java#658).
The probe waits for the three enabled palettes, flushes pending broadcasts
to applications and requires the same ready Activity generation, overlay set
and resource sequence in two more samples before authorizing a single bind.
The sequence tag is optional in Android diagnostics. The probe never
resumes after an unexpected recreation once bound. The regular workbench
also undergoes a real rotation after terminal revocation. It must return
to the device list with no terminal authority or stale preview.

The API 36 Pixel 6 AVD requests 3072 MiB RAM to keep guest memory
reproducible during first boot, launcher startup and native frame capture.
The runner prints the actual guest total. This does not reserve the app
process. Warm entry uses Android's launcher flags (NEW_TASK and
RESET_TASK_IF_NEEDED) after the original window reports onStop. Any new
Activity or process in this step fails. A separate Activity then forces a
real orientation change and rejects stale input after destruction and
recreation. Finally the runner force-stops the process while it has control
and a pending composition, confirms it exited, and checks a new process
starts without authority. Only a fresh synthetic read grant may render.
Diagnostics use allowlisted stages, frame and gesture counts, launch flags,
configuration and process-change indicators, and the last Android exit
reason code when available. A process change alone does not identify
memory pressure as its cause.

These checks do not establish behavior with a particular installed IME,
real hardware, API 24 devices, a locked screen, a network transition, or a
remote session. The probe contains no credentials, release path or real
terminal authority. Do not use it in a production manifest.

## Android to Linux probe

A second test-only APK in `remote/` links the authenticated Rust
`khor-mobile-transport` host. The JNI bridge copies each page, checks
bounds and keeps pointers on the native side. Calls from Java and Kotlin
run on one worker thread. A pending input permits checking only its
original receipt. A refused file read does not cancel terminal authority.

This second APK requests network access. The disposable runner creates
two independent fresh installations, one for a Task user and another for
a reviewer. Each installation creates its own private device store. Only
the public device ID, test steps and a public peer ID with a loopback port
are exchanged with the runner through the app's sandbox. The probe accepts
no Intent arguments for peers, commands or approvals. All actions and
decisions are synthetic and limited to the lab. The APK may never be used
as a release manifest or as authorization UI.

The Task test connects from the emulator via its 10.0.2.2 alias to a
Linux gateway bound to 127.0.0.1. It checks the paired but empty catalog
before the runner grants access, creates a Task and binds its first
revision to an existing PTY. Input goes through the Android editor and
Rust parser. The runner checks the side effect once and verifies the shell
PID after restarting the gateway. The original writer proof and file grant
must fail. A fresh lookup and explicit open must recover the same Task and
terminal, then a real terminal revocation must reject the next write.
The reviewer test runs the existing approval harness with an Android
reviewer. The owner checks decline, reissue, approval and withdrawal
against the actual request, without publishing anything.

The isolated workflow checks ABI alignment and boots a fresh API 36 AVD.
It runs the two probes and exercises the regular workbench entry point in
a separate test package. The remote probe drives approval over the ABI.
The regular workbench test covers pairing, Task creation, terminal input,
preview, Home, resume and revocation. It does not exercise the review UI.

## Everyday Android entry point

`app/` contains a separate launchable Activity for `dev.khor.rebuild.mobile`.
The isolated job builds an unsigned x86_64 APK. A test-only manifest with a
different package name exercises that same Activity on the disposable AVD.
It includes the shared `src/` terminal and `common/` transport, with no
test Activity, automatic test commands, credentials or imported device
stores. The APK has no release signature or publishing step.

1. Create a local identity. Copy its public ID to the execution device and
   pair it there. Select **添加执行设备** and choose **直连** with local IP:0
   and remote IP:port, or **公共中继** with one HTTPS relay origin. Enter
   the execution device's public ID and compare the authenticated ID and
   route before confirming. A relay can see connection addresses and traffic
   sizes. Never enter credentials. A fresh install has no default relay.
   The public origin stays in memory for this selection and is passed to
   directory, review, Task and terminal requests separately from identity.
   An installed network.json takes precedence. The UI offers no public
   override and the shared Rust policy rejects conflicts, invalid or disabled
   configurations. For a provisioned relay-only connection both addresses
   are `relay`. A host lacking the public selection field rejects that request
   without silently falling back to a different route.
2. Select **终端和文件** to inspect current grants. Choose a read-only or
   controllable shell, optionally a file, then create or query a Task.
   The initial request is saved before sending. Reopening an uncertain
   entry queries only the original request. Explicit binding requires
   control and the selected revision. Opening a Task rechecks its locator
   and the current terminal grant at the execution device.
3. On an interrupted link the authorized foreground frame can remain
   visible with input frozen. App suspension hides the frame, retires the
   editor and discards queued input. Resume requires the same writer proof.
   A lost input acknowledgement is reconciled by its original number.
   A revoked terminal clears the display. The user can still query a
   separately authorized Task. File previews are bounded to the first
   chunk and disappear on a failed refresh or background transition.
4. **查看审批** works separately from a shell grant. Only the existing
   isolated publish review is actionable. Inspect the exact target, digest
   and deadline. Decisions require confirmation and are journaled before
   transmission. A retry only checks the original outcome. The reviewer
   cannot grant themselves capabilities or dispatch a publication.

`ci/workbench.py` drives only the isolated UI package through Android
accessibility and key input. No production data or real device is used.
The test does not establish physical lock-screen, WAN, installed IME,
power or ARM64 behavior. Android currently uses a manual address form,
one bounded text preview and a local Task index.

### HOME failure evidence

The 16KiB first-boot CI failure with `pause=1 stop=0` only proves entry into
`onPause`: that summary is written before suspension and its frame/IME checks.
It does not prove that callback returned, nor that Android covered the window
and delivered `onStop`. Android distinguishes paused from no-longer-visible
activities ([Activity lifecycle](https://developer.android.com/guide/components/activities/activity-lifecycle)).
No timeout or acceptance condition is changed based on this incomplete sample.

The test-only APK now records fixed stages around pause entry, terminal
suspension, hidden-frame verification, pause exit, stop entry/exit and resume.
Failure summaries print only this allowlisted stage and coarse input focus:
probe, resolved Home, unmatched or unknown. Unmatched is not proof that Home
failed; component aliases or unavailable diagnostics can prevent a match.
Raw window text, component names, process identifiers and terminal data are
never printed. Focus sampling happens only after the original HOME gate has
already failed and cannot turn the result into a pass.

A last `suspend-begin` points inside the adapter/IME suspension path;
`hidden-begin` points inside the test's blank-frame check; `pause-exit` with no
stop isolates the wait for the platform visibility transition. `stop-enter`
without stop exit identifies work in that callback. These are observation
boundaries, not conclusions that a specific system or application component is
faulty. Retain the exact failure and rerun the real 16KiB AVD on the same source
before making any behavior or timing change.

The read-only parser controls in `ci/boot_guard_test.py` run without Android and
verify stage retention and rejection of arbitrary/private diagnostic text. They
do not simulate or replace lifecycle acceptance. The real harness still sends
one HOME, requires actual `onStop` from the original Activity before returning,
uses the same 100×50ms on-device observation and 30-second outer bound, and then
requires real warm foreground entry, stale-callback rejection, explicit read-only
restoration and revocation. Rotation/cold-start checks remain separate. No system
settings, test authority or lifecycle callbacks are changed by this diagnostic.

### Bounded pending input and output turns

`InputFlow` is shared source in `src/`, so app, native Probe and remote APK
compilation all include it. The ordinary app's ShellScreen uses this exact queue
and dispatch turn; the native Probe additionally verifies that stale and revoked
output callbacks cannot emit an ordering boundary into the current view.

Capacity remains **16 original UI events**, not 16 merged packets. Enqueue keeps
an owned copy of each event and never frees capacity by merging. Only worker
removal freezes adjacent events into one packet, with the same Binding object,
generation and ordering segment, valid UTF-8, and a combined byte size <=1024.
Cc and Cf control/format scalars, CR/LF, Zl/Zp line/paragraph separators and
malformed UTF-8 remain independent events and are still sent unchanged. They
cannot bridge surrounding text. Resize and remote-feed boundaries fence the
queue too. Android has no remote device-reply output channel in this adapter;
all nonempty remote feeds conservatively fence text rather than translating a
reply into Shell input. No new debounce or batch-wait timer is introduced.

A turn dispatches at most eight Input requests, or ends when the queue drains,
then performs its existing Read. A single ordinary key still goes directly to
Input followed by that original Read; no extra preflight or per-key Read is
added. Replenishing the queue cannot indefinitely extend a worker turn. This is
a request-count fairness bound, not a wall-time promise during slow NFS or
network calls. An already running synchronous Read cannot safely be preempted
on MobileClient's existing thread-affine FFI; this change does not introduce
another client, alter request deadlines, or claim to fix that separate limit.

Removed packets are immutable and never requeued. Unknown input still queries
only its original receipt and uses the original failure/reconnect flow. A pause,
withdrawal or close increments generation and clears only unsent events. Late
output/error callbacks retain ShellScreen's generation/Binding guards; the View
rejects stale output before invoking the new boundary callback. Reconnect cannot
merge new events with the preceding binding or generation.

The production queue/turn has a standalone Java 8 regression, also run beside
the existing clipboard controls when packaging the ordinary app. It does not
use Android stubs, ADB, a network or a second model of the queue. On an authorized
validation machine with a JDK, from a clean checkout at red commit `0470c627a`:

```sh
bash apps/mobile/android/ci/input_flow.sh /absolute/new/flow-red-fair fairness
bash apps/mobile/android/ci/input_flow.sh /absolute/new/flow-red-merge merge
```

Both failed independently on WSL2/JDK 17: continuous replenishment reached a
ninth dispatch without a Read turn, and queued adjacent text remained separate.
The red commit extracts the preceding production behavior into the test seam.
From the repaired checkout, use fresh output directories and the same commands,
then run all controls:

```sh
bash apps/mobile/android/ci/input_flow.sh /absolute/new/flow-green all
```

Controls retain exact bytes, original-event capacity, UTF-8 byte limits, all
control/format/newline boundaries, unknown/inflight immutability, generation and
binding changes, withdrawal and eight-write fairness. Full hosted API 36/16KiB
Probe and authenticated remote/workbench acceptance remain required; the pure
queue regression does not replace real lifecycle, input or remote authorization
checks. These JDK/SDK builds are not run in the source-only MacLab checkout.
