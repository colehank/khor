# 0013 · Bind terminal input to the server sequence and the original intent

Two independent local controllers can submit the same sequence and identical
bytes through the original Input operation. The original protocol intentionally
recognizes them as one request. A desktop window needs to distinguish two user
intents, without choosing sequence numbers from client clocks or replaying bytes
when a reply is lost.

The existing Host now offers `highwater + 1` and an independent opaque nonce through
an explicit `WriteOffer` operation. This query does not advance the fence, reserve
a writer, create a receipt, start a process or write files. `InputOffered` binds
that offer to a caller intent and exact payload. Acceptance advances the existing
durable highwater and uses the existing bounded receipt/PTY writer. The offer
rotates on acceptance of either an original or offered input. Busy, stale offers,
noncanonical number aliases, mismatched intents and payload conflicts are refused.

Two windows with the same offer and bytes but different intents have one winner.
A duplicate of the original intent only returns its original receipt. An intent
already present in the bounded window cannot move to a new sequence. Once a
receipt ages out, the original sequence remains fenced. The controller retains
an immutable original sequence/intent/payload and queries `ReceiptOffered` when
the outcome is unknown; it never allocates another number or resubmits bytes
automatically. A user-confirmed new input uses a new intent. `delivered` means
PTY write/flush and durable receipt completion, not command or agent completion.

## Authorization and compatibility

All operations retain the original cookie and exact Session/generation checks.
The local cookie belongs to the private Runtime directory's OS owner and grants
full local control. An offer is admission state, not another authorization grant
or an exclusive controller lease. Network controller leases and Trust grants
retain their own write checks. No new operation is exposed by the remote terminal,
guest/sharing, Resource Graph or plugin adapters. Original Read/History outputs
have no offer data. Any future remote exposure must explicitly validate current
write authority and controller ownership before obtaining or consuming an offer.

Original operation response shapes stay unchanged. New operations have distinct
typed responses, so an old Host rejects them and the view remains read-only;
there is no fallback to an original Input. Original Input and Receipt operations
cannot claim an intent-bound record. The same bounded disk record has an optional
intent binding, with its original top-level state fixed to `intent_bound`.
An older Node reading that record after Host exit cannot report it as delivered;
current Nodes recover only the matching original intent. Ordinary legacy records
keep their original three fields and state semantics. No second transaction log,
authorization store, client clock or client-side allocation lock is added.

## Reproducible boundary

```sh
cargo build --locked -p khor-node -p khor-session-host
python3 tests/runtime/offers.py target/debug/khor-node target/debug/khor-session-host NEW_PRIVATE_FIXTURE
```

This uses a real isolated `/bin/sh`, independent simultaneous TCP callers, exact
side-effect counts, conflicting payload/intent and legacy-alias refusals, Node
restart and post-Host-exit receipt recovery. It also verifies original response
schemas contain no offer. CI runs it beside the existing Runtime checks. Cross-
version binaries and window continuity are independently reviewed before the
complete P4.2 UI is accepted. Existing receipt capacity and resource budgets stay
unchanged. No agent identity is inferred from a shell, process name or history.


## Runtime controller and actual PTY geometry (next slice)

The additive controller operations retain the same private Runtime cookie and
exact session generation. A Host owns one in-memory, 30-second monotonic lease
per existing PTY. Acquire compares the observed epoch and a fresh caller intent;
recovering that same acquire does not renew it. Explicit renewal, release, expiry,
and bounded resize are checked by the Host. A competing window cannot steal its
geometry or input. Read-only TerminalInfo neither acquires nor renews a lease.
The secret proof is not returned in metadata, generic recovery hints, history,
remote read responses, Resource Graph or plugin responses.

InputControlled uses the existing sequence, intent, payload digest, bounded
receipt ledger and PTY writer; it adds no second transaction log. Existing receipt
lookups remain recoverable after ownership changes. New legacy writes are refused
while a controller is held. Every actual acquisition, release and expiry rotates
the old offered-input nonce without advancing the high-water mark. Same-token
acquisition recovery leaves the epoch and deadline unchanged. An old offer cannot
become valid after a geometry-only controller handoff. Unknown writes are queried
under their original identity and never resent automatically. Unknown acquisition
is recovered using its original epoch/token, never a new caller intent.

