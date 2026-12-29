# Explicit SSH terminal carrier — first slice

Baseline `a0356d588`, independent `feat/rebuild-ssh-carrier`. This implements only
P2.4/G5's ordinary SSH byte carrier, separately opt-in from Peer Relay. It is not
G1 fresh-ACK/path selection, a general proxy, shell execution API, resource RPC,
new device pairing, an automatic reconnect loop or a default route change.

## Reuse and exact ownership

Reuse `network::p2p::carrier::{CarrierEndpoint,Links,Attachment}` and iroh 1.7's
custom transport and end-to-end device TLS. The process's normal existing Khor
identity remains the endpoint identity. The adapter has no IP socket, Relay,
discovery, forwarding authority or terminal authority. Retain its eight links,
queue 32, frame 16 KiB, nonrenewing maximum 300s lease and serial-bound close.
The new `ssh-carrier` feature shares the low-level `carrier` feature; it must not
enable `peer-relay` service/ALPN or forwarding policy. Node-wide carrier admission
shares the existing eight lock slots, retaining old filenames for compatibility.
No dependency or resource budget is increased.

Historical `609cf5c1c:crates/node/src/carry.rs` ran OpenSSH stdin/stdout through
`crates/net/src/carry.rs` and retained final iroh device authentication. Its 5s
resident sweep, automatic reconnect/backoff, password/secret store, add/pair flow
and loopback handoff are outside this increment. Existing shared adapter tests
protect backpressure, capacity, old owner, cancellation and actual IO retirement.

## Intended fixed service boundary (owner confirmed)

The local user explicitly chooses an SSH host/alias and expected Khor target,
Session/generation and existing terminal attachment. Platform OpenSSH invokes
only installed `khor-peer ssh-carrier-stdio`. Its DATA/RUNTIME are bound by the
remote user's explicitly enabled existing terminal Host, never supplied by the
SSH caller or carried preamble. It opens existing identity/state; missing configuration or
identity fails, never initializes one. Synthetic tests may directly supply their
own precreated isolated binding to the service primitive without changing real
user configuration or installing software.

The small versioned stdio preamble contains only exact source/target device,
Session/generation and bounded lifetime. It is an allocation/scope request, not
authentication. Final iroh TLS must authenticate the expected device, and each
operation still carries and rechecks the original terminal grant. Only the one
bound Session/generation can enter. Attachment, read-only/write rights, writer
ownership and original-number Receipt semantics remain existing Khor behavior.
Unknown/failed writes are never sent again. Ending this view does not end its
Node/PTY or ongoing Task. A failed attempt cannot replace an existing adapter or
close a direct/other carrier. Deadline/cancellation own and reap only their SSH
child, exact attachment generation, endpoint and shared slot.

OpenSSH uses the user's existing host alias/jump/authentication, with batch mode,
strict known-host verification and no host-key update, agent forwarding, port
forwarding, TTY, local command, background fork or shared ControlMaster. There is no user-supplied
SSH option, executable, remote command or credential field. Khor does not read,
copy, export or modify SSH keys/configuration. No transport is advertised or
opened merely because it was compiled in. Setup retains the original absolute
five-second admission budget; ordinary request and resource gates remain intact.

## Primitive red/green acceptance

The first primitive red commit intentionally aliases `bind_ssh` to the existing
Peer Relay-labeled adapter. Its real TLS positive test must fail the `ssh` mode/
path label; the wrong-final-device TLS negative must still reject. Follow-up
introduces a distinct custom-address namespace without copying the adapter.
On the independent build machine, not MacLab:

```
cargo test -p khor-network --features ssh-carrier --lib ssh_primitive_tests
cargo test -p khor-network --features ssh-carrier --lib p2p::carrier::tests
cargo test -p khor-network --features peer-relay,ssh-carrier --lib p2p::carrier
```

Require actual test counts, not zero. These are synthetic byte-stream/TLS
primitive controls, not evidence that OpenSSH/host keys or a real terminal grant
has been exercised. The fixed-service/CLI and end-to-end positive/negative tests
follow separately. Source-only preparation runs Rust parsing/format and static
checks; it does not claim builds, remote execution or performance acceptance.

The primitive green keeps the existing Peer Relay address namespace unchanged
and assigns SSH a different custom transport identifier. A sender rejects the
other namespace even for the same device ID. Both use exactly the same bounded
framing/ownership/retirement implementation. Diagnostics derive `ssh` from that
actual custom address, rather than changing a generic label after connection.
No old route or endpoint is reset merely to prepare this explicit carrier.

## Shared Gateway Unix handoff

The fixed local IPC location is `$HOME/.khor/rebuild/ssh-carrier/carrier.sock`.
It uses a new reserved subtree, not the legacy Node store or a Runtime default.
It writes only its own lock/socket; no identity, peer/grant record, SSH config,
key or Runtime record is created/modified. Explicit enabling may create those
private application directories, but never chmod an existing unsafe directory.
Missing/unsafe helpers reject; stdio helper never creates the path. It has no
path override. Tests use only isolated temporary private directories/HOME, never
the operator's real `~/.khor`. Windows has no server/CLI entry in this slice.

