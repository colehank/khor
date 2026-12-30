# Installed iPhone → Turing → original result on z9

This is acceptance support only. No App, signing, TestFlight, device container,
identity, default route, product permission or publication target is changed.
The phone is operated by the user; programs operate only owned synthetic
executor/exit/reader fixtures. The Shell is not a filesystem sandbox: use only
the disposable secret-free execution environment, and **type no terminal command**.

## Existing package and sources

The installed signed development App is declared a776c1d91. Its iOS sources,
apps/mobile/src and apps/mobile-transport have no changes through `9274df686`.
These are source compatibility facts, not automatic verification of the actual
installed signature, phone screen or hardware behavior. No new package is
needed for ordinary create/bind/one-GET/original receipt recovery.

This tree precisely reuses e8c8b4225→3acb0ac50 and b720c08d7→dfc30258b.
The existing taskref_handoff and desktop discovery client are unchanged. Their
original Simulator/GPUI success does not constitute an iPhone result. New
phone_discovery_console.py only writes operator attestations and copied locators;
it has no device, clipboard, RPC, process-launch or product-result interface.

## Three machines, one explicitly selected strict Relay

Do not assume the household phone and z9 are on the same LAN. The authorized
origin for this run is **https://aps1-1.relay.n0.iroh.link./**. Preserve that exact
origin on phone, Turing fixture and z9 reader, all **relay_only**, not automatic.
There is no default origin in the scripts. No port forwarding or personal
network.json import is required or allowed by this fixture.

The ordinary phone Public Relay form has two fields: full execution-device ID
and HTTPS Relay origin. Use the new executor in phone-setup.json. Do not choose
among LAN/IPv6/localhost addresses. Strict Relay fixture Ready must contain
addresses=[]; nonempty IP addresses fail that scope. Several paired devices are
not several routes to the same executor: select the exact new executor ID.

Preview/cancel does **not** create network.json. Rust configuration constructs
an in-memory policy, while cancel only clears the in-memory proposal. Confirm
persists pairing, and the current Swift Picker remembers its confirmed route
only in that controller's memory. Clicking a paired device always opens the
connection chooser again; reselect Public Relay. The same Picker pre-fills the
confirmed origin; returning later creates a new Picker with an empty route
cache, so re-enter the exact origin if needed. Selecting Direct intentionally
does not borrow the old Relay address. Do not create/alter network.json to hide
this current product gap. A separate route-memory regression/fix must bind only
confirmed actor/executor state, respect explicit mode changes and erase withdrawn
or replaced pairing state.

## Single-host automated coordinator, when a disposable Mac is the executor

The existing `ios_discovery.py phone` owns executor plus real GPUI on the same
logged-in Mac. It cannot silently put its executor on Turing. It still requires
explicit Relay for the physical phone. Reuse frozen matching QA binaries; it
neither builds nor installs. In one terminal:

```sh
umask 077
python3 -BS tests/mobile/ios_discovery.py phone \
  --bins "$FROZEN_QA_BINS" --root "$NEW_SHORT_ROOT" \
  --actor "$OWNED_PHONE_PUBLIC_ID" \
  --relay-origin 'https://aps1-1.relay.n0.iroh.link./'
```

After phone-setup.json exists, a second terminal can replace all manual file
creation with this operator-only console:

```sh
python3 -BS tests/mobile/phone_discovery_console.py \
  --provider-root "$NEW_SHORT_ROOT/p" \
  --provider-log "$NEW_SHORT_ROOT/provider.stderr"
```

It does not issue a verdict. It requires paired/offline human attestations and
two intentional locator pastes. It writes only exclusive `0600` empty checkpoints
or exact locator files, rejects PASS/result/grant JSON and pins the recovered
Task to the original pasted Task. The provider independently pins the actual
original Task, Run, binding, revision, operation, artifact bytes and process.

## Turing provider + z9 real GPUI (separate roles)

Choose new short private roots; provider root is at most 50 path bytes because
of the unchanged native Unix-socket limits. Keep Turing HOME/TMPDIR under the
allowed isolated home directory. Use foreground owned SSH/supervisor sessions,
not nohup or a background job inheriting ignored SIGINT. The controller does
not configure SSH, install packages, change devices or run these commands here.

Start the original **provider role on Turing**, capturing stdout as the role
protocol and private stderr separately. The provider needs CLI tasks+P2P,
Node and Session Host, not a desktop/GUI binary:

```sh
umask 077
python3 -BS "$QA_REPO/tests/mobile/ios_discovery.py" provider \
  --bins "$FROZEN_TURING_BINS" --root "$NEW_TURING_PROVIDER_ROOT" \
  --actor "$OWNED_PHONE_PUBLIC_ID" \
  --relay-origin 'https://aps1-1.relay.n0.iroh.link./'
```

Run the operator console in a **second Turing foreground session**, pointing at
that provider root (no automatic /p nesting in provider mode) and its private
stderr file. It reads no remote phone data.

