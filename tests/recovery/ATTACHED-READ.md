# Attached Read completion work

Independent b48283a2e base. No ABI/wire, policy, persistence or budget change in
the red slice. The proposed optimization is ordinary already-bound Read only,
without renewal; implicit restore, Input, Receipt and WriteReady stay unchanged.
A completion scope is not cached authorization. Final fresh checks remain at the
original publication point and retain the original absolute request deadline.

First guard-level red/control group uses a real native connection and committed
view, then calls the actual private Owner capture/validate guard. It does not
claim a real PTY, a complete Read or a remotely reachable ABA exploit. Logical
observed times are arguments to that guard, not clock changes or sleeps.

- original_read_view_aba_cannot_reuse_a_preserved_deadline: remove the read-only
  view, recreate the same key through add_view and preserve its old deadline.
  The old guard has no independent view-instance identity and accepts it; expected
  RED is “recreated view was accepted as the original completion authority”.
- unchanged original view is valid, original writer loss denies, and an old
  captured lease cannot be extended by later state: expected PASS controls.

This separates scope-instance continuity from permission freshness. The existing
writer epoch cannot identify read-only view ABA. A deadline is not an instance
generation. No production guard or registry type has been changed to make it green.

```sh
cargo test --locked --offline --features peer-relay,tasks -p khor-host --lib attached_read_regression:: -- --test-threads=1
```

MacLab only checked rustfmt/diff; executor must independently compile/run. Keep
all original read_lock_regression tests and their deadlines. The next independent
red observes repeated final metadata work on one actual original Read; it must
not reinterpret absent data or a timed-out setup as success.

## View-instance identity GREEN (separate from IO reduction)

Each explicit add_view establishes a private ViewLease {until,instance}. A
checked monotonic allocator belongs to the existing Gateway registry lifetime;
the individual instance is copied into the original completion scope. No token
is serialized or accepted as authorization. Original connection/live/grant and
writer-epoch checks remain. Explicit re-establishment cannot reuse an old token,
even when restoring exactly the same key and absolute deadline. Exhaustion fails
without wrapping or replacing a live view. No random/IO/global task is added.

Same-instance renewal changes only until. Existing-scope implicit Read returns
without replacing the lease. An old completion retains its captured until, so a
later renewal cannot extend its own lifetime or request deadline. Adding another
grant's view changes its own instance only; a global allocator value is never
used as a freshness check. The delta is one integer per existing bounded view and
one allocator per registry, with no extra map, per-view heap object or background
work. Registry lifetime/connection membership and live checks keep a retired
Gateway's original request from acquiring authority in another Gateway.

The guard group adds same-instance renewal, implicit-preservation, unrelated-view
and exhausted-instance-space controls. Run the original renewal/recovery tests
as well as attached_read_regression and read_lock_regression. No metadata round,
policy check, sync or final response guard has yet been removed in this commit.
