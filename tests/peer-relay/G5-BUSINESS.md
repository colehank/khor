# G5 actual second-leg Relay business matrix

Source-only preparation; product results are not claimed. Builds must include
`peer-relay` (and therefore p2p), using the **same binary set** for all cases.
No SSH, screen, remote host, network namespace, root or new dependency is used.
On the authorized Linux test machine, run one command with a new private root:

```
python3 -B tests/peer-relay/g5_business.py \
  --peer /absolute/bin/khor-peer --node /absolute/bin/khor-node \
  --host /absolute/bin/khor-session-host --relay /absolute/bin/private-relay \
  --root /absolute/NEW-PRIVATE-ROOT
```

Default is all nine cases (six topology/fault cases and three owner/permission
red controls), one fresh owned A/M/B topology and native PTY per case.
`--case CASE` selects one. Root must not exist. Stdout is one scalar/category JSON
summary, never terminal bytes, grants, tokens or identities. Bounded private
child stderr (128 KiB each, at most six launched service/client children including
the exited stale-hint precursor) and result.json are retained including failures.
Replies are bounded to 256 KiB, resource observations to 32 transitions, one
forwarding carrier (two only during explicit owner replacement) and one Input
per applicable case. All essential services
must remain alive until close, and successful Attach must hold exactly one slot
in each pool before zero-at-close can count as release evidence.
The fixture holds stdin pipes, owns all shutdown signals, ends only its recorded
Session and checks Input count and the side effect again after process shutdown.
A failed cleanup or missing/overflowed trace makes the sample red. No product,
CI, dependency, permission, original business deadline or grant semantics change.

## Why this is the second leg

A has no Relay configuration and no alternate neighbor: its actual outer route
uses the one explicit M IP hint. B binds `relay` under `relay_only`, yielding no
IP addresses/sockets; Network's existing policy forbids a UDP alternate. M binds
an IP with the controlled Relay configured and uses target hint `relay` (or the
real retired B IP in the stale case). Only M and B have credentials/configuration
for this fresh private Relay. The normal source→middle→target carrier still runs
real inner QUIC/TLS to B and attaches the original PTY. The fixture checks all
four original Session identity fields in that authenticated Attach reply.

`RelayGate`'s optional observation callback sees only already parsed Relay V3
client single/batch datagrams (0x04/0x05) / server single/batch
datagrams (0x06/0x07) headers, per iroh-relay 1.7.0 `protos::common::FrameType`.
Each requires the complete key/ECN/(batch segment-size) header and nonempty data, before its existing fault decision.
It counts client out-to-M/out-to-B and server in-from-M/in-from-B. IDs are held
only for exact local comparison and never output; bodies are not stored. All
four counts must be positive and foreign peer packet count zero. The observer
is `None` by default; existing callers acquire no callback/log/file work.

Successful actual inner Read/Input plus B's no-IP policy and these M/B Relay
packet facts establish second-leg Relay use. Inner `peer_relay`/Custom labels
alone do **not** prove it, nor does the first-leg IP or a generic Relay counter.
This topology does not claim physical WAN diversity or all Relay implementations.

## Fixed cases and gates

- `relay-second-leg`: one explicit M, current Relay hint, original PTY writer,
  one Input, original-number Receipt only if needed, real Read and clean close.
- `stale-hint`: first start the actual B identity on IP, retain its real published
  hint, gracefully SIGTERM that service using its pre-Ready-installed handler,
  reserve that retired UDP port without any
  responder, restart the **same B identity and same PTY** Relay-only. M receives
  that genuine stale IP hint and must complete via its configured Relay. No fake
  cache success or replacement Session is accepted.
- `relay-recover`: pause one real original Node Read reply, blackhole only the
  Relay's M/B business data while retaining control Pongs; release the reply,
  require actual drops + two fresh Pongs, then restore. The same Read must finish
  by the original five-second gate, with exactly one target dispatch.
- `relay-unavailable`: same actual second-leg business blackhole, no restore
  within the original Read. Require structured refusal or CLI EOF by five
  seconds, not just a harness timeout; no alternate path, replay or new writer.
