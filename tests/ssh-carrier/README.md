# Explicit SSH carrier component acceptance

`component.py` defaults to a real fixed-service/TLS/PTY **not_ssh** component
proof. In this mode it never invokes SSH, edits configuration, installs a service, or substitutes a
command in the production OpenSSH path. A real SSH client/server, host-key
checking, account authentication and remote fixed-service lookup require the
separate explicit owner-run private SSH mode below. Successful component output cannot prove those properties.

Use matching artifacts from the candidate revision, built on the independent
acceptance machine. MacLab remains source-only. Required roles:

- `--peer`: the `khor-peer` CLI built with `ssh-carrier` (independent of Peer Relay).
- `--node`, `--host`: the real `khor-node`/`khor-session-host` executor binaries.
- `--driver`: the **khor-host library test executable** from
  `cargo test -p khor-host --features ssh-carrier --lib --no-run`; not the Host
  executor binary. The exact ignored component test must be present.

For example, after the owner's existing build produces these four paths:

```sh
python3 tests/ssh-carrier/component.py \
  --peer "$QA_BIN/khor-peer" --node "$QA_BIN/khor-node" \
  --host "$QA_BIN/khor-session-host" --driver "$QA_HOST_TEST" \
  --root "$HOME/netlab/s30"
```

The root must not exist. Use a short path: the complete Unix socket pathname
must be less than 104 bytes on both Unix platforms. This command creates only
that private root (umask 077), sets a private HOME for **every** child, removes
shell startup environment hooks, and never touches `~/.khor` or `~/.ssh`. It holds
stdin open for the Node/server. All sessions, endpoints and children are owned
by this invocation. It ends only remembered synthetic sessions, stops its owned
processes and retains the private root as evidence. No extra account is needed.
The driver launches only the same supplied `khor-peer ssh-carrier-stdio` helper,
through the production owned-child and authenticated carrier setup functions.

The component starts the real Node and two real PTYs. The actual target process
owns **one** Gateway: a direct native connection and independent fixed-stdio
carriers share it. It checks original session/generation,
competing-writer exclusion, readonly Input refusal, exactly one actual Input,
original-number Receipt only, and the actual `X` side effect within eight seconds.
The typed RuntimeGate forwards every request to the real Node. For cancellation,
it holds the original Read reply only after the real backend replied. Within the
unchanged 1.8-second barrier, the source cancels that read and resumes the native
writer on the **same local connection instance**, before releasing the barrier.
A second session on that connection survives cancellation and grant revocation.
A new SSH Read after actual revocation must refuse or terminate; it cannot return
protected output. This does not claim a remote rejection when only EOF/error was
observed. Both carrier slot pools must actually be zero within each original
8-second close/cancel gate; notification alone is insufficient. Node/PTY lifetime
is independent of carrier cancellation.

`summary.json` and stdout contain fixed fields, counts and monotonic elapsed
milliseconds; no identities, destination alias, service argv or SSH stderr.
`component-plan.json`, `driver.stdout` and bounded child stderr are private local
raw evidence and must not be published unredacted. No process payload is read
outside the owned children. Actual Input count and `effects == X` are checked
again **after** all children stop and the typed gate quiesces. Missing evidence,
late resource release, trace overflow, a barrier failure or any cleanup failure
makes the command exit nonzero. The 70-second fixture watchdog is only a hang
safety bound; it cannot extend the five-second action/setup deadlines, the
1.8-second barrier, or either eight-second resource gate.

Lightweight, product-free verdict negative controls:

```sh
python3 tests/ssh-carrier/test_component.py
```

For independent lint/feature validation, build the SSH-only and combined
`peer-relay,ssh-carrier,tasks` configurations as documented in
`docs/architecture/ssh-carrier.md`. This fixture is Unix-only. Windows and actual
OpenSSH transport evidence are intentionally unverified by the default mode.

## Explicit preprovisioned private OpenSSH mode

The default command above remains an independent **not_ssh** test. The private
plan projects only id/generation from the public Create reply; it never requires
an internal Session Endpoint, cookie or other credential. The additional
mode is only for the owner's already-isolated, wholly synthetic environment
(e.g. bwrap with loopback only). It neither creates that isolation nor attests it.
The owner supplies a private current-user HOME, OpenSSH client, existing
synthetic authentication/host-key files, and an SSH service accepting **only** the
unchanged fixed command. No real user/account files may be mounted into it. In the reviewed bwrap
layout, synthetic `/etc/passwd` gives the QA account home `/work/home`, HOME is
`/work/home`, and only the private `/work`, read-only system programs and loopback
are exposed; user and system SSH configuration are synthetic.

Run **inside that environment**, with existing private `QAHOME`:

```sh
HOME="$QAHOME" python3 tests/ssh-carrier/component.py \
  --private-ssh --qa-home "$QAHOME" \
  --peer "$QA_BIN/khor-peer" --node "$QA_BIN/khor-node" \
  --host "$QA_BIN/khor-session-host" --driver "$QA_HOST_TEST" \
  --root "$QAHOME/s31"
```

