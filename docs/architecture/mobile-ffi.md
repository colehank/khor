# Native mobile FFI host contract

`apps/mobile-ffi` is the narrow native host boundary for iOS and Android. It
shares `khor-terminal::GhosttyEngine` through `khor-mobile::MobileAdapter`.
Swift and Kotlin own the platform view, IME, selection, scrolling gestures and
lifecycle callbacks. The Rust side owns terminal state, authority epochs and
write gating.

## ABI shape

The checked-in C header is `apps/mobile-ffi/include/khor_mobile_ffi.h`. The ABI
uses only `extern "C"` functions, opaque `uint64_t` handles, bounded integers and
a `KhorMobileStatus` value. No Rust pointer, string, socket address, Relay URL,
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
`khor_mobile_pending_message_len` and `khor_mobile_pending_message_byte`, then
calls `khor_mobile_clear_queue` after its authenticated transport has accepted
the bytes. A future bulk-buffer ABI requires a separately audited ownership and
lifetime contract. Each input and response queue is bounded to 128 messages and
64 KiB, while resize events are bounded to 128 messages. A full queue returns
`KHOR_MOBILE_REJECTED` and never grows. Replacing an authority, detaching or
destroying a host clears all queued messages before the next authority can
write, so an old session's bytes cannot be drained through a new session.

## Lifecycle contract

1. Create the handle on the native view's UI thread.
2. Attach the already-authorized session epoch with `khor_mobile_attach`.
3. Set `KHOR_MOBILE_CONTROL` only after the host has authorized writes. Use
   `KHOR_MOBILE_OBSERVE` for a read-only view.
4. On background, call `khor_mobile_set_lifecycle(...BACKGROUND)`. Input,
   resize and terminal replies are rejected while suspended.
5. On foreground, call `...FOREGROUND`, then `khor_mobile_finish_reconnect`
   with the still-current authority. The adapter remains reconnecting until
   that check succeeds.
6. On network changes, call `khor_mobile_begin_reconnect` and complete the
   same authority check after the host has rebuilt its transport.
7. Call `khor_mobile_detach` and then `khor_mobile_destroy` when the view is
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
