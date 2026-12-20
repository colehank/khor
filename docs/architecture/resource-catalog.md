# Authorized resource catalog (P3.1 session slice)

`khor-peer catalog DATA BIND SERVER_ID HINT` reads metadata over the existing
paired-device authenticated status connection. Run the server with
`serve-terminal DATA BIND RUNTIME`. A paired identity without an exact terminal
grant receives no sessions. Each fresh query re-reads policy; read/input remain
separate capabilities. Discovery never grants authority to execute an operation.

The session provider reads existing Runtime records and performs a bounded Read
preflight. No PTY or plugin is created. Output bytes and endpoint credentials are
never included in catalog replies. Node/IPC errors produce `unknown`, while an
exited process or mismatched generation is unavailable. Entries include source,
resource kind, generation, operation, and observation time. Observations can
become stale; execution continues to use existing terminal authorization.

At most two preflights run per catalog. A separate single catalog permit bounds
concurrent preflights to two even after a caller times out. After 500 ms no
additional probe starts. The existing request deadline bounds delivery. Slow
filesystem/IPC work retains its real permit until completion. Policy is not
locked across probes. A changed policy snapshot rejects discovery and allows a
fresh retry; it does not revoke valid readers.

Trust resource targets include fixed kind namespaces, preventing an identically
named file and session from sharing metadata authority.

Validation: `tests/catalog/verify.py PEER NODE SESSION_HOST FIXTURE` starts real
PTY and authenticated QUIC processes with two request identities. It verifies
read-only discovery, invisible sessions, input grants, revocation, subject
changes, and IPC failure reporting. On Turing, the initial session slice passed
four groups on isolated tmpfs. An NFS fixture attempt failed during Runtime Create with WouldBlock before catalog assertions; tmpfs coverage does not certify NFS Runtime behavior.
CI runs this alongside the existing terminal integration checks.

The source adapters below extend the initial session slice. Physical cross-device and non-Linux acceptance remain separate from these isolated Linux checks.

## Explicit file, agent, and quota sources

Publish before starting the service, then grant after it is ready:

```sh
khor-peer publish-resource DATA file RESOURCE /absolute/file
khor-peer publish-resource DATA agent AGENT /absolute/executable
khor-peer publish-resource DATA quota QUOTA /absolute/counter
khor-peer serve DATA 127.0.0.1:0
khor-peer grant-resource DATA KIND RESOURCE SUBJECT TTL_MS
```

TTL zero revokes; other grants last at most 24 hours. Quota counters contain a
single unsigned integer. Only a subject granted `inspect` receives the remaining
amount. Zero means exhausted; invalid or unreadable counters mean unknown and do
not include an amount. File observations report presence, not a content copy.
Agent executable presence is evidence only: availability remains unknown because
no agent is launched and login credentials are neither read nor copied.

Publication and grant state live in a separate private catalog record. Each
publication has a generation; republishing clears its grants. Admission generations
change on unpair/re-pair and are checked before and after a snapshot, so old grants
do not revive. Unpaired subjects cannot receive advance grants. Temporary source
grants belong to one exclusive catalog service lifetime; restarting the service
clears them and requires explicit regrant. Startup may write lifecycle state;
discovery only reads. A monotonic process anchor rejects backward clock movement.
This fail-closed restart rule prevents an old expired temporary grant from becoming
usable after a restart with an earlier wall clock.

There are at most 512 publications and 128 subjects per publication, with a 1 MiB
private record budget. The bounded wire response permits 560 entries and 512 KiB,
including 48 possible session operations and publications with 128-byte IDs.
`tests/catalog/sources.py` checks real sources, same-name kind isolation, quota
states, replacements, expiry, admission changes, service restart, and concurrent
reads of 509 maximum-length IDs plus three existing publications while another
subject's grants change. It also revokes from that large snapshot.

## Pairing migration and rollback

Reading a v1 pairing record does not upgrade it. Existing terminal grants remain
visible even when a legacy subject has no admission generation; new publications
stay invisible. The first administrative `grant-resource` for an already paired
subject allocates only that subject's generation and writes pairing schema v2.
A later explicit `pair` also writes v2. Subjects do not need to repeat the device
pairing handshake. Unpaired subjects remain rejected.

The previous binary rejects v2 records. To roll back, stop peer gateways (Node and
PTY processes can continue), run `khor-peer rollback-pairing DATA` with the new
binary, then launch the old peer gateway. This atomically writes the old v1 shape,
preserving identities, peer membership and terminal grants. Writers of a v1 record,
including terminal grant updates, omit an empty admissions map. New-source grants
require a new service lifetime and explicit regrant after upgrade. The real old
binary check is `tests/catalog/rollback.py OLD_PEER NEW_PEER FIXTURE`.

An independent catalog failure does not prevent status, terminal, or sharing
startup. Catalog replies preserve authorized session entries and report
`sources_confirmed: false`; no unconfirmed publication entries are returned.
Metadata readers, `id`, and `init` never reset grants. The service owns its catalog
epoch before announcing readiness, so resources may first be published after it
starts. A second gateway cannot reset an active source service's grants.

`input` is an authorization, not a claim that input can be sent now. Optional
`input_ready` reports Runtime capacity and `writer_attached` reports a known
attached writer. Both can change after discovery; the terminal write path still
checks authorization, writer ownership, generation and capacity.

Quota reads reject symbolic links. The regular-file metadata before opening must
match the opened descriptor and the path metadata after opening (device and inode).
Normal atomic replacement by a new regular counter is allowed. No replacement
symbolic link can make discovery publish another file's numeric contents.
Authorization time uses the process monotonic floor and an in-memory high-water
mark, so even a clock change within tolerance cannot revive expired grants.

The final Linux validation passed architecture checks, full-feature Clippy with
warnings denied, workspace tests, network/host full-feature tests, all three
catalog process suites and the existing terminal process suite. The latter kept
70 sequential real shell batches (p50 14.220 ms, p95 15.584 ms). Quota acceptance
includes normal atomic counter replacement and rejection of a link to a separate
numeric fixture. The generation race suite fails before the fix (the old grant
incorrectly succeeds) and passes after it, using a real CLI paused on the kernel
administration lock. A deterministic unit test covers expiry within clock tolerance.
