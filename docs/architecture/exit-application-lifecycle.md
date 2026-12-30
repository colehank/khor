# Borrowed-exit application lifecycle and local-owner compatibility

Base: `0eab400d6`. Scope: the application ownership/confirmation behavior reviewed
in `2df55a8fa`, adapted for ordinary Unix directory compatibility. This change
includes no earlier experimental scripts, transport diagnostics, native ACK/FIN
work, network recovery change, new dependency or CI change.

## Normal business behavior

An admitted CONNECT belongs to one exact exit publication, executor, actor and
grant instance. The owner retires that original application flow when its grant
changes; explicit regrant does not revive the old window. Another independently
authorized window remains usable. The application data poll uses its in-memory
flow fence; no filesystem read or asynchronous management wait occurs under that
flow lock. Existing per-flow limits and IO deadlines are retained.

The ordinary CLI is a separate process. Its successful management return now
requires the current local owner to reconcile the changed scopes after the
existing durable policy update. The same management lock orders registration
and reconciliation. Confirmation describes local application retirement, not a
remote result, native ACK or a completed external request. An unconfirmed change
is an error, never a claim of rollback; no command is replayed automatically.

Offline `publish-exit` and `publish-route` configuration remains supported.
`grant-exit` already needed a running gateway in the base. Startup still creates
a new owner epoch and clears former grants. No business policy/grant schema,
TTL, peer identity or remote CONNECT protocol is changed.

## Directory compatibility

The local management endpoint is still a same-user Unix socket, not a new TCP
service. Existing protocol private-dir, random-token, atomic-record and
peer-credential/inode conventions are reused:

- If the canonical data directory can hold `exit.sock` within the common
  macOS/Linux pathname bound, keep that ordinary address. A long TMPDIR does not
  affect this case.
- Otherwise create one exclusive private short directory within
  `std::env::temp_dir()` (respecting TMPDIR), and bind its socket there. Business
  data stays where it is. There is no fallback to another temporary filesystem,
  environment mutation or unbounded allocation/retry loop.
- The private `exit-owner.json` sidecar records a version, owner epoch and raw
  Unix address bytes; ordinary non-UTF8 names gain no new UTF-8 restriction.
  It is address discovery, not a resource grant. Normal restart can replace this
  format's former publication; an unknown/newer record is not overwritten.
- Normal shutdown removes only the owned publication, socket and empty temporary
  directory. The bound listener closes before its socket pathname is unlinked;
  a served listener retains its owner until that handle is closed as well.
  This ordering avoids an open NFS socket retaining an internal directory entry
  when the one normal empty-directory removal runs. Business records are retained.
  The live owner still holds the
  existing gateway ownership lock throughout its service lifetime.

If **both** the data directory and configured TMPDIR are too long for a pathname
socket, borrowed-exit management explicitly reports unavailable and asks for a
shorter absolute TMPDIR when restarting the owner. It does not move data or
silently choose `/tmp`. Other routing/file/Task service remains independent.
This is the OS-address boundary, not a new maximum on stored business paths.

## Versions and platforms

A new management CLI cannot claim completion from an old/unavailable owner.
Its error advises upgrading or restarting the owner with matching `khor-route`.
If a requested persistent revocation can be saved but live retirement cannot be
confirmed, it reports that distinction and the same upgrade guidance.
Old binaries retain their old success semantics; their output is not evidence
of this new completion exchange. Upgrade the local management pair together.
Remote client compatibility is separate from local owner management.

Windows remains an existing client-only product path: `khor-route` was already
Unix-only and `PeerHost::serve` already refused Windows serving. No Windows owner
or additional client operation is added. Trusted Rust callers using a reopened
store must use the explicit confirmed management method instead of assuming an
out-of-owner direct mutation also retired live application objects.

## Ordinary executor verification

No Cargo build or runtime execution was performed on the source-only host.
These commands use the coordinator's ordinary isolated synthetic application
fixtures; no old experimental driver is required:

```sh
cargo test --locked --offline -p khor-host --features p2p --lib exit_admin::lifecycle_tests
cargo test --locked --offline -p khor-host --features p2p --test browser
cargo test --locked --offline -p khor-host --features peer-relay --test browser
cargo clippy --locked --offline -p khor-host --features p2p --lib --tests -- -D warnings
cargo clippy --locked --offline -p khor-host --features peer-relay --lib --tests -- -D warnings
cargo clippy --locked --offline -p khor-cli --features peer-relay --bin khor-route -- -D warnings
cargo build --release --locked --offline -p khor-cli --features peer-relay --bin khor-route
python3 -BS tests/routing/egress.py --route "$ROUTE" --root "$NEW_PRIVATE_ROOT"
```

Synchronous owner-address setup does not require an entered Tokio runtime;
listener registration happens when the actual async service starts.

The local lifecycle group independently reviews ordinary short/long directories,
normal restart/publication cleanup, retained business state and legacy-owner
upgrade guidance. It injects its owned temporary base as a function argument,
without changing process TMPDIR. The new normal browser test opens two granted
windows, uses both, explicitly revokes/regrants one and verifies its old binding
stays retired while the other continues its ordinary bidirectional IO. Existing
browser selection, half-close, explicit retry and view lifetime tests remain.
A separate ordinary test also prepares exit/route publications with no live owner.
No malformed frames, artificial network faults, bypass or crash scenario is
introduced. Version/directories and normal lifecycle outcomes must be recorded
individually; compilation is not a runtime pass.


## Coordinator ordinary application results

The following independent executor records use the `f5171dc9a` application
candidate. They do not imply native Windows owner support or a release approval.

| Platform / retained label | Ordinary test result |
| --- | --- |
| Linux / `tx56b` | Address lifecycle 7/7; application lifecycle 2/2; browser p2p 21/21; browser peer-relay 21/21. Host p2p, Host peer-relay and route CLI lint commands also exited zero. |
| macOS / `z9x57m` | Matching source revision; address lifecycle 7/7; application lifecycle 2/2; browser p2p 21/21; browser peer-relay 21/21. |

The earlier Linux `tx56a` address run on `be34214a7` remains recorded as 5/6:
the socket name disappeared but its temporary directory remained. The listener
shutdown ordering fix in `f5171dc9a` retains that original cleanup assertion;
`tx56b` and the macOS run pass it along with the added served-listener lifecycle
case. No retry, sleep or relaxed cleanup criterion was added to obtain these
results.

For independent evidence matching, SHA-256 of the retained `tx56b` manifest is
`0df5526685214b5d6956b195cc5ef72b3a73ba0b076caf7b2d082c1d0fff499a`;
SHA-256 of the `z9x57m` manifest is
`4194b7ca275ef0594dfb73d1cb14cccb3b5d27e4712eb3c38dca6afa25275eba`.
Only opaque evidence labels and digests are published here. Actual old/new CLI
handoff, source/binary matching, and the separately retained ordinary egress
failure are described in
[`EXIT-OWNER-COMPAT57.md`](../../tests/routing/EXIT-OWNER-COMPAT57.md#coordinator-runtime-record).
