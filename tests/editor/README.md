# Optional editor acceptance

Use separate disposable, owner-only lab directories on two machines. Never
use an installed identity, a user repository, or a signed release. Use a
new lab on every run. The fixture has write access **only to synthetic
content** and exercises the same host authorization as a real editor.
Keep private keys on their source device.

## Build

Use the pinned Rust toolchain and repository Cargo configuration. Build
`cargo build --locked -p khor-cli --features p2p --bin khor-route --bin khor-peer`
on each side and `cargo build --locked -p khor-desktop --features editor,qa --bin khor-desktop`
on macOS. Set `BIN` to the absolute Cargo debug directory. Create a new
directory `LAB` and private `TMPDIR` per device outside the checkout.
For the Mac view, supply a local, verified Zed archive and trusted
prepopulated Cargo cache matching `apps/desktop/zed/component.lock`.
Use a separate build directory for the view. The builder runs offline,
checks the archive and both locks, and never replaces an executable.

```sh
umask 077
mkdir -m700 "$LAB/desktop"
cp "$BIN/khor-desktop" "$LAB/desktop/"
chmod 700 "$LAB/desktop/khor-desktop"
CARGO_HOME="$VIEW_CACHE" CARGO_TARGET_DIR="$VIEW_TARGET" \
  python3 apps/desktop/zed/build.py --archive "$ZED_ARCHIVE" \
  --output "$LAB/desktop/khor-zed" --qa-image
python3 tests/editor/window.py "$LAB" local local local
```

The editor archive is the `zed-industries/zed` source snapshot
`3b41dc26161f439597e42a189131869c46775d8c`. The component requires
Python 3.12+, Cargo's offline cache, and the native macOS prerequisites
including CMake. The project pins the same GPUI revision as Khor. Omit
both QA features for a normal development build. Installation, signing,
license review and redistribution are outside this test.

## From an authenticated catalog to the real window

On both sides, run the following with the other party's **public** ID.
An operator-provided relay policy may substitute for the test relay.
Use the same copy of the policy at each end.

```sh
umask 077
printf '%s\\n' '{"mode":"relay_only","relay_url":"https://aps1-1.relay.n0.iroh.link./"}' > "$LAB/network.json"
"$BIN/khor-route" init "$LAB/identity"
# Exchange the IDs out of band. Set OTHER to the far end.
"$BIN/khor-route" pair "$LAB/identity" "$OTHER"
```

On the executor, initialize a temporary Git worktree with a staged base.
Keep the service in its foreground terminal. In a second terminal with
the same lab variables, grant access only after the service printed its ID.

```sh
mkdir -m700 "$LAB/repo"
git -C "$LAB/repo" init -q
printf 'khor-editor-sample\\n' > "$LAB/repo/one.txt"
git -C "$LAB/repo" add one.txt
"$BIN/khor-peer" publish-resource "$LAB/identity" workspace repo "$LAB/repo"
"$BIN/khor-route" --network "$LAB/network.json" serve "$LAB/identity" relay
# Second terminal, OTHER on the executor is the Mac's public ID.
"$BIN/khor-peer" grant-resource "$LAB/identity" workspace repo "$OTHER" 300000
```

On the Mac, save the authenticated catalog. Check `sources_confirmed`
and the single `workspace / repo / edit` entry. Use its generation for GEN.

```sh
"$BIN/khor-route" --network "$LAB/network.json" catalog "$LAB/identity" relay "$OTHER" relay > "$LAB/catalog.json"
python3 tests/editor/window.py "$LAB" remote "$OTHER" "$GEN"
```

The workbench launches the adjacent editor. It enters text using the
native input handler, exercises undo, submits one save, obtains the
executor Git diff, captures both views, and waits for the task to finish
and its cache to disappear. Verify the executor file contains exactly
`界面验收` and `khor-editor-sample` on separate lines with final newline.
The QA wall time includes input delays, capture and close. The harness
starts no local session Node. The editor uses its own disposable identity.

## Live conflict, revocation and disconnect

Run the following on the Mac with the same lab after the successful
remote window. The ignored test uses real workbench document operations
without driving UI. It will not run without an explicit lab. Each control
step permits 60 seconds.

```sh
KHOR_EDITOR_TEST_ROOT="$LAB" cargo test --locked -p khor-desktop --lib \
  --features editor peer_workspace_lifecycle -- --ignored --nocapture
```

For each `waiting NAME` in order, perform the indicated action on the
executor **before** touching `$LAB/NAME.done` on the Mac. A new lab
has no pre-existing ready/done markers. Never retry a write to make
this test pass.

| NAME | Executor action |
| --- | --- |
| change | `printf 'outside\\n' > "$LAB/repo/one.txt"` |
| verify | Ensure the file is still `outside` after the stale save and local conflict decision. |
| revoke | Verify the explicit save wrote `draft`. Compare `git -C "$LAB/repo" diff --no-ext-diff -- one.txt` byte for byte with Mac `$LAB/owner.patch`. Run the grant command with TTL 0. |
| grant | Verify the file still contains `draft` after the unauthorized save. Repeat the original grant command with TTL 300000. |
| disconnect | Stop only this test's foreground service with Ctrl+C. Wait for it to exit. |

