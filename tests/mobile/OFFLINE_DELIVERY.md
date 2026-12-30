# Original Task delivery while the mobile client is absent

The intended sequence is one mobile-created TaskRef and one detached GET Run:
mobile submits once, leaves, an independently authorized computer reads that
same progress/artifact, mobile reconnects by its original receipt, the creator
explicitly selects that completed original artifact and prepares one manifest,
an independent granted reviewer approves once, then mobile checks that same
version/decision and the effect of withdrawal. No new Task, Run or Shell may
repair a failed step. A read grant does not convey creator/approval authority.

## Existing executable evidence and exact limits

- `bash apps/mobile/ios/build.sh detached-test`: isolated Simulator App starts
  one real GET, is terminated, an independent reader sees the original working
  Run and its completed body, then the same App journal recovers the original
  request after terminal authority is withdrawn. One GET is required.
- `bash apps/mobile/ios/build.sh detached-blocked-test`: the same test with an
  interrupted HTTP body must become `needs_reconciliation`, not success. This
  is not a fabricated approval-blocked Task phase.
- `bash apps/mobile/ios/build.sh approval-test`: a separate synthetic Task's
  actual iOS review inbox checks decline, explicit approval, stale confirmation,
  foreground lookup and withdrawn authority. It does not prove the first
  detached Task or a physical iPhone's offline continuity.
- [TASKREF_HANDOFF.md](TASKREF_HANDOFF.md) proves iOS-created TaskRef to the same
  original Shell in a real GPUI window, with no detached Run or review. The
  reference is a locator, not a grant.

These remain required gates. None alone or in aggregate is a physical-iPhone
offline/approval end-to-end verdict. The Windows minimal CLI supports terminal
binding and read-only results, not arbitrary coordination action files; this
increment must not expand that boundary.

## First independent headless authority control

On the authorized acceptance host, use aligned frozen `khor-node`,
`khor-session-host`, `khor-route`, `khor-peer`, `khor-task` and
`libkhor_mobile_transport` (`p2p`) binaries. Never run this on the source-only
Mac. Select an absent evidence directory:

```sh
python3 -BS tests/mobile/offline_delivery.py headless-boundary \
  --bins "$QA_BINS" --root "$NEW_EVIDENCE/offline-boundary-01"
```

This directly reuses `detached.verify` and its real ABI/QUIC/HTTP/PTY fixture.
The optional completed-artifact observer runs only after the independently
paired reader has explicit progress **and** body grants and verifies that real
body. Before the mobile's original receipt recovery, both that reader and the
local owner must receive the exact `denied` result when attempting to prepare
the original artifact as creator. The owner does not impersonate the mobile.
Unknown, unavailable and rejected replies do not satisfy this denial proof.
The original Run is queried again unchanged. Existing stale-draft, original
operation/request, single-GET, terminal/body/progress withdrawal and session
cleanup checks continue; the observer neither starts work nor approves it.
The default successful/interrupted detached gates receive no new observer.

The fresh private root is never adopted. Existing disposable identity/runtime
owners retain cleanup; only fixed scope/count/boolean results are public, with
`physical_phone=false` and `full_approval_chain=false`. There is no physical
device command, network setting change, HTTP publication adapter or retry of an
unknown Start. Lightweight controls are:

```sh
python3 -BS -m unittest discover -s tests/mobile -p test_offline_delivery.py
```

## Confirmed next integration boundary

`task-store::prepare_manifest` requires the actual Task creator principal,
the unchanged current revision, a completed original Run and its actual
artifact/body authority. Host checks also bind the target's live pairing.
Progress/body grants cannot confer this authority. Preparing a manifest while
the mobile-created GET is still working, or on its behalf while absent, would
change existing rules and is excluded.

The CLI already exposes authenticated `coordination.prepare` and explicit
review grant/request/resolve/status actions. The original mobile `tasks::Intent` exposed
info/submit/lookup/inspect/bind/detached; iOS TaskDirectory exposes
route selection, one Start and original receipt recovery. The mobile review
directory is a reviewer inbox/status/answer client. The reviewer directory does not provide creator preparation. The narrow shared
creator ABI below now provides that boundary; a complete phone chain
needs a separately reviewed, narrow creator preparation entry after reconnect,
with original TaskRef/Run/artifact/revision pins and current permission checks;
it must never forward unrestricted coordination/admin actions. A same-Run CLI
chain is the next real protocol counterpart, followed by that minimal shared
entry and actual iOS UI/Simulator/physical-phone acceptance. No permission model
change is proposed. Expiry must be tested as natural expiry of the same grant,
not by timing out or replacing a Run. Pending review is reported as a review
state alongside the real Task/Run phase, never relabeled as Task `blocked`.


