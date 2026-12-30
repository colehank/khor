# Clean normal mobile slice on the #184 candidate

Base `cd3d71162`; reference `d98ff2562`. This branch ports normal mobile fixes
without the B1 qa-input-event experiment. The original experiment/branches are
retained. No Node/Host/Protocol event provider, feature, default policy, wire
protocol, renderer switch or runtime dependency is imported. No merge, push,
deployment or release is performed by this preparation.

## Logical commits

| Commit | Scope |
| --- | --- |
| `7bad87797` | Rust remaining operation budget, original receipt fence, typed-authority priority and deterministic unit controls |
| `04d59bf73` | Normal Swift batch deadline, original-number explicit check, lifecycle and unsent-edit correction; nine slow plus two interruption controls |
| `1a1199126` | QA-only scalar timing, schema-2 journal and strict capture; ordinary builds unsampled |
| `197b343e7` | TaskRef CR/desktop continuation contracts, original receipts, owned desktop QA readiness, generic successful-End ledger |
| `7c8354568` | Native warnings-as-errors fix: assert first presented=true, duplicate/empty/wrong-binding/invalidated presented=false, keeping all timestamp assertions |

The 37 paths in [CLEAN-MOBILE53-FILES.txt](CLEAN-MOBILE53-FILES.txt) are the retained
source list. 36 match d98ff2562 byte-for-byte. Only DeviceInputTiming.swift differs
by the final QA return-value assertions above; its recorder behavior is unchanged.
This is a review manifest, not a permanent hash-freeze gate. The Rust Session
has ten Unix unit-control annotations versus the base's one. Compilation and
native results remain independently owner-validated, never invented by this port.

## Mixed files, reviewed by segment

| File | Included segment and boundary |
| --- | --- |
| apps/mobile-transport/Cargo.toml | Only Tokio dev test-util/macros; no event or runtime dependency/feature |
| apps/mobile-transport/src/session.rs | Optional local within_ms; one deadline around Task verification and original request; checkpoint/restore of irreversible admission; only genuine delivered confirms; late typed StaleTask/AuthorityLost/Refused remains authoritative; deterministic controls. The file has no B1 branch. Host input_next_within already exists in #184, so no Host source port is needed |
| RemoteClient.swift | Remaining budget after actor dequeue, original batch/number retained, actual explicit lookup after expiry, bounded Read; unchanged C layout/exports and ordinary Rust connection path |
| RemoteTransport.swift | Normal absolute five-second batch, original Receipt backoff/binding/lifecycle guards and explicit lookup; exact-binding queue loss observation and pre-offer correction; separately compiled KHOR_DEVICE_QA recording. No event capability/provider selection |
| TerminalSession.swift | Existing correction epoch carried only through this Session's synchronous owned transition. Detach/new attachment/revoke resets it. QA viewport invalidation grants no authority |
| TerminalInput.swift / TerminalController.swift | Only QA timing additions relative to #184; existing IME, bracketed paste, oversize/overload and explicit correction behavior retained. No layout/token/default renderer change |
| build.sh / remote_smoke.py | Native 9+2 and explicit device-QA capture; both success/failure capture paths and original budgets retained. No B1 feature enabled |
| tests/mobile/transport.py | Generic confirmed-End ledger: no second End before final.json, still require final and both processes gone. Independent pure controls; no experimental IPC |
| Desktop macos/receipts/qa + task_context_gui | QA-only readiness from the real guard, one own-window non-business prepare, serial acknowledgment, shared 20 s, no replay. Formal activation/#183 browser behavior retained |
| TaskRef provider/tests | Declare the mobile CR stream before either branch starts; extend with desktop CR only after the real original desktop receipt/effect verifies. Ordinary phone CR and headless LF stay separate |

Historical RED hashes in the preserved deadline documentation are provenance,
not a requirement to build/enable B1. Candidate frame application remains neither
causal key echo nor physical pixels. The normal runtime behavior/authorization
fixes are the intended port; no experimental acceleration becomes default.

## Excluded, preserved independently

