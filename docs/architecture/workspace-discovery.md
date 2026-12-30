# Explicit workspace discovery (P4.3 / P5.3)

Workspace catalog entries remain resource metadata. Existing `edit` grants do
not permit enumeration. The owner must explicitly enable discovery for a
particular paired peer with a currently valid edit grant:

```
khor-route serve OWNER_DATA BIND
# In a second terminal after the routing gateway is ready:
khor-peer workspace-discovery OWNER_DATA WORKSPACE PEER on
khor-peer workspace-discovery OWNER_DATA WORKSPACE PEER off
khor-peer workspace-list ACCESSOR_DATA BIND NODE ADDRESS WORKSPACE GENERATION BATCH
```

The provider must use the existing `khor-route serve` routing gateway;
`khor-peer serve` only exposes status/terminal protocols. The accessor uses
`routing_connect_address` and the exact selected node/address, with no fallback.

The enable command returns a random `batch`. The owner supplies that batch and
the catalog generation to the accessor. Neither is automatically added to the
catalog. There is no path argument, recursive listing, content read, alternate
node selection, fallback, or automatic discovery capability upgrade.

A private versioned `workspace-discovery.json` sidecar binds consent to the node,
workspace generation, exact existing edit grant (including its ID, admission,
gateway and expiry), batch, and root directory identity. The existing catalog
admin lock serializes changes. Disabling remains possible after grant expiry
or gateway shutdown. Re-enabling generates a new batch. Revocation, reissue,
publication replacement, pairing/admission changes, expiry and gateway changes
invalidate old consent. Existing catalog/Publication/Access/Record schemas are
unchanged.

The `/zed/workspace/list` read-only RPC uses the existing authenticated routing
transport and blocking-policy capacity. Live authorization is checked before
and after scanning. Requests bind node/workspace/generation/batch. Old providers
reject the unknown RPC; accessors do not downgrade or retry another operation.

Unix opens every root ancestor with held descriptors and `O_NOFOLLOW`, compares
the root device/inode recorded at consent, and enumerates that held directory.
Only top-level UTF-8 single-segment regular-file/directory names are returned,
sorted and unique. Symlinks, special/unknown types, `.git`, `.khor*` staging
areas and control-character names are omitted. All directory entries count
towards the 256-entry scan budget; output is limited to 64 entries and 16 KiB.
Exceeding a budget rejects the whole operation. No file contents are opened.
The published path identity is checked again after scanning. Root replacement
requires fresh explicit owner consent.

Non-Unix platforms fail closed. A future platform adapter must provide no-follow
ancestor traversal, a stable root identity and enumeration relative to a held
root before discovery can be enabled there. This change activates the existing optional rustix dependency for p2p and its fs feature; it adds no dependency package,
UI integration, network optimization changes, or CI changes.

## External validation

This checkout is source-only. Rust tests and real CLI tests require the external
build environment; syntax/format checks alone do not establish acceptance.

```
cargo test -p khor-host --features p2p discovery::tests
python3 -BS tests/catalog/workspace_discovery.py PEER_BINARY ROUTE_BINARY NEW_EMPTY_ROOT
python3 -BS tests/catalog/workspace_discovery.py PEER_BINARY ROUTE_BINARY NEW_EMPTY_ROOT NODE_BINARY HOST_BINARY
```

The last command runs real PTY operations through the same provider identity and
routing process as discovery. It does not invoke `sources.py`.
The fixture root must not exist; all files, peers and workspaces are synthetic.
Run the new CLI acceptance against the baseline binary first: it must fail
because discovery is absent (RED), then run against the candidate (GREEN).
Also retain existing `tests/catalog/{sources,generation,rollback,verify}.py`
regressions using their documented arguments. No build or runtime acceptance
has been performed on the source-only Mac checkout.


### Real PTY concurrency and cleanup

`tests/catalog/sources.py` remains a separate, unchanged 509-publication gate.
Its PTY-related helpers are not executed by its current main path; spawning that
script did not demonstrate concurrent PTY activity. The old workspace optional
child also had an unrelated 90-second parent wait which could interrupt its own
cleanup. The optional NODE/HOST entry now uses the existing Runtime `Lab` and
reviewed Create registration/End/PID cleanup in-process, without an external child
acceptance timeout or modifying production deadlines.

The existing ROUTE `serve STORE ADDRESS RUNTIME` entry shares one owner identity,
provider process and Endpoint for directory discovery and the selected original
Shell. A single `/bin/sh` is created in the new private fixture root. The accessor
opens one real terminal view, checks the original Shell PID and performs three
finite rounds of `write_ready`, one unique Input, receipt confirmation/query and
Read. Input is a fixed synthetic printf through the public PTY Input API, not a
shell kill/exit/control mechanism; the expected output marker never appears
contiguously in the input, so PTY command echo cannot fake execution. The existing
receipt helper checks original generation/digest/state under the same turn's
five-second deadline. No uncertain Input is resubmitted.

The original twelve concurrent directory requests remain. At most 32 additional
real directory requests keep the finite PTY activity window occupied; this never
replaces the twelve checks or a production deadline. Monotonic-nanosecond
start/completion intervals are retained for real calls, and every kind
(`write_ready`, `input`, `receipt`, `read`) must have an interval intersecting a
real listing interval. Merely starting a future, adjacent intervals, a missing
operation kind or insufficient overlap fails. These are externally observed call
intervals, including CLI request setup; they do not claim simultaneous execution
inside a particular filesystem syscall or server thread.

All original discovery revocation/reissue/expiry/replacement/budget/restart checks
remain. After revoking the workspace edit grant and confirming that the old
listing is denied, the **same established view** completes another full PTY round.
Its operations must begin after the grant revocation, and Runtime History plus a
local read must retain the original session/generation/Shell PID. The original
local Shell is checked again after the routing gateway restart; no remote old
view is silently reattached to the restarted gateway and no second Shell is
created. Workspace authority is never used as terminal authority.

`pty-overlap.json` contains anonymous flags, counts and numeric operation intervals.
`terminal-fixture/pty-observations.json` retains completed operation evidence even
on failure. Runtime's existing `fixture-cleanup.json` separately proves cleanup.
No terminal output, commands, credentials, grant IDs, paths or Shell PIDs enter
these timing reports. On failure, finite worker operations settle under their
existing deadlines; owned terminal/services are reaped and Lab cleanup still
runs. A service needing forced termination fails acceptance. The original 509
source gate is run independently using its original command and limits.

Lightweight controls and actual acceptance:

```sh
python3 -BS tests/catalog/test_workspace_pty.py
python3 -BS tests/catalog/workspace_discovery.py PEER_BINARY ROUTE_BINARY NEW_EMPTY_ROOT NODE_BINARY HOST_BINARY
```

Keep the no-NODE/HOST run as the original independent discovery gate. The optional
run requires the reviewed Runtime cleanup integration and existing terminal-capable
ROUTE binary; missing capability is failure, never a synthetic replacement or skip.