- `middle-freeze`: pause an actual Read, SIGSTOP only the owned M, confirm its stopped status with owned-child waitpid, release its
  Node reply, wait a fixed 500ms, SIGCONT M. The same Read must finish in five
  seconds and the original PTY/Input remain unchanged. This is process freeze,
  not a fake Relay label.
- `forward-disabled`: revoke the existing middle forwarding grant before use,
  then attempt its old exact grant. Require refusal under five seconds, zero
  target Node calls/Input/side effect and **zero second-leg Relay data packets**.
  A permitted source→M attempt is not counted as forwarding to B.

Attach/Read gates stay five seconds. Input confirmation retains the existing
QA eight-second original-ID receipt budget: Input is submitted exactly once.
Fault proof time consumes the original Read budget. Actual barrier admission
must occur within 500ms; RuntimeGate's existing 1.8s barrier is not extended.
Close plus all three actual slot pools must reach zero in **eight seconds from
close start**, including CLI exit time. Ordinary writer carriers do not receive
the short readonly-candidate lease. A stranded ordinary carrier or deadline
miss is a product red, never excused by restoring the Relay after the gate.
Cleanup may restore it only after recording that failed verdict. No slow result
is reclassified green. Original cold G2 and read-choice matrices remain separate.

Lightweight controls on the source machine:

```
python3 -B -m unittest discover -s tests/peer-relay -p '*_test.py'
```

The two new attribution controls reject missing/partial pairs, mismatched frame
direction/opcode and unexpected peers. They are not real product or topology
proof. The additional owner/permission controls below remain unexecuted on the source
machine and do not establish broad G5 closure.


The original g5tua run is retained: four cases stopped at missing incoming Relay
proof because the observer incorrectly used opcode 0x05 for server packets;
0x05 is actually a **client batch**. Stale-hint separately failed immediate
SIGINT retirement: its ctrl-C future need not have registered when Ready was
first received. SIGTERM already has a handler installed before Ready in the
product service; the fixture uses it without delay or a longer gate. These
fixture corrections do not convert the original runs into product passes.


## Owner / in-flight permission red controls

These are additional actual protocol cases, not changes to G1 quality sampling.
Run individually with the same command and a fresh root, adding one of:

```
--case inflight-terminal-revoke
--case inflight-forward-revoke
--case owner-late-close
```

Both `inflight-*-revoke` cases pause a real Node Read reply after Node has read
it, withdraw respectively the terminal grant or middle forwarding grant, then
release **that same reply**. They require denial/EOF within the original five
seconds, exactly one original Read dispatch and no second Input. A successful
old reply after withdrawal is a red, as is an unobserved admission, premature
1.8s fixture barrier timeout, replay or deadline miss. Administrative withdrawal
time consumes that five-second budget. No write is used to manufacture the race.

`owner-late-close` freezes the owned **old source process** while its actual Read
is in flight, confirms the stopped child, releases Node's existing reply and
establishes an explicit same-attachment/same-grant `resume` writer via a second
source controller. The actual old Node reply delivery is observed, and the new
Attach must retain the same four PTY identity fields. Two live source carrier
slots must really exist. The first race through new WriteReady consumes the
same five-second original decision window, not an extra cold-start allowance.
The fixture then closes old stdin and resumes that source only after the new
writer is ready. Old carrier retirement must return all pools to [1,1,1] within
eight seconds **from old close start**, including its process exit. The new owner
must still have WriteReady and the same next request, original-number Receipt 1
must still be delivered, and a fresh cursor-zero Read must be consistent.
Finally new owner close retains the separate original eight-second zero-slot
resource gate. Input was submitted once before the race and never replayed.

An old success that was legitimately sent before replacement can already be in
the stopped source's buffer. It is not called an authorization leak or reused
as a new owner's result. This control proves delayed old **source completion /
carrier retirement** does not dismantle the surviving new writer; it does not
claim precise injection of a particular encrypted QUIC STOP/CLOSE packet after
replacement or every network-order permutation. Failed phases and raw elapsed
milliseconds remain in result.json, including setup or new-owner-prerequisite
failure. The source-only unit controls cover withdrawal-before-release ordering,
zero reissue and rejection of an old successful reply; they do not impersonate
real network acceptance.

