# iPhone terminal host

This source-only UIKit adapter mounts the shared Rust terminal engine. It
targets arm64 iOS 18 or later. The device build uses the [authenticated mobile client](../../mobile-transport/README.md).
A new installation can create its own private identity and select authorized
resources without an imported profile. The lab still supports explicit
selections in Application Support/mobile-selection.json or mobile-targets.json.
No endpoint, grant or shell is built into the app.

## Build on the Mac builder

Use an Apple Silicon Mac with Xcode, an iOS Simulator runtime, Python 3 and
the workspace Rust toolchain. Install the matching targets if missing.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
apps/mobile/ios/build.sh device
apps/mobile/ios/build.sh test
apps/mobile/ios/build.sh remote-test
apps/mobile/ios/build.sh task-test
apps/mobile/ios/build.sh enroll-test
apps/mobile/ios/build.sh approval-test
apps/mobile/ios/build.sh simulator
```

The device command compiles the Rust static library, imports the checked-in
C header and links an **unsigned** iPhone app under
`target/khor-ios/iphoneos/`. It does not install, sign for distribution or
publish an app. The simulator command uses a fresh disposable simulator and
deletes it on exit. On success it saves a snapshot of the test view alone
to `target/khor-ios/evidence/terminal.png`. Set `KHOR_SIM_DEVICE` to an available device type if
the default iPhone 17e is unavailable. Apple builds of the pinned
`ghostty-vt-sys` use its checksum-verified XCFramework.

## Integration contract

- Keep UI and terminal engine calls on the main actor. The remote client
  serializes foreign calls off the main actor. Rust network futures are
  polled on a dedicated Tokio worker to avoid the small Swift executor stack.
  After authenticating a grant, attach the
  authority and its observed access to `TerminalSession`. Keep the returned
  `TerminalBinding` alongside that subscription. Deliver output or access
  changes using the **captured** binding, never the latest global binding.
- The view accepts whole UTF-8 commits of up to 1024 bytes. A larger paste
  fails before enqueue. Marked text remains local until committed. Input,
  device responses and geometry use separate writes. The transport must
  enforce its own capability and generation checks at the final write and
  discard queued data on disconnect. Reject a write if the route cannot
  accept it immediately. The adapter never replays rejected input.
- Scene deactivation hides and clears the native surface and composition.
  On activation or a transport change, complete `revalidate` with a fresh
  authorization and the same callback binding. For a change of authority,
  attach a new grant. Use `revoke` on the current subscription to destroy
  parser state and scrollback. Old callbacks cannot authorize a replacement.
- `TerminalController` draws sparse snapshots with shared semantic tokens,
  supplies native marked-text input, touch keys, pan scrolling and bottom
  navigation. A suspended or disconnected view cannot write through a prior
  route. The renderer does not create an identity, network connection or PTY.

## What the simulator tests prove

The test target uses UIKit marked-text APIs to commit a Chinese phrase. The
test runner checks the committed bytes and sends them to a fixed shell reader
on a real Mac pseudo-terminal. Its ANSI prompt and output pass through the
same Rust engine and Swift viewport used by the device build. The simulator
sandbox carries these test bytes only. No listener is opened. The test also
checks scrollback, read-only suppression, duplicate and stale callbacks,
revocation, route rejection, oversized input and clearing uncommitted text.

The separate `remote-test` target provisions two private identities, opens a
real authenticated QUIC view into a Mac test Node, types in its PTY, reads
a 20 KiB selected file across a simulated inactive/active callback, then
forces a path-change callback. It checks the unchanged Shell PID, one side
effect, rejection of stale bindings and screen removal after actual grant
revocation. Only a synthetic command and the isolated Shell prompt appear
in `target/khor-ios/evidence/remote.png`. The simulator sandbox contains the
test selection, device identity and test verdict. It carries no terminal
input, file payloads or remote output between peers.

Separate deterministic controls exercise delayed and permanently unknown
input receipts, bounded same-number verification, initial refusal, temporary
read failure, retry with retained history and confirmed revocation. Retry
does not resubmit a command. The UI preserves the old frame only during a
foreground reconnect to the same authority. Backgrounding always hides it.

Physical typing, hardware keyboards, text selection, a real lock/unlock,
Wi-Fi ↔ cellular, cross-host onboarding, remote resize,
device replies and energy use remain separate acceptance items.

## Pair a new installation

1. Open **添加执行设备** on the task list, choose **创建设备身份** and copy
   the public ID. The private key stays in the installation's private store.
   Have the other operator verify and admit that public ID, for example
   with `khor-peer pair "$store" "$phone_id"` on an isolated executor.
2. Choose **添加执行设备** and provide the executor's public ID. On a fresh
   installation choose **直连** for an explicit local unicast IP with port
   zero and a reachable peer IP and port, or **公共中继** for the HTTPS
   relay origin agreed with the executor. The public relay can observe
   connection addresses and traffic volume. The origin applies to the
   current selection only. Select a route again when reopening the picker.
   A provisioned network policy takes precedence. Relay-only policies require `relay` for both. The form accepts no secret,
   trust token, command or private key. An invalid or disabled local policy
   cannot be bypassed through the public relay form.
3. Check the full ID returned on the confirmation page against the trusted
   device. Confirm within 60 seconds. Cancellation or leaving the app before
   confirmation discards the pending local admission. The operator can remove
   the pair locally by swiping the row and confirming removal.
4. Select an admitted device and verify its route. The live catalog only
   offers granted sessions and confirmed files. Choose a read-only view or
   control when available. Optionally select a file. Tap Done to return to
   the task list. No task, writer or file read starts on selection.

The isolated `enroll-test` starts with an empty simulator installation. It
drives the native controller actions, including a cancelled preview, explicit
confirmation and a separately granted real Shell and file over loopback QUIC.
It captures `device-picker.png` only on the new disposable simulator. It
also checks terminal withdrawal, task progress without terminal authority
and local pair removal. This does not exercise physical touches or a remote
approval flow. All paired IDs and session IDs in the capture are disposable.

### Separate relay-only enrollment fixture

Run `apps/mobile/ios/build.sh enroll-relay-fixture` to build the test app
under `target/khor-ios/enroll-relay-fixture/`. The command does not install
or launch it. Use only a newly created disposable simulator. Keep the
execution Host, grants and paired identities isolated, and keep the relay
operator's own configuration on the executor. Never transfer signing
material, auth tokens or a device secret.

Use the same step markers as [the local driver](Tests/enroll_smoke.py).
Before launching with the one-use lab nonce, put the known executor pin in
`Documents/expected-relay.json`. Its fields are the independent public
`node`, `bind` and `hint` both set to `relay`, and `publicRelay` set to
the credential-free HTTPS origin. The fixture consumes the pin before
publishing its disposable actor to the driver. Supply an identical
`Documents/peer.json` after the remote operator admits that actor. Mismatch
or a pre-provisioned network file fails the test. The fixture creates the
Task only after separate terminal and file grants. Record stage outcomes
without device IDs and dispose of both isolated identities and the simulator.
This route does not exercise a physical phone, its radios or keyboard.

### Physical acceptance still required

Use a development-signed isolated installation and a separate execution
Host. Operate the normal picker without test files. Confirm the public
identity, verify the empty catalog, then issue time-limited terminal and
file grants on the Host. Select those resources, create and bind a Task,
and compare the returned session and generation on the Host. Enter a
Chinese phrase with marked-text composition and verify exactly one delivery.
Lock and unlock, move between Wi-Fi and cellular with the same process and
check that old callbacks cannot type. Test a file read, withdraw the
terminal grant, and verify the screen clears while Task progress remains
available. Remove the pairing and retire the test grants and identities.

## Task workbench

The device and normal simulator builds start in the same UIKit task list.
The user selects a paired executor and a terminal. The list displays the
executor's Task phase and the current revision's latest Run phase when known.
A denied terminal does not by itself hide independently authorized progress.
The client rechecks the same task and revision before showing this status.
A pending Run is never displayed as a pending approval.
Creating a task records
its request ID on the phone before Submit. The list can look up a pending
request, inspect a saved task, or open a known Task by store generation and
ID. It never retries a submission or changes devices on its own. A local
journal stores the user-entered label and identifiers using iOS complete
file protection, without terminal output, grants or file contents.

Binding requires a separate tap and a currently granted terminal. The user
then opens that exact Task revision. After a gateway restart, a previous
writer cannot automatically reclaim control. Return to the list, select
the saved task, verify the current revision and tap Open. The gateway can
grant a fresh view of the original running PTY. A new revision needs a new
explicit binding. The file button previews up to 16 KiB from a separately
authorized file on the same executor. It is not a Task artifact. A retired
terminal binding clears the preview. The app does not continuously renew a
file preview after its initial read.

`task-test` uses disposable identities and a real gateway, Task store and PTY
on one Mac. It drives the production controller methods. It requests a gateway
restart and grant withdrawal through test-only flags inside the simulator.
It records `tasks.png`, `task-terminal.png` and `task-file.png` in
`target/khor-ios/evidence`. All contents come from the isolated lab. The
test invokes lifecycle callbacks programmatically and does not validate
physical interaction, a real device lock or switching cellular networks.

### Manual simulator provisioning

From the repository root, build `apps/mobile/ios/build.sh simulator`, then
run `python3 apps/mobile/ios/Tests/prepare.py create`. It returns the new
simulator ID and the public identity of the lab device. Configure a separate
isolated executor with this public identity and an explicit terminal grant.
Use `khor-task init` to initialize its Task store and
`khor-task serve "$store" "$bind" "$runtime"` for the gateway. The executor
provides the public node ID, the session and its current generation, and
an address reachable from the simulator. Set `bind` to the simulator's
specific unicast address with port 0. Wildcard addresses are rejected.
A preconfigured relay-only lab can use `bind=relay` and `hint=relay`.
Do not transmit a private key.

```sh
python3 apps/mobile/ios/Tests/prepare.py select "$sim" \
  --node "$node" --session "$session" --generation "$generation" \
  --bind "$bind" --hint "$hint" --write --file document "$file_generation"
