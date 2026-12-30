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


### Explicit automatic Direct/Relay choice

The existing connection chooser now also offers **自动直连与中继**. On a fresh
pairing or a local change of a paired device's connection, it asks only for the
execution device ID and a chosen HTTPS relay origin. The mode is local and
in-memory; invitations, Task locators and persisted Selection data cannot enable
it. The original fixed-address **直连**, strict **公共中继**, and existing private
network configuration path retain their meaning. The execution device still
checks pairing, grants and the original Task/terminal binding.

Directory/approval, Task and terminal launches carry the explicit
`native_auto_direct_relay` mode together. Mode changes use the existing page,
lifecycle and transport retirement fences; no unknown input is replayed. The
selected policy is not an observation of the selected network path. See the
[shared real acceptance checklist](../../../tests/mobile/NODEID_AUTO.md) for
source controls, authorized build-host entry points, two-platform real-device
steps and the remaining native recovery/interface limitations.
## Opt-in real system keyboard and warm return

The ordinary native Probe calls `setComposingText`/`commitText` directly; its
Chinese composition is a synthetic InputConnection regression. The workbench
uses ADB text/key injection for its commands, and system paste for clipboard
ownership. Neither establishes real keyboard candidate selection. Their existing
assertions remain required and their success is not a Pinyin IME result.

An independent, test-only `SystemImeActivity` now receives input through the
**unchanged production TerminalView**. It never calls an input connection,
prefills an editor or reads the clipboard. A single real editor tap requests the
system keyboard through the View's normal touch path. The gate requires the
focused Activity/View, active accepting InputMethodManager connection, visible
IME insets, the current system IME and its interactive accessibility key nodes.
Only taps on those nodes produce `a`, `b`, then space. English key descriptions
`a`, `b`, and `space`/`spacebar`/a literal space are supported; localized or
language-only space descriptions fail rather than being guessed. The in-app sink checks exact
bytes and rejects extra input; report files contain counters/booleans only, not
text. Expected bytes are comparison fixtures, never injected into the View.
The gate then sends one HOME, requires real onStop, returns to the same Activity
and explicitly restores read-only access. Tapping that returned View must not
open input or produce another commit.

Run only on the existing disposable hosted API 36/16KiB AVD, explicitly selected
by serial. Physical devices, multiple attached devices, non-emulator serials,
non-system IMEs and absent/ambiguous key nodes fail. There is no fallback to
`input text`, guessed keyboard coordinates, paste, direct commit or synthetic
composition. No keyboard is installed or selected, no system setting is changed,
and no network service is used by the harness. One test-only public-API
`SystemImeAutomation` Instrumentation connection stays alive from before the
editor's first entry through HOME and read-only return. It observes only the
owned focused application window and the selected system IME window. No full
hierarchy/XML, screenshot, arbitrary UI label or unrelated IME name is retained.
The script never sends touches to a physical device.

```sh
python3 apps/mobile/android/ci/system_ime_test.py
# On the authorized hosted runner, while its isolated emulator is still booted:
python3 apps/mobile/android/ci/system_ime.py --serial emulator-5554 --apk /absolute/owned/probe.apk
# Or independently opt in during the existing emulator acceptance script:
KHOR_SYSTEM_IME_QA=1 bash apps/mobile/android/ci/emulator.sh
```

The APK must be built from this source; the new Activity exists only in `test/`
and has no network permission. This source-only checkout does not build or run
an AVD. The parser controls issue no device commands and do not count as IME
acceptance. The existing rebuild Android hosted workflow explicitly enables
`KHOR_SYSTEM_IME_QA: '1'`, including its same-repository PR acceptance. Its
permissions, triggers, timeout, runner policy and original native/remote/workbench
checks remain unchanged. This gate never substitutes for those checks. Some system keyboards expose no interactive
key nodes to UIAutomator, or remain hidden with a hardware keyboard; those cases
remain failed/manual-required rather than being silently skipped or reconfigured.

The persistent observer checks report existence only during startup. Once that
same observer has returned a validated startup sequence, each poll reads its
atomically replaced report directly instead of launching another ADB process
just to list the same filename. Each observation still triggers a fresh dynamic
whole-tree query with cache clearing, occlusion/state checks and increasing
sequence; two fresh consistent observations remain required. Missing or unreadable
reports fail, and all original deadlines and real InputConnection callback checks
remain unchanged. Mock-only controls verify stale/late reports and cleanup; only
the original hosted API 36 gate can establish real timing and input acceptance.