## Reconnected creator plus independent CLI reviewer counterpart

The next mode retains the same ABI Start/offline observer/receipt sequence, then
uses the mobile's original private store as the **authenticated CLI creator**.
It is not an iPhone prepare UI or a second device's physical-offline proof:

```sh
python3 -BS tests/mobile/offline_delivery.py headless-review \
  --bins "$QA_BINS" --root "$NEW_EVIDENCE/offline-review-01"
```

Only after the native ABI returns the pinned original completed receipt does
that creator explicitly prepare a manifest. The old revision must be exactly `rejected`; the unselected artifact must be
exactly `denied` before the original prepare. The generic mobile `coordination` action must
remain unavailable: this test does not create an unrestricted ABI tunnel. The
creator's successful prepare occurs once, and only its original request is
looked up. TaskRef, Run ID, revision 2, input version and artifact reference must
remain identical. No second Start, Task, Shell, GET or publication is dispatched.

The independently paired reader's body access and creator/approver authority
remain separate. Without an approval grant it cannot approve. After one explicit
30s review grant and request, the inbox must pin the exact original artifact and
pending review. The creator cannot impersonate that reviewer. The reviewer sends
one ResolveReview; the controller intentionally ignores its immediate reply and
queries only that original request, requiring the recorded approved decision.
This does not repeat approval after an unknown response. The native mobile
receipt is read again unchanged.

The fixture then waits for the same review's actual server `until`, using the
existing wall/monotonic natural-expiry and clock-discontinuity guards. Only
explicit denial of the original review plus an empty inbox proves expiry.
Timeout, clock movement, unknown or a revoked/reissued grant cannot pass as
natural expiry. This synthetic 30s authorization is the existing approval-test
scale, not a changed product deadline. Explicit approver withdrawal, independent
reader progress withdrawal and the original body-access policy withdrawal are
checked separately; the original route must remain current. The old manifest remains the original manifest but becomes
inapplicable, while the native original completed receipt remains recoverable.
There is no `fixture_publish` dispatch; approved metadata does not claim a
published effect. Public results retain `physical_phone=false`,
`mobile_prepare_entry=false` and `full_approval_chain=false`, with the separate
`protocol_review_chain` boolean. Fixed stages identify failures without exposing
TaskRefs, grants, action files, body, endpoint, identity or exception text.

For actual iPhone acceptance, the existing Task/Deliver UI can perform the
single GET and recover its stored request after a real, operator-controlled
network absence. The new narrow artifact-selection/creator-prepare UI is still
required before this entire same-phone chain can be claimed. No script here
accesses a physical phone, simulates its network absence or substitutes CLI
preparation for that manual product action. Simulator detached/approval gates
and the physical device requirements remain independent.


The creator also re-reads the same manifest and original Run activity after the
independent approval. The current product deliberately exposes `MyReview`, not
another principal's private review: the creator's direct ReviewStatus must be
denied, its own handoff `review` must remain null, and no dispatch/publication
receipt may be inferred from approval metadata. Seeing the same Run/manifest is
not inheriting the computer's approver role. A future creator-visible approval
summary or actual delegated dispatch receipt is a separate product decision;
this fixture grants no extra role to manufacture that view.


The unknown generic mobile `coordination` Intent is a **format** control:
`ffi::Request::parse` and the public header define `KHOR_TRANSPORT_MALFORMED=-4`,
with zero response bytes. It is not `REJECTED=-1` and proves no authorization
verdict. The valid detached Start-without-grant control remains `REJECTED=-1`;
authenticated CLI reader/owner preparation still requires exact `denied`;
wrong original revision still requires server `rejected`, while a changed
unknown artifact id requires server `denied`. These layers
are intentionally independent, and unknown/unavailable never satisfies any of
their positive or explicit-denial assertions. No product error mapping changed.


The artifact-id negative control reaches Host `task_body_authority` first. Its
owner-scoped `artifact_origin` lookup refuses the unknown reference as
`NotVisible`, mapped to `denied`, before `Store::prepare_manifest` is entered.
The genuine original artifact with an old revision instead reaches the Store's
head revision conflict, mapped to `rejected`. Swapping these outcomes is a
failure, not an accepted alternate. The old fixture's shared `rejected`
expectation was incorrect; product checks and mappings remain untouched.


### Source-policy ordering and the reader's independent body-grant expiry

The extended creator preparation runs in the completed-artifact continuation,
**before** the original detached reader test's destructive `body_access=false`.
The native client has already retired its transport, the independent reader has
seen the original working/completed Run, and mobile resumes only by the original
receipt. The original successful/interrupted detached modes have no continuation
and keep their existing ordering. No source/body grant is reissued to repair a
failed positive step.

