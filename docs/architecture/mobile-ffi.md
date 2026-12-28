# Native mobile FFI host contract

`apps/mobile-ffi` is the narrow native host boundary for iOS and Android. It
shares `khor-terminal::GhosttyEngine` through `khor-mobile::MobileAdapter`.
Swift and Kotlin own the platform view, IME, selection, scrolling gestures and
lifecycle callbacks. The Rust side owns terminal state, authority epochs and
write gating.

## ABI shape

Version 2 uses authority-bound `_for` symbols for mutations and queue access.
The unscoped symbols have been removed to prevent an older host from calling
the changed ABI with missing arguments. Rebuild native hosts with this header.
The checked-in C header is `apps/mobile-ffi/include/khor_mobile_ffi.h`. The ABI
uses only `extern "C"` functions, opaque `uint64_t` handles, bounded integers and
fixed-size status, frame, page and theme values. No borrowed pointer, socket address, Relay URL,
credential or transport object crosses the boundary.

`khor_mobile_create(columns, lines)` returns a handle, or zero for invalid
geometry. Every operation returns `KHOR_MOBILE_OK`, `KHOR_MOBILE_REJECTED`, or a
negative error. Native code must inspect `khor_mobile_status` after lifecycle
and reconnect events. A stale authority is rejected with
`KHOR_MOBILE_STALE_AUTHORITY`; missing queue messages return
`KHOR_MOBILE_NOT_FOUND`, while an unknown queue returns
`KHOR_MOBILE_INVALID_ARGUMENT`.

The bootstrap data path packs at most eight bytes in little-endian order into a
`uint64_t`. The host repeats `khor_mobile_feed_chunk` for remote output and
`khor_mobile_send_input` for user input. Generated terminal replies and user
input are separate queues. Native code reads a queued message with
`khor_mobile_pending_message_len_for` and `khor_mobile_pending_message_byte_for`, then
calls `khor_mobile_clear_queue_for` after its authenticated transport has accepted
the bytes. A future bulk-buffer ABI requires a separately audited ownership and
lifetime contract. Each input and response queue is bounded to 128 messages and
64 KiB, while resize events are bounded to 128 messages. A full queue returns
`KHOR_MOBILE_REJECTED` and never grows. Replacing an authority, detaching or
destroying a host clears all queued messages before the next authority can
write, so an old session's bytes cannot be drained through a new session.
Suspension, reconnect and downgrade discard pending writes too. Every fresh
attachment starts in observe mode. Replacing an authority or detaching resets
the parser, visible cells and scrollback. A foreground host must explicitly
grant control after validating the current capability.

## Visible frames

Call `khor_mobile_frame(handle, authority, dark)` once per redraw, then read
`khor_mobile_frame_page(handle, authority, generation, index)` from zero
until exactly `byte_count` bytes have arrived. Each page owns up to 1024 bytes.
The [C header](../../apps/mobile-ffi/include/khor_mobile_ffi.h) defines the
little-endian record layout. Cells may span pages. The frame is capped at
4 MiB and only one capture is cached per handle. A new capture, terminal
output, scroll, resize, capability or lifecycle change invalidates that cache.
A detached, suspended, reconnecting or mismatched reader receives no bytes.
Discard the entire result on an error, including pages already read. Clear
native copies and uncommitted text immediately upon revocation or replacement.

The frame contains visible cells only. Hidden glyphs are omitted, inverse is
resolved, widths are terminal columns, and foreground/background colors are
packed sRGB values. `khor_mobile_theme` exports shared opaque-surface tokens.
`khor_mobile_scroll` applies signed libghostty viewport deltas locally.
`khor_mobile_scroll_to_bottom` returns to live output. Both work in observe
mode. Native bindings must also bind asynchronous callbacks to the current
transport generation, since the renderer cannot authenticate sessions or
revocations itself.

## Lifecycle contract

1. Create the handle on the native view's UI thread.
2. Attach the already-authorized session epoch with `khor_mobile_attach`.
3. Set `KHOR_MOBILE_CONTROL` only after the host has authorized writes. Use
   `KHOR_MOBILE_OBSERVE` for a read-only view.
4. On background, call `khor_mobile_set_lifecycle(...BACKGROUND)`. Input,
   resize and terminal replies are rejected while suspended.
5. On foreground, call `...FOREGROUND`, then `khor_mobile_finish_reconnect`
   with the still-current authority. The adapter remains reconnecting until
   that check succeeds. The resumed view is read-only until the host explicitly
   restores control with the validated authority and capability.
6. On network changes, call `khor_mobile_begin_reconnect_for` and complete the
   same authority check after the host has rebuilt its transport.
7. Call `khor_mobile_detach_for` and then `khor_mobile_destroy` when the view is
   permanently released.

The libghostty-vt object is thread-confined. All operations for one handle must
remain on the creating thread. A host that receives network callbacks on a
worker thread must marshal them to the UI/engine thread. This avoids an unsafe
cross-thread claim while the upstream engine remains non-`Send`.

## Evidence and limits

Rust unit tests exercise authority replacement, background/foreground recovery,
read-only response suppression, terminal output and resize through the C ABI
functions. The crate builds `cdylib`, `staticlib` and `rlib` artifacts for a
native packaging pipeline. This slice does not include Swift or Kotlin source,
JNI/Swift module generation, IME/selection behavior, lock-screen recovery,
network switching, simulator runs, or real-device acceptance. Those remain
explicit P4.5 work after a platform host is wired to this contract.