After the test, verify the file and patch still equal the confirmed
`draft` version. The test checks that the disconnected edit survives
as an unconfirmed in-memory draft. Retire disposable identities with
their labs. Do not copy credentials into evidence.

## Explicit workspace file picker

The discovery picker is opt-in and uses a separate owner-issued batch. Keep the
existing direct `--editor-file` entry unchanged. To show the top-level picker,
supply `--editor-batch` instead of `--editor-file`, together with the existing
remote node/workspace/generation/identity/bind/hint flags. Mixing file and batch
is rejected. Local files do not accept a remote discovery batch.

```
khor-desktop --node-data NEW_RUNTIME \
  --editor-node OWNER_ID --editor-workspace WORKSPACE \
  --editor-generation GENERATION --editor-batch DISCOVERY_BATCH \
  --editor-identity ACCESSOR_IDENTITY --editor-bind 127.0.0.1:0 \
  --editor-hint OWNER_ADDRESS
```

The owner uses `khor-route serve` and explicitly enables discovery with
`khor-peer workspace-discovery OWNER_DATA WORKSPACE ACCESSOR_ID on` only after
issuing the existing edit grant. The picker does not grant edit/discover rights
or persist a batch. It shows the exact public device ID and workspace ID. Every
file click revalidates the fixed node/workspace/generation/batch and the named
file before handing a Selection to the existing editor task. No directory
navigation is supported. Failed refreshes retain old rows but disable opening.
An existing editor must be closed before choosing another file; its content,
conflict and revoked draft lifecycle remain owned by the existing editor.

External compile/runtime acceptance (source-only Mac checkout does not run it):

```
cargo check --locked -p khor-desktop --features editor,qa
cargo test --locked -p khor-desktop --lib --features editor \
  synthetic_git_discovery_opens_saves_and_preserves_a_revoked_draft
python3 -BS tests/editor/workspace_pick.py \
  PEER_BINARY ROUTE_BINARY DESKTOP_BINARY NEW_ROOT
```

The Rust test creates disposable loopback peers and a synthetic Git repository;
it exercises the actual discovery RPC followed by document save, stale-save
conflict, edit revocation and draft preservation. The Mac GUI script requires
the adjacent verified `khor-zed` component and a visible desktop. It first
checks that edit alone creates no picker rows/editor task, then drives actual
GPUI pointer down/up events at painted row bounds: directory clicks do nothing,
a file click launches the real Zed QA editing path and confirms the owner file,
and discovery revocation retains old rows while disabling further opening.
The QA report includes only row types/count, status, epoch and completed pointer-dispatch count; it excludes
identity paths, device ID, generation and batch. This uses the app's ordinary
pointer handling, but does not replace physical mouse or keyboard acceptance.

Real app review remains required in light/dark appearance and wide/narrow
windows: check sidebar scrolling with many files/tasks, clipped long names and
device IDs, unchanged main content while loading/failing, disabled directory
semantics, and the existing editor conflict/revocation/draft lifecycle described
above. No JSX/Glisse replacement, new tokens, icon set, or additional framework
is introduced by the native GPUI mapping.

The picker harness isolates Git configuration, initializes a bare-template
synthetic repository with a staged baseline, and gives every owned process a
separate session. Cleanup reaps owned leaders and descendants, attempts every
cleanup even after a failure, and rejects forced/unconfirmed shutdowns. Pointer
assertions wait for completed down/up dispatch counts, so merely acknowledging
a command while the window is inactive cannot satisfy a click check.

### Workspace picker PNG publication ordering

The picker script keeps the same original 60-second editor-completion window
for both the closed-editor report and the workbench image. Before withdrawing
workspace discovery, it now requires the same authorized picker epoch, expected
row kinds, one task, no active editor, positive glyph count, `image_ready=true`
and a fully published PNG, then verifies decoding with the same frozen desktop
binary. It sends no extra screenshot request and uses no system recording.

Image encoding is asynchronous. A 33-byte same-directory `.part` file is only
PNG signature/header, not a published screenshot; editor close and pointer
command acknowledgements cannot stand in for image completion. The script must
not enter cleanup and terminate the owned process while that original encode
is pending. Timeout/early exit diagnostics contain only bounded booleans and
part counts/bytes, not private paths or raw image data. The original deadline
is shared, never restarted. Epoch changes fail instead of accepting a different
workspace frame.

After this barrier, the existing discovery revocation, retained old rows,
blocked real pointer click, unchanged task count and exact owner file assertions
still run. Launch this real-window fixture under its original foreground SSH
context: a `nohup` process may inherit ignored SIGINT and fail the existing
normal-exit assertion. That independent signal-context issue is not treated as
an image fix or permission to ignore forced cleanup. Terminal-engine metadata
is outside this script-only change.

Pure checks: `python3 -B -m unittest discover -s tests/editor -p 'test_*.py'`.
They cover delayed publication, incomplete header, deadline, changed epoch and
process exit; they do not launch a GUI or replace the coordinator's same-binary
real-window acceptance.