The report's scope is **system-latin-input-only**. `candidate_selection` and
`pinyin` remain `manual_required`, even when the Latin gate passes. The terminal's
normal NO_SUGGESTIONS flag stays intact. Before-separator byte counts do not prove
preedit/candidate handling. Real Pinyin must still be tested by a person on a
separately authorized environment that already has its system Pinyin IME: type a
syllable, observe/change an actual candidate, verify no premature terminal input,
select/commit once, and test HOME/return while composition is still uncommitted.
Record the actual candidate UI and exact-once result separately using synthetic
session data. Existing synthetic Chinese tests, Latin key taps, pasted Chinese
text and prefilled strings cannot satisfy that requirement.

API 36 multi-window reachability is required: plain active-window dumps cannot
establish absence of a separate IME window. The earlier AOSP `dump --windows`
experiment is replaced by the persistent test-only observer below, without
writing an all-window XML file. The observer uses the same public interactive
window retrieval capability but returns only verified synthetic key geometry.

AOSP LatinIME's
[KeyboardAccessibilityNodeProvider](https://android.googlesource.com/platform/packages/inputmethods/LatinIME/+/refs/heads/main/java/src/com/android/inputmethod/accessibility/KeyboardAccessibilityNodeProvider.java)
exposes virtual keys with exact hit boxes, `isTextEntryKey=true`, descriptions
and `ACTION_CLICK`, without requiring `clickable=true`. Runtime class strings
come from the key's implementation class and are diagnostic only. Only the
public text-entry role **and** actual click action in the verified current
system IME qualify; a merely clickable candidate/button is insufficient. No system accessibility or touch
exploration setting is changed. An image with inaccessible or differently named
keys still fails; source facts do not establish hosted acceptance.

Failures contain fixed stage/label pairs only: observer connect/configure/query,
missing/ambiguous window, virtual keys, unsupported description, disabled or
invisible keys, invalid/out-of-window geometry, occlusion, changed orientation,
Activity focus, inactive/nonaccepting/hidden IME connection, changed IME owner or
InputConnection, ADB permission, exact submission, actual stop and read-only
return. Unexpected errors report only `harness-error`; raw exceptions,
non-fixture descriptions, window names and terminal text are excluded. Private
reports are atomically replaced; missing evidence remains a nonzero exit.

LatinIME constructs its keyboard accessibility delegate conditionally when
laying out the keyboard with accessibility enabled. Establishing one public
UiAutomation connection before showing the keyboard and retaining it through
input removes the former per-dump accessibility connect/disconnect cycle. It
neither restarts the IME nor claims universal virtual-key reachability.


The real-IME gate additionally verifies the emulator's console name is exactly
`KhorIsolated` and its `ANDROID_AVD_HOME` is the current hosted
`RUNNER_TEMP/khor-android.*/avd` tree. The target test package must be absent
before installation. A failed or unconfirmed install never grants cleanup
ownership: it cannot force-stop or uninstall a pre-existing package. Only a
confirmed `Success` installation enters the owned cleanup scope, on both success
and test failure. Cleanup failure prevents a green result. Missing evidence
including an ambiguous install is a failure, not a reason to remove a package.
These refusal/cleanup controls use synthetic callbacks and issue no ADB commands.

The packaging chain remains `apk.sh`'s test-suite Java glob (including
`SystemImeActivity` and `ProbeLaunch`), D8's package class glob, and the test-only
manifest's exact Activity. `ProbeLaunch.write` writes ASCII private reports;
this Activity's fixed ASCII stages/counters are atomically renamed into its
separate JSON report. It does not use the helper's small process-marker reader.
The existing native Probe installs and uninstalls the same test package before
the real-IME gate independently checks absence and installs its owned copy.
Actual compilation, launch and IME node accessibility still require the hosted
SDK/AVD run; source inspection and parser controls cannot establish those facts.

Latin `a`/`b`/space establishes that the focused production View opens a visible,
active system IME connection, real uniquely identified system key taps produce
exactly the expected sink bytes, HOME reaches a real stop, and the same Activity
returns with read-only input blocked. It does **not** establish a candidate was
shown or selected, a preedit was withheld, a Pinyin composition was correct,
remote network/PTY delivery, or text behavior on another keyboard/image. The
read-only return is an explicit local fixture decision, not a simulated remote
revocation result. Existing remote, authorization and synthetic-composition tests
remain independently required.

