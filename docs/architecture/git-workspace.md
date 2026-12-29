# Git workspace on the execution device

`khor-workbench::git::GitWorkspace` owns repository access for the editor.
It delegates object hashing, status and diff to the execution device's Git.
The remote editor never checks out files on the viewing device.

- `open` resolves a local Git worktree. `open_published` retains the exact
  published directory as the file boundary, even for a workspace nested
  inside a larger repository.
- `status` returns machine-readable changed paths and their status.
- `diff` returns a colourless patch for one validated literal file path.
- `open_buffer` creates an `EditorBuffer` with the Git hash of the exact
  bytes read as its confirmed revision.
- `save` handles an authorized local request. The Unix workspace service
  uses `save_if` with a live authorization check before publication.

The execution device rejects traversal, absolute paths, links, Git metadata,
directories and missing files. A changed revision detected during validation
produces a conflict. Unix saves coordinate cooperating writers and publish a
complete replacement through a private staging directory. An external writer
that ignores the lock can still race the last check and rename. An ambiguous
result requires the user to reconcile before any further save.

See the [desktop editing workflow](zed-adapter-closed-loop.md) for the
publication boundary, permission checks and renderer. The
[replay procedure](../../tests/editor/README.md) separates temporary
repository tests from authenticated transport and native device tests.
