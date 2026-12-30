# Normal owned browser cost: desktop and one native helper

Base: `07de771cf`. Opt-in macOS QA only. This uses the ordinary GPUI browser
local mode, one loopback synthetic HTTP page and existing `owned_cost.py` plus
`owned_cost.c`. No Host, exit selection, real browsing profile, screen capture,
process inventory, system setting or additional permission is involved.

The existing four-window hardware test remains separate and unchanged. Its
helper discovery uses a global process listing, so this restricted measurement
does not invoke it or claim to replace its four-window assertions.

## Authorized QA Mac

Use an ordinary logged-in GUI build session. The source-only machine must not
run these build/GUI commands. Preserve revision, compiler and build-feature
records alongside the evidence. On z9:

```sh
cargo build --locked --offline --release -p khor-desktop --features browser,qa
xcrun clang -Wall -Wextra -Werror -O2 tests/browser/owned_cost.c -o "$BUILD_DIR/owned-cost"
python3 -BS tests/browser/normal_owned_cost.py \
  --desktop "$CARGO_TARGET_DIR/release/khor-desktop" \
  --sampler "$BUILD_DIR/owned-cost" --root "$NEW_PRIVATE_RUN" --interval 1
```

`BUILD_DIR` must already exist. RUN must be a new absolute directory beneath an
operator-owned private parent; existing RUN is refused. The fixture creates it
0700 and files under umask 077. Do not use real workspace data. An absent node
path prevents starting an ordinary Node. The fixture launches its own temporary
app executable with `Popen`, retaining the actual process handle even if startup
fails. The ordinary app activates its own window; it does not unlock the system.
Locked/headless/unsupported startup remains a failed run.

### Sequence and evidence

1. Launch the actual desktop with a fixed synthetic text task and no manager;
   record an interval before any browser opens.
2. Explicitly choose Local and open the sole synthetic page. Require Ready and
   exactly one target GET. QA-only state carries the PID returned by that exact
   native helper spawn and its cache-scoped executable path, through the original
   BrowserClient watch state into that browser window's private report. Ordinary
   non-QA builds have no registration field or code.
3. Sample desktop and helper separately at steady state. Each phase uses the
   existing sampler's two identity checks, raw kernel counters, start identity
   and timebase conversion. Sampling never discovers a replacement process.
4. Close the last page using the existing QA action. Require client release,
   actual original helper PID disappearance and empty temporary profile cache.
   Continue sampling the same desktop and original task after page close.
5. Close the workspace normally, require zero process exit and verify the owned
   desktop PID disappeared. Cleanup by terminate/kill is only for a failed run;
   any such cleanup makes acceptance fail. A lingering registered helper gets a
   bounded exit observation, then only the existing explicit-PID/marker-checked
   cleanup; no process-name search or replacement PID is used.

`--interval` is limited to 1–5 seconds. Startup/Ready/action/profile/exit waits
are bounded (20/30/10/6/8 seconds respectively); each sampler invocation has a
30-second outer bound and retains the sampler's three-second API checks. There
is one navigation and no business retry or automated reopen. The bounded waits
observe completion; interval sleeps measure quiet elapsed time and are not
counted as application work. The fixture retains raw before/end reports,
`helper-closed.json`, `desktop-closed.json`, logs and result even on failure.
The private `owned-inputs.json` contains only the two launched-role identities
and exclusive paths; do not publish it or raw gui.json. Public result contains
fixed phases, scalar counters and supplied binary digests, not those identities.
Build records, not digests alone, establish source provenance.

`result.json` reports per-role footprint, RSS, interval CPU and the same desktop's
footprint change after closing the last view. It sets `complete:false` on every
outcome. Footprint may legitimately increase after close; no invented resource
threshold or zero-memory requirement is introduced. Samples are sequential,
not an atomic whole-group snapshot. WebKit content/network/GPU XPC services are
unattributed and unsampled. This is neither full browser-group RAM nor proof of
physical memory reclamation, energy, wakeups, subscriptions, timer cleanup,
long-term stability, four-window capacity or QA.1 completion.

