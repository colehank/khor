# Explicit short readonly candidate lease (instance opt-in)

This implements the approved six-second upper bound without changing ordinary
forwarding grants, global idle/drain or request deadlines. Original SIGTERM and
SIGKILL failures remain evidence; the two cases retain the same eight-second
resource gate and report late release without changing their failed verdict.

## Negotiation and compatibility

The existing authenticated primary Attach reply advertises
`read_candidate_lease_version:1` **only** when this terminal-relay Host instance
has explicitly called `with_read_candidate_leases()`. The builder requires both
terminal and forwarding service ownership. Default and separately opened/cloned
ordinary instances remain off; enabling a consumed clone does not mutate its
shared forwarding gateway or other clones. There is no process-global env switch.
The policy performs no I/O or background work.
An unsupported/missing capability prevents the speed episode entirely: no extra
candidate, handshake, sentinel or measured Read. Capability is cleared on a new
connection/restore and read again only from a validated Attach reply.

The new optional `candidate_lease_ms` is on the encrypted, authenticated terminal
Request envelope, and emitted only for the explicit readonly-candidate Attach.
Ordinary requests omit it, preserving their old wire shape. Existing outer
Hello/Ready framing and middle behavior are unchanged. The middle only forwards
the opaque inner TLS/QUIC flow, so it needs no new capability or persistent data.
Old targets reject unknown fields; the source never sends the new field without
advertised support. A replaced/downgraded target that cannot acknowledge it fails
closed and leaves the primary unchanged. No same-request write is replayed.

A source accepts only an explicit version-1 readonly lease acknowledgement,
zero writable/epoch capability, a positive lifetime no greater than its request,
and the original grant/view binding. It intersects requested lifetime with the
original triggering Read's remaining deadline, frozen primary authority,
episode cap and six seconds. This can produce a useful window **shorter than
six seconds**; no additional request budget is acquired. The reply's remaining
interval is conservatively anchored at source Attach start, not at receipt.

The unchanged Reply/Value decoder compatibility test accepts the nested new
capability. Full binary proof is still separate: run the existing prerequisite
fixture with `--legacy-peer /absolute/OLD-khor-peer`. The real old writer must
receive the advertised field, attach/read, retain WriteReady and execute only
one original Input while the manual ordinary readonly peer carrier coexists.
Do not use this decoder-only result to claim every shipped old binary passed.
Advertising remains an explicit local target policy; the verified old writer
combination does not establish compatibility with every historical binary.

## Target enforcement

After existing TLS identity, forwarding/terminal grant and Session generation
checks, the target binds this one carrier's lease to its exact inner connection,
attachment and grant. It uses a local monotonic deadline, clamped by its original
forwarding authority. Repeat negotiation can only shorten the original deadline;
expiry cannot be revived. No grant, pairing or writer record is rewritten.

Once armed, this Proof allows only Read, non-renewing bounded KeepAlive and
readonly/non-resume Attach. Input, WriteReady, writer/resume Attach and Detach
are refused before existing terminal mutations or Node dispatch. The primary
writer remains a different unchanged connection. A KeepAlive cannot extend this
carrier deadline. All scope/epoch/current-permission checks remain in place.

One target-local timer wakes on arming/shortening and expires the carrier even
if the middle disappears without notification and no later frame arrives. No
network polling or idle probe is added. Expiry cancels only this inner serving
future, makes its proof non-live, and uses existing acknowledged carrier/adapter
retirement. The scarce slot stays held until retirement really completes; a slow
or failed cleanup must still fail the original resource gate. Six seconds leaves
room for the existing one-second carrier drain and bounded adapter retirement;
it is not a hard real-time promise under arbitrary scheduling or failed IO.

This is explicit Attach-level agreement, not a new network ACK claim. It does
not identify an unannounced loss before a candidate lease has been negotiated;
pre-Attach ordinary service/transport bounds remain separate evidence.

## Independent checks

```
cargo test -p khor-host --features peer-relay --lib read_lease::tests
cargo test -p khor-host --features peer-relay --lib terminal::tests::read_candidate_attach
cargo test -p khor-host --features peer-relay --lib terminal::tests::ordinary_request_serialization
cargo test -p khor-host --features peer-relay --lib terminal::tests::unchanged_reply_decoder
```

Real matrix entries remain `read_choice.py --case candidate-loss` (SIGTERM),
`--case candidate-loss-kill` (SIGKILL), and the negative `--case lease-unsupported`.
Each invocation owns a fresh root; the target acceptance flag is set only for
supported cases. Six original Read events, one setup sentinel and three paired
extras remain the frozen collection gate. Slow/unstable/missing candidate quality
must not be forced into promotion. Existing default G2 cold recovery remains a
separate experiment without the speed-choice flag.

MacLab has only parsed/formatted source and run lightweight Python controls.
Rust typing, timing tests and the actual two-machine matrix are pending the
coordinator's independent execution. No push, merge or deployment is performed.


## Attach transaction correction

Independent review found an eager-arm ordering bug: before the correction,
lease validation could arm the timer before original request grant/resume-epoch
validation and readonly view publication completed. The red commit exercises
that actual production validation path and the missing writer-connection fence.

Validation is now read-only. Original grant/epoch/Attach checks must complete
before a memory-only publication callback runs under the existing registry
lock. The lease lock computes a proposal, invokes that callback (including
candidate deadline/live/ordinary-writer fence and add_view capacity checks), and
only on success publishes its deadline and timer notification. A callback error
preserves the original error type and either absent or previous lease state;
failed re-negotiation cannot shorten, extend or revive an existing lease.
No new timer is started by a failed grant/epoch/capacity/cancellation check.
An existing writer on this same carrier is rejected before conversion and is
checked again at publication. A separate primary writer remains unaffected.
Ordinary requests with no candidate field retain their prior validation path.

## Explicit application activation

The CLI `--allow-read-candidate-lease serve-terminal-relay DATA BIND RUNTIME`
only permits this target instance to advertise/accept authenticated short
readonly carriers. Other commands, including forwarding-only service, source
`terminal`, and `terminal-via`, reject that flag; a binary without `peer-relay`
also rejects it. This is independent of the source
`--foreground-read-choice --peer-relay-fallback CONFIG terminal ...` opt-in.
Neither flag grants access. Original pairing, terminal and forwarding grants,
Session generation and all frozen quality/permission/deadline gates remain
required. The primary Attach on that same original connection supplies support;
a missing/old capability adds zero comparison/sentinel/candidate traffic.

The old `KHOR_QA_READ_CANDIDATE_LEASE` env is removed rather than becoming a
hidden product policy. The matrix and old-writer admission fixture now use the
explicit target flag. `lease-unsupported` omits it and must remain no-extra-work;
old writer/reject/transaction, same-instance generation/revoke/cancel, healthy
no-switch, choice, and both SIGTERM/SIGKILL resource gates remain unchanged.
No ordinary writer, Input/Receipt, default G2 recovery, timeout, sample budget,
permission or disk record is changed. This is an opt-in callable CLI/Host path,
not a claim that GUI/mobile automatically enable foreground choice.

Additional independent build checks:

```
cargo test -p khor-host --features peer-relay --lib read_candidate_policy_is_explicit
cargo test -p khor-cli --features peer-relay --bin khor-peer read_candidate_policy_tests
cargo clippy -p khor-host --features peer-relay --all-targets -- -D warnings
cargo clippy -p khor-cli --features peer-relay --bin khor-peer -- -D warnings
cargo check -p khor-host --features p2p --lib
```

The previous red tests and new real-policy matrix must be run by the coordinator;
source-only formatting and Python controls do not establish Rust or live results.