## G5tub/G5tuc failure/retirement observation (verdict unchanged)

The retained real `relay-unavailable` samples had actual four-way Relay frames,
3–6 drops, two fresh Pongs and exactly one Input effect, but no stdout Reply/EOF
by 5002/5005ms. G5tuc forwarding withdrawal also lacked Reply/EOF by 5004.8ms.
The CLI currently propagates `client.act` errors **after** awaiting carrier
retirement and endpoint close. `OwnedCarrier::close` has a separate bounded
retirement wait. Therefore absence of EOF alone does not say when the action
failed internally, nor whether slots are reclaimed; it cannot be excused as a
pass. The terminal withdrawal rejected in 1935.6ms and reclaimed slots in 515ms,
but RuntimeGate reported an error. That remains a separate fixture red; its
precise category/stage must be observed before attributing it to product trust.

Existing `KHOR_DIAG_TRACE=1` (already enabled by this private harness) now adds
bounded `terminal_via_lifecycle` events: action_started, action_reply or
**action_failed**, response_published, carrier_close_started/finished and
endpoint_close_started/finished. Only fixed operation/error enums and local
monotonic microseconds are logged, at most 64 events plus an incomplete marker.
No IDs, payload, request numbers, paths or credentials appear. Without that
existing flag the addition emits zero I/O. The production action result, error
type, stdout, exit status, writes, retries and all deadlines are unchanged.
`action_failed` is not a received remote Reply, a refusal or evidence that an
Input was not executed. Closing stages are not slot-reclamation certification.

The driver now arms a bounded stdout/EOF listener **before sending** each fault
or withdrawal Read. The original absolute five-second verdict is unchanged.
After a red it keeps only that existing listener active until eight seconds
from send (at most three seconds of extra **observation**, no request, cleanup
signal, Relay restoration or additional acceptance budget), then records the
late Reply/EOF/observer-timeout category, raw elapsed time and actual pre-harness
slot counts. A late observation cannot turn `passed` back on. The harness
cleanup start is recorded separately. Missing/invalid/saturated lifecycle data
is explicitly incomplete, never fabricated as zero or a client response.

Results also retain fixed RuntimeGate error classes, last Read's admitted /
Node-sent / Node-reply / client-reply stage times (missing stages null), actual
withdrawal duration and release time. The existing 1.8s barrier is unchanged;
withdrawal exceeding it remains a fixture failure, even if the product correctly
rejects the later result. No client directory or target is preemptively killed
to obtain EOF. Input and post-shutdown once-only checks remain unchanged.

Build and run the same three red cases with the new matching binaries, retaining
all raw results. On the authorized build machine also run:

```
cargo test -p khor-cli --features peer-relay --bin khor-peer action_boundary
cargo clippy -p khor-cli --features peer-relay --bin khor-peer -- -D warnings
```

The two Rust tests call the production action-observation wrapper and preserve
both a real Tokio timeout type and an unrelated original error. Python controls
verify early listener arming, immutable failed-deadline verdict despite later
output, EOF versus Reply, lifecycle schema/privacy and withdrawal ordering.
MacLab only ran Python/static checks. No product fix or new error/publication
shape is claimed by this diagnostic increment. The next correction must keep
actual errors/exit semantics distinct from remote Reply and preserve retirement
ownership while making the true failure visible without waiting on cleanup.

### Independent g5td27 terminal-revoke prerequisite failure

Retain the original red: actual admin call 1872.606ms, original Read release
1919.267ms, RuntimeGate `BarrierTimeout`; held Node reply had arrived in 2.175ms
and was never delivered by RuntimeGate. A false response was observed at
1864.909ms, **before the admin call returned**. Since the original 1.8s barrier
had already expired, that false response might reflect the fixture EOF rather
than the intended post-withdrawal response recheck. It proves neither an
authorization bug nor a successful in-flight revocation test. Slot recovery at
669ms and exactly one Input are separate valid observations.

