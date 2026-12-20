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

The full platform dependency graph adds nine exact license exceptions, without
changing the global license allowlist: arrayref 0.3.9 (BSD-2-Clause), exr 1.74.3,
lebe 0.5.3, tiny-skia/tiny-skia-path 0.12.0 (BSD-3-Clause), libloading 0.8.9 (ISC),
and cbindgen 0.28.0, dwrote 0.11.5, option-ext 0.2.0 (MPL-2.0). These are unmodified
upstream sources. Their copyright/license notices remain in the fetched sources;
any later distribution must retain the applicable notices and MPL source files.
This task does not package or distribute an application. MPL exceptions do not
permit introducing the GPL Zed editor. Version/source changes require review again.

All nine rejected SPDX expressions have one license, rather than a selectable
MIT/Apache alternative. The application disables upstream default features and
its QA-only image dependency enables PNG alone. GPUI itself unconditionally
enables its image codec list (including EXR), resvg and tiny-skia; Cargo features
are additive, so downstream cannot disable these without forking the agreed GPUI
revision. cbindgen is gpui_apple's build dependency; dwrote is zed-font-kit's
Windows path; option-ext comes through dirs-sys/dirs/font-kit. Exact direct edges,
platform conditions, declared SPDX expressions and archive checksums are recorded
in `docs/architecture/evidence/p41/dependency-review.json` and enforced alongside
the original P2 policy, including mutated source/license/parent negative controls.
The `tauri-winrt-notification` adapter through notify-rust is permitted only for
Desktop, at its reviewed archive/Windows edge; Tauri and Wry application stacks
remain forbidden, as do all GUI dependencies in Core and Headless roles.

## Informational font-parser maintenance exception

[RUSTSEC-2026-0192](https://rustsec.org/advisories/RUSTSEC-2026-0192) reports
`ttf-parser` as **Unmaintained**, with no fixed version. The native GPUI dependency
uses 0.25.1 directly for font parsing and via fontdb/usvg for SVG text; the full
platform graph also includes gpui_wgpu. This is reachable only from Desktop.
The exact archive/source, version and parent edges are in the P4.1 evidence file;
the policy rejects newly reachable Core, Headless and SessionHost paths with
negative controls for each role.

The one advisory ID is ignored while `unmaintained = "all"` remains enabled.
This does not ignore other advisories or future vulnerabilities for ttf-parser.
Reassess by **2027-01-15**, before distribution, and on any GPUI/parser version,
source, dependency-path or supported-platform change. Prefer an upstream GPUI
migration to the suggested `skrifa`/fontations APIs; it is not a drop-in package
rename for the pinned GPUI interfaces. A safe compatible upstream replacement
removes the exception. This narrowly permits development of the entry and makes
no claim of completed distribution compliance.