Each real-IME phase now emits only a fixed stage marker, flushed immediately, so
an outer timeout retains its last reached stage. Its existing independent two-
minute budget and workflow's 30-minute budget are unchanged. The #166 original
receipt failed at `copy-ordinary-reference` after about 31 seconds of its UI
wait; it was not evidence of an IME success or a whole-job timeout. The separately
reviewed v2 reference-only run has its own six-minute budget, including fixed
122-second expiry waits. This IME increment does not edit, borrow from, skip or
weaken that reference-copy control, the original four-minute workbench gate or
its waits.

The #167 API 36 run reached `tap-a` and failed `ime-ownership` before its first
key tap. The old matcher expected `mCurMethodId`. Android 16's
[BindingController dump](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android16-release/services/core/java/com/android/server/inputmethod/InputMethodBindingController.java)
instead distinguishes selected configuration (`mSelectedMethodId`) from the
currently bound IME (`mCurId`). The gate now checks the unique current IME user's
bounded `mBindingController` section, requiring both IDs to match the previously
verified system IME, a main connection and a non-null invoker. Selected-only,
other-user, history, null, missing and ambiguous evidence fail closed. No legacy
field fallback is used. Fixed labels distinguish user/binding evidence missing,
binding ambiguity and actual ownership mismatch, without printing components.
After selecting a real key hit box, host focus, live connection and binding are
checked again before touching it. A change prevents the touch. Fourteen synthetic
controls pass without ADB; actual image layout and keyboard accessibility still
require the hosted run. The existing two-minute IME budget is unchanged.

The next #167 run passed ownership and issued all three system-key taps, then
timed out awaiting exact submission. A completed tap command is not proof that
the IME committed its character. The gate now emits one bounded snapshot after
each tap and on exact timeout: fixed Activity stage, byte/event counts, focus,
IME live flags, lifecycle counters and read-only state only. No editor text,
component, key description, XML or arbitrary report fields are exported.
Fixed failure labels distinguish no sink submission, partial expected prefix,
connection change, inconsistent evidence, wrong stage and late exact submission.
These labels do not infer whether an IME held composition; candidate/Pinyin
verification remains manual. Exact bytes/events/stage, actual stop and the same
host's read-only return remain mandatory. A blocking snapshot returning after
the original 15s observation deadline cannot pass; the two-minute outer budget
and number of real taps are unchanged. No tap or Input is retried or injected.

The subsequent run confirmed one sink byte/event after `a` and two after `b`,
but refused `space` before touching it because the latest connection was no
longer live. The gate now pairs `before-windows-*` and `pre-touch-*` evidence,
including the failing current counters/live flags, verified host focus and
current bound-IME verification (fixed status only). Even an inactive connection
is observed alongside its current owner before refusal; no failed state reaches
touch. These fixed states continue around the persistent observer queries,
without printing components or reopening/closing the keyboard. SystemImeActivity
has no 20/30s internal timeout; its 100ms observer publishes state changes. The
subsequent persistent observer keeps every failed-state and single-touch gate.


### Native system-network hints

Foreground platform callbacks now notify existing opted-in iroh transports through
the metadata-free `khor_transport_network_changed()` bridge. No business request,
connection, permission or route policy is created by that signal. See the
[mobile G4/G6/G7 subset and real roaming checklist](../../../tests/mobile/ROAMING.md) for source evidence,
callback/cleanup controls, build-host commands and the real-device gaps. This is
not a claim that physical 5G/Wi-Fi, IPv4/IPv6 or VPN acceptance has already passed.


### Persistent real-key observation (#167 v4 follow-up)

The former `uiautomator dump --windows` command connected and disconnected an
accessibility automation service for each observation. That also left a proven
selector hole: an IME-owned clickable candidate/onboarding button labeled `a`
could qualify as a keyboard key. The isolated negative control fails that old
behavior. V4's no-submission receipt establishes that active/accepting/visible
alone is insufficient; it does **not** establish which of coordinates,
accessibility reconnect or composition caused the missed taps.

The gate now declares a test-only Instrumentation runner, compiled by the
existing `apk.sh` test-source glob and the same D8 class glob. It uses the public
`UiAutomation.getWindows`, `AccessibilityWindowInfo` and `AccessibilityNodeInfo`
APIs, not hidden APIs or a new product dependency. A fresh query before each
single touchscreen tap must find exactly one visible, enabled system IME key
with the public text-entry role and ACTION_CLICK plus its supported English
label in the bound package's actual `TYPE_INPUT_METHOD` window on display 0.
Candidate/onboarding buttons cannot qualify. Out-of-window, higher-layer
occlusion, ambiguous windows/keys, unsupported descriptions, changed window or
rotation all fail. Only the fixed requested `a`/`b`/`space` and bounded key/window
rectangles, orientation and display may be printed, never the keyboard's other
labels, terminal contents, XML or screenshot. Editor geometry is likewise only
for this synthetic test's actual TerminalView.

