# P4.3 · Editing a workspace document

The desktop target uses one native editor for local and remote text. Build
`khor-desktop` with `--features editor` and place the companion built from
[the pinned component](../../apps/desktop/zed/build.py) beside it. The toolbar
action **编辑文件** lets the user choose a local Git file. A caller may open
a task for a specific file on an authorized device by providing all of the
following launch arguments.

```sh
khor-desktop --node-data "$NODE" \
  --editor-node "$DEVICE_ID" --editor-workspace "$RESOURCE_ID" \
  --editor-generation "$GENERATION" --editor-file "$RELATIVE_PATH" \
  --editor-identity "$PRIVATE_IDENTITY" --editor-network "$NETWORK_POLICY" \
  --editor-bind relay --editor-hint relay
```

The relay values show one tested transport. The same client accepts IP
endpoints and can use the default network policy by omitting
`--editor-network`. The authenticated peer catalog supplies the execution
node, exact published workspace ID, capability `edit` and generation.
Choosing another node or generation requires an explicit new selection.
The local form takes exactly `--editor-node local`, a directory in a Git
repository as `--editor-workspace` and a relative `--editor-file`.
Incomplete or mixed selections fail closed.

## Ownership

| Layer | Responsibility |
| --- | --- |
| Workbench | Own one active editor task per desktop workspace. Bind the target before loading. Keep the file contents out of task history. |
| Khor editor component | Run the upstream Zed GPUI `Editor::for_buffer` in a dedicated native window. Render drafts, owner patches and conflict choices. Exchange bounded JSON over the parent pipes. |
| Desktop document worker | Open one local Git adapter or authenticated peer connection. Hold the lease and the confirmed base revision. Keep edits in memory. Release the lease and private session cache on normal close. |
| Execution device | Resolve the published directory, verify identity, admission, current grant, generation, file, lease and connection. Read the file, commit saves and produce Git diff on that device. |

The component accepts no repository path, credentials or network endpoint.
Khor launches the adjacent executable in a private directory with a cleared
environment and explicit HOME and TMPDIR. The component is trusted local
code running as the same OS user. File checks and process separation do
not provide an OS sandbox or replace signing and review.

An idle open view checks its lease every 12 seconds. A check does not open
another document or renew the grant. Failed authority or transport checks
stop remote editing and leave the draft available for copying while the
window remains open. Explicit close and dropping a connection release the
session's leases. The executor limits the live lease count to 64.

## Edits, conflicts and recovery

The owner hashes exactly the UTF-8 bytes it reads. A document is limited
to 128 KiB. Save compares against the confirmed base. A stale or uncertain
save triggers one read to check the owner version. Only explicit Save may
send a new write. The user can adopt the owner version or keep the draft
against the reviewed revision. A subsequent external change must raise
another conflict. Git diff is the owner's unstaged diff for this literal
file. Unsaved editor text and files absent from the Git index may therefore
produce an empty diff.

On Unix the owner validates path components via directory handles, rejects
links and special files, and locks the original inode. A private sibling
directory holds the replacement until publication. The worker verifies
mode, ownership, metadata, the selected grant and content, then rechecks
the grant immediately before the only rename. Permission mismatches and
unsupported extended attributes block publication. The reader of a
previously opened file can finish reading the original inode. A later
reader sees the complete replacement.

The lock coordinates writers that honor the lock. An external editor that
ignores it can change the pathname between final validation and the rename.
The operation does not implement a filesystem compare-and-swap. The
post-publication check can report uncertainty. It never rolls back a newer
target or retries an ambiguous rename. Cleanup is restricted to the
original stage identity. A crash or unrecognized replacement may leave a
private staging directory. Neither a malicious process under the same UID
nor a compromised filesystem is isolated by this design.

## Build and evidence

The [replay procedure](../../tests/editor/README.md) covers a local window,
an authenticated remote window, and a separate controlled test of
conflict handling, re-grant and disconnect. Routine regression commands
are below.

```sh
cargo test --locked -p khor-workbench --lib
cargo test --locked -p khor-host --features p2p --test browser zed
cargo test --locked -p khor-host --features p2p --lib routing::zed
cargo test --locked -p khor-desktop --features editor --lib editor_client
cargo test --locked -p khor-architecture
```

The renderer has its own lock and reuses the reviewed GPUI revision.
It adds no Zed dependency to the regular Khor workspace graph. The
supporting component was tested on macOS arm64 with a Linux x86-64
executor. The deterministic model, loopback RPC, and device tests are
distinct levels of evidence. A general remote resource picker, Windows
and mobile UI support, signing, redistribution review, and release
resource measurements remain separate acceptance work. Upstream Zed
editor declares GPL-3.0-or-later. The process layout establishes no
licensing conclusion.
