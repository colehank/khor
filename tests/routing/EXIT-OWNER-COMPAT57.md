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
matching ordinary features (for example `peer-relay`), and preserve their source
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
by the coordinator. This source-only branch has not run it.
