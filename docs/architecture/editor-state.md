# Embedded editor state contract

`crates/workbench/src/editor.rs` is the Khor-owned state boundary around an
embedded editor such as Zed. The editor widget remains responsible for input,
undo and rendering. Khor remains responsible for the selected node/resource/
generation, confirmed remote revision, save confirmation and authorization
state.

A buffer has five states. `Clean` means the draft equals the last confirmed
remote content. `Dirty` means local input has not been confirmed by the owner.
`Conflict` preserves both the local draft and the last confirmed base after a
remote change. `Revoked` and `Closed` reject new edits and saves.

The owner must call `confirm_save` with the expected revision and the exact
committed content before a draft becomes clean. A stale confirmation, a
changed generation, a revoked buffer or a closed buffer is rejected. This is
the contract a Zed adapter or a mobile editor adapter must use.

The [desktop integration](zed-adapter-closed-loop.md) uses this state
through the [Zed adapter](zed-adapter.md). The model tests exercise the
state transitions independently of native input. Mobile input still needs
separate device acceptance.
