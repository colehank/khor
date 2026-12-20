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