Old Hosts reject the new operation names; a client must retain a read-only view
rather than falling back to legacy input or resize. Original operations and their
response shapes remain unchanged. The lease ends with its Host; no on-disk proof
or credentials are added, and no extra PTY, Host or agent is launched.

**Transitional remote boundary:** the existing legacy gateway uses a global
runtime lock and cannot yet present a Runtime controller proof. A live legacy
lock conservatively prevents *new* local controller claims; it does not revoke an
already owned local controller. An unlocked residual file does not reserve any
session. This is not the final remote coordination model: bridge the existing
per-session authenticated gateway writer registry to these Host operations before
claiming simultaneous permanent gateway/local controller support. Reuse its Trust
grant and attachment checks, and release/renew the Host proof on the same existing
writer lifecycle. Do not introduce another authentication or ownership store.

```sh
python3 tests/runtime/controller.py target/debug/khor-node target/debug/khor-session-host NEW_PRIVATE_FIXTURE
```

The isolated real PTY regression verifies independent simultaneous callers, wrong
cookie/proof refusal, actual `stty size`, exact Shell side effects, geometry-only
old-offer invalidation without high-water allocation, original receipt recovery,
real lease expiry, independent sessions and a real separate-process legacy lock
startup/crash/residual lifecycle. That lock fixture is not an authenticated QUIC
integration test. Native grid rendering and continuous key input remain the next
slice and are not claimed by this protocol test.

## Mature grid presentation

Desktop uses the same `alacritty_terminal 0.26.1-dev` Git revision as the reviewed
Zed tree: `4c129667ce56611becdc82de6e28218c80e2e88f`, default features disabled,
Apache-2.0. It consumes the existing Host stream; it never opens a PTY, starts a
Host, executes a terminal application or infers an agent identity. Each retained
view owns its screen parser. The existing one-MiB transcript and sixteen-view
cache remain bounded; the grid's mature scrolling history is capped at 1,000
lines and is released when switching back to text.

The published `vte 0.15.0` archive is retained under `third_party/vte` with only
two read-only boundary queries. The exact archive, patch explanation, licenses
and per-file SHA-256 set are recorded there and in the registered vendor review.
The mature parser retains its screen and partial UTF-8 state across ownership
changes. An unfinished device request spanning replay or controller epochs is
muted until that parser reaches a clean boundary; a new full request under the
current epoch may then reply. OSC52 is disabled. No escape lexer or pattern
matching parser is added. The dependency guard rejects a second backend/parser,
a source or version change, changed vendor bytes and any Core, Headless or
SessionHost reachability. Existing advisory and global license policies remain. Because cargo-deny 0.20.2
skips path crates during advisory matching, the shared vendor policy also
checks a separate, unpatched registry baseline with the same name/version and
original archive checksum. The CI-only upstream-audit workspace is never linked
into a product. It uses the same root deny.toml for advisories and yanked
versions, and fails if a vendor registration or mirror dependency is removed,
patched, duplicated or changed. The normal whole-product deny check still runs.

`TerminalGrid` is an explicit view of a currently confirmed Host geometry. A
failed initial geometry query keeps the text page and draft available. Ordinary
read contention retains the grid; a confirmed source/generation withdrawal
clears its cells, cached diagnostics and text without restoration reviving them.
An observer never resizes the Host or forwards device replies. The wrapper
uses the mature backend's own MIN_COLUMNS/MIN_SCREEN_LINES constants (currently
two columns and one row). A confirmed unsupported PTY size withdraws the old
grid and shows a visible explanation while retaining the original record and
draft. It never silently clamps a one-column PTY into a fake two-column screen;
a later supported size rebuilds the grid. Geometry queries
are single-flight and at most once per second; unchanged observations neither
reparse the screen nor repaint it. A real geometry change replays the retained
stream once under the new confirmed dimensions. Missing retained history is
still visibly marked; an old or ended Host with no verifiable geometry does not
receive an invented screen size.

