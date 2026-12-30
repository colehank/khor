# Native desktop entry

P4.1 adds a macOS GPUI window. It reads an explicitly selected existing Node data
directory; it never initializes or starts a Node, searches an installed Khor's
files, or prints endpoint credentials.

```sh
cargo run --locked -p khor-desktop -- --node-data /absolute/private/node-data
# Explicit file input uses the same action as the native file picker.
cargo run --locked -p khor-desktop -- --node-data /absolute/private/node-data --open-text /absolute/text.txt
```

The task entry runs the existing `Workbench::Task` / Host / Runtime `text.stats`
capability against the selected real UTF-8 file (at most 1 MiB). This is local work
owned by the current application, independent of Node availability. It returns a
real Artifact; only its presentation is localized. Tasks and results live in the
window and disappear on close. This does not implement P5 durable or remote tasks.

Node Ping runs off the UI thread, with one in-flight read per view. Unknown,
disconnected and failed refreshes retain the last successful reading and never
replace the active task page. Old refresh generations and late task completions
cannot select another page. Closing the window does not stop the Node.

The window uses GPUI's native titlebar, system font and appearance, native file
picker and menu bar. The small appearance mapping references Khor's existing
609cf5c1c design tokens; it is not a new component system. Long filenames truncate,
and operation controls keep their width in narrow windows. The task list scrolls
independently of the detail pane; repeated `--open-text` options execute actual
files using the same action. This initial entry
has no editor, terminal renderer, agent login or Linux/Windows native window.
Unsupported targets return a nonzero status.

## Build and validation

The development toolchain is Rust 1.100.1, matching pinned GPUI's 1.100 requirement.
Core packages retain their 1.95 minimum; desktop declares 1.100. Both `gpui` and
`gpui_platform` use the single immutable Git revision in [decision 0009](../decisions/0009-native-desktop.md).
`font-kit` is required for real macOS glyphs; without it upstream intentionally
uses NoopTextSystem. `runtime_shaders` avoids requiring the standalone Metal compiler.

On macOS the ordinary default uses the shared Ghostty factory, as does explicit
`ghostty-vt`. The locked sys package uses its matching Apple XCFramework zip and
SHA-256 by default; this path needs no Zig. For offline builds place the matching
zip under `GHOSTTY_RELEASE_DIR` as described in [decision 0016](../decisions/0016-terminal-engine.md).
Cargo `--offline` alone does not provide native resources. Explicit source/library
or custom URL overrides are different paths, with their own preparation.
`alacritty-compat` selects the retained behavior fallback; explicit `ghostty-vt`
wins when both are enabled. The fallback still resolves the macOS Ghostty resource.

Normal builds contain no acceptance reporter or image writer. An explicit QA
build enables them:

```sh
cargo build --locked -p khor-desktop -p khor-node -p khor-session-host --features khor-desktop/qa
swiftc tests/desktop/owned-window.swift -o OWNED_CACHE/owned-window
python3 tests/desktop/macos.py OWNED_TARGET/debug NEW_PRIVATE_FIXTURE OWNED_CACHE/owned-window
```

Use separate private HOME, CARGO_HOME, target and TMPDIR when testing. The harness
launches only its own unique bundle and Node. WindowServer metadata is filtered
to its PID. Images come from that window's GPUI scene, not desktop/screen capture.
A foreground-pixel check catches missing glyphs. Reports use newly created owned
file descriptors, bounded asynchronous delivery and state deduplication; existing
files and adjacent `.new` paths are never replaced. QA images are encoded and
synced in unique temporary files, then atomically published with no-clobber
hard links. `image_ready` is reported only after publication completes. After
all owned processes exit, the harness fully decodes both PNGs with the QA-only
`--verify-image FILE` entry before publishing its success result.

Apple Silicon validation covered real light/dark windows, a 78-character Chinese
filename, 640/400-wide windows, a real Node and Artifact, temporary corrupt Node
metadata, Node stop/restart, retention of the active page, and scrolling through thirty real file tasks. The QA report keeps
the original `lines=2 chars=7 bytes=11`; the UI displays `2 行 · 7 字符 · 11 B`.
Dependency policy, full gates and core minimum-toolchain validation are recorded
with the final candidate; this entry is not a release or distribution package.


## Existing local Shell view (P4.2 first slice)

