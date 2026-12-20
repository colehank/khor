# 0009 · One GPUI source for the native desktop

P4.1 uses upstream GPUI and gpui_platform at
`72729192efec27c9f1072f5fba3c272dc38ee2fa`, matching the selected Zed editor revision's
GPUI dependency. Both come from one repository/revision so their App/Window types
remain identical when the editor is embedded later. No GPUI source is vendored or
patched. Zed's GPL editor is not introduced by this entry.

The upstream toolchain is 1.100.0. A real 1.95 build failed at the unstable
trim_prefix API in gpui_macros; the shared development toolchain moves to 1.100.1,
with desktop's declared minimum 1.100 and the core minimum left at 1.95. This
change does not relax the CLI budgets or domain boundaries.

Desktop is a distinct dependency role: it may use GPUI and existing application
services; Core, Headless and SessionHost continue rejecting GUI dependencies.
Desktop rejects a second Wry/Tauri stack. Architecture checks require exactly one
reviewed GPUI source. The two immutable upstream font/capture forks in the resolved
graph are explicitly named; unknown registries/Git sources remain denied and Git
sources must use revs. Offline builds require a prior `cargo fetch --locked` into
the isolated Cargo cache. Dependencies add resolution/download cost even when a
headless target does not compile the macOS window.

`font-kit` is explicitly enabled: disabling all default features otherwise renders
window geometry with no glyphs. `runtime_shaders` uses runtime Metal compilation,
verified on Apple Silicon with Xcode but no standalone Metal compiler. QA alone
enables GPUI's own scene readback; it cannot capture another application's window.

Positive cases are the real native window/Artifact and retained page during Node
failure. Negative cases include old refresh completion, missing Node without
initialization, unsupported target exit, overwriting QA files and glyph-free
images. A second or changed GPUI source must continue failing architecture checks.
Full editor/session/workspace UI and durable tasks remain later work.
