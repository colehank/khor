# Ordinary Android reference copy: staged acceptance

Base: `02f6b32d3`. Hosted run `52496729633` failed within the broad
copy-ordinary-reference stage. workbench.py:88 is a shared visible-control timeout
used by several operations in that stage, including navigation and paste. It
cannot establish whether the copy control was missing, Copy had already been
tapped, or a later paste/navigation check failed. Neither copy failure nor copy
success is proven. The scalar summary is consistent with an empty goal dialog
exposing its hint, but does not locate the preceding failure.

The old test lacked separate creation/copy/navigation/paste observations and an
explicit copy acknowledgment. Copy revalidation is asynchronous, while
WorkbenchActivity.onBackPressed ignores Back when busy; immediate Back therefore
must not be assumed to navigate or cancel the callback. The new acknowledgment
orders the test without asserting which behavior occurred in that run.

Separately, two 61-second sleeps preceded preview under a 120000ms file grant and
consumed over half the original four-minute budget. An accessibility hint also
makes `not text` unsuitable for checking clipboard expiry. These test-order and
verification issues do not identify the original device failure's root cause.

## Narrow change and authority boundary

ReferenceClipboard.copy returns success only after the system has accepted the
write and the app can verify its own descriptor token and nonnegative timestamp.
It never reads a clipboard body. The existing footer reports a fixed copied or
failed state; there is no new window, layout, token, IME handling or permission.
The callback still re-inspects the original Task, checks the same selected node
and exact three locator fields, and cannot copy a different task or grant.

The process-wide single pending callback, 60_000ms schedule and descriptor token
plus timestamp comparison before clearing remain unchanged. A native user recopy
of identical text must still survive the app's delayed cleanup. Clipboard manager
absence, failed write, missing/mismatching descriptor and exceptions cannot be
reported as success. Foreground paste still independently checks actual content;
the acknowledgment alone never passes copy acceptance.

Task progress inspection and terminal authorization are separate: MobileTask.State
allows a valid Task reference with terminal_denied=true and no binding.
MobileTask.inspect rechecks the saved actor/node/session/generation and calls
Task inspect; it does not reacquire terminal control. The dedicated fixture
first binds the original terminal through its normal confirmation (without
opening it or sending input), then explicitly revokes terminal access, refreshes
the Task, and requires its existing "task still viewable" state before copy. This does not grant access
or assume that a withdrawn Task itself remains readable.

## Two independent bounded CI portions

The existing emulator.sh `timeout 4m ... workbench.py` line is byte-for-byte
retained. The ordinary workbench still performs its original invalid-origin
control, direct pairing, resource choices, task creation, binding, preview,
real terminal input, HOME return, visible revocation, original PID check and
configuration recreation. It now explicitly confirms creation reached a detail
page with an enabled copy control and no form, rather than calling the later
failure a clipboard failure. No Submit or tap is retried.

Only at emulator.sh's end, a second invocation is appended:

```sh
timeout 6m python3 "$android/ci/workbench.py" "$CARGO_TARGET_DIR/debug" "$app/probe.apk" --references-only
```

This is a separate hard limit for a new test, not an extension of the workbench's
four-minute gate. Both invocations retain hosted-run checks, emulator serial/name,
16KiB page check, absent-package requirement, test-APK install, a new temporary
provider fixture, fresh identities, and uninstall in finally. Failure in the
first portion still stops CI before the second; the second cannot rescue it.

The copy portion uses direct pairing, task creation and the original-terminal
binding confirmation; the invalid public-origin negative remains mandatory in the first portion. Its six-minute budget includes
122 seconds of fixed expiry waits plus independent UI setup, system input,
UiAutomator round trips and cleanup. It introduces no retry, larger UI polling
window, longer clipboard lifetime or refreshed resource TTL. Every existing UI
observation stays at 20 seconds. Real timing must still be checked independently;
the hard new cap can fail rather than silently extending itself.

## Positive/negative copy sequence

- Fixed mode/stage markers distinguish awaiting-created-detail, source, tap,
  await-ack, acknowledged, field, paste and the two expiry waits.
- Each requested Copy taps once. It waits for a verified copied or failed state
  before navigation. If an earlier copied state remains, one read-only Task
  refresh clears that old acknowledgment before the next explicit copy. A stale
  state or failed/missing acknowledgment never substitutes for a new completion.
- Actual copy is checked by foreground system paste into an ordinary app edit
  field. The test first types and observes a unique nonempty sentinel, selects
  it all, and pastes once. JSON must have exactly node/store/task with the expected
  node; later copies must equal the original reference. No privileged clipboard
  API, app storage read or clipboard logging is used.
- After the first 61s wait, paste must leave the observed sentinel unchanged.
  Empty text or the goal hint cannot satisfy this assertion.
- Two separately acknowledged app copies replace the single cleanup callback.
  The pasted reference is then selected and copied through the native edit
  control. After the second 61s wait, a fresh sentinel must be replaced by the
  exact same reference; cleanup must not clear the user's same-body recopy.

Console diagnostics emit only stage enums, existing scalar UI counts and fixed
flags, never locator/clipboard text, user-facing wording, node/store/task IDs,
selection or exception bodies. Raw UI hierarchy is still not retained. Existing
per-failure type/file/line output remains bounded. The app's footer is normal
user feedback; the test maps it to fixed copy-confirmed/copy-failed flags.

## Local checks and independent acceptance

Source-only controls:

```sh
python3 -B apps/mobile/android/ci/reference_check_test.py
bash -n apps/mobile/android/ci/emulator.sh
```

These execute the real copy-stage function against synthetic UI states. Negative
controls cover the failed-run empty-form shape, disabled controls, stale success,
missing/failed acknowledgment without retry, hint/empty-field false positives,
wrong or changed locator shapes and the separation of timed waits from ordinary
resource validation. They do not simulate Android clipboard or claim AVD success.

On the authorized hosted runner, keep the existing full emulator command and
both portion limits. Independently run `ci/clipboard.sh` with a new isolated Java
output directory to exercise actual descriptor ownership matching, then build
and run the Android APK through the normal CI entry. Require both portions to
pass, initial paste to validate exact reference shape, expiry sentinel unchanged,
and the user's recopy to remain after cleanup. Neither an acknowledgment-only
pass nor a later rerun replaces the original failed evidence.

No local Java/APK/Rust build, emulator, SSH, push or merge was performed for this
change. The original copy-stage root cause remains unresolved by the
available snapshot; the added stages make a repeated failure attributable to
creation, source readiness, copy completion or paste rather than guessing.