RuntimeGate now exposes only its original first-hit arm/deadline timestamps;
its waiting budget and behavior stay unchanged. The permission case requires
withdrawal complete and explicit release **before that exact deadline**. Missing
or expired timing fails at `fixture-revocation-before-original-barrier-expiry`,
without claiming `inflight_permission_rejected`. The late response observation
and original failure remain retained. Negative controls include the observed
1.8726/1.919267s and exact 1.8s boundary; no sleep, warm-up, deadline or permission
change makes this red green. The available evidence does not locate whether
admin time was NFS loading, startup, locking or grant persistence.

### Actual carrier EOF propagation, Read only

Red `71b0fee80`, implementation follows independently. `Attachment::closed`
waits for its **existing actual IO-retirement acknowledgement**, with no timer,
directory test, synthetic Reply or new network work. It does not detach; a
cancelled wait preserves the live owner. A cached acknowledgement lets later
close retain the original result without polling a completed oneshot twice.
Its serial guard still prevents an old handle/close detaching a replacement.
The node-wide slot remains owned until existing endpoint retirement finishes.

`RelayedTerminal::read` races the original client Read against that exact
attachment acknowledgement. A fully validated ready result retains priority;
an actual closed carrier produces a transport error promptly rather than
waiting for inner QUIC idle/request timeout. Existing Read errors/deadline
remain unchanged if they arrive first. Only the actual terminal-via Read call
uses this entry; Input/Receipt/WriteReady/renewal still use their existing API.
There is no application reply, unknown-write replay, new permission or shorter
healthy-read deadline. A blackhole without actual EOF still reaches the same
five-second error; the separate CLI failure-publication/cleanup ordering is not
claimed solved by this change.

On the build machine:

```
cargo test -p khor-network --features peer-relay --lib observing_real_carrier_end
cargo test -p khor-host --features peer-relay --lib read_end_tests
cargo clippy -p khor-network --features peer-relay --all-targets -- -D warnings
cargo clippy -p khor-host --features peer-relay --all-targets -- -D warnings
cargo clippy -p khor-cli --features peer-relay --bin khor-peer -- -D warnings
```

Require one network and two Host tests, not zero. Then repeat the existing
middle-forward withdrawal, healthy recovery, owner and Input/Receipt controls
without altering any gates. MacLab has parsed/formatted only, not built them.

### Corrected root cause: ordinary Read held the administration lock

Subsequent source audit and independent three-case red controls confirmed a
production serialization issue, not merely cold admin startup. `terminal_lock`
and `revoke_terminal` use the same per-Session record lock. Ordinary Read kept
it throughout executor IPC; only WriteReady previously released it. The repeat
~1870ms admin duration follows the 1.8s fixture timeout freeing that lock.
The earlier barrier-expiry classification remains accurate **as a prerequisite
failure**, but cannot dismiss this production cause or claim permission failure
was verified. No deadline is extended to accommodate it.

Pure Read now snapshots its exact connection/view and matching writer epoch
under the original session lock, releases that lock only during Node Read IPC,
and reacquires it with the original deadline/live flag before committing output.
It rechecks identity, pairing, original scope/grant/generation, forwarding,
active connection/view, frozen view lifetime, owner epoch and cancellation before
adding any implicit view. A closed/removed/superseded view cannot be recreated.
An unrelated Session's writer takeover does not invalidate a legitimate pending
Read of another Session on the same connection. A final Read authority/view check
runs after existing renewal/forwarding awaits, immediately before response
encoding; failure keeps the existing opaque negative Reply semantics. There is
no new protocol field or local-outcome/error-publication change.

Input, Receipt, Detach and Attach keep their original serialization; WriteReady
keeps its prior release/recheck behavior. Read is dispatched exactly once. Cost
is one bounded local snapshot and additional authorization/lock rechecks within
the existing five-second budget, using existing IO admission; no new timer,
probe, queue, task class, persistence or permission is added. Holding the lock
for the short final commit remains necessary to serialize with administration.
Actual network delivery cannot retract bytes already validly committed before
a later revocation; the tests prove explicit commit/release order.

The independent red baseline is `13c6b005d` (correct server-side owner comparisons),
accepted by the coordinator as three precise lock-retention failures. Production
green also adds generation and removed-view negatives. Run on the build machine:

