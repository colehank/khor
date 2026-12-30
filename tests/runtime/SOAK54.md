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

## Independent Turing release smoke (2026-12-31)

The coordinator's private `resume-1557/tsoak55/roll39/smoke55` evidence records
status zero and `passed=true` for the requested 600-second smoke. All five
fixture/helper hashes match this `3125487bd` source. Supplied primary/alternate
Node and original Host hashes match `frozen.sha`/`base.sha`. No test, artifact,
threshold or runtime behavior was changed while adding this record.

There were 115 Input attempts, 115 confirmations/ordered single effects and
920/920 successful Reads, three interleaved idle windows and two normal Node
restarts: primary → alternate → primary. Both restarts retained the original
Session, Host/Shell and receipt; no replacement Shell was created. Original
Host/Shell exit and registered/confirmed/ended counts of 1/1/1 were verified;
cleanup and sampling failures were empty. The recorded elapsed 616.702 seconds
starts after Create and includes post-End idle, excluding cold setup and final
cleanup. Confirmed-effect latency was p50 190.952 ms, p95 646.144 ms, maximum
1711.954 ms under the existing eight-second Input/effect contract; this is not
phone keystroke/UI latency or a new five-second network acceptance result.

### Direct resource observations

There are 364 owned-process samples and 26 separate phase/role/epoch/window
summaries. Values below are KiB, with first → last PSS/RSS. Sample spans do not
claim continuous observation of each full scheduled idle interval.

| Window / role | Samples / sampled span | PSS first → last | RSS first → last | Max threads / FDs | CPU ticks / context-switch net delta |
| --- | --- | --- | --- | --- | --- |
| Cold idle / primary Node, first process | 3 / 10.080 s | 1489 → 1514 | 3176 → 3328 | 3 / 9 | 0 / 3 |
| Final idle / returned primary Node, new process | 12 / 55.245 s | 1560 → 1560 | 3304 → 3304 | 2 / 8 | 0 / 0 |
| Final idle / original Host | 12 / 55.245 s | 3004 → 3004 | 4752 → 4752 | 4 / 8 | 0 / 0 |
| Final idle / original Shell | 12 / 55.245 s | 183 → 183 | 1656 → 1656 | 1 / 4 | 0 / 0 |
| Post-End / same returned Node | 4 / 12.086 s | 1582 → 1582 | 3324 → 3324 | 2 / 8 | 0 / 0 |

Final-idle and post-End rows have zero deltas for every recorded `/proc/io`
counter. Cold idle instead has one write syscall/eight written characters;
it must not be described as entirely I/O-free. Same-process comparison permits
the returned Node's final-idle to post-End endpoints (PSS +22 KiB, RSS +20 KiB),
and the original Host's first-active to final-idle PSS (2886 → 3004 KiB).
It does **not** permit interpreting the three different Node processes as one
shrinking or growing memory series. Across sampled activity, maximum Node /
Host / Shell PSS was 1783 / 3004 / 183 KiB; sampled maxima are not exact peaks.
Shell PSS varied with shared-page accounting; endpoint equality is not a leak
or long-term stability proof.

`pressure=unspecified`: no dedicated/exclusive-host claim. Load averages changed
from 57.66/76.23/62.07 to 24.61/35.03/46.88 on 128 reported CPUs. These existing
samples are directly comparable within matching role/process epochs and idle
windows. Historical P1 tmpfs release results in
[runtime-validation](../../docs/architecture/runtime-validation.md) remain a
separate workload/storage/build reference, not an interchangeable baseline for
this run. Preserve normal same-platform/build/storage/load controls before
making a regression or resource-budget verdict. Context switches are not
physical wakeups; `/proc/io` is not NFS RPC count, network traffic or energy.

The result remains `resource_budget_verdict=measurement_only_no_new_threshold`.
This is a ten-minute local Runtime/PTY smoke with one original Host and a Node
version round trip, not whole-package rollback, domain Task/approval, iPhone or
GUI acceptance. The three-hour run has only started and supplies no completed
long-duration conclusion here. **QA.1 remains pending**; no new resource budget
or additional use case is introduced by this documentation.
