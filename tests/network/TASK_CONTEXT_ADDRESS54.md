# Original Task Context beside the address-change PTY

This is application QA only, based on `cd3d71162`. The nine existing
`tbusiness50` cases at `6312e6dda` already cover the original Node, Host, Shell,
receipt, single input effect, address-change Read and positive-case withdrawal.
Their runner, forwarder and contract are unchanged between those two commits.
The retained nine-case evidence reports nine passes; it does not satisfy or
replace G1's independent `original_health_window` condition.

`task_address_change.py` reuses that namespace controller and runner. The
optional hook starts the existing `khor-task serve` with the same original
provider identity and Runtime, rather than the terminal-only service. It uses
ordinary paired creator and read-only observer identities. Public Task commands
submit exactly one synthetic Task and bind revision 1 to the already created
original Shell/session generation. There is no Run, manufactured result,
additional terminal Input or replacement session. The observed Task is honestly
reported as a bound draft without a Run; this is not execution-progress proof.

The original persistent PTY client still performs the address change and its
original five-second Read. A separate Task observer calls the same provider by
its original direct address, before and after that operation. **Those Task
requests do not traverse the changed PTY carrier.** Their results are recorded
under `task_context`, separately from the original migration evidence. This is
not a phone, physical roaming, Relay, or Task-over-migrated-carrier test.
In particular, a reachable independent Task observer does not turn the
blackholed original PTY into a successful Read.

The observer pins the provider, Task Store generation, TaskRef, revision,
original progress, session and generation in memory. It then requires:

- Original Context and an explicitly read-only original Session binding; a
  write-binding request must receive `denied`. The existing Session API is
  creator-scoped: these binding requests use the original creator, downgraded
  to terminal read after binding; the independent reader observes Context.
- Revoking only these two QA actors’ terminal grants keeps original Task progress
  visible, removes the Context session, and explicitly denies the old binding.
- Restoring both terminal read grants makes precisely that original binding visible again.
- Revoking Task progress explicitly denies Context and Session while terminal
  read remains granted. Pairing is checked with confirmed Info. The creator is
  also denied; owner-only local management verifies unchanged original progress
  and the original Store, without restoring the reader's Task permission.
- Original Node, Host record, receipt and single effect remain intact, followed
  by the original runner's withdrawal and owned-process cleanup checks.

Only a real `denied` Task reply for the pinned resource counts as denial.
Unknown, timeout, rejected/unsupported replies and successful empty values fail.
Every observer command runs once within five seconds, including response decode;
these independent calls occur outside the original fault-to-Read time window.
A maximum of 64 private action files and fixed operation summaries is allowed.
The new summary contains no identity, address, path, terminal text or Task body;
private action files contain only this run's synthetic inputs and references.
Existing original evidence files retain their existing contract.

## Pure controls and independent Linux run

On the source-only machine:

```sh
python3 -BS tests/network/task_context_observer_test.py
python3 -BS tests/network/task_address_change.py --help
```

On the separately authorized ordinary-user Linux runner, build/reuse matching
normal binaries; no B1 or other experimental feature is required:

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --offline --locked -p khor-cli -p khor-node -p khor-session-host --features khor-cli/tasks
```

Use the existing reviewed `udp_gate.so`, and an absent private root under the
runner's approved home directory. Set `BINS` and `GATE` to the frozen matching
binaries and reviewed gate, and keep `TMPDIR` under `$HOME/khor-netlab`. Never
use `/tmp`, `/dev/shm`, root, or an existing user's session. The original Linux
user/network namespace prerequisites from [ADDRESS_CHANGE.md](ADDRESS_CHANGE.md)
and its isolated-prefix prerequisites still apply.

```sh
python3 -BS tests/network/task_address_change.py \
  --peer "$BINS/khor-peer" --task "$BINS/khor-task" \
  --node "$BINS/khor-node" --host "$BINS/khor-session-host" --gate "$GATE" \
  --change ipv4-address --case rebind \
  --root "$HOME/khor-netlab/task-net54/ipv4-rebind"
```

Run the same command for each combination of changes `ipv4-address`,
`ipv6-identifier`, `ipv6-prefix` and cases `stable`, `rebind`, `blackhole`, each
with a new root. Preserve each original failure and exit status; do not retry
inputs or interpret an observer pass as an original Read pass. `result.json`
adds `task_context` and `task_context_original_owner_intact`. Acceptance requires
both original `passed`/cleanup assertions and every Task proof, not either one.
This source-only increment has not itself been executed against product
binaries; independent Linux evidence is required.

## Independent Linux acceptance record (2026-12-31)

The coordinator ran the frozen `802251e86` driver and matching normal artifacts.
Private evidence labels below are relative to its `resume-1557` evidence root;
no raw identities, action files, paths or terminal contents are copied here.
`driver.sha` matches all five checked-in driver/forwarder files. The recorded
binary/gate manifest is identical across the following runs and `taskbuild55`;
the SHA-256 of that `bins.sha` manifest is
`4b23617f3fd64c5f512257d6b629081adca4e3cb7e150d448abfe20abed26934`.
The recorded normal build and eight pure controls both exited zero.

| Evidence | Actual result retained |
| --- | --- |
| `troll55/wp43/context55a` plus `context55b` | First batch, split as one case plus eight: **8/9**. The single IPv4 rebind in `a` passed. In `b`, IPv6 identifier stable failed in setup: `bind_session` observation took 5015.956 ms and was rejected by the original five-second bound. It submitted zero terminal inputs; cleanup errors were empty. The failure is retained, not converted into migration evidence. |
| `tcontext55c/wp43/context55c` | Subsequent complete **9/9**, each case status zero, original owner/receipt and Task observer assertions true, cleanup errors empty. This does not erase the earlier preparation failure. |

The six stable/rebind cases returned the original primary-connection business
Read in 22.697–112.502 ms and retained the original Node/Host/Shell/receipt and
single successful input effect. Their separate post-withdrawal input attempts
were denied. All three blackholes passed the **expected negative** contract:
no business reply within the unchanged five-second Read window (recorded end
observation 5003.699–5004.892 ms), rather than a recovered or successful Read.

Every case in the complete run also passed 18 independent Task observations:
one original Task submission/binding, no Run or terminal input by that observer,
read-only Context, original binding denial after terminal withdrawal, and
Context/binding denial after Task progress withdrawal despite live terminal
read permission. Owner-only management confirmed the original progress/store.
This is a bound draft's progress and authorization proof, not Run execution.
The Task observer still calls the original authority directly; its successful
queries do **not** traverse or repair the changed/blackholed PTY carrier.

This records real synthetic Linux application processes in an owned isolated
namespace. It is not a physical iPhone, NIC/Wi-Fi transition, public-Relay or
phone UI acceptance, and does not satisfy G1's separate return criterion.
No source, deadline, test condition or frozen artifact was changed for this
record; only the coordinator's existing local evidence was read.