The runner explicitly removes `FLAG_REQUEST_TOUCH_EXPLORATION_MODE` from its
own service flags, preserves other accessibility services, and requires global
`isTouchExplorationEnabled()` to be false before every query. It never changes a
system setting or converts a tap into an accessibility ACTION_CLICK. The caller
still issues exactly one real `input touchscreen tap` for each key. The exact
three-byte sink, event checks, first-entry, actual HOME stop and same-instance
read-only return gates remain required. Pinyin/candidate selection is still
manual; Latin `ab ` is not evidence of that workflow.

The existing current-user IME ownership and live host focus checks remain.
Android 16's actual `mServedInputConnection` TerminalInput identity is compared
in memory before every key and after commit; any change/deactivation fails.
Neither that opaque identity nor its enclosing dump is logged or persisted.
Replies have monotonic bounded sequence numbers so even the post-HOME editor
query cannot reuse a stale reply. All observer queries share the original
single two-minute gate deadline; no per-key budget is added or reset, and the
15s exact/HOME/return observations retain their existing limits. The owned
runner gets only the remaining outer budget and is stopped in `finally`; the
existing package owner still force-stops/uninstalls only its own successful
installation. Fixed observer-connect/configure/query and geometry/connection
failures replace raw exception details. No emulator settings or workflow budget
changes are required. Hosted acceptance must still establish the real result;
source-only controls are not a physical-keyboard success claim.


### V6 first-editor accessibility-class correction

V6 stopped in `focus-and-ime` before **any** `a`/`b`/space tap. The test runner
incorrectly required the editor's Java subclass name as its accessibility class.
AOSP Android 16 `View.getAccessibilityClassName()` returns `View.class.getName()`;
production TerminalView inherits it unchanged. The owned editor therefore
correctly reports `android.view.View`. The test-only matcher now requires that
public class plus the unique fixed terminal description, only inside the owned
focused test application's window. IME nodes remain strictly LatinIME Key and
can never qualify through this editor rule. No production View override is added.

The runner filters the provider **before** reading its description, so candidate,
onboarding and unrelated system controls have no text inspected. Missing or
ambiguous editor windows/nodes now have fixed `editor-*` labels distinct from
IME key-description failures. `SystemImeLabelsTest` exercises the exact matcher
used by the runner: owned default View/readonly editor, real a/b/English space,
wrong editor label/provider, candidate Button, generic View as IME key, null and
unknown request controls. `apk.sh` runs these pure-Java controls for the test APK
before SDK compilation, while app APK/source lists are unchanged. On an isolated
JDK validation host the independent command is:

```sh
bash apps/mobile/android/ci/system_ime_labels.sh "$FRESH_CONTROL_OUTPUT"
```

The source-only host did not compile Java or operate the emulator. Persistent
observer lifecycle, one real tap per key, same connection, exact three bytes,
HOME stop/readonly return and existing deadlines are unchanged.


### V6 virtual-tree readiness on the same observer

LatinIME `MainKeyboardView.setKeyboard` creates its accessibility delegate only
when its process sees `AccessibilityManager.isEnabled()`. Hover/touch exploration
is a separate condition and is **not** required for real virtual key nodes.
An automation connection callback alone is not proof that the IME has processed
that state or completed its first keyboard layout. Missing keys remain a failed
precondition, never permission to tap a guessed layout or ordinary Button.

The test observer now explicitly includes and verifies
`FLAG_INCLUDE_NOT_IMPORTANT_VIEWS` plus interactive-window retrieval, waits for
its own enabled state before reporting startup ready, and retains the old dump's
one initial public `waitForIdle(1000, at most 10000)` barrier on that **same**
connection before the first editor tap. It never enables touch exploration or
changes/restarts/selects an IME. Public `UiAutomation.clearCache()` precedes every
window-tree read, including the actual per-key selector.

After the real editor tap, the existing 15s IME-connection preparation deadline
also bounds whole-keyboard readiness; it is not reset to add another wait.
The first owned-editor-ready wait and the single two-minute outer deadline stay
unchanged. Before any `a`/`b`/space touch, two fresh snapshots must contain exactly
one enabled visible real LatinIME Key for each supported label, all in the same
IME window/display/orientation, with distinct nonoverlapping in-window rectangles
and no higher-window occlusion. The observer query batches only those three
fixed key labels. Missing window, zero virtual keys, unsupported descriptions,
unstable layout and late snapshots have separate fixed failure labels. There is
no touch while waiting and no key retry. After preparation, each key is selected
again from the fresh current tree and must match its prepared rectangle; changed
geometry fails rather than waiting for a more favorable layout. Focus, current
IME ownership and the same actual InputConnection are rechecked after selection
and immediately before the one real tap.

