# iOS original artifact page: actual exchange loss and explicit refusal RED

This isolated native UI regression is based on #177 `7fb2e695f`. Product Swift,
Rust, permissions, default rendering and existing test modes are unchanged.
The UI assertions follow the repository design index
`docs/design-system/README.md` and behavior rules in
`docs/design-system/guidelines/30-behavior.md`. This test changes no product
layout or display tokens.

## Narrow z9 automatic command, frozen host counterparts

Use the authorized logged-in macOS Simulator builder with existing Xcode,
pinned Simulator runtime, Zig and Rust target. Do not run on the source-only
Mac. Point to the independently frozen normal **tasks** counterparts:
`khor-node`, `khor-session-host`, `khor-task`, `khor-route`, `khor-peer`.
No `task-fixture`, publisher capability, new server feature or desktop rebuild
is needed. Use the coordinator's #174 cleanup integration for final runs;
this increment does not repeat its cleanup fix. Freeze/archive actual binary
hashes and source separately; compatible existing counterparts are reuse, not
a claim that they were rebuilt from this test-only commit.

```sh
KHOR_ARTIFACT_TEST_BINS="$EXISTING_FROZEN_TASK_BINS" \
KHOR_SIM_DEVICE="$PINNED_INSTALLED_MODEL" \
CARGO_TARGET_DIR="$EXPLICIT_IOS_QA_TARGET" \
bash apps/mobile/ios/build.sh artifact-refusal-test
```

This builds/signs only a separate `artifact-refusal-fixture/KhorTerminal.app`
with the same production Rust/native source plus new isolated Swift assertions.
Existing Cargo caches may be reused. The nonempty frozen-bins override skips
all CLI/Node/Host counterpart rebuilding. The original static native iOS library
must still match this source/header; an ordinary device/device-qa App cannot
run the new test entry. No signed iPhone/TestFlight artifact is replaced.

The command creates, boots and installs once on one fresh `Khor-P45-*`
Simulator and deletes only that owned UDID through the original build-script
trap. No existing/booted Simulator or phone can be selected. To build only the
separate QA app, `artifact-refusal-fixture` returns before Simulator operations;
that is not execution of this RED.

## Real stages and expected first failure

The existing native DetachedTests creates two actual Tasks: one unrelated
no-Run draft and one original bound Task with exactly one GET/Run. It uses the
normal TaskListController and preserves the original request journal, Shell
and artifact versions. The original detached/interrupted/creator modes keep
their old single-Task fixture and assertions; the second Task exists only under
`KHOR_ARTIFACT_REFUSAL_TEST`.

After the existing independent reader/authority control finishes, terminal
permission is withdrawn. The same App reopens the original Task/Run via its
journal, shows the production TaskArtifacts table and independently inspects
the unrelated original draft. Then:

1. The controller terminates **only its observed owned Task gateway Popen** and
   waits for exit. It sends a one-way marker, not an error reply or outcome.
   The native page performs its real refresh. It must retain the original
   artifact rows and local Task journal on the actual exchange failure.
2. The existing restart closure reopens the same gateway address/store. A fresh
   native refresh must again confirm exactly the original rows, and a native
   read of the unrelated Task must equal its earlier view.
3. The real owner commits `progress_access=false` for the original Task. A real
   authenticated CLI using the Simulator creator identity must receive exactly
   `denied/not_visible`, with no value. Unknown, rejection, network error or an
   unavailable gateway cannot satisfy this proof. Only then does the controller
   signal the native page to refresh through its ordinary handler.
4. **Expected RED on current product:** `TaskArtifacts.perform` catches this
   refusal generically and retains `artifacts`, so the native assertion
   `page.artifacts.isEmpty` fails. No test clears those rows or writes PASS into
   the App. The unrelated Task and journal must remain unchanged/readable.

The failure summary should name stage `artifact-refusal-cleared`,
`explicit_progress_refusal=true`, and `native_failure=artifact_refusal`.
Earlier missing native markers, composition/build issues, failure of the
unavailable-transport positive, absent refusal or cleanup failure are different
failures, not this RED. The App-generated `detached-result` and private logs
remain available to the coordinator; no raw references/body/identity are
printed by this new driver. If green, only the native test creates its cleared
marker after its real assertions, and the final fixed success summary is
written after existing owned cleanup completes.

This first RED covers original **artifact metadata rows** and independent Task
scope. It begins with no pending prepared manifest; it does not yet claim
nonempty manifest/unknown-Prepare or late-response coverage. It is Simulator +
real ABI/QUIC/HTTP/native UIKit, not hardware iPhone/IME acceptance.

All existing product request budgets remain unchanged. Native/controller
barriers have bounded 20 s observation windows within the original 100 s exercise;
no business command is retried. GET is still exactly once, no terminal input
is sent, and original Host/Shell identity is checked. The added optional
`observe_gateway` callback in the shared test fixture only exposes its already
owned Popen to this controller, including after restart. Default callers do
not receive it; original session/gateway teardown stays with the fixture owner.

Source-only checks:

```sh
python3 -BS -m unittest discover -s tests/mobile -p 'test_*.py'
bash -n apps/mobile/ios/build.sh
```

These pass 73 pure checks, including explicit-denial negatives, separate build
macro/artifact wiring and unchanged original App modes. Swift SDK typechecking,
real native RED and resource cleanup still require z9; they were not run here.

## Product repair on the rebuild baseline

The RED was independently reproduced by the coordinator on native Simulator
with frozen real counterparts: explicit_progress_refusal=true and native
failure artifact_refusal at artifact-refusal-cleared. The retained original
artifact rows caused that failure; transport loss had already retained them as
required. The baseline was re-applied as a separate test commit on 9274df686.

The repair scopes invalidation to TaskArtifacts. Explicit ABI refusal (-1),
retired lifecycle (-2), authority loss (-5), stale Task (-8), a local binding
mismatch, or a changed lifecycle epoch clears its artifact rows, pending view
and manifest result, and dismisses its own obsolete confirmation. It does not
alter the durable original request journal, parent Task, unrelated Task or
terminal. An unavailable/busy/unknown/malformed exchange and invalid frame
retain the last rows but disable further selection until fresh verification.
The existing native test now checks this production classification boundary as
well as its real stopped-gateway and explicit authenticated-refusal stages.
No UI layout/token, permissions, retry, request budget or test gate changes.

Reuse the same artifact-refusal-test command and frozen binaries above. The
native iOS app must include this repaired Swift source; no Rust ABI rebuild or
new iPhone signing is required for this Simulator test. This slice does not
claim a nonempty prepared manifest or in-flight policy transition acceptance.