`Admin` retains the existing Host's **same Gateway Arc** and lock; it never calls
`with_terminal` again. Ordinary Direct/Peer Relay and SSH therefore consult one
writer/view/epoch registry. A second Gateway remains locked out. The dedicated
Unix listener accepts only same-UID credentials, private directory/socket, live
owner lock and stable device/inode at connect. An old owner unlinks only its own
inode and explicitly unlocks its description; late close cannot remove or unlock
a successor. Eight pending local handoffs are bounded independently by the
shared eight actual carrier slots. No TCP listener or arbitrary forwarding target
is added. The fixed stdio helper only copies between stdin/stdout and this one
socket, with bounded Tokio buffers and maximum lease; either EOF cancels the
handoff. Either blocked adapter direction remains under its fixed lease.

Every operation retains the existing terminal grant checks, writer epoch and
request budget; early preamble shape/version/source/target/paired/session checks
precede endpoint admission. TLS still proves the final device, not the preamble.
Scope checks and the original deadline run before dispatch and protected Read
publication. The existing transport-completion watchdog is extended only to this
single-Session SSH inner connection; it cannot close a Direct/multiplexed or
outer Peer Relay connection. No operation is resent on child exit/cancellation.
The source obtains the shared slot **before spawning** and owns/reaps its OpenSSH child; its slot stays held until actual child
wait and endpoint/adapter retirement. Cancellation does not send Node End or
terminate a PTY/Task.

Independent source-only Host verification commands:

```
cargo test -p khor-host --features ssh-carrier --lib ssh_carrier
cargo test -p khor-host --features ssh-carrier --lib read_delivery
cargo clippy -p khor-host --features ssh-carrier --all-targets -- -D warnings
cargo clippy -p khor-host --features peer-relay,ssh-carrier --all-targets -- -D warnings
```

These include real private Unix socket and iroh TLS/terminal grant controls with
a synthetic existing-session fixture: shared original Direct writer, read-only
SSH view, cancellation preserving the original session/grant, wrong grant and
other authorized Session rejection, unpaired/bad version/path preamble rejection,
all eight carrier slots still available after early refusal, unsafe/stale socket,
inherited/late old owner and actual owned-child reaping. They do not claim a
real PTY or actual OpenSSH/sshd session; CLI and full binary tests follow.