At most eight changed readiness summaries print bounded node/real-Key/generic
View/Button counts and enabled/include-unimportant/window flags, never raw class
names, arbitrary control descriptions, other keys, XML or screenshots. Only the
owned test application's fixed terminal description and genuine LatinIME Key
labels are read for matching. Ambiguity, occlusion, disabled accessibility flags,
cache failure or touch exploration fail immediately. A layout which never
exposes the required real keys fails within the original deadline. These checks
separate readiness observations from the exact per-key selector; actual hosted
acceptance is still required, and no Latin success is a Pinyin result.


### V7 runtime class names are not the public key-role contract

V7 observed 152 owned IME nodes, enabled/accessibility/window flags all true,
but zero nodes matching the literal Java Key class and zero ordinary Buttons.
That proves the literal selector found no keys; it does **not** prove the IME
had no real virtual keys or required touch exploration. Why those exact runtime
class strings differ is not yet confirmed. AOSP's provider calls
`info.setClassName(key.getClass().getName())`, not a fixed protocol constant;
LatinIME's `java/Android.bp` also applies ProGuard rules which do not keep Key's
name. Optimization, another shipped provider revision or node implementation
remain possibilities, not an asserted diagnosis of this hosted APK.

The AOSP provider explicitly sets `setTextEntryKey(true)` and ACTION_CLICK.
API 36 publicly exposes `isTextEntryKey()` and `getActionList()`. The gate now
requires both of those semantics before reading any key description. A literal
class name alone cannot qualify; a merely clickable node, ordinary/candidate
Button without the text-entry role, text-entry node lacking the click action,
wrong label, wrong owning window and ambiguous geometry still fail. This changes
only observation/selection, not a touch action: the gate never calls ACTION_CLICK,
uses no injected characters, and still sends one actual touchscreen tap each for
a, b and space, followed by the existing exact three-byte and HOME/return checks.
The pure-Java matcher control includes a changed/obfuscated class name with valid
public semantics and the independent role/action/button negative controls.

Fixed API36 summaries separately count `text_entry_keys`, eligible-role `virtual_keys`
(text entry plus click action, before enabled/visibility/geometry selection), `text_entry_without_click`, old
`literal_class_keys`, `non_entry_click_actions`, and `clickable_without_action`.
Candidate suggestions and toolbar actions have no public dedicated candidate
role here; they are honestly grouped with other **non-entry** actions and never
used as keys or have their descriptions/text read. These are role distinctions,
not a fabricated exact candidate count. Only the preinstalled package's coarse
`aosp-latin-package`/`other-preinstalled` family is reported, never its raw name,
version, identifier or APK contents. Unknown class strings, labels and terminal
content remain excluded. No bitmap, OCR, screenshot, keyboard restart, system
setting change or touch-exploration activation is introduced. The next hosted
run must establish the actual semantic-role counts and real input outcome.

### V9 observed Gboard layout, separate from the AOSP key-role path

V8's hosted `google_apis_ps16k` image reported `other-preinstalled`, 152 nodes,
42 non-entry click actions, and zero public text-entry keys. This does not prove
that AOSP requires touch exploration: that image is running a different
preinstalled IME. The next gate reports only fixed `gboard-package`,
`aosp-latin-package` or `other-preinstalled` categories and corresponding booleans,
after the existing current-selection and system-install checks. Neither raw
package/component names nor raw labels are logged. The actual Gboard labels
and layout on this API36 image still require the hosted run; the earlier failure
alone does not establish which keys are exposed.

Only the exact currently selected, system-preinstalled Gboard package uses
`gboard-observed-qwerty`. AOSP and all other packages retain the public
`isTextEntryKey` plus ACTION_CLICK requirement above; failure never changes mode.
For Gboard, the observer examines public descriptions (or text when the
description is absent) only on visible enabled ACTION_CLICK nodes belonging to
the one selected IME window. It immediately reduces those values to fixed
ASCII a-z tokens, space/spacebar/blank, or explicitly supported English (US) /
English (United States). Unknown values are discarded, never retained or
serialized. Class names do not qualify keys.

