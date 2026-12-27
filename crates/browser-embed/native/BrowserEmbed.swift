// Minimal in-process WebKit probe. The GPUI crate owns the NSView hierarchy.
// This file deliberately has no navigation, proxy, credential, or page bridge.
import AppKit
import WebKit

private func checkedView(_ pointer: UnsafeMutableRawPointer) -> WKWebView? {
    Unmanaged<WKWebView>.fromOpaque(pointer).takeUnretainedValue()
}

@_cdecl("khor_browser_embed_create")
public func khorBrowserEmbedCreate() -> UnsafeMutableRawPointer? {
    guard Thread.isMainThread else { return nil }
    let view = WKWebView(frame: .zero, configuration: WKWebViewConfiguration())
    return Unmanaged.passRetained(view).toOpaque()
}

// Releases the initial retain returned by khor_browser_embed_create. GPUI has
// its own retain after NativeView::new succeeds.
@_cdecl("khor_browser_embed_release")
public func khorBrowserEmbedRelease(_ pointer: UnsafeMutableRawPointer?) {
    guard let pointer else { return }
    Unmanaged<WKWebView>.fromOpaque(pointer).release()
}

// GPUI controls the frame. This probe only checks that the view is attached to
// a live window after a GPUI frame has painted it.
@_cdecl("khor_browser_embed_is_attached")
public func khorBrowserEmbedIsAttached(_ pointer: UnsafeMutableRawPointer) -> Bool {
    guard Thread.isMainThread, let view = checkedView(pointer) else { return false }
    return view.window != nil
}

@_cdecl("khor_browser_embed_close")
public func khorBrowserEmbedClose(_ pointer: UnsafeMutableRawPointer) -> Bool {
    guard Thread.isMainThread, let view = checkedView(pointer) else { return false }
    view.stopLoading()
    return true
}