OpenSSH option semantics follow the platform manual ([ssh_config(5)](https://man.openbsd.org/ssh_config)).
Configured user aliases/jumps/authentication remain the platform client's concern;
no credentials are read/exported by Khor. A configured RemoteCommand conflicting
with the fixed command must fail, not select another command. Unsupported client
options also fail without a shell/transport fallback.

### Host lifecycle red and bridge controls

The first Host commit deliberately leaves `Owned::arm` at the legacy manual-only
retirement behavior. The regression
`expired_lease_returns_shared_slot_even_while_view_handle_is_retained` must fail
its original eight-second gate from the actual lease expiry: the underlying link
ends, yet the node slot remains held by the idle view handle. The following green
will move retirement under one bounded owner task, without relying on a later
Read or dropping that handle. Other Host controls are intended green.

Dedicated stdio uses safe public Tokio Unix pipe Receiver/Sender or UnixStream
adapters, not deprecated AsyncFd constructors or unsafe registration. It rejects
terminals, ordinary files and TCP descriptors before changing any status flags.
Neither a blocking stdio worker nor a generic path/FD/command interface is added.
Binary Ready packets are flushed without requiring a newline. The owner-approved
bridge contract is **five continuous seconds with no actual positive write**;
partial successful writes update that timestamp, pending write/flush polls do
not. Flush shares the last write deadline. Earlier business/authority/lease
deadlines still win. Idle reads do not acquire this timer or generate probes.

Native socket backpressure tests witness successful kernel writes then hold the
receiver; stalled write and stalled flush both expire. A separate native slow
reader causes actual positive writes on two three-second intervals and completes
a copy spanning more than five seconds without being mistaken for no progress.
This tests the bridge, not a longer business Read budget or consumer Delivered.
Tests inspect only their own sockets/files/child and private temporary directory.

The owner green arms **one** retirement task after verified setup. It owns the
exact attachment/endpoint/child/slot and selects actual IO end, the original fixed
lease expiry, or its one cancellation channel. An idle view handle no longer
retains a retired slot. Duplicate arm cannot renew; late old close cannot release
a replacement's newly acquired slot. A watch notification only means unusable/
cancelling; the separate close acknowledgement is sent after actual child wait
and endpoint/adapter retirement. Cancellation of that acknowledgement does not
cancel the owner task. A delayed kernel child wait retains capacity until it
really completes, while the caller's original bounded close still reports failure.
The owner task is bounded by the existing eight admitted carriers, adds no probe
and never ends the Node/PTY. Source and target both check the original setup
deadline again before accepting a late TLS completion.

## Explicit CLI product entry (pipe/Unix-stream JSON)

Build `khor-peer` with `ssh-carrier`. The feature shares the adapter and does not
enable Peer Relay. On the **remote device itself**, the operator starts its
already-installed, already-configured existing terminal Host with explicit
`--allow-ssh-carrier`:

```
khor-peer --allow-ssh-carrier serve-terminal EXISTING_PEER_DATA BIND EXISTING_PRIVATE_RUNTIME
```

For an already enabled Peer Relay Host, the same flag may be added to its
`serve-terminal-relay` command; this requires both features. Neither flag enables
the other service. It creates only the private application IPC described above,
using the very same Gateway. Missing identity/unsafe Runtime/another Gateway or
local IPC owner fails without initializing identity, replacing a service or
modifying existing permissions. No helper installs/downloads/configures software.

The source's explicit command is:

```
khor-peer terminal-ssh EXISTING_SOURCE_DATA SSH_ALIAS TARGET_ID SESSION GENERATION ATTACHMENT read
```

Mode can be `read`, `write` or explicit `resume`, with the original ownership
rules. The target's fixed installed `khor-peer ssh-carrier-stdio` must already be
available on its noninteractive SSH PATH. That fixed command accepts **no DATA,
RUNTIME, path, mode, environment, extra argument or option**. It only connects to
the already-enabled private local IPC. Host key/authentication failure, missing
binary, disabled service, wrong device or grant fails without another route,
install, host configuration edit, pairing or retry.

This new JSON controller requires pipe/Unix-stream stdin **and** stdout. TTY,
ordinary file and TCP stdio are rejected before opening the source data or
starting SSH; use a pipe consumer or the typed `terminal_over_ssh` Rust API for
real application integration. It is not an interactive SSH shell. Existing
`terminal` and `terminal-via` TTY/default behavior is unchanged. Setup, Attach and
its publication share one original five-second deadline. Each command charges
its full line admission before parsing; output is bounded to 256 KiB, and a
partial/late frame is not a received result. No next command runs after failed
publication. The external consumer must still time from **before enqueue**:
kernel/earlier-command queueing and CPU stop cannot be hidden by internal timing.

Actions/positive or negative remote Reply remain the existing terminal schema.
`--local-read-outcome-v1` is an explicit optional comparison for safe Read only,
using the existing 50ms reserve and distinct local unknown result; it does not
change Input/Receipt, claim Delivered or turn the legacy five-second line green.
Source cancellation/lease loss wakes without a blocking stdin thread and awaits
its original owned close; Node/PTY and other connections remain alive.

Run these source/feature/role controls independently:

```
cargo test -p khor-cli --features ssh-carrier --bin khor-peer
cargo test -p khor-cli --features peer-relay,ssh-carrier --bin khor-peer
cargo clippy -p khor-cli --features ssh-carrier --all-targets -- -D warnings
cargo clippy -p khor-cli --features peer-relay,ssh-carrier --all-targets -- -D warnings
```

Tests run only on isolated private directories/owned descriptors. Existing or
extra-argument fixed-service roles are rejected before any data-path dispatch;
malformed/extra SSH JSON roles do not start a process. Common cancel-safe line
reading is reused with a generic owned reader; the old constructor remains the
same Tokio stdin path. Partial lines survive renewal cancellation without being
replayed. These checks do not substitute for the real SSH/PTY end-to-end fixture.

## OpenSSH 8.2 compatibility without a fallback attempt

OpenSSH's [8.7 release notes](https://www.openssh.com/txt/release-8.7) introduced
ForkAfterAuthentication, StdinNull and SessionType together as config counterparts
of -f, -n and -N/-s. Ubuntu 20.04's 8.2 rejects those keywords; it cannot enable
them from config, and this fixed client never passes the corresponding CLI flags.
The one command therefore begins with the **exact** IgnoreUnknown list of those
three names while retaining their forced no/no/default values for clients that
recognize them. There is no wildcard, capability retry, connection retry, version
probe, algorithm override or weaker authentication/host-key mode. Unknown
security options remain errors. All other guards remain mandatory. The owner
independently checked isolated 8.2 -GT positive/negative controls; actual SSH
session evidence is separate from the not_ssh component test.

No destination alias, service command, SSH stderr, key/config body or argv is
exported by product diagnostics or the QA public summary. OpenSSH receives the
necessary fixed command locally; Khor never logs its actual invocation.

## Real fixed-service component (not SSH)

The opt-in [single-command fixture](../../tests/ssh-carrier/README.md) uses matching
Node, Host executor, Peer CLI and Host library-test artifacts. It launches the
actual fixed stdio helper against the already-running isolated target Gateway,
then exercises real authenticated TLS, PTY Input/Receipt/Read, writer exclusion,
held-read cancellation, revocation, another native session and actual slot
retirement. Source tests add no release API or alternate product command. All
children use a new private HOME; final once-only checks run after process stop.
This is explicitly `fixed_service_stdio_not_ssh`: no OpenSSH/sshd, host-key or
remote account claim. The actual SSH phase must separately use the unchanged
platform client and installed fixed command in an owner-prepared environment.
