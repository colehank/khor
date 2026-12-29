# Natural file authorization expiry, independent of restart/revocation

The existing iOS `task-test` remains unchanged. Its `expired_file` result follows
a gateway restart, which discards transient catalog grants. It cannot establish
natural TTL expiry. Android's reference-only 61+61s waits concern clipboard
ownership, not file grants; its hosted gates are also unchanged.

This independent fixture reuses the production file `grant-resource` TTL,
FileRead's grant checks, the ordinary iOS preview and the validated
[single-target cleanup owner](DEVICE_HANDOFF.md). No product code, permission,
timeout, clock, backend default or CI workflow changes. There is one original
Node/Host/Shell and one file publication. No HTTP target, extra executor or
desktop reader is started.

## Run on the authorized acceptance host

First use aligned frozen `khor-node`, `khor-session-host`, `khor-route`,
`khor-peer`, `khor-task` and `libkhor_mobile_transport` (`p2p`) binaries for the
real ABI/QUIC/PTY counterpart:

```sh
python3 -BS tests/mobile/file_ttl.py headless \
  --bin "$QA_BINS" --root "$NEW_EVIDENCE/file-ttl-headless-01"
```

Then on the isolated Mac build/Simulator host:

```sh
export CARGO_TARGET_DIR="$QA_ROOT/target"
export KHOR_SIM_DEVICE="$PINNED_SIMULATOR_MODEL"
bash apps/mobile/ios/build.sh file-ttl-test
```

The latter builds a separate `file-ttl-fixture` artifact, creates a new
`Khor-P45-*` UDID, installs only there and runs the matching one-shot Swift
fixture. It retains private evidence under the printed target's
`khor-ios/file-ttl-evidence.*/run` tree and deletes only its newly created
Simulator through the existing shell trap. No phone or existing Simulator is
selected. `file-ttl-fixture` is the build-only variant for an already coordinated
isolated run; `--sim` is restricted to the explicit fresh test UDID, its booted
test name and empty installation. All identities/data are synthetic. Automated
Swift input is not hardware/system IME evidence.

## Strict sequence and facts required

1. Start the original Shell and publish the synthetic file once. Grant only
   terminal write. The same selected file must be denied while ungranted,
   without retiring the independently authorized terminal.
2. Through the normal Task controls, create/bind a Task to that existing Shell.
   One Input writes the original PID and exactly one `X`; query only its original
   receipt. The terminal's split output marker cannot pass from command echo.
3. Only after the terminal is ready, issue **one** 15,000ms file grant. There is
   no initial long file grant, refresh, revoke, republication or gateway restart.
   The UI must actually read the expected file while that grant is still live.
   Close the preview and require its retained text to clear before the next read.
4. Wait for the original recorded `until_ms`, using both host wall time and
   elapsed monotonic time. A baseline already expired, a discontinuity over 100ms
   between those clocks or a stalled clock fails. The clock observation starts
   before gateway startup, staying stricter than its 250ms backward-clock refusal
   tolerance so that refusal cannot masquerade as TTL. The host clock is never set.
   This is a new test grant lifetime, not an extension of any business deadline.
5. Reopen the same file on the same terminal binding. Only the exact
   `KHOR_TRANSPORT_FILE_DENIED` / preview `.denied` result passes. Timeout,
   unavailable, stale Task or terminal retirement is failure. Previously cached
   content cannot satisfy the new read.
6. The original terminal must still read output and accept one explicitly new
   Input, producing exactly one `Y` in a separate synthetic file. Its original
   `X` and original receipt bytes must be unchanged. Query the original Task
   again; the iOS test returns normally to the list and invalidates its displayed
   entry before inspecting the persisted original Task, so an unchanged row or
   disabled inspect callback cannot masquerade as a successful read. No new
   Shell is created/opened.

Throughout the grant interval the controller pins the complete catalog/grant
record and its file identity, original file inode/size/mtime/ctime, session
record and original owning process handles. A changed grant ID, admission,
deadline, publication generation, gateway epoch, file replacement, process
restart or session change fails. The grant is neither removed nor edited after
expiry. Authorization metadata is read only in the private owned fixture and
never included in public output. This distinguishes natural expiry from the
older restart or explicit-revocation cases.

The Task query envelope retains its original unbound selection. Only terminal
Open receives a separate deep copy with the exact original Task, Store, Shell,
generation and revision-1 binding. The Task ABI intentionally rejects a
terminal-bound selection; attaching must never mutate later Task queries or
strip a binding from an already contaminated query to make it pass.

## Evidence and limits

Only exit 0, final `scenario_and_cleanup_complete`, `result.json` with
`passed=true`, and `fixture-cleanup.json` with `confirmed=1`, `ended=1`,
`failures=[]` constitute success. The results record fixed facts and bounded
durations/counts, not IDs, origins, grant values, file or terminal contents.
Keep the raw private evidence root for review, especially on failure; never
discard an unconfirmed cleanup or start another session to hide it.

The overall fixture lease is 180s. Individual UI observations stay 20s; the
multi-step cold setup checkpoint is separately bounded at 90s. These are harness
coordination limits and do not reallocate a product request's existing 5s/8s
budget. There are no retries of an Input or a failed file read. The last fixed
phase is retained when cleanup starts. Hard kill/crash recovery uses the same
original-root cleanup command as DEVICE_HANDOFF.md.

This is source plus executable acceptance tooling, not a claim that the real
Simulator/binaries have already passed. Physical iPhone/network/IME and Android
remain independent acceptance; Android keeps the genuine hosted-only boundary.

Source-only controls (no binary, device or system-clock operations):

```sh
python3 -BS -m unittest discover -s tests/mobile -p test_file_ttl.py
python3 -BS -m unittest discover -s tests/mobile -p test_device_handoff.py
python3 -BS tests/runtime/fixture_cleanup_test.py
bash -n apps/mobile/ios/build.sh
```

UIKit observation: terminal readiness also requires the original key window and
completed navigation/presentation transitions. Each file response must be on its
settled, visible original preview before dismissal; the existing dismissal wait
requires `viewDidDisappear` retirement, cleared text and the settled original
terminal. These are conditions within the existing 20s observation waits, not
new sleeps, repeated reads or expanded deadlines. Fixed request/response/dismiss
failure phases distinguish a UIKit presentation failure from a file denial;
only the exact original `.denied` still proves absence/expiry of the file grant.