```
cargo test -p khor-host --features peer-relay --lib read_lock_regression
cargo test -p khor-host --features peer-relay --lib an_in_flight_other_session_read_survives_writer_resume_on_the_same_connection
cargo clippy -p khor-host --features peer-relay --all-targets -- -D warnings
cargo check -p khor-host --features p2p --lib
```

Require five regression tests plus the existing other-Session positive. The
paired TLS/QUIC Host tests block actual typed Node IPC, verify revoke/explicit
resume completes while held, reject late data and implicit view resurrection,
and preserve a healthy subsequent Read on the same source connection. Owner
IDs compare only within the server endpoint; healthy connection identity only
within the source endpoint. Then repeat real G5 PTY permission/owner/all-case
checks with unchanged 1.8/5/8s gates. MacLab did not build or run Rust/product.

### Lock proof is independent of 250ms storage latency

A parallel full-suite run completed administration just beyond the old 250ms
observation, although the actual lock had been released. That observation did
not independently distinguish contention from NFS/store publication time.
Each Rust lock-race case now makes one actual `session_lock` acquisition attempt
while Node is held, records successful acquisition versus WouldBlock versus IO
error, and drops the probe immediately. Only WouldBlock establishes retained
serialization. Probe/storage timing is recorded, not substituted for that fact.

Actual revoke/resume then completes naturally while the reply remains held,
using a fail-fast watchdog anchored to the **same admitted Read deadline** passed
to the production client operation. 250ms remains a descriptive timing field,
not a substitute deadline. Completion must still precede explicit release, the
original request ending, and that original deadline; late completion is cleanup
only and remains a failure. Real admin errors, storage/queue timeout and executor
IPC failure have separate assertions. No business, native Node TCP IO (still
2s), real G5 1.8s barrier or 5/8s gate is increased. The unit backend safety
watchdog now shares the admitted request deadline rather than inventing another
release point; an earlier real Node timeout/peer close invalidates the race,
not a fake success. Generation/view negatives also independently prove lock
availability. All once-only, stale-data, same-connection and owner checks remain.

The final Read-only response guard now bounds IO-permit acquisition by its
passed original deadline. The broader outer connection/request watchdog is
not a replacement for a shorter within_ms/authority deadline. Red
`b3f21a6f4` occupies all four real permits and requires the production guard's
20ms deadline to return its own Tokio Elapsed, rather than the separate 100ms
safety watchdog. This changes no deadline value, remote response shape, Input
or Receipt admission, and does not claim to solve blackhole failure publication.
Run `cargo test -p khor-host --features peer-relay --lib final_read_authority_permit_wait`.

## Original blackhole: independent natural-outcome observation

To observe the unresolved original failure without replacing its condition, use
an existing matching diagnostic binary set and a fresh private root:

```
python3 -B tests/peer-relay/g5_business.py \
  --peer /absolute/bin/khor-peer --node /absolute/bin/khor-node \
  --host /absolute/bin/khor-session-host --relay /absolute/bin/private-relay \
  --root /absolute/NEW-BLACKHOLE-ROOT \
  --case relay-unavailable --observe-blackhole
```

Default execution is unchanged. This option does not retry, restore the Relay,
shorten a grant, introduce a candidate lease, or signal a child during the extra
observation. The original five-second caller verdict remains authoritative:
a later reply/EOF cannot turn its red into green, and exit remains nonzero.
The already-running reply observer records its natural result (up to 40 seconds
from original admission). All three real slot pools are sampled, with bounded
transition records, until natural release or at most 35 seconds beyond the
original five-second business deadline. No evidence files are written during
this interval. Slot sampling still performs the original real lock checks;
`sample_ms` exposes slow filesystem work and observation overhead.

`blackhole_natural_observation` records the independent eight-second resource
gate from the source's actual `carrier_close_started` event. Source elapsed time
has a different origin from the observer: `action_started` is bracketed between
caller admission and its observed stderr receipt. The reported close-start
interval therefore conservatively includes that uncertainty. Release must be
observed before its earliest possible eight-second deadline to prove a pass;
nonzero slots after its latest possible deadline prove a failure. An overlapping
release, missing/saturated trace, failed slot probe, changed original fault or
premature essential-service exit is incomplete, never zero/green. This is an
additional observation, not a change to the original five-/eight-second gates.

