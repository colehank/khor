# Repeatable owned Runtime soak

Source baseline: `cd3d71162`. This additive QA driver changes no business code,
CI, transport/authorization budgets or old acceptance gate. No existing soak
entry was present under tests; historical soak18 evidence remains separate.
`soak.py` reuses verify.Lab, wire, write_receipt.submit_once, resources.metrics
and FixtureCleanup. Only its fresh private root, explicit supplied binaries and
owned process IDs are accessed. Node/Host/Shell receive a fixture-local HOME and
TMPDIR plus fixed PATH/LANG; user startup/preload variables are not inherited.
It never scans other processes or user stores.

## Authorized Linux host commands

Freeze a same-source release `khor-node` and `khor-session-host` using the normal
build-host setup. Build outside the run interval. Select an absent private root
on the storage being tested. The script does not provision a machine, build or
change network settings.

```sh
python3 -BS tests/runtime/soak.py \
  --node "$QA_BINS/khor-node" --host "$QA_BINS/khor-session-host" \
  --root "$NEW_EVIDENCE/soak54-smoke" --duration-seconds 600 --pressure exclusive
```

```sh
python3 -BS tests/runtime/soak.py \
  --node "$QA_BINS/khor-node" --host "$QA_BINS/khor-session-host" \
  --root "$NEW_EVIDENCE/soak54-long" --duration-seconds 10800 --pressure exclusive
```

Use a different fresh root and `--pressure external-load` for intentional
pressure comparison. The driver does not create load, kill other builds or
prove exclusivity. It records the declared condition, load averages and CPU
count; leave `unspecified` if unverified. Do not compare NFS and local storage
as equivalent or erase a pressured failure after an exclusive pass.

Requested duration covers active/interleaved-idle work and a full final
60-second idle; a final admitted cycle may overrun the scheduling boundary. Setup includes 10 seconds cold idle; post-End idle is 15 seconds, then
existing bounded cleanup. The smoke therefore takes slightly more than ten
minutes. No native execution was performed on MacLab. Use the lab supervisor
to retain evidence after hard kill; SIGINT/TERM enter owned cleanup. A hard
kill cannot execute finally: preserve the root and use existing FixtureCleanup
ownership/recovery procedures, never PID searching or a replacement run there.

## Work and actual checks

- One real /bin/sh PTY. Controlled sequential inputs append exactly one
  `sequence original-shell-pid` line and print a sequence/PID marker. The file
  must match 1..N in order, without duplicate, missing or replacement-PID rows.
- One ordinary Input attempt per sequence. A naturally unconfirmed result uses
  only Receipt for that original request; no input is resubmitted. No response
  is deliberately discarded. Timeout fails and stops new workload, as does a
  resource sampling failure. The original records remain available for review.
- Confirmation uses existing submit_once's eight-second budget; actual effect
  must fit that same original deadline. Output uses existing until_text's
  eight-second allowance and wire's unchanged four-second per-I/O cap. Each
  cycle reads at least eight times, validates contiguous cursors/no gap and
  requires its actual marker. No budget is raised or retry added.
- Default input spacing is four seconds after a completed cycle, without
  catch-up bursts. Optional spacing 1..4 seconds changes load, not deadlines.
  Every 30 inputs inserts 15 seconds idle. Every 60 normally terminates only the owned Node,
  restarts it and checks original Session/Host/Shell/generation, latest original
  receipt and exactly one session record. No replacement Shell or command.
- Final idle retains the actual Host/Shell for resource observation. End must
  publish its final record and both original processes must exit. Post-End Node
  idle precedes FixtureCleanup's independent single registered create/end
  verification. Success is published only after confirmed cleanup.

This covers ordinary local Runtime sessions/PTYs and Node lifecycle. It does
not create domain Task records or claim complete Task/approval compatibility,
whole-package installation, mobile or GUI acceptance. Those existing gates
remain separate; do not silently replace historical soak18 results with this
new schedule.

## Optional existing-version compatibility

Add `--alternate-node "$BASE_BINS/khor-node"` to either command. The alternate
must be a real, different-hash Node build. Scheduled normal restarts alternate
primary and alternate. If needed, a final normal restart returns to primary.
Every restart checks the exact original session and latest receipt digest.
`node_version_sequence` records the actual transitions; `node_version_round_trip`
only becomes true when both Node versions actually ran and returned to primary.
The original supplied Host/Shell stay alive: this measures Node-to-existing-Host
compatibility, not replacing an active Host or an installed whole package.
Run a separate fresh smoke with the other version as primary **and its matching
Host**, and the first Node as alternate, to cover the other original Host build.
Keep source/build identities for both supplied directories.

Domain Task and approval data rollback already has an independent driver:
`tests/tasks/rollback.py --first BASE_BINS --second CURRENT_BINS --root NEW_ROOT
--scenario all`. It requires the corresponding complete five-binary sets and
must not be inferred from this Node/PTY run. No new duplicate Task harness is
introduced here.

## Evidence and resource interpretation

Private files: summary.json with binary hashes/sizes and driver/helper hashes; original-session.json;
operations.jsonl with failed sequence/type; restarts.jsonl with old/new Node
PID and receipt/history checks; resources.jsonl; Runtime and cleanup records.
No command text, credentials, body or IDs are printed to stdout, only fixed
counts and failure stages. Keep the root private.

Every five seconds by default (configurable 1..5), sample only current owned
Node/Host/Shell IDs with process-start guards: PSS/RSS, CPU ticks, threads, FDs,
active-thread context switches and /proc I/O. Node replacement holds sampling
ownership lock; PID epochs are never merged. Sample timestamps expose gaps.
Each idle window is separate. Per-phase/role/PID/window summaries supply
first/last/min/max, PSS regression slope,
counter deltas and sample counts. Idle phases require multiple samples; a
single point never supplies a slope or idle proof. Missing samples fail
completeness instead of disappearing. Active-thread context-switch totals may
decrease as workers retire; net differences are not physical wakeups. /proc
I/O is not network traffic or power consumption.

There is no new numeric memory/CPU trend budget. budgets.md distinguishes
workloads and sets no universal P1 long-soak threshold. `passed` means workload,
effects, identity, recovery, sample completeness and cleanup assertions passed.
Separate `resource_budget_verdict=measurement_only_no_new_threshold` always
remains: compare cold/active/final-idle/post-End trends with a suitable existing
same-platform baseline before claiming resource return-to-budget. No fixed low
sample, negative slope or averaged counter is called a resource-budget pass.

## Source-only controls

```sh
python3 -BS tests/runtime/soak_test.py
python3 -BS tests/runtime/soak.py --help
```

Controls cover exact effects, original PID, epoch/phase separation, single-point
limits, natural-pending receipt-only reconciliation, normal restart scope,
reused-PID refusal and
non-replay after transport timeout. They start no native process or sampler
thread. Turing smoke and multi-hour runs remain required; preserve failed and
partial roots, fixture source commit and binary hashes alongside passing runs.
