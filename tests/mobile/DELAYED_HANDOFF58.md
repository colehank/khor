# Delayed native creator and independent CLI reader

This QA-only increment uses the existing creator-fixture App, ordinary Task CLI,
GET fixture, configured synthetic target and discovery. It changes no product,
permission, TTL, handshake or business deadline and never publishes. The reader
is a real CLI process, not GPUI or a physical iPhone.

## Prerequisites

Reuse the already frozen 02d914d08 binaries and creator-fixture App. Linux needs
khor-peer, khor-route, khor-task, khor-node and khor-session-host with CLI
task-fixture support. macOS needs khor-route, khor-task and the creator-fixture
App. This Python-only slice needs no native rebuild. Stage the same source tree
on both hosts: imports use tests/mobile, tests/desktop, tests/tasks and
apps/mobile/ios/Tests. Use an already installed Simulator model.

If building on authorized hosts, the existing commands are:

```sh
cargo build --offline --locked -p khor-cli -p khor-node -p khor-session-host \
  --features khor-cli/task-fixture
bash apps/mobile/ios/build.sh creator-fixture
```

Evidence roots must be absent children of existing owned directories. The
executor places HOME/TMPDIR and all stores beneath its root; use only a
home-directory root on Turing, never /tmp. macOS places its reader and temporary
state beneath its new root. No old root, user store or existing UDID is adopted.
The new App's explicit test network.json selects the authorized strict Relay;
this is QA provisioning, not ordinary onboarding or persistent route-hint proof.

## Two foreground phases

The outer command on macOS starts the supplied executor command itself. The
executor runs in the foreground and owns ordinary Node/Task/exit processes.
There is no daemon, scheduled job, retry or network fault injection. It remains
owned throughout the gap; this is not coordinator restart or store adoption.

With an authorized direct SSH path, use frozen paths and fresh roots:

```sh
python3 -BS tests/mobile/delayed_handoff.py run \
  --bins "$Z9_BINS" --app "$CREATOR_APP" --model 'iPhone 17e' \
  --root "$HOME/khor-qa/delayed58-short-a" \
  --relay-origin https://aps1-1.relay.n0.iroh.link./ \
  --minimum-gap 65 --maximum-gap 300 -- \
  ssh -o BatchMode=yes -o ConnectTimeout=8 turing \
  'export PATH="$HOME/.cargo/bin:$PATH"; cd "$HOME/khor-netlab/delayed58-src"; exec python3 -BS tests/mobile/delayed_handoff.py executor --bins "$HOME/khor-netlab/delayed58-target/debug" --root "$HOME/khor-netlab/delayed58-short-a" --relay-origin https://aps1-1.relay.n0.iroh.link./ --minimum-gap 65 --maximum-gap 300'
```

If macOS cannot reach Turing, keep the same `-- CHILD` interface and use the
operator's owned foreground FIFO/SSH bridge. Do not add ports or services.
The bridge must forward bytes promptly in both directions, preserve line
framing and EOF, and propagate the actual remote exit status. A cat/adapter's
zero exit is not independent evidence of the executor's exit.

The live role channel refuses a TTY and contains only required synthetic public
addressing and receipt/Run/artifact metadata. It rejects body, credential and
admission fields. Never tee/display the wire. No file bytes, keys or tokens cross
it. Each JSON line is at most 16KiB; no banner or stderr may enter this stream.
Public summaries contain fixed flags/counts and elapsed seconds, without IDs,
addresses, paths, digests, exception text or raw child stderr.

After phase_a_complete appears, wait at least 65 actual seconds, then type
`continue` and Return in the controlling terminal. This is a QA coordination
action, not Input or approval. Early/late input, EOF, other text or a role failure
fails and enters cleanup; there is no wait/retry until green. The creator App is
already terminated and its owned Simulator shut down/deleted. Keep the ordinary
executor and foreground coordinator alive. Do not claim the macOS host slept.

A generally takes a few minutes of preparation/two native exercises. B usually
takes tens of seconds. Short mode adds at least 65s and reports hours_observed
false. Real slow storage/Relay failures remain failed samples.

After short success, use fresh roots and set both roles to `--minimum-gap 3600
--maximum-gap 10800`. Explicitly continue after an actual one-to-three hour gap.
Both hosts check monotonic elapsed time; existing wall/monotonic discontinuity
guards apply. No business request, renewal, heartbeat, polling or scheduled action
spans the interval. Finite phase coordination does not extend a product limit.

## Required observations

A uses production TaskListController to create one Task, bind the original Shell
and Start one GET. The existing native exercise must create its own PASS and
successfully terminate the App. The executor then observes the same working Run
before releasing the response inside its original 12s hold. No accepted.json,
receipt or native PASS is manufactured. It checks original completion/body and
withdraws creator terminal authority.

The same App reopens its journal, explicitly prepares that original artifact
through the existing creator continuation and terminates again. Its receipt is
pinned to actual Task/Run/manifest data. A separate synthetic CLI approver uses
the original 30s permission/request and one programmatic QA decision. This is
not operator consent. No Dispatch is allowed, Publisher effect/source-fetch
counts must remain zero, and the work GET count must remain one.

A only initializes the independent reader identity: no reader RPC/process runs
before B. It enables existing Task progress sharing and gives the existing 60s
body permission. B starts a new CLI reader receiving only execution-node metadata,
not Task/Run IDs or body. Discover must return one authorized Task; Context and
Run are compared to A's originals by the executor. The old body permission must
return exactly denied. Unknown/unavailable/rejected/timeout is not refusal.
Only an explicit new grant with the same 60s TTL enables original-byte checking.
Body withdrawal must deny that resource; progress withdrawal must deny Context
and produce an authenticated empty discovery. Task/Run/Shell records stay fixed.