`--session ID --session-generation GENERATION` explicitly attaches an existing
local Runtime generation. Both arguments are required together. The desktop
also discovers owned session records in resumable 512-record/250ms pages, with
virtualized rows. Direct attachment is independent of the history directory size.
The UI identifies each Shell by its real PID and a short session identifier.
An incomplete initial or explicit discovery gets only one delayed recheck after
two seconds; persistent bad records stop there and keep a visible retry action.
Discovery generations discard delayed rechecks after a newer explicit refresh.
An explicitly requested exact generation gets at most eight direct retries with
backoff, independently of directory scans. Manual navigation cancels that
startup selection and invalidates late selection results. Every three seconds a
single background audit checks at most the sixteen cached views, including
inactive views; it never scans the history directory. Ordinary uncertainty keeps
their drafts, while confirmed generation or authority changes clear and retire
the old view even if old metadata is later restored. Waiting, incomplete loading,
retry and confirmed withdrawal remain visible in the sidebar footer at both
widths, including when there are no session rows.
No click starts, recovers or replaces a Host or infers an agent identity.

Live reads follow up a full block in the same background batch, with at most
four blocks or 100ms before yielding. Empty reads retain the 250ms polling
interval; unchanged output skips parsing, wrapping and UI updates.

Each retained view owns its output, native single-line draft, composition,
focus and scroll. A target is independently verified before a cached view is
shown. Ordinary partial metadata or failed Node Ping retains the page; confirmed
root/session identity or permission changes clear the affected content and
cannot be undone by restoring old files. Completed views continue checking their
authority. A full scan removes only independently confirmed withdrawn records,
never an unseen record from an incomplete scan. At most 16 view entities are
cached; drafts and unresolved input protect a view from automatic eviction.

When a temporary identity or authorization change requires reattaching a
records view, the last confirmed records remain visible with a non-blocking
status notice. The replacement stream is installed only after its first complete
reply. A confirmed withdrawal still clears and retires the affected view.

Writer readiness is independently refreshed from the Host and expires after
750ms without a new confirmation, measured conservatively from query start.
Output and readiness each have at most one in-flight request per view; output
contention cannot erase fresh independent writer confirmation. Neither cached
readiness nor a receipt bypasses the write entry point's scoped authority check.

Input uses the intent-bound Host offer and receipt from decision 0013. An offer
is consumed locally before dispatch; accepted sequence floors and refresh epochs
prevent old offers from returning. Unknown writes are never resent. The first
receipt reconciliation queries the same intent at 0/20/50/100ms, then single
queries back off through 0.5/1/2/4/8 seconds. A live authoritative refusal permits
a new explicit send. Disk conflict remains unknown. Delivery clears only the
sent editor revision in the window context, preserving intervening typing.
CR/LF/TAB paste becomes spaces; oversized/control-character edits are rejected
whole and block sending the preceding draft. Closing the window does not stop
its Shell. Window drafts and view preferences are not persisted in this slice.

The default text view uses mature `vte` syntax parsing and virtualized Unicode
rows. “终端网格” currently uses the pinned Zed Alacritty backend on the **same existing PTY**,
including cursor motion, alternate screens, wide characters and program colors. New
terminal work follows [decision 0016](../decisions/0016-terminal-engine.md) and
targets libghostty-vt behind the same engine boundary.
It begins read-only. “取得控制权” explicitly requests the existing Host's bounded
controller proof; another window cannot claim or resize that terminal while it
is held. Only the current holder submits the real painted viewport's geometry.
Unsupported one-column geometry shows an unavailable state rather than stale
cells. The viewer never creates another PTY or Host.

Raw input reuses the Apache-2.0 GPUI example's native IME/UTF-16 path. Only committed
text is sent; composition remains local. Enter, Escape, Tab, arrows, Home/End,
Backspace/Delete and Ctrl-C/Ctrl-D use focused window actions. Multiline/control
paste is rejected whole. This slice does not provide mouse reporting, all function
key encodings, ACP messages or parsed CLI conversation records.

A 64KiB queue coalesces only unsent compatible packets up to the existing protocol
chunk limit. The immutable in-flight payload/intent is never modified. Delivery
advances directly to queued input without a new offer per keystroke. Lost replies
query that same intent immediately with a bounded short retry, then back off.
Continuing uncertainty pauses further input; subsequent typing stays queued.
Receipt recovery alone does not replay the paused queue: “发送保留的输入” is explicit.
“丢弃保留输入” clears only input known not to be in flight. “交还控制权” preserves an
unresolved receipt and keeps reconciling it without sending another input.

Control expiry, ordinary capacity errors and uncertain metadata retain the grid,
queued draft and focus while disabling new writes. The exact scoped source and
Host identity are checked again before and after every operation. Confirmed
withdrawal/replacement clears and retires the view, including protected raw input;
restoring old records does not revive it. Device answers carry their controller
epoch and cannot be replayed under a later claim. A view change pauses input and
stops renewal. Returning rechecks the proof; continuing queued input is explicit. Closing the
window does not end the Shell; any unreleased proof expires at the Host within
its existing 30-second lease. View drafts are not persisted.

