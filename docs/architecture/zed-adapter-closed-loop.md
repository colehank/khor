# P4.3 Zed adapter closed-loop plan

The merged P4.3 slice has a headless Rust boundary and a minimal native GPUI
mount. `ZedAdapter` routes open, refresh, save and diff through an injected
`ZedRemoteWorkspace`. `GitRemoteWorkspace` is the first production adapter. It
keeps a `GitWorkspace` in the execution process and is mounted by the opt-in
`khor-desktop --editor-workspace ... --editor-file ... --editor-node ...`
window. The GPUI window is a deliberately small one-line editor shell that
opens, edits, saves and displays Git diff through the real workbench adapter.
It is not the official Zed editor surface.

## Current boundary and gaps

| Concern | Current state | Closed-loop requirement |
| --- | --- | --- |
| Authorization open | The trait receives a `DocumentTarget` and writable flag. | A host-side service must validate the selected grant, node, generation and resource scope before opening. |
| Remote editing | `EditorBuffer` holds an ephemeral access-side draft. | The only persisted edit must be a save RPC executed by the selected device. No access-side path, checkout or Zed temporary file may be used. |
| Save | Revision-checked `SaveRequest` and exact-content confirmation are modeled. | A concrete executor service must compare the remote revision immediately before writing and return the committed revision. |
| Conflict | Refresh retains a dirty draft and records the remote version. | The remote service and adapter must test stale saves, refresh conflicts, explicit keep-local/accept-remote and revoked grants. |
| Git diff | The trait asks the backend for a patch. | Git must run in the executor's worktree, with the target and authorization checked there. |
| Resource lifetime | `ZedAdapter` owns the generic backend. `AsyncZedAdapter` adds an explicit remote lease release and keeps a revoked view closeable. | Open, disconnect, revoke and drop must release remote handles and credentials deterministically. |
| Transport | The host exposes versioned `/zed/workspace/{open,save,diff,release}` RPCs over the existing authenticated routing QUIC stream. `PeerHost::register_zed_workspace` publishes a `workspace` ResourceGraph entry, and `GitWorkspace` handles are restored from that durable publication. Short-lived grants and leases are revalidated on every request, including after a host restart. `khor_workbench::AsyncZedAdapter` provides the headless async boundary and explicit lease release without requiring a UI executor. `peer::routing::RoutingZedWorkspace` maps the authenticated `RoutingClient` RPCs to that boundary and retains the lease until explicit release. | The existing GPUI shell uses the synchronous `GitRemoteWorkspace` mount. Replace that shell with the Zed text surface driven by the authenticated async adapter. A real cross-device run remains. |
| UI | `khor-desktop` has an opt-in GPUI editor window backed by `GitRemoteWorkspace`. It is a minimal one-line shell for the local execution-device path and intentionally does not vendor Zed or pretend to be a remote editor. | Replace the shell with the Zed text surface and mount a real authenticated transport adapter. |

## Test boundary

### Contract tests

Keep the existing fake transport tests for pure state behavior. They cover
target-node rejection, call routing, stale-save retention and refresh conflict.
They remain unit evidence and must not be reported as remote editing
acceptance.

`AsyncZedAdapter` adds the transport-shaped version of this contract. Its
deterministic tests prove that an asynchronous open/save/diff sequence keeps
the same remote-only state rules and calls `release` exactly once when the
view closes. A target for another execution node is rejected before the
transport future is created. The tests use an in-memory future and therefore
remain headless evidence, not a network or device result.

### Executor integration tests

Add a real host-side service backed by `GitWorkspace`. The test creates a
temporary repository **only in the executor process**, starts the same RPC
handler used by the product, and drives it through a concrete adapter client.
The access-side test process must not receive a filesystem path. Required
cases are:

1. authorized open returns content and a remote revision;
2. edit followed by save changes the executor worktree;
3. a changed remote revision rejects the save without overwriting;
4. refresh while dirty reports a conflict and keeps the access draft;
5. Git diff is produced by the executor worktree and reflects the saved edit;
6. wrong node, generation, authority, path traversal and symlink targets are
   rejected before any filesystem operation;
7. revoked or expired grants reject subsequent open/save/diff calls;
8. closing the adapter or dropping the transport releases the remote lease and
   leaves no helper, socket or credential behind.

The integration test may use a local loopback transport for determinism. It is
still a product-path test only when it invokes the real host handler and
serialization, rather than a fixed response fixture.

The current host integration exercises the real routing handler and QUIC
serialization. Its resource format is `workspace-id/repository-relative/path`.
The executor validates the node, generation, temporary grant, lease, revision,
path traversal and symlink policy before reading or writing `GitWorkspace`.
The test also proves that a stale save leaves the executor file untouched and
that revocation invalidates both the lease and subsequent release. A durable
catalog test proves the workspace generation and active grant survive a host
restart, while revoke removes the grant from both the catalog and live handles.

### Cross-device acceptance

After the executor integration is green, run the same flow on a macOS, Linux
and Windows pair using the normal Khor transport. Record the selected node and
generation, authorization result, open/save/diff timings, conflict result and
resource counts. Verify the access device has no temporary repository copy.
This is the only evidence that can mark P4.3 remote editing complete.

## Explicit non-goals for this slice

Do not vendor Zed editor code, invoke the Zed CLI, or copy a remote file to an
access-side temporary path. The GPUI shell is a real adapter mount, but it is
not a full Zed UI and does not complete remote editing. Do not mark P4.3
complete from the shell, fake transport tests or a loopback-only test.
