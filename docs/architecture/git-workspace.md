# Git workspace slice

`khor-workbench::git::GitWorkspace` is the first executable P4.3 boundary. It
keeps repository access outside the editor widget and delegates Git's object
and status semantics to the installed `git` binary.

The slice provides four operations.

- `status` returns machine-readable changed paths and their status.
- `diff` returns a colourless patch for one repository-relative file.
- `open_buffer` reads one file and creates the backend-neutral `EditorBuffer`
  with a Git content hash as its confirmed revision.
- `save` compares that revision before writing and returns the new revision.

The path is validated before any process or filesystem operation. Absolute paths,
parent traversal, directories and missing files are rejected. A stale hash is
reported as `StaleRevision` and cannot overwrite an external edit. The editor
still decides whether the request is writable, dirty, conflicted, revoked or
closed. Git does not grant authority.

This is a real local worktree bridge, not the final Zed integration. A Zed view
can consume `EditorBuffer` and forward its save request through this boundary.
The repository still does not vendor Zed's GPL editor or construct a GPUI
`Editor::for_buffer`. That work requires the separate dependency/licence and
native-window decision recorded in `docs/research/zed-editor.md`. Therefore this
slice must not be marked as full P4.3 completion or as mobile support.

The unit tests create an actual temporary Git repository and exercise status,
diff, open, save, stale-write rejection and path traversal.