xcrun simctl launch "$sim" dev.khor.rebuild.terminal
```

Omit `--file` if no file was shared. Omit `--write` for read-only selection.
Use `--append` to add another explicit target before launch. The provisioner
accepts only its own fresh simulator and does not issue any remote grant.
The normal app does not run a test command. Shut down and delete that
disposable simulator after acceptance. Revoke the lab grants and remove
the executor fixture independently.

### Driven cross-host acceptance

`task-fixture` is a separate simulator-only binary. Its only supported
target is a new, disposable PTY in an empty private lab directory with a
new identity on each side. Use neither a personal Shell nor a persistent
grant. The fixed commands append one byte to `task-output` and print two
markers. Both commands execute on the granted machine.

1. Run `apps/mobile/ios/build.sh task-fixture` and then
   `python3 apps/mobile/ios/Tests/prepare.py create --task-fixture`.
   Record the simulator ID and public actor. Configure the isolated
   executor and network policy separately, as for manual provisioning.
2. Publish a file named `document` containing exactly the output of
   `printf 'Khor mobile preview\n'`. Grant its read and the isolated
   terminal's write access to that actor. Keep the file TTL long enough
   for the first preview. The same-host test uses 60 seconds.
3. Run the `select` command above with both `--write` and `--file`. Replace
   manual launch with the command below. A matching lab marker, single
   profile, fresh journal and an exclusive approval are required. Swift
   consumes that approval before creating a task. Keep the launcher
   running until it reports the Documents directory. Only the explicitly
   identified disposable simulator is captured. The launcher waits for
   each screen to become visible, obtains the composited system image and
   writes it atomically. The fixture checks separate regions for title,
   navigation controls and content. Transparent or uniform captures fail.
   A bare `simctl launch` cannot drive this acceptance test.

   ```sh
   python3 apps/mobile/ios/Tests/prepare.py start "$sim" \
     --confirm-node "$node" --confirm-session "$session"
   ```

4. Monitor the returned Documents directory. When `restart` appears, restart
   only that Task gateway at its original address, wait for readiness and
   touch `restarted`. Keep the Node and Shell running. Do **not** regrant
   the temporary file. The second preview must receive the executor’s
   explicit file refusal. A timeout, skipped action or stale completion
   cannot satisfy this assertion. Verify the terminal remains usable. At `revoke`, withdraw the terminal grant. There are 180
   seconds for each external action.
5. Require `task-result` to contain `PASS`, a matching original Shell PID
   and `task-output` containing exactly `X`. The three screenshots are in
   Documents. If the run fails, inspect `task-phase.json` for the stage,
   preview outcome and connection state. This simulator-only diagnostic
   contains no identities, tokens or content. Capture only these controlled artifacts. Confirm the
   executor's grant removal, close the temporary PTY, stop the isolated
   processes, shut down and delete only the created simulator. No grant,
   simulator fixture or writer should remain live after the test.

`task-test` enforces the same one-shot approval and checks both wrong-target
and duplicate-start rejection before driving the loopback test.

## Review an authorized request

Build the ordinary `simulator` or unsigned `device` target. From **执行设备**
choose the paired Task authority, enter its address and choose **查看审批**.
This does not require a Shell or file grant. The approver can accept or
decline a specific, unexpired request. Review status survives a lost reply
on the authority. Returning to the screen only queries the existing request.
The current operation is an isolated fixture publication. No publishing
adapter is enabled or invoked by the app.

The [cross-machine walkthrough](../../../docs/architecture/approval-inbox.md)
describes owner setup and independent receipt lookup with the regular CLI.

The simulator-only `approval-test` uses a separate, newly paired reviewer
with no Task body, Shell or file rights. It exercises the production UIKit
controller handlers over authenticated loopback QUIC, including decline,
replacement, stale confirmation, approval, foreground lookup and withdrawal.
It does not simulate physical touches or authorize real publication.

### Continue a Task while the phone is offline

Create a new Task here and bind the selected writable terminal. Tap
**选择执行出口** to list the execution device's currently authorized fixed
routes. Select a route, check its executor, exit device and fixed target,
and enter an encoded relative path such as `/report`. **创建版本并执行**
saves a second revision of this Task and requests one HTTP GET. The
terminal stays on revision 1. This action does not execute a shell command
or authorize a new session. An imported Task ID is query-only here.

The app journals the request ID, operation number and expected revision
before sending. It never stores the path or grants in that journal.
Tap the Task again to check the original operation. After a cold launch
open the paired execution device and choose **查看已提交任务**. Checking the
original request requires live Task authorization, even if the original
terminal is gone. This screen cannot reopen a Shell. Tap **复制任务引用与执行编号**
to copy the exact Task JSON and Run ID on two lines. The local pasteboard
entry expires after 60 seconds. An unanswered request remains unconfirmed. The two-step update can
leave a ready revision without a Run. A second device needs separate
progress and exact artifact grants from the owner to verify delivery.

Run `apps/mobile/ios/build.sh detached-test` for a fresh isolated simulator
with a temporary phone profile, gateway, fixed exit, and CLI viewer. The
driver terminates the app with the fixed GET outstanding, observes the
same Run independently, verifies the one delivered artifact body, revokes
the viewer grants and Shell, removes the bootstrap selection and relaunches
to look up the original Run. Use `apps/mobile/ios/build.sh detached-blocked-test`
to close the target after the first byte. Both devices must observe the
original Run waiting for reconciliation, without a new GET or a claimed
artifact. `detached-fixture` builds only the simulator control binary. It requires a
single-use pin for the exact isolated selection and route. Neither command
is present in `device` or the ordinary simulator app. This lab does not
cover physical lock/sleep, background execution by iOS, arbitrary commands,
multiple bound Shells or a real WAN handoff.

#### Reproduction record, 29 December 2026

Revision `ca64248122a2a1140807303f29a070fbc2e940b0` ran on Apple Silicon
with Xcode SDK 26.5. Two freshly created iPhone 17e simulators used iOS
26.5. Each contacted a real Task gateway and a separate exit over
authenticated loopback QUIC. The companion CLI used a fourth identity.
The successful and truncated runs each saw one GET, an independent
`working` observation with the app terminated and successful lookup of the
original operation after terminal access was removed.

| Command | Evidence in `target/khor-ios/evidence/` | Observed |
| --- | --- | --- |
| `apps/mobile/ios/build.sh detached-test` | `detached.json` | `results_available`, two artifact references, one verified HTTP body, separate body and progress withdrawal |
| `apps/mobile/ios/build.sh detached-blocked-test` | `detached-blocked.json` | `needs_reconciliation`, zero artifacts, no delivery confirmation, progress withdrawal |

The [Rust transport lab](../../mobile-transport/README.md#detached-fixed-route-get)
also passed both cases. All six mobile transport library tests passed with
`p2p` enabled and Clippy passed with warnings denied. The unsigned arm64
`device` binary linked against iOS 18 or newer. No phone signing, device
installation or external network was involved in these checks. The
simulator result covers UIKit controller actions. Physical input, lock and
network changes still need independent verification.

### Device QA evidence (development signing only)

Compile the ordinary GUI app with `-D KHOR_DEVICE_QA` to enable a local
`Library/Application Support/device-qa.json` journal. Do not enable it in release
builds. Retrieve the file from the development app's data container using Xcode
Devices and Simulators (Download Container), or `xcrun devicectl device copy from`
with `--domain-type appDataContainer --domain-identifier <development bundle ID>`
and `--source 'Library/Application Support/device-qa.json'`.

The journal retains the latest 256 fixed-name events (under 64 KiB), overwrites
atomically, and contains only monotonic elapsed milliseconds. It resets on app
process launch and never records user text, file data, addresses, or identifiers.
Pair and operate the app normally; the flag adds no test shortcuts. Match
`reconnecting`/`recovered`, `fileStarted`/`fileCompleted`, and receipt events to
manual scenario notes. These are application completion times, not packet times.
`actual_route: unavailable` and `first_network_packet_ms: null` explicitly mean
this ABI exposes neither actual transport path nor first network packet time.
A successful recovery uses the existing client's suspended session proof; the
journal itself does not establish remote process identity or prove non-replay.
Use the remote transport regression suite for those invariants. Unpaired events
may represent cancellation/failure. Remove the dev app container after exporting
needed QA evidence. Normal builds compile out every journal call and writer.

Use `bash apps/mobile/ios/build.sh device-qa` for an independent unsigned
ordinary GUI artifact at `target/khor-ios/device-qa/KhorTerminal.app`. Development
sign/install it through the existing device workflow. This entry enables Swift
`KHOR_DEVICE_QA` and Rust `native,device-qa`; `device` remains unchanged. It adds
no simulator commands, pairing shortcuts, upload or network probes.

In this opt-in build, successful existing request JSON may carry `_device_qa`.
The C structs/version/page layouts remain unchanged. Each `response` journal row
names only a fixed operation, selected path **after that response** (`ip`, `relay`,
`peer`, `unknown`), local successful request completion milliseconds, and whether
it is the first successful read after open or reconnect. Reads after recovery
reset this marker. Failed calls do not claim successful response timing.
The sample reads the existing terminal connection's selected iroh path; it is
not inferred from network configuration, preferred relay or TCP/QUIC RTT. It does
not establish which path carried every byte while paths changed during a call.
Input timing includes its existing preflight and receipt work. It is application
completion elapsed time, never first packet latency. `first_network_packet_ms`
remains null; top-level legacy `actual_route: unavailable` remains unchanged.
Attach has no response body and remains unobserved. File uses a separate routing
connection, so its selected path is explicitly unknown in this first instrument.
No terminal path is attributed to File. Unknown also covers a missing snapshot
or omitted diagnostic. Select/pair/authorize/routing behavior is unchanged.

Metadata is best effort: if adding it would exceed the existing reply limit,
the original successful business JSON is returned intact. QA captures scalar
snapshots only, retains no connection and adds no requests. Ordinary builds
compile out response capture, timing, JSON augmentation and journal consumption.
The host selected-terminal wrapper only forwards the existing identity-free
route evidence. No address, relay URL, identity, authorization, packet or text is
passed into this journal. Export remains manual from the app container.

Remote verification (not run in the source-only checkout):

```sh
cargo test --locked -p khor-mobile-transport --features native,device-qa device_qa_is_allowlisted_and_cannot_overflow_business_reply
```

For simulator journal controls, run `bash apps/mobile/ios/build.sh remote-device-qa-test`; these controls check fixed path decoding, 256-response
64KiB capacity and the first-read marker after reconnect. This is separate from
the ordinary device-qa GUI and does not constitute real-device network evidence.

Diagnostic sampling is bounded independently of terminal polling. The first
successful read after open/reconnect, a changed selected path and non-read
operations are retained immediately. Identical subsequent reads are aggregated
at a fixed five-second cadence; `aggregated_reads` counts suppressed samples.
There is no timer or delayed read task: a later response emits the summary, so
closing the view schedules no diagnostic work. Response rows occupy at most 128
of the 256 journal slots, preserving space for lifecycle events. The MainActor
handoff has one bounded 32-scalar mailbox and at most one queued drain; overflow
keeps the earliest 31 pending samples and the latest sample instead of queuing
unbounded tasks. Journal I/O retains its existing single-writer/dirty-snapshot
coalescing. This is diagnostic sampling, not a lossless per-request trace.

For File and unknown paths, Rust returns the original JSON allocation unchanged;
known paths append only a small serialized scalar suffix, never reparse or
serialize the business payload. Swift also skips metadata decoding for File and
local operations. Near-limit replies still omit metadata rather than fail.
The simulator controls cover the five-second boundary, changed path, first read,
key operations, lifecycle reservation and mailbox bound. Normal builds compile
out the sampler, mailbox, metadata decoder and writer.

### Input burst fairness regression

On the authorized macOS simulator build host, from a clean checkout:

```
bash apps/mobile/ios/build.sh remote-test
```

`RemoteTests.swift::runInputFlowControls` uses the actual RemoteTransport drive
with a separate actor backend. Sixteen queued CR commands must retain their
individual payloads and permit a read after at most eight write RPCs. This is a
negative control for the previous drain-first loop, not evidence of real network
latency. The same run then checks adjacent Chinese commits coalesce, CR/escape
stay separate, invalid UTF-8/control classification, and the original 32-event
queue capacity. Existing delayed receipt/reconnect/revocation controls still run.

To reproduce red independently, use baseline `841e0c928` plus test-only commit
`24c9a9c24`; run the same command in an exclusive checkout. It must fail at the
new burst control (16 writes before a read). To reproduce green, use the fixed
branch and run the identical command with a fresh test root per the existing
smoke harness. Do not count a build or a zero-test run as regression execution.
Neither simulator run was executed in the source-only workspace.

Only already queued same-binding compatible text coalesces at dequeue, ≤1024
bytes. Queue admission still counts original events (32). CR/LF, escape, delete,
Unicode Cc/Cf/Zl/Zp scalars, invalid UTF-8, resize and terminal-response events are boundaries.
There is no batching timer. A pending/unknown write is never modified or replayed;
new binding/disconnect clears queued events. Eight RPCs is the maximum write
burst, not a requirement to wait for eight keys; an empty queue reads immediately.
A read can still take its original protocol timeout. Slow-read results must pass
the existing post-await binding and authority checks before display.

Lifecycle completion regression: test-only `5394ab92a` on `814ecbf21` gates a
Receipt completion while MainActor backgrounds or revokes the binding. No Read
may be issued after that completion. A separate Read gate returns `STALE` after
background changed the binding; the hidden viewport must remain empty. These
run in the same `remote-test` command. The follow-up fix schedules fairness only
at the lifecycle-checked loop head, retains explicit retry priority, and checks
post-read lifecycle before updating burst counters or rendering. Gate callbacks
execute before returning the actor operation; sleeps only allow observing the
completion, not select the fault timing. Source-only review did not execute them.

For a strict independent lifecycle red run, use a clean `814ecbf21` checkout and
copy only the latest `Tests/RemoteTests.swift` from this branch into it before
running `remote-test`. The latest test freezes its read counter inside the
Receipt gate, avoiding an unrelated idle-read race while installing the gate.
Keep product RemoteTransport.swift at the old revision for that negative control.


### Explicit automatic Direct/Relay choice

The existing connection chooser now also offers **自动直连与中继**. On a fresh
pairing or a local change of a paired device's connection, it asks only for the
execution device ID and a chosen HTTPS relay origin. The mode is local and
in-memory; invitations, Task locators and persisted Selection data cannot enable
it. The original fixed-address **直连**, strict **公共中继**, and existing private
network configuration path retain their meaning. The execution device still
checks pairing, grants and the original Task/terminal binding.

Directory/approval, Task and terminal launches carry the explicit
`native_auto_direct_relay` mode together. Mode changes use the existing page,
lifecycle and transport retirement fences; no unknown input is replayed. The
selected policy is not an observation of the selected network path. See the
[shared real acceptance checklist](../../../tests/mobile/NODEID_AUTO.md) for
source controls, authorized build-host entry points, two-platform real-device
steps and the remaining native recovery/interface limitations.


### Native system-network hints

Foreground platform callbacks now notify existing opted-in iroh transports through
the metadata-free `khor_transport_network_changed()` bridge. No business request,
connection, permission or route policy is created by that signal. See the
[mobile G4/G6/G7 subset and real roaming checklist](../../../tests/mobile/ROAMING.md) for source evidence,
callback/cleanup controls, build-host commands and the real-device gaps. This is
not a claim that physical 5G/Wi-Fi, IPv4/IPv6 or VPN acceptance has already passed.
