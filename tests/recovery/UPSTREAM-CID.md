# Published Noq CID fixture source chain

The product uses vendored Noq. The recovery fixture intentionally tests the exact
published 1.7.0 regression, independently of product source. Its checksum and
registry identity come from `tools/architecture/upstream-audit/Cargo.lock`.
The business recovery job first runs Cargo fetch with `--locked` against that
isolated audit manifest, then retains the existing archive selection and exact
upstream test command. The runner verifies the archive hash before extracting it,
only strengthens the error assertion, and records the source and lockfile path.
No implementation is edited in the replay workspace.

`python3 -B -S tests/ci/rebuild_route.py` checks the frozen inventory without
changing any digest. Removing exactly the required new fetch prerequisite yields the original frozen business recovery job. The prerequisite must appear
exactly once, immediately before the published fixture step. Case-runner controls
run through the existing context-test entry point, as in integration bd1c3c4e7. Missing, duplicate or
unlocked prerequisites fail, as do changes to the original commands or timeout.

RED: before adding the prerequisite, the new decomposition check failed with
`exact locked CID prerequisite required once`. GREEN: all eight routing checks
pass. `python3 -B -S tests/recovery/upstream_cid_test.py` independently verifies
that a corrupt archive is refused before creating a replay directory or running
Cargo. Full Linux verification remains the unchanged business recovery job;
no Rust build or test was executed on the source-only Mac.

Other registry archive consumers are `tools/architecture/vendor_policy.py` and
`tools/architecture/check-network-policy.py`; their reviewed archive/audit policy
already handles vendored dependencies and was not modified.
