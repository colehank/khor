# Normal public CLI exit-owner compatibility

QA base: `f5171dc9a`. Supplied old CLI: `4f58c33be`; supplied new CLI:
`f5171dc9a`. This increment changes no product, existing gate or platform policy.
It does not run prior transport, diagnostic, crash or other experimental cases.

## Caller and version review

The public owner `serve` line retains `id` and `addresses`; the new optional
`exit_administration` describes local management capability. Repository callers
in routing egress, Task delegation/approval and browser setup parse these known
fields instead of rejecting extra keys. `grant-exit` success remains exactly
`{"granted":true}`. The result must still be checked before starting a business
operation; a failed/unconfirmed management call cannot be treated as a grant.

The supported local management boundary is explicit:

| Live owner | Management CLI | Normal meaning |
| --- | --- | --- |
| Old | Old | Existing persistence semantics |
| Old | New positive grant | Refused with upgrade/restart guidance, without changing the policy |
| Old | New withdrawal | May save persistent removal but returns unconfirmed with upgrade guidance |
| New | Old | Existing persistence semantics, not the new live-flow completion confirmation |
| New | New | Success only after normal owner reconciliation |

The new owner cannot retroactively change an old binary's success semantics.
For confirmed live retirement, upgrade the local owner/management pair. A normal
owner restart retains identity/publications and clears former grants, as before;
normal explicit grants are required again. Existing remote clients keep using
the ordinary business protocol. No old object is silently given a replacement
grant. The new private owner publication is removed on normal shutdown, so it
must not prevent an old owner from reopening this pair's compatible stores.

`tests/routing/compatibility.py` covers older journal-format behavior and expects
an old startup refusal for that historical format. It is not a generic oracle
for these two journal-compatible builds. `tests/tasks/rollback.py` covers Task /
approval service compatibility, not this owner-management pairing. Neither
existing script is changed or weakened here.

## Actual normal mixed-build entry

Build the two actual `khor-route` programs on the authorized executor, using
matching ordinary features (`khor-cli/peer-relay,khor-cli/tasks` in the recorded
release comparison below), and preserve their source
build records. Supply directories containing those programs:

```sh
python3 -BS tests/routing/exit_owner_compatibility.py \
  --old-bins "$OLD_BINS" --new-bins "$NEW_BINS" \
  --root "$NEW_PRIVATE_EVIDENCE" --temporary-parent "$PRIVATE_TMP_PARENT"
```

`--temporary-parent` is optional; the default respects inherited TMPDIR. The
fixture allocates its own temporary child beneath that parent, never changes
the parent's environment and never falls back to another filesystem. Choose a
normal sufficiently short temporary parent for the local Unix management
address. The root must be absent. No existing user store or working directory
is used. Child HOME/config are private children of the evidence root; child
TMPDIR is independently owned. All product destinations and listeners are
loopback, and the sole HTTP target serves only a fixed synthetic response.

The program executes old owner + old management, both remote CLI versions,
new management against the old live owner, normal withdrawal, normal close,
new owner startup on the same identity/store/address, both management versions,
then normal close and old-owner reopening. It verifies complete response bytes,
seven actual target GETs, ordinary withdrawal outcomes, unchanged successful
JSON shape, upgrade guidance and the publication's normal cleanup. Each stage
is retained. No management call or business request is automatically retried.
Normal owner stop is SIGINT and requires exit zero. Unexpected forced cleanup
of an owned child makes the run fail; it never supplies a passing close result.

`inputs.json`, per-command stdout/stderr, owner readiness and `stages.json` stay
under the private root. Public output contains fixed phase/stage labels, counts,
binary hashes and expected source labels, not paths or identities. Hashes prove
the supplied files differ, not that they came from the named source: the
coordinator's build records must bind each hash to its actual revision. Keep
failed results. A passing pure test below is not a mixed-build runtime pass.

## Source-only check

```sh
python3 -BS -m unittest discover -s tests/routing -p test_exit_owner_compatibility.py
```

These six tests exercise only ordinary known-field parsing, preflight, retained
evidence and child-home configuration. They never execute a supplied product
binary or start a network fixture. The real two-build entry is run separately
by the coordinator. The source-only machine did not execute it.

## Coordinator runtime record

The ordinary Linux release comparison used the same
`khor-cli/peer-relay,khor-cli/tasks` feature combination on both sides. The old
build source `0eab400d6` has the same tree as `4f58c33be`; the new source
`3a0e72337` differs from `f5171dc9a` only in the three QA files. These relations
were checked with Git, separately from the executable hashes.

| Retained evidence label | Result and limit |
| --- | --- |
| `txc57` | All seven mixed-version stages passed, seven actual synthetic GETs, normal close and reopening passed. |
| `txexact58` | The same old/new executables passed the original ordinary egress script three times each; five target GETs per run. These are six egress runs, not six mixed-version runs. |
| `txegress57` | A separately built new executable with only `peer-relay` failed the ordinary segmented-response assertion once. Retained as a failure; cause is unconfirmed. |
| `txcompare57`, `txorder57` | Separate comparisons with per-call timing passed (one pair and three pairs respectively). They do not erase or explain the earlier failure. |
| `txegress56` | The first harness lacked a parent directory and stopped before business execution. It is not a product result. |

The mixed comparison's old/new executable SHA-256 values were respectively
`c7aff3946bd403966710e34fe6eeb81d4f29f187c15b1c47955ac1e2f7483949`
and `0657998c3e32891cfc546d3e8c374535ec4789b29483080abde6d94d5fa604b1`.
The mixed result log SHA-256 is
`d3a98e7dcd508bd82d38442d9d2ef2214f5c97a29015a6f78512dce16fb7eaf6`;
the `txexact58` evidence manifest SHA-256 is
`52fd4d6c4742b4e478291c0c6d829f8cfcbc1c3c2634d4c8674bfca2f77c7aaf`.
Private runner locations and identities are intentionally omitted. The record
supports this normal CLI/version matrix; it does not establish a cause for the
separate failure or any conclusion about lower transport layers.

Linux and macOS ordinary application tests are recorded separately in
[`exit-application-lifecycle.md`](../../docs/architecture/exit-application-lifecycle.md#coordinator-ordinary-application-results).