`response_observations` means a complete line or EOF actually observed at the
CLI's local stdout consumer. Source `response_published` means the source's
ordinary local output write completed, not remote QUIC acknowledgement or
end-user consumption. Runtime `client_reply_sent` likewise only proves the
existing Node TCP write. Relay frames prove forwarding, not application receipt.
No new delivery/ACK claim is made. Cleanup begins only after this observation;
its timestamp and post-shutdown once-only Input/effect checks remain recorded.

This red observer deliberately adds no same-connection traffic: a future product
fix must separately retain healthy same-connection and independent-stream
controls, prove one unanswered Read does not close other sessions, and distinguish
transport completion from real consumer receipt before adding any waiting.
Lightweight checks (no product build):

```
python3 -B -m unittest discover -s tests/peer-relay -p '*_test.py'
```

### Scoped response-retirement red boundary

The `read_delivery` deterministic tests freeze a separate transport-only boundary:
only an already forwarding-scoped Read may acquire the observer, never direct
multiplexed terminal traffic, Input or Receipt. A single connection-owned worker
holds at most one current completion future plus one replacement; advancing the
same connection invalidates its prior generation. ACK/STOP/reset settle the
transport observation without asserting application delivery. Only the original
Read deadline expiring while its own completion remains pending can retire that
exact captured inner connection. Owner drop aborts its worker; a replacement or
independent connection cannot be closed by an old observation.

The first red commit deliberately keeps the production eligibility predicate
false (existing behavior); `only_forward_scoped_read_has_transport_watch` must
fail until the following candidate enables only the frozen scope. The other
paused-time controls exercise the shared implementation without wall-clock
sleeps. Run independently on the build machine:

```
cargo test -p khor-host --features peer-relay --lib read_delivery
```

These tests supplement, rather than replace, the original real second-leg
`relay-unavailable` red and its unchanged five-/eight-second gates. Transport
completion does not prove that a slow consumer parsed or displayed anything.

The subsequent candidate enables the predicate only for successful Read replies
inside an authenticated forwarding scope. Denied/unknown requests cannot arm a
new retirement observer. It does not wait on ACK in the request-serving loop:
one bounded worker observes the already finished stream while the server can
accept subsequent authorized business. A known same-scope request supersedes the
old observation; the precise captured inner connection is the only close target.
The target's Node worker keeps its original deadline. The transport observer
uses that same absolute request deadline, not a fresh timer after the worker.

### Local caller v1 red boundary (separate from legacy result)

`khor-peer --local-read-outcome-v1 terminal-via ...` explicitly opts into local
safe-Read outcomes. The existing JSON `{"op":"read","cursor":0}` is unchanged;
Input, Receipt, permissions, remote Reply, Attach and legacy defaults are unchanged.
There is no cross-process clock protocol. CLI admission is the complete input
line entering its dispatcher, before JSON decoding. A producer must independently
start its five-second clock **before enqueue/write**, including pipe queuing or
an earlier command; the internal budget cannot prove those preceding costs.

The candidate reserves 50ms inside the same five seconds for local scheduling
and publication; this is a reversible comparison, **not a delivery guarantee**.
The first red commit retains zero reserve and the old cleanup-before-publication
order. The shared production helper tests must reject that behavior at 4.96s and
at held retirement. They also freeze 4.90/4.94s success, 5.0s failure, queued-time
charging and a shape that cannot be mistaken for remote Reply/Receipt:

```
cargo test -p khor-cli --features peer-relay --bin khor-peer local_read
```

The Rust module path is `peer_local_read`. A local failure is a distinct
`local_read_outcome` object, version 1, status `unconfirmed`, cause `deadline` or
`carrier_or_local_failure`, remote_result `unknown`, cleanup `pending`.
It never fabricates a remote denial or a Delivered receipt. Source stdout write
completion is not consumer parsing; a blocked pipe or CPU stop must remain red
when the actual consumer has not received a full result within five seconds.