There is no hostname/alias/port/command option. The separate ignored Rust entry
`peer::ssh_carrier::component::real_private_openssh_pty_component` invokes the
**production** `PeerHost::terminal_over_ssh` with the literal `owned-test` alias,
then reuses the same real Input/Receipt/Read/cancel/revoke/resource checks. It does
not spawn a substitute command or reimplement the OpenSSH arguments. The client
is the production fixed `/usr/bin/ssh`. Missing service, auth failure, host-key
failure or absent alias is a real failure; there is no probing, downgrade,
alternate destination or retry. Each carrier requested by the existing scenario
is one explicit attempt, not a retry of an uncertain write.

Provisioning contract for the reviewer (the fixture does none of this setup):

- The sandbox's current account **passwd home must physically equal QAHOME**;
  HOME alone is insufficient because OpenSSH uses account home for its default
  config/identity paths. The fixture checks that mapping with `pwd.getpwuid`,
  plus current HOME and private-directory metadata, before starting a process.
  The synthetic client's private SSH config in `QAHOME/.ssh` defines only the
  fixed alias and the loopback endpoint/authentication/known-hosts files needed
  for this environment. Authentication material and host keys stay isolated;
  the Python/Rust fixture never opens, copies or prints them. OpenSSH applies all
  production mandatory options, including strict host-key checking.
- The server exposes the matching candidate `khor-peer` in its existing fixed
  service lookup, accepting only `khor-peer ssh-carrier-stdio`; no other shell,
  command, forwarding, installer or user path selection is permitted. It must
  provide the fixed helper the **same absolute QAHOME and current user** as the
  target Gateway. The fixture passes HOME to the Gateway and source driver; it
  cannot propagate a client environment through SSH or alter the server HOME.
- The fixture starts the already-authorized target Gateway from its fresh run
  root. Its fixed local IPC is `QAHOME/.khor/rebuild/ssh-carrier/carrier.sock`.
  The fixed remote service connects only there, never to another registry or a
  caller-selected DATA/Runtime path. An existing incompatible owner/path fails.
  The fixture's DATA, Runtime and PTYs remain in the new `QAHOME/s31` root.

`--qa-home` must already equal the wrapper's current HOME, be a real (non-symlink)
current-user directory with no group/other access, and contain the new run root.
Only directory metadata is checked; credentials/config contents are not read.
The complete socket path must still be shorter than 104 bytes. The server-side
HOME/service PATH checks are explicit reviewer responsibilities, not claims of
the script. The fixture never starts an SSH server/listener or changes system,
SSH or real application configuration.

Successful output is separately marked `transport: private_openssh`,
`production_ssh_path: true` in the component evidence, and
`actual_ssh_verified: true` only after all checks and cleanup pass. These fields
prove the exercised synthetic SSH path, not arbitrary hosts or host isolation.
No alias, service command, SSH stderr or credentials are emitted in the public
result. The original default `fixed_service_stdio_not_ssh` remains false for
actual SSH verification and rejects a private-SSH plan at its Rust test entry.

Real SSH refusal controls use a **separately owner-provisioned isolated
namespace**, still with the same fixed alias, candidate artifacts and fresh run
root: e.g. mismatched synthetic pinned host key, unauthorized synthetic SSH key,
or disabled fixed service. The unchanged command must exit nonzero, retain its
private failure logs, dispatch zero Input and create no side effect. Do not run
these by editing an active environment or by adding a fallback/alternate alias.
Such refusals are independent negative evidence, never a pass of the business
positive scenario. Existing Khor readonly/grant/cancel controls then run after a
successful authenticated SSH setup, in the same full component scenario.

Receipt reconciliation sends the original Input exactly once and queries only
request `1`, at offsets 20ms, 1s, 2s, 3s, 4s, 5s, 6s and 7s from Input admission
in the driver. Queries share the original absolute eight-second gate; late
queries consume remaining time, never extend it. Eight unknown results remain a
failure at the original gate. Fixed receipt observations preserve the first
Input reply (`query=0`) and subsequent results (`query=1..8`), with only
refused/delivered/unknown/other and monotonic cumulative milliseconds. These
appear in private driver logs and the public `receipt_observations`, including
failed runs. Adjacent elapsed differences show each wait/request segment.

Input uses the real write-granted alpha session, writer Attach and WriteReady,
request `1`, then matching Receipt only. The one synthetic shell command writes
`X` to relative `effects`; both PTYs were created with cwd equal to the private
run root, and checks read exactly `root/effects`. No confirmation is inferred
from file mtime, output echo, transport success or an unknown receipt. Persistent
unknown state after the full gate is retained as a substantive red for further
diagnosis; the fixture does not rewrite receipts or reissue input.