The original approver's exact review must be denied and its inbox empty after
its server until. This is checked again after body regrant: observation or a body
permission cannot revive a decision. This test does not reissue approval or
claim regrant repairs a stale source/manifest. Source permissions retain their
original 120s TTL. Later approval recovery needs current applicability and
explicit current permissions; no replay or renewed approval is claimed here.

Original 5s Task calls, 12s GET hold, 120s source grants, 30s approval, 60s body
grants and 100s native wrappers remain unchanged. Setup uses bounded 300s role
preparation; normal coordination replies use 30s. GET-entered-to-creator-stop
must be forwarded immediately inside 12s. Hold the channel open across the gap.
App termination proves process absence; Simulator shutdown/deletion is separate.
Neither proves a physical phone, radio transition, keyboard, pixels or GPUI.

## Failure and cleanup

Ctrl-C, SIGTERM, SIGHUP, EOF or role failure unwinds the owned resources. The
existing FixtureCleanup ends the original Shell; macOS deletes only its owned
Simulator and reaps its reader/executor handles. Exit zero requires final
executor_closed, passed=true, one confirmed End, no cleanup failures and zero
child exits. Missing final evidence is not success.

Retain phase-a-summary.json, executor-summary.json, delayed-summary.json when
present, outer-failure.json and fixture-cleanup.json. The private phase-A pin file
is audit-only and never sent to the reader. A lost management channel means
unconfirmed outer cleanup, even if services later exit. For forced interruption,
the original identity-checked Runtime recovery entry remains:

```sh
export PATH="$HOME/.cargo/bin:$PATH"
python3 -BS tests/mobile/device_handoff.py cleanup \
  --bin "$HOME/khor-netlab/delayed58-target/debug" \
  --root "$HOME/khor-netlab/delayed58-short-a"
```

This recovers the registered original Runtime/session, not every gateway after
SIGKILL/crash. Stop only still-owned foreground jobs through original handles;
never signal rediscovered PIDs, adopt another root, delete records or replay.

Source-only controls start no product, SDK, Simulator or connection:

```sh
python3 -BS -m unittest discover -s tests/mobile -p test_delayed_handoff.py
python3 -BS -m unittest discover -s tests/mobile -p 'test_*.py'
```

## First ordinary run and fixture correction

The coordinator's first d59a run reached the owned Simulator, executor identity,
pairing and catalog. The outer process failed at native_submit and did not retain
outer-failure.json. The independently observed executor later confirmed cleanup,
zero GETs and one End. These remain a failed original sample, not a product or
Relay failure verdict; the removed Simulator's native FAIL step was not retained.

Source comparison identified an incompatible fixture attachment: the original
DetachedTests pin requires mobile-view, while this coordinator supplied a new
value. The coordinator now uses the original attachment and selection shape;
the native guard, permissions, Relay policy and deadlines are unchanged. A pure
control compares the actual selection builder with the frozen native pin.

Native failures now retain only the closed native-step vocabulary and measured
elapsed milliseconds before deleting the owned Simulator. Unknown status suffixes,
command arguments and exception payloads are discarded. A failed launch/terminate
is separately classified and cannot become a successful offline observation.
The outer failure is saved before cleanup, then updated with each local role's
close/reap result even when another close fails. A reaped bridge adapter alone
never proves remote cleanup. Success is published only after cleanup returns.

The executor's bounded creator/GET wait also observes channel closure before GET
entry. A legitimate original accepted/stopped event may arrive first and is kept
once while awaiting GET within the same original 100s window. Once GET enters,
its original 12s hold still applies. A readable pipe is not itself a failure;
EOF, invalid/duplicate events and the unchanged deadline remain failures. No
operation is replayed, and normal raw channel interfaces remain unchanged.

## Creator target service and partial-failure counts (d59c)

The second retained ordinary sample d59c failed before prepare_original. The
outer observed role EOF at native_submit; the executor recorded native_prepare,
created the isolated publisher directory and the first owner action file, then
confirmed original cleanup. No phase-A completion was produced. These failures
remain separate from d59a and from any successful native/Relay result.

The discovery-only exit helper originally launched khor-route serve. That is
sufficient for its GET but has no Task admin listener. The existing native
creator fixture instead uses detached.resources(task_exit=True), initializes its
exit Task store before startup and serves it with ordinary khor-task. The new
coordinator now explicitly selects the same capability through an opt-in
exit_resource(task_exit=True). Ordinary ios_discovery callers keep their original
route-only default. Strict Relay startup, addressing checks and all grant/time
values are unchanged. Initializing a database after starting a route-only Host
would not add its missing live management capability and is not attempted.

The creator helper's old transport.run inherits the launching environment; the
fixture roles explicitly use their isolated environment. This coordinator now
injects a bounded owner-admin runner into that existing helper, supplying the
same fixture HOME/TMPDIR. Admin still uses the original authenticated local
Task management socket: Relay policy and cwd do not provide that capability.
Closed classifications record target stage (initialize/configure), CLI exit
code and reply state (confirmed/denied/rejected/unknown/invalid), without stdout,
stderr, file contents, credentials or exception text. Unknown is unconfirmed,
never a permission refusal or success. Default helper callers are unchanged.

Before the target has been observed, gets is null and gets_observed is false.
Once the real target supplies its counter, failure cleanup records that actual
count, including a measured zero. In particular the old initial gets=0 field in
a failed sample was not evidence of zero GETs; it is not retroactively rewritten.
The final observed count is captured even if phase A never completes. Original
Task/Run/body verification and one-GET/zero-publication assertions remain.
