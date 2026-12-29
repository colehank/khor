# Task / persistent Shell vertical

`vertical.py` exercises real CLI, Node, gateway and PTY processes in a fresh private
directory beneath `--parent`. It creates a Task with an explicit execution device,
binds its existing Shell, sends one input, restarts both Node and gateway, resolves
the same Task binding, reconciles the original input receipt, reads during output
through eight independent controllers, reads the resulting file through the
authenticated file protocol, then verifies revocation rejects lookup and input.

```sh
python3 tests/tasks/vertical.py --task "$BIN/khor-task" --peer "$BIN/khor-peer" \
  --route "$BIN/khor-route" --node "$BIN/khor-node" \
  --host "$BIN/khor-session-host" --parent "$PRIVATE_TEST_PARENT"
```

Build the CLI with `--features tasks`. Run on the remote Linux test host; this is
not desktop rendering, a physical-device test, or a network-switching measurement.
The test retains `result.json` and process logs beneath its private directory.

The `bind_session` task action accepts `binding` containing `task`, `revision`,
`node`, `session`, and `generation`. `session` resolves that binding (`write` defaults to false; input/resume requests set it true). Only the
creator's current admission or local owner may access it; the gateway also checks
the current terminal grant for the requested read/write mode and the original host generation. Neither action
creates a Shell or grants permission. The Task definition must explicitly select
that device with capability `terminal`. Repeating the identical binding is
idempotent; replacement in the same revision is rejected. Revising the Task fences its old binding;
the new revision can be bound explicitly.

`khor-task terminal DATA BIND DEVICE HINT TASK_JSON ATTACHMENT read|write|resume`
resolves the binding before each connection and uses the existing selected-terminal
controller and input receipt protocol. It never resends input on reconnect.
Its first reply reports either the task lookup denial or terminal attachment state.
Following replies use the existing terminal JSON-line protocol.

Bindings use one bounded `session:<task>:<revision>` row per revision in the existing transactional store
and its existing capacity accounting. Existing task rows and their version remain
unchanged; old tasks have no binding. Older binaries reject the new actions, and
do not interpret these references as authorization. Binding does not claim a Task
is complete or turn a mutable file into a durable Task artifact.

## QA.3 actual-build rollback

`rollback.py` requires two directories containing `khor-task`, `khor-peer`,
`khor-route`, `khor-node`, and `khor-session-host`. It hashes supplied binaries,
refuses identical Task builds, and refuses an existing evidence root **before
starting processes**. It never upgrades an existing user store. Use an isolated
Linux host and a new directory below its dedicated test root:

```sh
python3 -S tests/tasks/rollback.py --first OLD_BIN --second NEW_BIN --root NEW_PRIVATE_ROOT
```

Both directions use independently created synthetic identities/stores. Each Task
case cycles the actual Node and Task gateway through alternate/original builds
under write, revoked and read-only grants. It preserves the original Host/Shell,
Task binding and request receipt, rejects altered request bytes and stale binding,
and verifies the Shell side effect remains exactly one byte. The original Host
binary stays alive intentionally, as in an upgrade of a live session.

Approval cases reuse the actual authenticated HTTP artifact fixture and persistent
coordination store. Separate pending, approved and revoked scenarios switch Task
service binaries back and forth with the same bind address and data. They require
original record/request identity, idempotence, exact-binding rejection and revoked
approval rejection. Each failure remains a failed scenario; the driver proceeds to
the next independent scenario and exits nonzero if any fail. Ten-minute fixture
grants avoid conflating slow network filesystem startup with intentional expiry;
the existing six-second expiry test remains unchanged. There is no real publisher,
installer, signing, deployment or system networking change.

`results.json` records each direction/scenario; `passed.json` exists only after all
pass. Keep stderr, individual private directories and binary hashes together.
Do not interpret a missing passed.json, syntax check or preflight unit test as
cross-version compatibility. The JSON report omits full exception payloads;
private raw stderr may contain synthetic identifiers and stays in the evidence
root. Existing fixture logs and state are retained, never migrated back manually.
Recovery after a refusal is to stop that test service and restart the originally
recorded binary on its **own test store**, preserve evidence, and investigate;
never delete production records or broaden a grant to make the fixture pass.

`python3 -m unittest discover -s tests/tasks -p rollback_test.py` checks identical
build/existing-state refusal without executing a candidate binary. For the final
combined tree, rerun using its independently identified binaries: successful older
candidate pairs are not evidence for the final combination.