Do not port Node admission/input_event, Session Host event service/writer,
Protocol event messages, Host Gateway provider/capability/views, Runtime event
support, Windows event fixtures or the experimental fsync extensions. No older
snapshot replaces #182/#184 metadata/read completion, #183 browser, editor,
file routing, vendor, lock or dependency policy changes.

Experimental input_event/input_compat/input_batches/input_wait/gate-timing
runners stay on d98ff2562. Their 33 pure controls (12 batches, 8 compatibility,
4 event, 5 gate timing, 4 wait) were absent from #184; they are not relabeled as
normal release gates. Thus this clean tree has 111 mobile pure tests versus
144 in the experiment. No #184 gate or the complete accepted native 9+2 is
removed/reduced. Mixed-old-Host/event A/B acceptance remains an independent
experimental claim rather than silently becoming a pass in this slice.

## Reproduce the comparison, no build/network

These optional review commands require the two local reference objects. CI does
not depend on fetching an unpublished experiment:

```sh
python3 -BS - <<'PY'
from pathlib import Path
import subprocess
paths=Path('tests/mobile/CLEAN-MOBILE53-FILES.txt').read_text().splitlines()
exception='apps/mobile/ios/Sources/DeviceInputTiming.swift'
for name in paths:
    if name==exception:continue
    assert subprocess.check_output(['git','show','HEAD:'+name])==subprocess.check_output(['git','show','d98ff2562:'+name]),name
print('36 retained files match exactly; inspect the QA assertion-only exception')
PY
git diff d98ff2562 HEAD -- apps/mobile/ios/Sources/DeviceInputTiming.swift
git diff --exit-code cd3d71162 HEAD -- crates/host crates/protocol crates/runtime \
  apps/node apps/session-host vendor Cargo.lock apps/desktop/native/browser tests/browser
```

The final diff must be empty: baseline positive changes are preserved, not
restored from an older experiment. Only this note and its manifest are additional
paths outside the 37-file source list.

## Validation, source-only then owner-run native

```sh
python3 -BS -m unittest discover -s tests/mobile -p 'test_*.py'
python3 -BS apps/mobile/ios/Tests/slow_input_summary_test.py
python3 -BS apps/mobile/ios/Tests/interrupted_input_summary_test.py
python3 -BS apps/mobile/ios/Tests/device_qa_capture_test.py
python3 -BS tests/desktop/test_receipt_readiness.py
bash -n apps/mobile/ios/build.sh
```

Observed source-host counts: 111 + 7 + 4 + 9 + 10, all passing, with Rustfmt and
diff checks. No local Cargo/Swift or native acceptance is claimed.

On authorized Linux/macOS build hosts, use locked dependencies:

```sh
cargo test --offline --locked -p khor-mobile-transport
cargo test --offline --locked -p khor-mobile-transport --features p2p
cargo clippy --offline --locked -p khor-mobile-transport --features p2p --all-targets -- -D warnings
cargo clippy --offline --locked -p khor-mobile-transport --features device-qa --all-targets -- -D warnings
```

Windows default/p2p builds protect non-Unix compilation; Unix Session controls
are not Windows/iOS evidence. There is no qa-input-event feature in this clean
tree. Native iOS on the owner's isolated build/Simulator host:

```sh
bash apps/mobile/ios/build.sh remote-test
bash apps/mobile/ios/build.sh remote-device-qa-test
```

Use new independent target/evidence roots. Both retain the original 50 s runner,
5 s operation, original nine slow and two interruption rows. Device-QA requires
its validated bounded journal. Real PTY/effect/permission checks precede the
controlled actors; no controlled actor is a physical keyboard/slow-host result.

Use [TASKREF_HANDOFF.md](TASKREF_HANDOFF.md)'s existing exact builder/coordinator
for the same original Task on native iOS plus Desktop qa,task-results,ghostty-vt
and ordinary CLI tasks. Require original receipts, exact declared stream, single
effect/PID, read-only first, explicit handoff, withdrawal, cleanup, active visible
owned window and no replay. Simulator remains distinct from iPhone; the owner
alone handles native builds, actual devices, CI and independent QA.