The Gboard proof requires a unique complete observed 10/9/7 QWERTY layout,
coherent measured spacing/heights, ordinary row indents, no overlapping keys,
and a unique observed wide space bar immediately below the bottom letter row.
The top row must cover at least three quarters of the selected window width;
floating, one-handed, other languages and unknown labels are unsupported and
fail. Candidate/toolbar letters above the rows cannot substitute for keys.
Duplicated rows/keys/bars, a narrow language switch, uppercase/mixed-case layout,
covered keys, incomplete rows and ambiguous layouts fail. All 27 observed
rectangles must fit the same window and be clear of higher windows and other
actionable overlays. No coordinates are guessed: the selected tap center comes
from the actual node rectangle, never from the row-spacing model.

The same observer must return two identical full 27-key layouts within the
original shared 15s readiness budget. Every later a/b/space selection rebuilds
the entire proof and must match all prepared rectangles, window, display and
orientation; it cannot wait for or accept a replacement layout after typing
starts. Focus, current IME and the original InputConnection checks still run
immediately before each once-only real touchscreen tap. No ACTION_CLICK is
invoked, no text is injected, no setting/IME is changed, and touch exploration
remains disabled. Exact `ab ` (three bytes), actual HOME stop, and same-instance
read-only return remain mandatory; Latin success still proves no Pinyin or
physical-device behavior.

At most eight changed readiness summaries include fixed mode/family, bounded
recognized/unknown-action label counts, maximum matches per measured row,
complete-row counts, layout count, space-token kind and lower/upper/mixed/unknown
case. Zero row matches can mean no usable first-two-key spacing seed, not
necessarily no letter nodes. Existing role/generic View/Button counts remain
separate. New fixed failures distinguish incomplete layout timeout, ambiguous
layout, unsupported case, incompatible window shape and covered keys. No raw
labels, candidate text, arbitrary class names, XML, image, terminal content or
credentials are retained. The private report contains only fixed tokens and
synthetic key geometry and is removed with the owned package on exit.

Independent controls (no device, SDK, or network for the selector):

```sh
python3 -BS apps/mobile/android/ci/system_ime_test.py
bash apps/mobile/android/ci/system_ime_labels.sh "$FRESH_CONTROL_OUTPUT"
```

The latter is also wired into the existing test APK build. Its synthetic
translated/scaled layouts test observed-rectangle identity, complete rows,
candidate exclusion, missing/duplicate keys, multiple layouts, wrong order,
spacing, space ambiguity/location/width, unknown/localized labels, case and
window coverage. These controls do not replace the real hosted gate:
`KHOR_SYSTEM_IME_QA=1` continues to use the existing isolated API36 16KiB AVD
entry point with the same global deadline and no missing-key fallback.

### V10 interior spacing and fixed-key geometry evidence

V9 established the current system Gboard family and recognized 27 supported
labels, with 15 other click actions. It found complete top/bottom rows but only
2 middle-row matches under the first-pair spacing model. Those counts do not
prove the precise rectangles: expanded A/L edge hit regions are a plausible
explanation, verified by a separate synthetic failing control, not yet an
observed diagnosis of the hosted keyboard.

The row model now derives the horizontal step from the median of all adjacent
**interior** key centers and fits its origin from those interior positions.
It validates every observed interior center/width/height and all actual key
rectangles. Edge regions may extend outward, but must contain their fitted key
center, have the correct inner boundary, remain in the current IME window and
not overlap their neighbor. Cross-row spacing, fitted indents, row heights and
vertical gaps still have explicit checks. A missing or duplicate fixed label,
ambiguous band, wrong order, irregular interior spacing, overlapping/incorrect
edge, wrong row gap or incompatible window cannot pass. Tap centers still come
only from the original node bounds; no fitted rectangle is substituted.

Bounded readiness/failure evidence now includes `fixed_keys` with normalized
fixed a-z/space names, fixed kind/case and original rectangles. Letter rectangles
are retained only for complete observed row bands; isolated candidate/toolbar
letters are excluded. A space diagnostic requires a recognized wide bar below
the bottom row. Unknown labels and candidate text are never retained. A report
has at most 128 such fixed-token rectangles and an explicit truncation boolean;
an over-limit proof itself still fails. Readiness logging remains at most eight
changed reports, and a failed actual key selection emits one current report.

