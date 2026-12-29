# Zed remote editor boundary

`khor_workbench::zed::ZedAdapter` and its asynchronous counterpart
`AsyncZedAdapter` are the P4.3 contracts between the desktop editor
view and a selected execution device. They are deliberately headless and do
not add a Zed dependency or create a fake local worktree.

## Ownership

- `ZedRemoteWorkspace` is implemented by the authenticated execution-device
  transport. Its `open_file`, `save_file` and `diff_file` methods are the only
  repository operations available to the adapter.
- `AsyncZedRemoteWorkspace` has the same operations as futures and adds an
  explicit `release` and a read-only `check_lease`. A transport-backed view
  uses `AsyncZedAdapter` to keep its executor responsive. Its `close` releases the
  remote lease once and can be retried after a transport error.
- `khor_host::peer::routing::RoutingZedWorkspace` is the concrete adapter for
  the authenticated `RoutingClient`. It maps the versioned open, save, diff,
  check and release RPCs, rejects a mismatched target node before I/O, and keeps the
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

## Desktop integration

The [desktop document worker](../../apps/desktop/src/editor_client/document.rs)
binds the chosen workspace before opening the dedicated Zed window. It owns
the authenticated connection and the confirmed revision. The native editor
owns text input, selection, undo and rendering. The window can present an
owner version alongside the current draft. Keeping the draft updates the
base to the reviewed version and requires an explicit save. Choosing the
owner version discards the conflicting local draft.

While the editor is idle, the worker checks that the same lease is still
valid. An unconfirmed lease disables further saves. Closing the window
releases the document. A future grant requires a new selection.

See the [desktop editing workflow](zed-adapter-closed-loop.md) for the
component build, native window, supported devices and acceptance limits.
