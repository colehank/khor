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
