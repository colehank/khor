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

This slice does not yet publish files, agents, or quota providers. Large snapshot
and concurrent metadata-update acceptance remain required before P3.1 completion.