The API sampler needs no task port, private API, added entitlement or elevated
permission. Denied access is unconfirmed and fails; do not rerun with sudo.

## Source-only controls

```sh
python3 -BS -m unittest discover -s tests/browser -p test_normal_owned_cost.py
python3 -BS -m unittest discover -s tests/browser -p 'test_owned*.py'
```

These mocks check exact registered Ready helper ownership, no attribution by
name alone, wrong-run context, incomplete versus complete results, failed
sampler, missing/short intervals, explicit close confirmation and existing-root
preflight. No actual product, process sampler or network fixture runs in them.
They do not certify the native/GPUI runtime. Preserve failed runtime artifacts
and validate actual one-GET/normal-close results independently.


## Explicit same-process cycles

Baseline `ac3d850f8`. The original invocation still runs one page once, with one
interval per phase, the same filenames and result shape. Optional `--cycles`
accepts 1..5. For multiple cycles the default is three stable-interval samples
per phase; `--stable-samples` may explicitly select 3..10. The interval stays
1..5 finite seconds and all existing Ready/action/profile/process/sampler waits
remain unchanged. No product or control behavior is changed.

After building separately on the authorized GUI machine, reuse those binaries
and the existing sampler. Do not rebuild during measurement.

```sh
python3 -BS tests/browser/normal_owned_cost.py \
  --desktop "$CARGO_TARGET_DIR/release/khor-desktop" \
  --sampler "$BUILD_DIR/owned-cost" --root "$NEW_PRIVATE_RUN" \
  --interval 2 --cycles 5 --stable-samples 3
```

The same desktop process and original text task stay alive. The browser window
is shown once; each cycle sets the loopback URL, explicitly selects Local and
opens once through the same controls. It requires exactly one additional GET,
closes the page, confirms that exact registered Helper exited and verifies the
owned temporary cache is empty before proceeding. Only after the last cycle
does it close the workspace normally and confirm desktop exit. A failed cycle
stops the run; it is not retried or replaced. Cleanup remains failed-run cleanup,
never a witness of a normal close.

Cycle-prefixed raw files preserve every phase's initial sample and all interval
endpoints, each chained to the preceding sample for identity and CPU interval
validation. No raw file is reused as a replacement sample. The same desktop
start identity is checked across phases. A later Helper may legitimately reuse
a PID; its identity baseline is scoped to that cycle and exclusive helper context.
Each cycle first
verifies the previous Helper's disappearance and uses the new explicit spawn
registration. No name-based lookup or process inventory is added.

Each cycle retains before-open, opened-desktop, opened-helper and after-close
phase scalars plus all interval samples and their min/p50/p95/max. P50 is the
median; p95 is sorted zero-based index `min(n-1,int(n*0.95))`, without
interpolation. With only three samples it is the maximum. Samples occur at
regular requested intervals, but collection itself adds elapsed time, and the
observed interval is retained in each raw sampler file. This does not establish
that the application has reached an equilibrium. Desktop and Helper phases are
sequential, not a simultaneous group footprint.

Per-cycle GET count, original-task/process retention, normal Helper exit and
zero cache entries are explicit assertions. Five cycles require five total
GETs. `complete:false`, `webkit_xpc_attributed:false` and
`physical_memory_reclaimed_proven:false` remain on every outcome. Neither an
individual footprint delta, the retained endpoint delta nor these small-sample
quantiles establish a leak, release threshold, whole-WebKit cost or QA.1
completion. WebKit content/network/GPU XPC services remain unmeasured. No user
windows, browsing state, external site, permission or system setting is used.

The 12 pure controls pass, including mocked one-cycle compatibility and five
full ordinary cycles without GUI, real process, network service, sampler or
thread startup. They verify action counts, five individual Helper exits/cache
resets, interval sample counts, distribution definition and finite bounded
options. Native five-cycle acceptance is still pending and must retain the
actual raw files and normal close witnesses.
