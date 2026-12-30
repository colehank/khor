# P5.3 · Open a phone Task on another desktop

The second reader uses its own pre-paired device identity. Select the same
execution node that accepted the original Task. Build on macOS with
`cargo build --locked -p khor-desktop --features task-results` or use
`--all-features` for the desktop acceptance build.

```sh
khor-desktop --node-data "$NODE" \
    --receipt-identity "$READER" --receipt-node "$EXECUTOR" \
    --receipt-bind relay --receipt-hint relay --receipt-network "$NETWORK"
```

For an isolated direct route use a local bind address and the peer address
instead of the two relay values. The reader honors the existing private
`network.json` in its identity directory. An explicit policy must match it.
Missing setup, changed identity or pairing generation and invalid policy
cannot fall back to another device. Each read checks the pinned identity,
pairing and policy. A failed connection is retired. An idle channel closes
after seven seconds.

1. The Task reference alone identifies an existing task, including a task
   without any Run. To select an exact result add the original Run ID on
   a second line. Neither identifier contains credentials or permissions.
2. Choose **查看远程任务** in the desktop sidebar. Paste the two lines into
   the editable field, or type the Task JSON optionally followed by a space
   and the Run ID. Verify the execution device and choose **查询进度**.
   A Task-only lookup uses `Context` after the selected store advertises
   `task_context: 1`. It shows current progress and any separately authorized
   Shell bindings. Older peers return `Inspect` progress only. Select
   **查看这次运行** to pin a visible Run. A subsequent revision cannot
   silently switch the selected Run.
3. Check the selected run's status, revision and results. **核对完整编号与摘要**
   expands full identifiers and digests. Compact labels are hints only.
   The optional copy button uses unabridged values from a still visible
   result, excluding the goal, criteria, body and identity credentials.
   Pending reconciliation stays visible as uncertainty.
   A read never reconciles, retries a side effect or changes an assignment.
4. Choose **核验并预览正文** on the desired artifact. A separate read grant
   is required. The desktop verifies the full versioned reference, length,
   kind, run and input against the received bytes. It displays plain text
   only. The viewer never executes or navigates response data.
5. **查看任务关联** explicitly requests the current Task phase and revision
   alongside the selected Run. A historical run never replaces the selected
   reference with the latest one. The service filters the selected goal,
   criteria, readable sessions, exit and handoffs as described in
   [durable tasks](durable-tasks.md). This section cannot attach to a
   session or decide a review. Closing this section stops the extra read.

## Explicitly resume the current Shell

Use the Task reference **without** a Run number. Under its current revision
choose **只读查看终端**. A separate, live terminal read grant is required.
Historical bindings are informational. The grant owner must explicitly
withdraw any previous writer and grant the receiving device write access
before it can use **接管输入**. Choosing it can supersede a writer with the
same attachment. Closing the view or **结束控制** releases the client link
without stopping the remote process or changing its durable grants.

The foreground view shares the selected endpoint and serializes task reads
and terminal operations. Both sides of each operation check the same Task,
store generation, revision, execution device and Shell generation through
the live context. The terminal service independently checks its grant and
writer lease. Task checks and terminal dispatch are separate RPCs. A revision
change racing a dispatched input cannot retract it or move it to a new Shell.
A failed view requires explicit selection to reattach. Losing focus closes
the view, and stale responses cannot restore it. The task field remains
editable if terminal access ends.

The existing desktop terminal engine renders an 80 × 24 viewport. The
attach response does not specify size. There is no PTY resize, interactive
key forwarding, automatic terminal response or clipboard read. The control
field sends one UTF-8 line plus carriage return on an explicit click.
Only a matching request, digest, generation and grant can confirm delivery.
After three automatic receipt checks, use **按原编号核实** for a further
bounded check. Pending receipts are in memory in this pane. They prevent a
second send on the same binding while unresolved, including after hiding
and reopening that view. Closing the pane or exiting the process discards
the pending lookup. Inspect the actual result before deciding to type any
new command. No view reconstructs or resends old inputs.

### Isolated terminal check

Use a private, short temporary directory and the same revision of the
gateway executables used by `tests/tasks/vertical.py`. These tests create
their own temporary identities and real PTY on loopback.