`row_geometry` is three fixed arrays, ordered top/middle/bottom:
`[fitted_origin_x, center_y, interior_step, interior_height, left, top, right,
bottom, first_edge_width, last_edge_width]`, rounded/bounded to screen units.
`row_rejections` and `layout_rejection` contain only fixed causes, separating
missing/duplicate labels, interior spacing/width, edge inner boundary, overlap,
row height, cross-row step/indent/gap, space shape, case and multiplicity. The
selected synthetic IME window rectangle is included when observed. These
records contain no unknown class/label, other-window contents, credentials,
terminal text or arbitrary metadata. They establish the actual API36 geometry
on the next hosted run rather than guessing why a key was rejected.

The existing Java selector control now includes expanded edge regions whose
centers are not equally spaced, interior rounding, row-gap deviation, edge
overlap, and the original missing/duplicate/order/space/language negative cases.
Python controls verify that expanded real targets remain pinned, inferred
replacement targets fail, and only bounded fixed-key geometry/rejection enums
can reach diagnostics. No readiness, request, exact-submit, HOME or global
budget is extended and no touch is retried.

### V11 per-key fresh-tree readiness

V10's hosted proof observed the actual expanded A/L hit regions and a complete
10/9/7 lower-case layout. The later first-key observation reported every row
missing before any touch. The collector already traversed the same Gboard
window for whole-keyboard and a/b/space requests; source inspection does not
support claiming that an `a` filter caused this loss. The old selection-failure
report omitted node/action/visibility counts, so it cannot distinguish a
transient empty tree, changed node visibility, a switched first-run panel or
provider/cache behavior. Those remain unconfirmed runtime explanations.