Approval restart expectations are deliberately fail closed. In
`crates/host/src/peer/routing/policy.rs::start_routing_service`, every service
startup creates a new routing epoch and clears route/exit grants.
`execution.rs::task_body_authority` obtains the current route-ticket fingerprint;
`coordination.rs::approval_binding` and Task Store's `current_manifest` require
that exact source authority. Thus the immutable manifest/decision can still be
observed, while `applicable` must become false and replay must be denied. The
fixture checks both properties; it does **not** require a stale approval to remain
usable after restart. Original request number, initiator, binding, artifact and
original approval identity remain pinned by equality checks and original lookup.

After explicit route regrant the original artifact is still stale. Recovery in
this fixture requires an explicitly named **new synthetic HTTP-GET Task**, a new
artifact, new manifest and new approver grant/decision. It first asserts that the
original GET has not rerun, then permits exactly one new GET; it never invokes a
publisher or repeats the original request. Revoked target pairing is explicitly
re-established only in that recovery case, and old approvals never revive.

For a same-build restart control use identical directories with
`--scenario approval --control-same-build`. The normal path still rejects
identical builds. `--scenario task` and `--scenario approval` allow focused reruns;
passed.json explicitly names the scenario, so a focused run is not full-suite
acceptance. Per-phase `rollback-*.json` records the alternate and restored-original
checks even if either fails. No failure is silently converted into approval.


### Native Windows debug Task attach stack boundary

The retained native x64 MSVC/Rust1.100.1 comparison at `890236151` passed the
same release cross-network Task test, including original PID/receipt and denial
and withdrawal, while two dev (`debug=0`) attempts overflowed the main-thread
stack during the first `Attach write`, before its attached frame or any Input.
Local Shell controls passed both profiles. This is not a timeout or permission
reason to retry a Task or change its execution device.

`khor-task` now uses one explicitly heap-pinned dispatcher at its process entry.
The existing Tokio runtime, command parser, allowed Windows operations, Task
Session lookup, selected terminal, connection/attach sequence, ownership and
all original deadlines remain unchanged. It spawns no extra thread/task and
sends no extra request. No linker/thread stack setting is changed. The ordinary
main-thread carrier retains only the small owning pointer instead of the whole
nested async dispatcher state while its child futures are polled.

The pure layout regression measures actual opaque future types through generic
function factories which are **never called**. It creates no host/endpoint/Task,
constructs no large future on the test stack and does not poll or contact any
peer. It prints only fixed byte counts for the entry, dispatcher, routing
connection, terminal connection and selected attach. The entry must remain at
most1KiB, independent of the OS's stack setting. This layout condition alone is
not a native attach pass: repeat the original `windows-pair.py` / ordinary
`windows-client.ps1` gate with the same explicit relay/network configuration,
compiler, features, dev profile and unchanged native stack. Keep release as an
independent positive comparison and retain all original identity, permission,
resume, original receipt/effect, read-only and withdrawal checks.

On the authorized native acceptance machine, with the original features:

```sh
cargo test --locked -p khor-cli --features khor-cli/peer-relay,khor-cli/tasks \
  --bin khor-task task_dispatch_entry_is_heap_bounded -- --nocapture
```

`32390d343` is the unboxed layout-control commit before this heap boundary. The
actual native debug stack overflow is retained as RED evidence; the type-bound
control and native debug/release comparison must be checked independently.
No process-stack increase, new timeout, request retry, permission change or
removed Windows assertion is part of this change.


Native validation of the single thin-entry candidate `03942c5c6` then measured
entry8 bytes with the other four future sizes unchanged, and passed the original
MSVC dev cross-network gate three times (`wan41d` through `wan41f`), retaining all
seven original scenarios. This is the runtime evidence; the8-byte carrier alone
cannot establish a peak-stack bound or prove which debug temporary caused the
old overflow. Tokio's own size-based boxing may already protect an outer future.
The fix therefore makes this process boundary explicit without increasing the
stack or changing any nested operation. Additional inner boxing is unnecessary
for this accepted candidate and is not part of this branch.

Cargo feature declarations are unchanged: the Task binary still requires
`tasks`, and the ordinary default package does not gain Windows coordination or
administration. On an authorized Unix acceptance host, validate both the default
package and the ordinary tasks configuration without peer-relay, in addition to
the existing peer-relay/tasks Windows matrix:

```sh
cargo check --locked -p khor-cli
cargo clippy --locked -p khor-cli --all-targets -- -D warnings
cargo test --locked -p khor-cli --features tasks --bin khor-task future_layout_tests -- --nocapture
cargo clippy --locked -p khor-cli --features tasks --bin khor-task --tests -- -D warnings
```

These are acceptance-host commands; the source-only Mac does not compile them.
The platform cfg guards, restricted Windows parser and all Task/terminal code
inside the dispatcher remain unchanged.
