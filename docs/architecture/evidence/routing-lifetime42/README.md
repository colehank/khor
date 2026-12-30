# Original routing connection lifetime: independent merge scope

Base: PR171 commit `56f5cabad`. This branch contains only the independent
`routing/lifetime_tests.rs` regressions and the production128-request repair.
No G8 harness, read interposer, example executable, file-admission queue,
clock policy, UI, dependency, CI or persistent-schema change is included.

The production function is identical to the accepted `fa4ef03b9` function.
Its earlier RED `9ab05347b` failed at request129 after2097152 verified bytes
and separately closed the same connection after capacity refusals; its GREEN
passed10/10 full admission controls and Clippy on the acceptance host. Those
results establish the original case, not validation of this newly isolated
source hash. Revalidate this branch before merge.

The lifetime regression performs257 original16KiB reads with exact payload,
revision, generation and stable connection checks, then verifies explicit file
withdrawal denial, same-entry control and pair revocation. The overload control
holds all8 actual owned routing IO permits, observes257 real stream closures
without business replies, requires the same connection to stay alive, then
releases the slots and performs a real control operation. EOF/reset is overload
handling here, never evidence of authorization refusal. Fixtures create only
private0700 synthetic roots and use existing public product entry points.

The repair replaces cumulative128 accepted streams with sustained bounded
admission. Active global IO remains8. Retained per-connection JoinSet handles
are capped by that same constant and reaped on completion, busy/refusal paths
and while waiting for a stream. The one pinned30s accept timeout is not restarted
by task completion. The existing300s non-terminal absolute lifetime, connection
and QUIC flow caps, per-RPC deadlines, bodies, file/metadata limits, pair/epoch
and resource rechecks, lease capacity and original cancellation lifetimes remain.
No client reconnect, lease migration, write replay or unknown-result inference.

```sh
cargo test --locked -p khor-host --features p2p lifetime_tests -- --nocapture
cargo clippy --locked -p khor-host --features p2p --all-targets -- -D warnings
cargo fmt --all -- --check
```

The test-only parent is the independent RED; its child is the independent GREEN.
Native Linux/macOS checks belong on the acceptance hosts, not source MacLab.
The other protocols' cumulative limits and the300s long-session policy are
separate work and must not be folded into this repair.