`body_access=false` is not removal of the reader's grant: it sets the artifact's
`original_access=0`, rotates its policy and invalidates original source manifests
and prior body grants. The first combination mistakenly tried creator preparation
after this withdrawal; the real `denied` response was correct. This is a fixture
ordering correction, not relaxed creator authority.

The independent reader's original 30s body grant may expire while the separate
30s reviewer grant naturally expires. Its subsequent denial alone cannot prove
body-policy withdrawal. Immediately before the one actual policy mutation, the
**original creator** must still confirm `body_check` for the exact same artifact
with a positive display duration; immediately after it must receive exact
`denied`. The creator's original route is then queried and must still be exactly
the same live route, excluding route expiry as the cause. The old original
manifest must become inapplicable and the original native receipt remain
identical. An already-denied creator, expired/changed route, alternate artifact,
unknown response or absent positive control fails. No authorization TTL is
extended, no new grant/Run/GET is issued, and original progress/terminal withdrawal
and cleanup assertions still run after the continuation.


## Original creator through the shared Rust ABI

Use the same aligned binaries and a new private evidence root:

```sh
python3 -BS tests/mobile/offline_delivery.py headless-mobile-creator \
  --bins "$QA_BINS" --root "$NEW_EVIDENCE/offline-mobile-creator-01"
```

This preserves the real Task submission, detached GET, offline reader, original
receipt recovery and independent reviewer sequence above. After reconnect the
same creator uses `khor_transport_task`'s narrow `creator` entry to list the
original completed artifact, explicitly confirm its selection, prepare once and
query only the same manifest request. No generic coordination action crosses
the ABI. The fixture rejects an unconfirmed prepare without mutation, a wrong
Submit origin, Run, input version and artifact, and an independently paired
reader's attempt to use the creator entry. Error replies must be empty and zeroed.
The original Run/Task/revision/artifact remain pinned through review expiry and
body withdrawal; a later own-manifest lookup must report it no longer applicable.

The creator's auxiliary read-only activity/body checks and the independent
reviewer's grant/decision still use existing authenticated CLI counterparts.
This is a headless shared-ABI integration gate, not native UI or physical-phone
acceptance. It dispatches no publication and does not give the creator the
reviewer's private status. The prior `headless-review` mode remains the CLI
counterpart control. The same pure fixture unit-test command above covers both.


## iOS original artifact continuation

Normal Task history and the device's original-request recovery page both expose
“查看原任务成果” only for a mobile-created completed original Run. It lists
bounded metadata through the same creator ABI without opening or restoring a
terminal. Foreground refresh never prepares. Permission failures retain the
last rows disabled until a fresh read; neither this page nor its errors replaces
the parent Task, Session or local Shell. An original pending preparation locator
is saved before the write and is queried by its same request after uncertainty.
No body, route credential or replayable Start is journaled.

Normal builds honestly report that no production publication target is currently
discoverable. The existing test-only publisher is native-private and must not be
presented as a general resource or inferred from a GET route. A synthetic target
can be injected only in `KHOR_DETACHED_TEST` Simulator code, using the exact
locator returned by the existing owner's Configure action. This is not a new
authorization or a production input file.

The existing `bash apps/mobile/ios/build.sh detached-test` now also taps the
original artifact row after offline recovery with terminal authority withdrawn,
checks both real original artifacts, and invalidates an in-flight refresh while
retaining the parent and prior metadata. `detached-blocked-test` keeps its
original reconciliation condition and never exposes completed-artifact actions.
Simulator compilation and execution remain acceptance-host work.


## Android original creator continuation

The normal workbench now creates and journals its own Task, offers only actual
ABI-provided GET routes after the original binding, and requires a path form
plus an explicit “创建版本并执行” confirmation. The stable revision-2 Run request
is stored before Start. Neither the path nor the chosen route is persisted;
unknown Start results are read by that original request only. Repeated old
confirmation/draft pages cannot bypass the journal's existing attempt.

The paired device page's “原任务进度” reads this installation's locators using a
read-only historical session selection. It requires no still-visible terminal
resource, restores no control and issues no new Task or Run. Completed originals
show bounded artifact metadata through the shared creator ABI. Other phases keep
the real Run phase and receipt, including needs-reconciliation. No production
publication target is inferred or fabricated. Authoritative refusals and stale
results retain the current page; native lifecycle/page tickets fence callbacks
before they can replace a newer Task or Shell. Every new access still reaches
the existing live authorization checks.

