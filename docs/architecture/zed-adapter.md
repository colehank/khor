# Zed remote editor boundary

`khor_workbench::zed::ZedAdapter` and its asynchronous counterpart
`AsyncZedAdapter` are the P4.3 contracts between a future Zed or GPUI editor
view and a selected execution device. They are deliberately headless and do
not add a Zed dependency or create a fake local worktree.

## Ownership

- `ZedRemoteWorkspace` is implemented by the authenticated execution-device
  transport. Its `open_file`, `save_file` and `diff_file` methods are the only
  repository operations available to the adapter.
- `AsyncZedRemoteWorkspace` has the same operations as futures and adds an
  explicit `release`. A transport-backed view uses `AsyncZedAdapter` so it
  never blocks its executor thread. `AsyncZedAdapter::close` releases the
  remote lease once and can be retried after a transport error.
- `khor_host::peer::routing::RoutingZedWorkspace` is the concrete adapter for
  the authenticated `RoutingClient`. It maps the versioned open/save/diff/
  release RPCs, rejects a mismatched target node before I/O, and keeps the
  server lease private to the workbench boundary.
- `EditorBuffer` is an ephemeral view model for text input, undo integration
  and conflict presentation. It is not a checkout and the adapter exposes no
  access-device path.
- `ZedAdapter::save` sends the expected revision and exact draft to the
  execution device. The buffer becomes clean only after the device confirms
  the committed revision and content.
- `ZedAdapter::refresh` re-reads the execution-device version. A dirty draft is
  retained as a conflict, and the remote version is available for an explicit
  user decision.
- `ZedAdapter::diff` asks the execution device for the Git patch. It never
  invokes Git or reads a path on the access device.

Every request is checked against the target node before the transport call.
The transport must also validate the target generation and authorization. A
new generation or revoked permission is a new selection, not an implicit
fallback.

## Future Zed/GPUI integration

The native view should construct a `ZedAdapter` from the selected remote
workspace, feed editor changes to `edit`, and route save, refresh and diff
commands through the corresponding adapter methods. Zed text, selections,
undo and rendering remain UI concerns. Khor owns the target, revision,
authorization, save confirmation and conflict state. No `zed /path` CLI or
temporary local file is an acceptable implementation of this boundary.

This slice contains the synchronous and asynchronous Rust contracts, a
concrete `RoutingClient` host adapter, and deterministic fake-transport tests.
It does not claim a Zed/GPUI window, mobile support, or real-device remote
editing acceptance.
