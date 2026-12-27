//! Small, audited bridge for a future in-process WKWebView renderer.
//!
//! This crate is intentionally a spike. It creates one WebKit `WKWebView`,
//! hands its `NSView` to GPUI's native-view compositor, and exposes only the
//! lifecycle operations needed to prove ownership. Navigation, proxy setup,
//! authority, and browser tickets remain in the existing BrowserClient.

#[cfg(all(feature = "inprocess", target_os = "macos"))]
mod macos {
    // Keep the platform backend in the feature's dependency closure. The
    // executable probe selects `gpui_platform::application`, while this crate
    // owns the NativeView attachment and must compile the same backend.
    use gpui::{App, Focusable as _, NativeView, Window};
    use gpui_platform as _;
    use std::{ffi::c_void, ptr::NonNull};

    unsafe extern "C" {
        fn khor_browser_embed_create() -> *mut c_void;
        fn khor_browser_embed_release(pointer: *mut c_void);
        fn khor_browser_embed_is_attached(pointer: *mut c_void) -> bool;
        fn khor_browser_embed_close(pointer: *mut c_void) -> bool;
    }

    /// A GPUI-attached native WebKit view. The returned handle owns the GPUI
    /// attachment. All methods must run on the macOS main/UI thread.
    pub struct BrowserEmbed {
        view: NativeView,
        pointer: NonNull<c_void>,
    }

    impl BrowserEmbed {
        /// Creates a WebKit view and attaches it to the supplied GPUI window.
        /// The initial Swift retain is transferred to GPUI on success.
        pub fn new(window: &mut Window, cx: &mut App) -> Result<Self, &'static str> {
            // SAFETY: the Swift function returns a retained NSView only on the
            // macOS main thread. It is immediately passed to GPUI's documented
            // NativeView attachment API and released on every failure path.
            let pointer = NonNull::new(unsafe { khor_browser_embed_create() })
                .ok_or("WKWebView must be created on the macOS main thread")?;
            // SAFETY: pointer is a live, retained WKWebView and is not attached
            // to another hierarchy before NativeView::new.
            let view = match unsafe { NativeView::new(pointer, window, cx) } {
                Ok(view) => view,
                Err(_) => {
                    // SAFETY: this consumes the initial retain returned above.
                    unsafe { khor_browser_embed_release(pointer.as_ptr()) };
                    return Err("GPUI cannot attach a macOS native view");
                }
            };
            // SAFETY: NativeView::new retained the NSView for its attachment.
            unsafe { khor_browser_embed_release(pointer.as_ptr()) };
            Ok(Self { view, pointer })
        }

        /// Returns the GPUI handle to paint as an element.
        pub fn view(&self) -> NativeView {
            self.view.clone()
        }

        /// Gives keyboard focus to the attached view through GPUI's native-view
        /// focus routing. This also synchronizes AppKit's first responder after
        /// the view has been painted.
        pub fn focus(&self, window: &mut Window, cx: &mut App) -> bool {
            window.focus(&self.view.focus_handle(cx), cx);
            self.view.focus_handle(cx).is_focused(window)
        }

        /// Reports whether the GPUI compositor has attached the view to a live
        /// macOS window. GPUI still owns the actual frame and resize operation.
        pub fn is_attached(&self) -> bool {
            // SAFETY: the GPUI attachment keeps the view alive until self drops.
            unsafe { khor_browser_embed_is_attached(self.pointer.as_ptr()) }
        }

        /// Stops loading without removing the view from GPUI's hierarchy.
        pub fn close(&self) -> bool {
            // SAFETY: the GPUI attachment keeps the view alive until self drops.
            unsafe { khor_browser_embed_close(self.pointer.as_ptr()) }
        }
    }

    impl Drop for BrowserEmbed {
        fn drop(&mut self) {
            // SAFETY: `view` is still alive while this runs. Dropping it after
            // this call releases GPUI's retain and removes the native view.
            unsafe { khor_browser_embed_close(self.pointer.as_ptr()) };
        }
    }
}

#[cfg(all(feature = "inprocess", target_os = "macos"))]
pub use macos::BrowserEmbed;

#[cfg(not(all(feature = "inprocess", target_os = "macos")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrowserEmbed;

#[cfg(test)]
mod tests {
    use super::BrowserEmbed;

    #[test]
    fn the_spike_has_a_platform_neutral_type() {
        let _ = std::mem::size_of::<BrowserEmbed>();
    }
}