Android APK compilation and real emulator/phone acceptance are required on the
acceptance host; this source-only change does not claim a physical Android
continuity verdict. Existing ordinary workbench/reference-copy gates must still
pass without changes to CI steps or their time limits.


## Independent iOS creator UI fixture

On the authorized macOS acceptance host:

```sh
bash apps/mobile/ios/build.sh creator-test
```

This new, separately selected mode builds the ordinary source plus isolated
`KHOR_CREATOR_TEST` Simulator commands and `khor-cli/task-fixture` counterparts.
It creates and removes its own disposable Simulator. `creator-fixture` builds
that test-only app without launching it for an independently managed lab.
Neither device/device-qa nor the normal simulator app contains the locator input
or synthetic confirmation driver. No CI step is changed.

The fixture retains one real native-created Task, one GET and the original Run
journal across termination. An actual owner Configure returns the target's
random generation for an isolated loopback publisher; only that four-field
locator enters the QA page. The artifact table row opens the real confirmation,
a lifecycle change refuses that old consent, and the fresh primary action
prepares once. Native lifecycle/write journals are then reread on a new launch;
the creator never acquires reviewer authority. The separately paired reader
requires an explicit 30-second review grant, resolves exactly once and reconciles
only its original request. The same actual server deadline must naturally expire;
expired private review access must be exactly denied. Source withdrawal then
requires the same native manifest/request to become inapplicable. Both real
publisher POST/effect counts must remain zero. Existing detached/blocked modes,
limits, negative controls and actual HTTP payload verification remain intact.

This proves a synthetic Simulator UI/shared-ABI/CLI scope chain, not physical
phone continuity or production publication-target discovery. The pure fixture
suite also rejects substituted native Task/Run/version/artifact/target/creator
and wrong original operation before any acceptance outcome is emitted.


The creator fixture's independent exit initializes its Task store **before**
starting `khor-task serve`, so owner initialization/Configure reaches that live
Host's private Task admin endpoint. Initializing a store after `khor-route serve`
starts cannot upgrade the running Host; its unknown admin result is a failure.
Only `creator-test` opts into the Task-backed exit. Existing route-only detached
and headless fixtures retain their previous startup path and strict checks.


## Independent ordinary Android creator UI gate

Inside the existing authorized disposable GitHub-hosted API36/16KiB AVD, use the
same frozen CLI binaries and ordinary smoke APK. Select an absent evidence root:

```sh
timeout 4m python3 -BS apps/mobile/android/ci/creator.py \
  --bins "$QA_BINS" --apk "$APP_SMOKE_APK" --root "$NEW_EVIDENCE/android-creator-01"
```

The controlled Android `emulator.sh` entry runs this gate after all original
IME, remote, workbench and references gates, using the same ordinary smoke APK
and tasks-only host binaries with a fresh private root. Its separate 4-minute
outer bound and the workflow's 30-minute total bound do not change any existing
gate. No `task-fixture` capability is built into the Android app or its host
counterparts. Run `python3 -BS tests/ci/rebuild_android.py` to check that wiring.
The standalone command neither creates nor reconfigures an AVD.
Its original UI helpers keep their existing observation bounds and never
retry a business tap or a failed hierarchy dump. A separate 180-second budget
includes setup and owned cleanup; no existing gate or authorization lifetime is
extended. It refuses physical targets, non-hosted contexts, pre-existing smoke
packages and an existing root. Cleanup removes only its installed smoke package
and fixture-owned processes/resources; success evidence is written afterwards.

The **normal app UI** creates its own independent identity and Task, binds the
original terminal, selects a real authorized GET route, supplies its path and
confirms Start once. The app is force-stopped after the actual GET enters; the
independent granted reader must observe the same working Run and exact HTTP
payload while the app is absent. Terminal authority is withdrawn. The same app
then reconnects with an explicit dial hint, uses “原任务进度” without a terminal
grant, recovers the same Task/Run/operation and displays the exact original
artifact/version. One GET and the original shell PID must remain. No app storage,
identity key or journal is read or fabricated by the driver. Production-target
absence must remain visible; this gate does not claim preparation, approval,
publication or physical-phone continuity on Android.

Pure verdict controls:

```sh
python3 -BS apps/mobile/android/ci/creator_test.py
```


## Native creator plus desktop discovery coordinator

The additive [iOS discovery entry](IOS_DISCOVERY.md) joins the original native
Simulator creation/offline/recovery flow to the existing real GPUI discovery
client, without passing Task/Run locators to that desktop or replacing these
independent authority/approval gates. Its physical-phone procedure uses the
ordinary signed App and separates operator attestations from server/window
facts. It does not implement a production publication target or establish an
unattended iPhone/full-approval verdict.
