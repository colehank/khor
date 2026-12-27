# In-process browser embedding spike

This crate proves the smallest possible GPUI/WebKit ownership boundary. With
`--features inprocess` on macOS, `build.rs` compiles `native/BrowserEmbed.swift`
into a static Swift library. `BrowserEmbed::new` creates a retained
`WKWebView`, attaches its `NSView` through `gpui::NativeView`, and releases the
initial Swift retain. `focus`, `is_attached`, `close`, and `Drop` exercise the
lifecycle. GPUI owns the view frame and resizing through its native-view scene.

The spike deliberately excludes URL loading, proxy configuration, credentials,
page events, and authority. Those remain in `BrowserClient` until this boundary
passes a real unlocked macOS test. The existing out-of-process helper remains
the production renderer while this is evaluated.

It is intentionally excluded from the root Cargo workspace and is not linked
into `khor-desktop` yet. Run it through this manifest directly so its optional
GPUI/WebKit graph cannot widen any product dependency role before the in-process
renderer migration is reviewed.

## Build check

```sh
cargo check --manifest-path crates/browser-embed/Cargo.toml --features inprocess
```

The build requires Xcode's macOS SDK and a macOS target. On Linux/Windows the
crate compiles as a no-op platform type.

## Manual probe

Run the included probe on an unlocked macOS desktop. It creates a GPUI window,
paints `embed.view()` as a full-size child, checks `is_attached()` after one
frame, calls `focus()` and `close()`, then drops the handle and exits.

```sh
cargo run --manifest-path crates/browser-embed/Cargo.toml --features inprocess --example native_view_spike
```

Only after this real GUI probe passes should BrowserClient navigation and
`BrowserSurface` events move in-process. The probe does not yet exercise URL
loading, proxy configuration, credentials, page events, or authority.