ANSI 0–15 reuse Khor's existing MIT Warm Light/Soft Dark presets; the light bright
cyan contrast against the existing canvas improves from 1.14:1 to 4.84:1. The
canvas/ink remain Khor tokens. Program RGB and indices 16–255 stay unchanged;
this is not a claim that arbitrary program-selected colors meet a contrast floor.

Remote session navigation, gateway/controller bridging, remaining TUI keys/mouse,
ACP/parsed conversation views and durable view preferences remain follow-up work.

An explicit QA build adds `--acceptance-commands PRIVATE_JSON_FILE`. It reads a
bounded owned 0600 file in the background; serial-numbered commands act only on
that application's active view via its native EntityInputHandler and normal
submit path. It sends no global keyboard or mouse events. Reports contain state,
counts and IDs, not draft/output contents or credentials. QA collection is
independent of rendering. Normal builds reject this switch with exit code 2.

```sh
python3 tests/desktop/sessions.py OWNED_TARGET/debug NEW_PRIVATE_FIXTURE
```

The owned-window harness exercises two sizes on one real PTY, distinct intents,
partial Node/scoped records, retained draft/focus, rejected paste, a 90KiB final
window, and withdrawal of completed views. PNGs come only from the owned GPUI
scene and are decoded after owned process cleanup. Native interactive testing is
required in addition to unit/CI checks.

```sh
python3 tests/desktop/raw.py OWNED_TARGET/debug NEW_PRIVATE_FIXTURE
```

The raw harness uses two owned windows and one real Vim/Shell, window-local IME
and focused actions, a bounded controlled channel that drops actual business
replies, capacity failures, early release, protected drafts and confirmed resource
replacement. It checks real file effects and decodes owned PNGs after cleanup.

## QA.2 · explicit libghostty-vt native acceptance

Run in a logged-in macOS desktop on the designated acceptance machine. This
source-only checkout does not run these builds. The single entry point builds
with explicit `khor-desktop/qa,khor-desktop/ghostty-vt`, uses a new isolated target
directory, compiles the existing owned-process memory helper, and runs the existing
`grids.py`, `raw.py`, and `grid_performance.py` sequentially:

```sh
python3 tests/desktop/vt_native.py /absolute/new/private/qa2-vt
```

For an already built acceptance artifact, the shortest equivalent is:

```sh
cargo build --locked -p khor-desktop -p khor-node -p khor-session-host --features khor-desktop/qa,khor-desktop/ghostty-vt
python3 tests/desktop/vt_native.py /absolute/new/private/qa2-vt --bin-dir /absolute/target/debug
```

The target-specific toolchain/resource requirements from decision 0016 apply;
default Apple XCFramework builds need no Zig. The wrapper
verifies actual native window reports say `libghostty-vt`, including with supplied
binaries; a requested feature or passing default-backend run is insufficient.
`vt-native.json` records completion only after each existing harness passes and
engine evidence exists. A failed run retains partial evidence and exits nonzero.
No default features are changed. Normal application builds contain no QA reporter.

The existing grid harness owns a real Node/SessionHost/PTY and Vim subprocess,
checks alternate screen, Unicode/wide cells, two observer windows, viewport
scrolling, real controller resize, and confirmed withdrawal. Raw acceptance uses
the normal window-local input handler and Host write path, verifies actual Vim
and Shell file effects, denies a second controller, injects dropped business
replies through an owned bounded proxy, reconciles original receipts without
replaying input, and checks handoff, expiry, retained queued input and withdrawal.
Single-line committed input and whole multiline-paste refusal are covered; this
does not claim unrestricted bracketed paste or mouse/function-key support.
The performance harness reports physical footprint and resize/scroll timings at
80×24 and 512×256. Its existing 256MiB safety ceiling is a fixture stop condition,
not a new product budget or a claim that every rendering budget passed. Review
`grid_performance/measurements.json` and owned-window images against the platform
budget and visual acceptance criteria. These same-Host proxy recovery cases do
not establish remote network-switch recovery or application-relaunch recovery.

Manual acceptance remains required. With a synthetic session only, enable the
system Chinese IME, acquire control, compose and edit Chinese text with candidate
selection, cancel composition, then commit exactly once and verify the PTY echo.
Repeat after resize and controller handoff; composition must remain local until
commit and the observing/lost-control view must not write. Check selection and
single-line paste from the real system clipboard, multiline rejection, focus,
font/cursor appearance, narrow-window scrolling and alternate-screen redraw.
Record macOS version, input method, display scale and observed results separately.
Automated EntityInputHandler calls exercise the native input seam but never count
as true OS IME or clipboard acceptance. `native.py` remains the ACP fixture and
is not evidence that a VT backend rendered these cases. Mobile platforms and
switching the default backend remain outside this desktop acceptance.