Only **after provider mobile_ready** start the **client role on logged-in z9**;
starting it before human setup would consume its unchanged 30 s peer wait. Give
its new independent reader a private explicit network file **outside** its still
absent client root:

```json
{"mode":"relay_only","relay_url":"https://aps1-1.relay.n0.iroh.link./"}
```

```sh
umask 077
python3 -BS "$QA_REPO/tests/desktop/task_discovery_gui.py" client \
  --bins "$FROZEN_Z9_GUI_BINS" --root "$NEW_Z9_CLIENT_ROOT" \
  --network "$PRIVATE_EXPLICIT_RELAY_POLICY"
```

Reuse the already verified native GPUI task-results/qa/ghostty-vt binary. No
mobile binary or simulator is needed for this role. `--network` is mandatory
for this cross-network strict Relay setup; do not let the reader fall back to IP.

An owned external supervisor forwards **only the original 18 EVENTS JSON lines**
from tests/desktop/task_discovery_gui.py between the two foreground roles in
order, exactly as ios_discovery.local does. Read each via the existing
read_event(..., 30), write/flush to the other role, reject wrong/order/extra/late
messages, require both owned processes exit 0. Do not print or copy Task/Run IDs
into that protocol. It carries only route metadata/public reader identity and
fixed event names. Do not hand-drive several independent commands or select a
new Run to repair a failed event. This document supplies the role interfaces;
the one-host local coordinator does not claim to supervise remote SSH ownership.
On any bridge failure, original remote cleanup is **unverified** until each
actual role's cleanup artifact is collected; transport EOF alone is not success.

The original provider result and fixture-cleanup.json stay on Turing, client
result/owned-window evidence stay on z9. Collect them with the authorized QA
supervisor. Do not fabricate a joined result from a manual checkpoint or merely
from protocol forwarding. Require provider/client passed, final provider_closed,
exit 0, and cleanup confirmed=1/ended=1/failures=[]. Keep their source/binary
hashes and the declared installed phone build separate.

## Minimum phone actions, original limits

1. Use the existing phone public ID; do not regenerate its identity. Add the new
   executor using Public Relay. Cancel its first preview once, preview again,
   explicitly confirm the exact ID. In the console enter paired only afterward.
2. Select the one granted original Shell, create **one** synthetic Task through
   the normal UI (one short synthetic goal). Do not type a Shell command. Use
   Copy Task Reference and intentionally paste its one-line JSON into the
   console. The provider rejects a Run, another Task scope or unbound revision.
3. At operator_start_once_then_offline, refresh routes in the normal Task UI,
   select mobile-run → lab-exit, enter /detached and tap Create version and Run
   **once**. After original acceptance, take the actual phone offline immediately
   without removing its identity/pairing. Enter offline in the console. The
   controlled response hold is 12 s from target entry, never a fresh 12 s at the
   checkpoint; original route/exit grants are 120 s issued once. A missed window
   is a failed run, never a repeated Start or longer budget.
4. Keep the phone absent until operator_recovery_available. Restore it then use
   View submitted Tasks to query its unchanged original journal without terminal
   authority. Require the same completed original Run; copy its Task+Run locator
   and intentionally paste the two lines into the console. Do not Start again.
   This can overlap remaining desktop checks, but original 20 s final manual and
   30 s peer waits still apply. The copied reference is local-only and expires
   after 60 s; Universal Clipboard must not be assumed or silently enabled.
5. Desktop is automatic and read-only throughout: authenticated empty discovery,
   grant→one original row, Context/current Run, body-denied without body grant,
   verified preview with a separate grant across 5 s, body revoke with progress
   retained, progress revoke→confirmed empty page, restore without body revival,
   creator revoke/re-pair→explicit denial and fresh confirmed empty page. No
   terminal input, new Task or replacement Run is sent from desktop.

The console records only which user checkpoints it wrote. Phone taps, keyboard,
actual absence and observed phone pixels remain operator-attested. Host facts,
GET count 1, original artifacts/receipt/process and GPUI state are program-verified.
No aggregate claims verified physical devices, hardware input latency, Chinese
IME, network-path migration, energy or publication.

## Honest blocked approval and phone refusal boundaries

Ordinary signed TaskArtifacts.select displays No available target. Its actual
creatorPrepare confirmation is compiled only for the synthetic Simulator test.
There is no production target-discovery form in `a776`/`9274`. Consequently this
same-Task physical run cannot prepare a manifest and exercise an independent
approval chain without a product change/new package. Do not impersonate the
creator through owner CLI or reuse a different synthetic Task's approval to
claim this chain. Existing offline_delivery headless review and approval-test
remain independently classified; full_approval_chain stays false here.

The separate `08e7b4cc1` artifact-refusal native RED has now actually reproduced:
explicit authenticated progress denial leaves old native artifact rows. That
is a separate phone/product safety blocker, not satisfied by desktop clearing.
Preserve that failed evidence and re-run the same native control after its
independent fix; do not claim a776's artifact page cleared on phone withdrawal
without its actual observation. No product/UI change is included in this support
slice. Next priority is that explicit-refusal fix, then confirmed Relay memory.