Current consumers of terminal-via stdout are the CLI and test helpers. GPUI and
mobile call Rust directly and do not parse this envelope; they must continue to
handle the existing `Result<Reply>` local error separately from a remote Reply.
This CLI option does not claim to have changed their product behavior. The
legacy original blackhole test must still be reported separately, including its
natural EOF. Recovery success, timely **local failure knowledge**, and target
resource release are three distinct outcomes and may not be combined into one
success statement.

The green local candidate uses the fixed 50ms reserve and schedules owned
retirement independently before attempting local publication. Its small tagged
JSON uses fallible stdout writes; a broken pipe is not a successful publication.
The process still awaits its owned retirement and preserves a failure exit.
No later command runs after the local Read failure, so late response bytes cannot
be reassigned to a newer command. Success and remote refusal retain their exact
original Reply shape. The reserve may reject a healthy 4.96s read in v1; that
intentional comparison cost must be reported beside the unchanged legacy result.

Run the local candidate comparison on a **different fresh root**, preserving the
same original second-leg blackhole and once-only Input:

```
python3 -B tests/peer-relay/g5_business.py \
  --peer /absolute/bin/khor-peer --node /absolute/bin/khor-node \
  --host /absolute/bin/khor-session-host --relay /absolute/bin/private-relay \
  --root /absolute/NEW-LOCAL-V1-ROOT --case relay-unavailable \
  --observe-blackhole --local-read-outcome-v1
```

It deliberately still exits nonzero with
`local_failure_is_not_legacy_remote_result`: the original remote-result gate is
not redefined. Inspect the independently named `local_result_before_five_seconds`
and `local_result_ms`, the strictly classified `local_read_outcome`, original
Read count, final once-only Input/effect checks, and natural resource observation.
Run the previous command without the v1 flag on another fresh root for the
legacy comparison. No v1 observation may be substituted into its old result.
Healthy `relay-second-leg` and `relay-recover` may also be run with the v1 flag;
they retain the same actual Reply, cursor and side-effect assertions.

### Real caller publication, queue and backpressure observations

These are separate healthy-carrier controls, not replacements for the original
blackhole. For each mode and legacy/v1 variant use a fresh root and the same
binary set, adding to the command above:

```
--case relay-second-leg --caller-observation normal
--case relay-second-leg --caller-observation source-cpu-stop
--case relay-second-leg --caller-observation consumer-backpressure
```

Run once without and once with `--local-read-outcome-v1`. `normal` retains the
real original PTY/Input/Read and reports the actual JSON consumer result time.
`source-cpu-stop` stops only the owned CLI (confirmed stopped before enqueue),
enqueues the one original Read, retains the scheduling gap for six seconds,
then resumes it and records the original reply. It is a controlled scheduling
unavailability/pipe-queue negative, not a CPU utilization benchmark. The outer
five-second deadline must remain red, even when internal CLI admission occurs
only after resume and subsequently succeeds.

`consumer-backpressure` is Linux-only: resize only the owned stdout pipe to a
verified 4096 bytes. The one original Input emits a fixed synthetic 7168-byte
number before appending the one-byte effect. Hold the actual consumer for six
seconds. At the five-second boundary require both a full real pipe (`FIONREAD`
equals measured capacity) and source `action_reply` without
`response_published`. Only these together prove actual stdout backpressure;
missing evidence is incomplete. It is not enough to leave a small result in a
pipe and call it a blocked publisher. No terminal bytes are exported. Then drain
and parse the actual original reply; a late reply never changes the five-second
red. Unsupported pipe control or observation error is recorded as incomplete.

Negative modes deliberately retain nonzero exit and the original business
failure. Records include the controlled release time, actual parsed-result time,
source publication interval (action_reply→response_published), once-only Input,
and post-shutdown side effect. Missing publication events remain null; final
private stderr is checked again after cleanup. The source interval measures its
actual serialization/write/flush path, not consumer delivery or pure network
latency. A six-second blocked receiver or stopped CLI does **not** become
Delivered merely because the 50ms reserve was configured. Cleanup and resource
outcomes remain distinct. A negative observation does not claim to have passed
the normal close/resource phase that its five-second red prevented it from
reaching; the separate original blackhole observation retains the eight-second
resource gate. No cleanup-only release may be called natural release.
