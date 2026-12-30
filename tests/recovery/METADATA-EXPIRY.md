# Metadata continuation after cancellation

The terminal gateway must recheck the original deadline/live flag before it
starts the next logical blocking metadata operation. These controls cover
PairRecord-to-session-lock, identity-to-PairRecord, and grant-to-Session.
Completed read/validation errors retain priority. A blocked syscall cannot be
interrupted by this check; its worker continues to own its permit until return.
Input persistence, original-number verification and mandatory cleanup are not
cancelled or modified.

The Unix tests reuse the existing real private-store/pairing/terminal fixture.
A task-local, test-only cue pauses after a real read. The first pair of negative
controls cancels or expires the original five-second deadline, then proves that
the next real lock open/create did not occur. A live control must create and
acquire the lock; a real grant denial must still return `terminal denied` before
cancellation. The dispatch controls use a genuinely paired and attached view,
actual KeepAlive dispatch, and an entry counter immediately before the next
real read. Each live positive must execute that read exactly once, preventing
a missing counter/hook from producing false success. Every case checks permit
ownership and strictly closes its owned fixture. No Input is replayed or issued
by these controls and no IO result/permission decision is substituted.

```sh
cargo test --locked -p khor-host --features p2p pair_record_ -- --nocapture
cargo test --locked -p khor-host --features p2p metadata_stage_ -- --nocapture
cargo test --locked -p khor-host --features p2p metadata_cue_is_not_inherited
cargo test --locked -p khor-host --features p2p peer::terminal
cargo clippy --locked -p khor-host --features p2p --all-targets -- -D warnings
```

Each first filter contains four controls. The unfixed implementation must fail
the two cancellation/expiry controls in each group and retain the live/denial
positives. The task-local isolation control must pass. No pre-existing
contention test, time assertion or workload is edited. Native Windows must
compile/lint the product and test configurations and run its existing Host
tests; these Unix fixture controls must not be counted as executed there.
The peer-relay and tasks feature combinations and full Host suite remain
required, as do the independent real terminal/receipt/revoke/End/cleanup gates.
These source-only changes make no claim of native test or performance success.
