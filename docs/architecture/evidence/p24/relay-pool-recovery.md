# Explicit native Relay-pool recovery adaptation

This is the controlled implementation after the preserved pool and native cause
experiments. `a1f309ca8`'s exact `known_home_prepared_original_connection` control
was independently red: its five-second budget began at 310.895 ms; prepare began
at 529.632 ms and returned false at 529.728 ms. Other controls repeatedly showed
a connected new home and two known Relay candidates but only one actual path.
Parallel fresh dial expired; closing only the old QUIC made same-Endpoint dialing
work. These results are not replaced by a passing registration or source-switch
control.

## Scope and reused native mechanisms

`Builder::relay_pool_recovery()` is an effective opt-in, false by default. Bind
requires two through four configured sources. Khor invokes it only for the
explicit `infrastructure_v1/self_hosted_auto_pool` source; disabled, force,
legacy/public and ordinary direct configurations do not invoke it. No JSON field,
dependency, pin, license, default entry, public discovery or new transport is added.
The existing allow-set hook, no-lookup pool, per-origin token map and TLS-root
restrictions remain in force. Disabled configuration still reads no credentials.

Only opted-in owners subscribe to native home changes. A same-URL
Connected→non-Connected transition requests the existing full net-report plan;
Connecting/retry repeats, a new URL, unchanged health and cleared/closed state
are not new loss episodes. There is no idle timer or application RPC. Existing
single-pending scheduling coalesces this full-report request without mislabeling
it a major interface change. It neither rebinds sockets nor notifies QUIC of a
fake OS transition. Legacy pending-reason order is unchanged when the new reason
is absent. Close cancels the existing report and socket actor.

The existing `prepare_alternative_path` carries the opt-in owner's current
configured Relay set into its same-peer actor. It keeps the original weak
connection, original carrier, recovery generation, deadline and closed-reply
checks. For a failed Relay only, the enabled path may validate at most one prior
IP candidate and three different still-approved known Relays. This matches the
four-source bound; default preparation still takes the original two candidates.
No new URL is introduced by preparation and a different peer is excluded.
The independent managed-path ceiling remains eight; CID/path-capacity exhaustion
gets no queued retry. A successful new path still needs its native Established
event on the same connection/generation, and existing report-unresponsive guards
still require real transmitted STREAM bytes and unchanged original reception.
Preparation does not close the original path/connection, change peer preference,
replay a request or reset a business deadline. The existing application recovery
and native PathSelector retain their roles.

This is not automatic source removal. No source is withdrawn in product code.
The old explicit-withdrawal controls remain causal evidence only. The acceptance
target is the unchanged `tests/network/relay_pool.py`: no withdrawal, the
original once-only Read and PTY/receipt/effect/withdrawal checks, within five seconds.
Source-only work does not claim that target passed.

## Patch and verification

The ordered `iroh-pool-recovery.patch` follows the existing recovery,
carrier-close and active-reprobe patches. `iroh-vendor.json` changes only actual
file hashes and the appended patch path. Its original source/version/archive
checksum/license, upstream file set/hashes, audit features and workspace roles
are unchanged. No other supplier is touched.

On the source Mac, all registered exact actual file sets and reverse ordered
patch reconstruction, plus the existing upstream audit manifest/lock checks,
pass through `vendor_policy.check_configuration()`. The cached official vte
archive also matches. The original iroh 1.7.0 crate archive is unavailable on
this Mac, so full official-archive comparison and unchanged cargo-deny/audit
checks remain required on the independent executor; they are not waived.

Independent checks include:

```sh
cargo test --locked --offline --features peer-relay -p khor-network --lib
cargo clippy --locked --offline --features peer-relay -p khor-network --all-targets -- -D warnings
cargo test --locked --offline --features peer-relay -p khor-network --test relay_pool_cause --no-run
python3 -B tests/network/relay_pool_cause.py --test-bin EXACT_TEST_EXECUTABLE --root NEW_PRIVATE_ROOT
# Original real pool contract: retain its existing binaries/options and new root.
# Run the normal vendor-policy/official archive and upstream audit gate unchanged.
```

The existing prepare control now explicitly enables the native pool capability;
the first five native controls retain the disabled/default behavior. Its
`relay_prepare_result` and the original business response are separate facts.
Vendor unit controls additionally cover same-origin loss, retry/new-home/empty
negative transitions and pending full-report coalescing versus unchanged legacy
order. They require a native iroh test build; they were not compiled on the Mac.


## Follow-up controls and fail-closed changes

`iroh-pool-recovery-watch.patch` corrects the initial watcher borrow to mutable
as required by the public watcher trait. Independent Turing validation verified
both official archive checksums/file sets and the ordered reverse reconstruction.
The later guard patch rejects a current enabled allow-set that has become empty
or exceeds four, instead of accidentally falling back to default preparation.
The configured-owner model still requires closing an old owner when replacing
a Khor configuration; this does not introduce live JSON reload or token reads.

The healthy opt-in pool and default single-source controls require actual
original replies, same identities/connections and no path changes from expired
or wrong-peer prepare calls. An additional actual-bind control rejects zero,
one and five sources before any owned receiver accepts. The original no-source-
withdrawal PTY test, original digest/generation receipt, once-only Shell effect,
revoke, disabled-token and close checks all remain unchanged and required.