Each Gboard observation now uses the public
[`UiAutomation.waitForIdle`](https://developer.android.com/reference/android/app/UiAutomation#waitForIdle(long,%20long))
accessibility-event quiet barrier (100ms quiet, at most a 500ms slice of the
remaining original outer deadline), then clears the accessibility cache and
reacquires the selected window/root and all keys. A busy event stream produces
a fixed pending `observer-tree-busy` result; it never supplies geometry.

Before **each** a/b/space touch, the runner now requires two new complete,
unique, identical 27-key observations. Missing windows/keys or an empty
incomplete layout may wait only within the original shared 120s outer deadline;
there is no new per-key budget. Initial preparation still has its original
shared 15s limit. Focus, actual current IME and the original InputConnection are
rechecked after every observation, including missing trees, and once more
immediately before the one touch. Owner/connection loss, ambiguity, occlusion,
unsupported case, cache/flag failure and malformed evidence fail immediately.
The original prepared window/display/orientation and full geometry pin remain:
a different later layout is rejected, not waited back into the old coordinates.
No partial/missing observation, cached coordinate or already-touched key can be
used to make progress; only observation is repeated, never a touch or input.

Readiness reports now include fixed root-child/null-child/foreign-node counts,
enabled/visible/eligible click counts, the existing node/role/recognized counts,
and actual idle/cache confirmation booleans. These distinguish an empty subtree
from labels or eligibility changing without exposing raw UI content. Every
observation, missing/busy result and completion is counted in a bounded
`virtual-tree-counts` summary for initial/a/b/space, including failure exits.
Detailed changed snapshots stay capped at eight per phase. Missing children also
consume the existing traversal budget. No arbitrary class, label, other-window
text, image, identifier or credential is collected.

The Python red control reproduces a per-key incomplete tree followed by two
fresh complete trees and requires exactly one final tap. Further controls cover
missing b after a without old-coordinate reuse or replay, deadline crossing,
owner/connection changes, ambiguity/occlusion, unconfirmed idle/cache, and a
newly changed full geometry. These synthetic controls are not a claim that the
hosted Gboard race has been diagnosed or resolved; the real system-IME exact
three-byte and HOME/return gates still decide acceptance.


### Initial system-IME observation alignment

A retained #170 failure reached `keyboard-tree-ready` with zero typed bytes and
zero events, one resume and no pause/stop. The first full-tree observation then
found the still-focused editor's IME window hidden and binding unconfirmed;
there had not yet been a key tap or two consistent initial trees. This is
preparation evidence, not a failed letter or a successful input run. Removing a
redundant report-file `ls` reduces sampling latency but does not itself establish
why the system binding changed. The original failure remains evidence.

Only before the first key, the original 15-second `focus_until` now coordinates
fresh whole trees with the originally pinned `TerminalInput` connection, the
focused Activity, zero bytes/events and unchanged lifecycle. A completely parsed
selected original IME with a temporarily null/unbound method or hidden IME window
is pending, never accepted. Missing, changed or unconfirmed input-connection
identity, a different IME, malformed/ambiguous binding, Activity/lifecycle/input
changes, covered/ambiguous keys and unsafe trees still fail. No connection is
replaced. Pending clears the consistency candidate; two subsequent fresh complete
and visible/bound trees are required before initial geometry is retained.

The original 120-second outer gate, 15-second focus budget, dynamic complete tree
and occlusion checks, final per-key ownership/connection checks, single a/b/space
touches and real callback/payload evidence are unchanged. No extra delay, IME
restart, settings change, post-key retry or CI step is introduced. Fixed pending
and rejection diagnostics retain only bounded state and counts. If the system
really loses or replaces the served connection, this gate must still fail.

Source-only controls:

```sh
python3 -BS apps/mobile/android/ci/system_ime_test.py
python3 -BS apps/mobile/android/ci/hierarchy_observation_test.py
```

Real API36 acceptance uses the existing isolated AVD command and original bounds:

```sh
python3 -BS apps/mobile/android/ci/system_ime.py --serial "$ANDROID_SERIAL" --apk "$TEST_APK"
```

The script still refuses physical devices, pre-existing packages, non-hosted
contexts and AVD homes outside the dedicated disposable runner directory.


### InputConnection candidates and authorized editing generations

The retained #170 `afail3` run reached two fresh initial keyboard trees and two
fresh trees before each a/b/space touch. The same actual connection and owner
remained focused, visible, active and accepting throughout. Real commit callbacks
increased1→2→3, but no accepted sink event or byte appeared. A callback-entry
counter alone cannot distinguish a retired object, empty commit, context refusal
or native/sink rejection. The test now records only bounded fixed counters for
these outcomes, connection creation/retirement/close and accepted delivery. No
text, key code, object identity or authority is recorded.

The product previously retired its prior object on every
`onCreateInputConnection` and accepted input only from the latest returned object.
[AOSP InputMethodManager](https://android.googlesource.com/platform/frameworks/base/+/e2a980fcfbb411bd4c2f6b6001e62ab3bf0d2d43/core/java/android/view/inputmethod/InputMethodManager.java)
creates a candidate before reacquiring its lock and revalidating the served view;
it only later deactivates the old wrapper. Thus another candidate query is not
proof of either a new served connection or a changed business authorization.
Reusing a single cached object also conflicts with that old-wrapper close order.

Each candidate now retains its own pre-edit and close state in one unforgeable
editing generation. Merely asking for another candidate does not revoke a live
keyboard object in the same authorized generation. Explicit hold, reset,
background, binding replacement and revocation first invalidate that whole
generation and clear all surviving candidate pre-edits through weak references.
Every callback and submit still checks active/ready/write, the live binding and
that exact generation. Closed, retired and older-generation objects cannot
write or regain rights. No old object is restored on reconnect or regrant.

[AOSP BaseInputConnection](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/master/core/java/android/view/inputmethod/BaseInputConnection.java)
closes through `finishComposingText`. The adapter explicitly retires and clears
that individual object before the superclass close, so an abandoned or closing
candidate never commits pre-edit. A live explicit finish still commits once.
`commitText` also copies its argument before clearing its own editable buffer,
so passing that editable cannot turn a nonempty commit into empty success.

The actual native ProbeActivity gate adds an independent TerminalView control:
two different candidate objects under the same binding, delivery through the
original once, close without commit/replay, clearing and refusal of **all** old
objects on hold and replacement, alias-safe single commit, and post-revocation
refusal. Existing terminal, lifecycle, read-only, sink-pressure, stale-callback
and real-system-IME gates retain every original input, payload, callback, two-tree,
identity, geometry and deadline condition. The test-only RED commit is
`2b4a84f15`; it intentionally fails the original product at
`ime-generation-original-delivery` and must not be accepted as a passing build.

The initial no-input keyboard barrier batches its three existing post-tree
reads into one fixed ADB shell transport: window ownership, app evidence, then
input-method/served-connection evidence. `set -eu` preserves command failure;
strict unique ordered frame markers and one JSON object reject missing,
truncated, duplicated or mixed output. The reads remain after each fresh whole
keyboard tree and retain their original order and all original validation.
This removes two redundant host ADB startups per initial observation, without
borrowing an old window/connection, overlapping observations, restarting the
IME or repeating a touch. The same15-second `focus_until`, two fresh consistent
whole-tree requirement and120-second outer gate remain unchanged. Fixed initial
observation timings report tree/post-tree cost and remaining original budget;
late results still fail. No dumpsys body, identity or input text is logged.
Pure controls cover the single transport, framing/command failures, wrong window,
changed served connection/owner/lifecycle and exact-deadline rejection after the
second full tree. Real hosted API36/16KiB acceptance is still required.