The current native grid slice is **read-only observation**. Its explicit mode
switch preserves the original single-line text draft. Continuous raw keyboard
input, controller acquisition UI and controller-owned viewport resize follow the
Runtime API above; they are not claimed by a grid screenshot. Existing receipt
reconciliation remains active when switching presentation. Parsed CLI records
and native ACP views remain separate follow-up work with verified source
identity; a shell running Vim is still a shell session.

The mobile libghostty decision is unchanged. Desktop Alacritty state and
libghostty snapshots are not interchangeable. Their shared Khor boundary is the
original raw stream/cursor and generation, current writer authority, immutable
input receipts and authoritative geometry. Mobile must separately prove replay
and observer muting and separate device responses from user input. Desktop's
parser-boundary test is not evidence that an iPhone or Android wrapper does so.

```sh
cargo build --locked -p khor-desktop -p khor-node -p khor-session-host --features khor-desktop/qa
python3 tests/desktop/grids.py target/debug NEW_PRIVATE_FIXTURE
```

This opens two test-only native windows onto real Vim in one existing PTY,
verifies observer high-water/geometry invariance, actual controller resize,
metadata contention and confirmed withdrawal. QA commands use the same view
mode switch and window-local pointer-scroll path. Explicit `capture_image` uses
a fresh path, the existing atomic no-clobber writer and a capture generation;
no late previous completion can mark a newer image complete. Tests reclaim all
owned processes and fully decode both PNGs before reporting success. No screen
capture or global keyboard/mouse automation is used. Production builds do not
accept the QA channel or publish terminal cells in reports.

The initial per-cell GPUI element renderer was measured after its freeze. A real
512×256 PTY in a 400×500 test window exceeded the fixture's memory safety stop
and could not handle its next QA command. Rendering now uses one GPUI canvas,
the existing ancestor content mask on both scroll axes, and GPUI's mature text
shaping/paint API for visible fixed-position cells. The complete parser state
remains in Alacritty; drawing does not resize or truncate the underlying screen.
The same short fixture completed after this change; raw counts and limitations
are in `docs/architecture/evidence/p42/grid-render-measurements.json`.

```sh
cc -O2 -Wall -Wextra -Werror tests/desktop/owned-memory.c -lproc -o OWN_PRIVATE_DIR/owned-memory
python3 tests/desktop/grid_performance.py target/debug NEW_PRIVATE_FIXTURE OWN_PRIVATE_DIR/owned-memory
```

Only the fixture's verified PID is sampled. The safety threshold is a stop for
this bounded experiment, not a product-memory allowance or a replacement for
long-run/release measurements. Existing CLI and architecture budgets stay fixed.

The native controller slice reuses the Host's proof instead of issuing an offer
for every key. A committed GPUI IME event or focused key action enters a bounded
64KiB queue. Only unsent packets from the same origin may coalesce. Each in-flight
packet freezes its payload and intent; late renewal cannot regress an acknowledged
sequence, and every completion must match that exact pending receipt. Early
release preserves the receipt and queued draft. No unresolved input is resent.
A sustained unknown outcome pauses subsequent packets; receipt recovery alone
does not replay them. Controller calls retain the same scoped metadata checks
before and after IPC. Ordinary uncertainty preserves the view; confirmed
resource withdrawal clears its drafts and permanently retires the old attachment.

Device replies are distinct from user input and carry their source controller
epoch. Historical bytes before the acquisition cursor remain replay-only, partial
queries are fenced by the mature parser boundary, and a queued answer from a
retired epoch cannot be sent under a new proof. Only the proof holder resizes the
existing PTY from actual painted bounds. Confirmed resize invalidates older
geometry observations; observers never resize, acquire or forward device answers.
The GUI does not start another Host or infer an agent identity. Basic keyboard and
native text input are covered; mouse reporting, remaining TUI keys, ACP/parsed
conversations and the remote gateway/controller bridge remain separate work.
