# Normal owner reassociation while real GPUI records remain visible

Base: `3088e0a7e`. This adds one stage to the existing `records.py` three-window,
two-owned-profile fixture. All original checks remain, including observation
withdrawal clearing both affected record views while keeping their terminal
drafts, an independent authorized record view remaining usable, and one actual
original-PTY input. No extra window, real user history, UI/render change,
background authorization, network recovery or new dependency is introduced.

## Existing supported owner path

The fixture already uses the local owner Node endpoint and normal
`CliObservationConfigure` / `CliObservationReceipt` operations. The new stage
submits exactly one configuration request with the current observation id as
`expected`, the original Session generation and the same synthetic authorized
spec. It queries only that original configuration receipt; it does not resend
the Configure, edit a binding file, restore a withdrawn grant or create terminal
input. Confirmation must name a new observation id with the same Session
generation and native conversation. A missing/uncertain result cannot pass.

Existing earlier/later fixture stages remain unchanged. In particular the new
stage does not replace the old metadata/withdrawal assertions or claim those
older stages are normal reassociation evidence. The current observation is used
by the existing explicit withdrawal after reassociation completes.

## What must actually be observed

Before Configure, all three owned report views must be confirmed. A bounded
25ms observer reads only those explicitly supplied private GPUI reports while
the ordinary owner operation runs. Each affected wide/narrow view must produce
at least one actual `reloading=true` report which still has a visible,
non-retired body, unchanged output byte count and terminal draft length, and the
original fixed synthetic assistant marker. Session/generation and original
Host/Shell identities must also remain the same. Then both must show the receipt's
new observation id, confirmed and no longer reloading. The independent profile
must retain its body, original scope and confirmed state throughout the sampled
reports. Clear/no-body/status-only rows fail immediately.

The fixed marker booleans and reloading flag exist only inside the existing
`feature=qa` snapshot. They neither affect rendering nor authorize anything.
Only literal `PROFILE0:initial-assistant` / `PROFILE1:initial-assistant` presence
is exported as booleans; arbitrary text and persistent hashes of user content
are never exported. Existing private gui.json still contains its normal
identifiers and should not be published.

`normal-reassociation.json` contains only fixed outcomes and sample counts. A
transition too short to be captured is explicitly
`replacement_transition_not_observed`, not a pass inferred from eventual
success. Counts describe report observations, not unique rendered frames.
Unavailable reports are counted, not treated as positive observations. This
checks original synthetic marker/length retention in actual UI state; it does
not establish byte-for-byte arbitrary-document equality or uninterrupted pixels
between samples (`continuously_rendered_pixels_proven=false`). Original owned
scene images and their decode checks remain independent.

The stage shares one absolute 20-second budget across baseline readiness,
Configure, original receipt and new visible binding, without changing any prior
fixture deadline. It stops and joins its one report observer on every outcome.
Original private logs, failing assertions, observer counts and successful
outputs must be retained separately. A legacy QA binary without these snapshot
fields cannot silently satisfy the new proof; rebuild the matching source.

## Coordinator Mac / z9 entry

Use the same authorized logged-in GUI build machine and isolated binary set as
the existing records test. The source-only host must not build or launch GUI.

```sh
cargo build --locked --offline -p khor-desktop --features qa
cargo build --locked --offline -p khor-node -p khor-session-host
python3 -BS tests/desktop/records.py "$BIN_DIR" "$SOURCE_DIR" "$NEW_PRIVATE_ROOT"
```

BIN_DIR must contain matching `khor-desktop`, `khor-node`, `khor-session-host`.
SOURCE_DIR is this source tree (including `tests/runtime/cli_observation.py`).
The private root must not already exist. Child HOME/TMPDIR and all histories,
producer programs, Sessions and profile adapters remain isolated synthetic
fixture resources. No login, real agent, external site, global input or display
capture is needed. The existing script still closes only its owned processes
and checks its own rendered images. Runtime acceptance is independent of builds
and pure controls; preserve missing-transition runs without adding artificial
latency or repeating until favorable scheduling appears.

Source-only controls (no product, GUI, socket, subprocess or user data):

```sh
python3 -BS -m unittest discover -s tests/desktop -p test_records_reassociation.py
```


## Separate native failure and coordination candidate

The independent `b2c1fdd3b` / `rec60a` run accepted one normal Configure,
observed four samples and no replacement transitions, then both affected record
views were retired/empty while their drafts and the independent view remained.
This is separate from the later independently confirmed manual-refresh clear.
The manual fix's native run retained its 1658-byte body and focus/scroll, while
the subsequent reassociation still failed. Neither result erases the other.

The existing subscription read returns its result inside `Fetched.reply`. A
revoked existing observation could therefore arrive as an inner error while the
old coordinator handled only the outer source error. The candidate uses one
shared coordination function for both revoked layers. It performs the original
Session's validation and existing public current-configuration query on the
background executor; the UI does not synchronously reattach or accept a fresh
execution identity. Only a distinct valid observation id with the same version,
Session generation and native conversation can stage a replacement. The
original revoked lease is closed, a fresh fixed reader intent is used, and its
first read uses no previous revision/cursor. The old token is never reopened.
No grant, Configure, terminal input, replay or authorization rule is added.

A public query confirming no configuration (including manual reload), a revoked
current source, or an incompatible replacement retires and clears the record
view. Temporary query/read uncertainty keeps the last confirmed body and
notice; it does not install new data. A pending new reader retains its same
intent, rather than opening a new reader on each uncertain reply. Only a real
Ready Window from the existing checked subscription is a complete replacement;
ReaderClosed, AuthorityUnconfirmed and Starting are not successful snapshots.
A returned unsupported/revoked replacement cannot refill the old page. Existing
Session input, unrelated views and explicit withdrawal checks remain unchanged.

QA-only `replacement_commit` records bounded fixed-marker/length/visibility and
new-ready booleans at the actual production snapshot exchange. It contains no
text, digest or identity. The normal result also retains this evidence for each
affected window, but the original required observed-transition gate is NOT
relaxed: an uncaptured fast transition remains red for independent review. A
new pure control ensures commit metadata alone cannot turn it green. All new
business IO remains in the original background fetch; the 250ms observer poll,
open budget, existing IPC limits and product deadlines are unchanged.

Native shared coordinator controls (on the authorized Mac only):

```sh
cargo test --locked --offline -p khor-desktop --features qa,ghostty-vt \
  --bin khor-desktop session_view::records::tests -- --nocapture
```

The module is the binary's `session_view::records::tests`, not a substitute
model or the library target. The Rust controls cover outer/inner revocation,
uncertainty, confirmed absence, current-binding rejection, wrong generation or
conversation, and incomplete/closed reply rejection. The original real
`records.py` entry, three windows, owner operation, original PTY and withdrawal
acceptance remain required. Source-only validation does not compile Rust.