```sh
export KHOR_TASK_TEST_BINS="$PATH_TO_ISOLATED_BIN_DIRECTORY"
cargo test --locked -p khor-desktop --features task-results --lib receipt_client
cargo test --locked -p khor-desktop --features task-results --lib receipt_client::shell::live -- --ignored
```

The second check verifies a read-only second device, an explicit transfer,
one command producing the original Shell PID exactly once, then terminal
withdrawal with progress retained. It exercises the production Viewer and
RPCs. Native window layout, hardware input and WAN latency need separate
acceptance. A QA-only `observe` action can open the current read-only view.
It cannot take control, send text or read the screen into a report.

## Limits and mixed versions

- Only a user action starts a foreground observation. One operation at a time
  checks the original Run every 2.5 seconds for up to 90 seconds. The entire
  operation including connection setup has a five-second budget. Progress
  lasts at most five seconds from the corresponding Run request. Transient
  errors leave the editable field and other tasks in place. Loss of window
  activation or visibility, navigation, editing and explicit denial discard
  affected data and cancel pending display updates. A late reply cannot
  restore a hidden or expired preview.
- `task_activity: 1` in the selected generation’s `info` response permits
  one read-only `activity` query in place of each Run query while expanded.
  Negotiation is scoped to the open connection and store generation.
  Replies are independently checked against the exact task, run, selected
  artifact versions and session generations. The details can expire before
  progress. A late refresh cannot reopen a hidden or expired section.
  A reader on an older host keeps reading progress, without sending an
  unsupported action. Older clients still receive the original Run shape.
- The existing `body` operation keeps its wire format. An optional
  `body_check: 1` in the extensible `info` response advertises a distinct
  read-only `body_check` action. The request supplies the exact artifact
  reference. A confirmed response contains only `reference` and
  `display_ms`. The host applies the original body checks and caps the
  interval at five seconds or earlier explicit grant expiry. It reads no
  body bytes and returns no credential.
- Only an explicitly opened, still visible version may continue via that
  check. A progress reply alone never extends a preview. A denial clears
  the preview while progress can remain visible. Revocation is observed
  at the next response or display deadline. There is no push channel.
  After an explicit body read the viewer checks the exact Run and body
  visibility on separate streams of the authenticated connection. Each uses
  its own local issue time, never the receipt time. Continuing a preview
  uses only those two metadata reads. An expired preview cannot be renewed
  by an in-flight check. A body denial with confirmed progress retains the
  healthy transport. Neither check supplies authority for another read.
  An older authority without this capability supports the same explicit
  body request, limited to four seconds per click. Older clients continue
  using the unchanged body response.

## Isolated verification

Run `cargo test --locked -p khor-desktop --features task-results --lib receipt_client`,
`cargo test --locked -p khor-host --features tasks --lib body_expiry` and the
Linux task verification in the rebuild workflow. These cover the reader
model and live authorization separately. They cannot establish rendering
or a cross-host desktop handoff by themselves.

For the real GPUI check use separate disposable identities, a controlled
response and a private directory. Run the QA build with the arguments
above plus `--acceptance-commands "$CMD" --acceptance-report "$REPORT"`.
Send each command once via the existing private QA file protocol while
the window is active and visible. Increase the serial for each action.

```json
{"serial":1,"receipt":{"action":"lookup","locator":"{\"node\":\"NODE\",\"store\":\"STORE\",\"task\":\"TASK\"}\nRUN"}}
{"serial":2,"receipt":{"action":"preview","index":0}}
{"serial":3,"receipt":{"action":"activity"}}
{"serial":4,"receipt":{"action":"details"}}
```

Use the actual isolated locator. These actions enter the field and invoke
the same user handlers without accessing the clipboard. The report's
`receipt` contains phase, artifact count and booleans for preview,
explicit checking, following and notice. The two toggle actions expose
`activity`, `historical`, `plan`, `details` and counts of visible `sessions`
and `handoffs`. Neither invokes the copy button. The report omits identifiers,
locators, digests and body bytes. Request a window image only when the
entire window contains synthetic data. Confirm denied progress, granted
progress with body denied, grant, continued visibility beyond five seconds,
withdrawal without losing progress, and eventual progress denial. Check the
original execution counter throughout. Keep raw screenshots private.

## Authorized discovery protocol (P5.3 continuity foundation)

`Info.task_discovery: 1` advertises `Discover { after: TaskRef | null }` on
that same authenticated Task service. Clients must not send this action to
older servers. The result is an array of at most 64 exact Task references,
ordered by task identifier. Start with `after: null`; use the last returned
reference for the next page, stopping on an empty page. A cursor supplies no
authority and must remain visible; after revocation restart discovery rather
than retaining the old list. The existing resource catalog is unchanged:
old catalog clients reject unknown kinds and must not receive task entries.

Discovery applies the same transactional progress visibility rules as
`Inspect`, plus the creator's current pairing admission fence. It returns
neither goals, criteria, body bytes, hidden placeholders nor hidden totals.
Tasks without Runs are included. Opening a reference must still invoke
`Context` (or older `Inspect`); discovery never authorizes body reads,
terminal input, review decisions or execution. It cannot resurrect tasks
whose creator was revoked and re-paired. Discovery reads only the existing
bounded task-head key range, so pre-existing stores need no schema rewrite;
private definitions, artifacts, sessions and Run rows are not scanned.

Choose **发现授权任务** on the existing remote Task pane to list the first
64 currently authorized references from the selected execution node. Titles
contain only a compact Task identifier. Select a row to open the original
Task via the existing Context reader, with no copied JSON or Run ID. Use
**下一页任务** for the next page. An expired page requires a fresh discovery.
The optional explicit-reference field continues to support older execution
nodes. Discovery is foreground-only, serialized with existing reads and
terminal operations, bounded to five seconds from issue, and discarded on
editing or loss of visibility. An error affects the list notice only.

Remote verification for this change: `cargo test --locked -p khor-task-store
--test records` and `cargo check --locked -p khor-host --features tasks`.

Additional checks: `cargo test --locked -p khor-host --features tasks --lib discovery_rechecks`,
`cargo test --locked -p khor-desktop --features task-results --lib discovery`.
On macOS also build `cargo build --locked -p khor-desktop --features task-results`.
Use disposable three-device identities (phone creator, execution node, second
reader). Create a Task with no Run from the phone, explicitly grant progress
visibility on the execution node, disconnect the phone, discover and select
it on the second desktop. Check original reference and revision, current
Shell read binding, separately granted body preview, and progress withdrawal.
Then revoke/re-pair the creator and verify discovery omits the old Task.
No new task, run, input, grant or review may be created by these reads.
Native rendering, live discovery across physical devices and WAN behavior
still require the coordinator's remote acceptance; source tests alone do
not establish them.

The QA-only read actions can also drive this path without a locator:

```json
{"serial":1,"receipt":{"action":"discover"}}
{"serial":2,"receipt":{"action":"select_task","index":0}}
```

`discover_next` requests the next still-visible page. The report adds only
`discovered_tasks` and `discovering`, never Task identifiers or titles.
Selection is resolved from the currently authorized page and invokes the
same Context lookup handler as a real row click. Keep synthetic fixtures
small so the intended row can be verified by the independent task store
fixture; discovery sorting is by exact Task ID, not creation time.

### Foreground discovery renewal

While its page remains visible, the list coalesces one same-page read at a
time, starting halfway through its five-second proof. A successful response
receives only its own issue-time deadline. It can replace the page only
before the previous proof expires; a late reply cannot reopen it. Expiry,
editing, navigation and visibility loss drop the response receiver. Manual
page selection discards any earlier refresh. A denied or changed authority
clears only this list; a transient refresh failure retains the original
proof until its original deadline, without renewing it.

Discovery has lower dispatch priority than ordinary task reads and terminal
operations. An arriving terminal command, attachment or task query cancels
an in-flight metadata read before proceeding. No terminal Input is cancelled
or replayed. The list may therefore expire under sustained terminal traffic;
use an explicit discovery when ready. A discovery failure does not retire an
existing terminal or clear independently authorized progress or body views.

A repeatable synthetic offline-creator → discovery → Context → Run/body-policy
real-window driver is documented in
[Task discovery GUI acceptance](../../tests/desktop/TASK_DISCOVERY_GUI.md).
It reuses the existing owned-window cleanup and exposes only route metadata
to the desktop. `current_run` is a QA-only action selecting the Run already
present in the current Context; it accepts no Task or Run locator. Physical
iPhone lifecycle acceptance remains separately identified in that guide.
