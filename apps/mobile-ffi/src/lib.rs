//! Stable, bounded C ABI for native mobile hosts.
//!
//! This crate is intentionally small. Swift and Kotlin keep their platform
//! views, IME, selection and lifecycle callbacks, while this library keeps the
//! Rust terminal engine and Khor's authority gates. The ABI uses opaque `u64`
//! handles and bounded integer arguments only. It does not expose Rust-owned
//! pointers, strings, socket addresses, relay URLs, credentials or transport
//! objects.
//!
//! The current bootstrap ABI feeds terminal data in chunks of at most eight
//! bytes. Native hosts can pack UTF-8 bytes into a little-endian `u64` and call
//! `khor_mobile_feed_chunk` or `khor_mobile_send_input` repeatedly. A future
//! bulk-buffer ABI needs its own audited ownership contract and is deliberately
//! outside this slice.

#![cfg_attr(not(feature = "libghostty-vt"), allow(dead_code))]

#[cfg(feature = "libghostty-vt")]
mod host {
    use std::cell::RefCell;
    use std::collections::{HashMap, VecDeque};
    use std::sync::atomic::{AtomicU64, Ordering};

    use khor_mobile::ghostty_vt::GhosttyEngine;
    use khor_mobile::{
        Lifecycle, MobileAccess, MobileAdapter, MobileConnectionState, MobileTransport,
    };

    mod frame;
    pub use frame::*;

    pub const KHOR_MOBILE_OK: i32 = 0;
    pub const KHOR_MOBILE_REJECTED: i32 = 1;
    pub const KHOR_MOBILE_INVALID_HANDLE: i32 = -1;
    pub const KHOR_MOBILE_INVALID_ARGUMENT: i32 = -2;
    pub const KHOR_MOBILE_STALE_AUTHORITY: i32 = -3;
    pub const KHOR_MOBILE_INTERNAL_ERROR: i32 = -4;
    pub const KHOR_MOBILE_NOT_FOUND: i32 = -5;

    /// Queue limits are deliberately small until the native transport gets a
    /// real acknowledgement path. Native hosts must drain queues promptly.
    pub const KHOR_MOBILE_MAX_QUEUE_MESSAGES: usize = 128;
    pub const KHOR_MOBILE_MAX_QUEUE_BYTES: usize = 64 * 1024;

    pub const KHOR_MOBILE_FOREGROUND: u8 = 0;
    pub const KHOR_MOBILE_BACKGROUND: u8 = 1;
    pub const KHOR_MOBILE_OBSERVE: u8 = 0;
    pub const KHOR_MOBILE_CONTROL: u8 = 1;

    pub const KHOR_MOBILE_QUEUE_INPUT: u8 = 0;
    pub const KHOR_MOBILE_QUEUE_RESPONSE: u8 = 1;
    pub const KHOR_MOBILE_QUEUE_RESIZE: u8 = 2;

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct KhorMobileStatus {
        pub code: i32,
        pub lifecycle: u8,
        pub connection: u8,
        pub access: u8,
        pub reserved: u8,
        pub authority: u64,
        pub columns: u32,
        pub lines: u32,
        pub pending_input: u32,
        pub pending_response: u32,
        pub pending_resize: u32,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum FfiTransportError {
        QueueFull,
    }

    #[derive(Default)]
    struct FfiTransport {
        input: VecDeque<Vec<u8>>,
        input_bytes: usize,
        responses: VecDeque<Vec<u8>>,
        response_bytes: usize,
        resizes: VecDeque<(usize, usize)>,
        close_count: u32,
    }

    fn enqueue_bytes(
        queue: &mut VecDeque<Vec<u8>>,
        queued_bytes: &mut usize,
        bytes: &[u8],
    ) -> Result<(), FfiTransportError> {
        if queue.len() >= KHOR_MOBILE_MAX_QUEUE_MESSAGES
            || queued_bytes.saturating_add(bytes.len()) > KHOR_MOBILE_MAX_QUEUE_BYTES
        {
            return Err(FfiTransportError::QueueFull);
        }
        queue.push_back(bytes.to_vec());
        *queued_bytes += bytes.len();
        Ok(())
    }

    impl MobileTransport for FfiTransport {
        type Error = FfiTransportError;

        fn send_input(&mut self, _authority: u64, bytes: &[u8]) -> Result<(), Self::Error> {
            enqueue_bytes(&mut self.input, &mut self.input_bytes, bytes)
        }

        fn send_response(&mut self, _authority: u64, bytes: &[u8]) -> Result<(), Self::Error> {
            enqueue_bytes(&mut self.responses, &mut self.response_bytes, bytes)
        }

        fn send_resize(
            &mut self,
            _authority: u64,
            columns: usize,
            lines: usize,
        ) -> Result<(), Self::Error> {
            if self.resizes.len() >= KHOR_MOBILE_MAX_QUEUE_MESSAGES {
                return Err(FfiTransportError::QueueFull);
            }
            self.resizes.push_back((columns, lines));
            Ok(())
        }

        fn close(&mut self) {
            self.close_count = self.close_count.saturating_add(1);
            self.input.clear();
            self.input_bytes = 0;
            self.responses.clear();
            self.response_bytes = 0;
            self.resizes.clear();
        }
    }

    struct FfiSession {
        adapter: MobileAdapter<GhosttyEngine, FfiTransport>,
        frame: Option<frame::CachedFrame>,
        reset_failed: bool,
    }

    impl FfiSession {
        fn new(engine: GhosttyEngine) -> Self {
            let mut adapter = MobileAdapter::new(engine, FfiTransport::default());
            adapter.set_access(MobileAccess::Observe);
            Self {
                adapter,
                frame: None,
                reset_failed: false,
            }
        }

        fn invalidate(&mut self) {
            self.frame = None;
            self.adapter.transport_mut().close();
            self.adapter.set_access(MobileAccess::Observe);
        }

        // Replacement also discards scrollback, terminal modes and partial escape sequences.
        fn reset(&mut self) -> Result<(), i32> {
            let (columns, lines) = self.adapter.dimensions();
            let lifecycle = self.adapter.lifecycle();
            self.frame = None;
            self.adapter.detach();
            self.reset_failed = true;
            let engine = GhosttyEngine::new(columns, lines).ok_or(KHOR_MOBILE_INTERNAL_ERROR)?;
            *self = Self::new(engine);
            self.adapter.set_lifecycle(lifecycle);
            Ok(())
        }
    }

    static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);

    // Never wrap back to a live handle or generation, even across UI threads.
    fn next_id(counter: &AtomicU64) -> Option<u64> {
        let mut id = counter.load(Ordering::Relaxed);
        loop {
            match counter.compare_exchange_weak(
                id,
                id.checked_add(1)?,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Some(id),
                Err(actual) => id = actual,
            }
        }
    }

    // libghostty-vt is intentionally thread-confined. Native hosts must call all
    // functions for a handle on the thread that created it, normally the UI
    // thread. A cross-thread host needs an explicit mailbox above this ABI.
    thread_local! {
        static SESSIONS: RefCell<HashMap<u64, FfiSession>> = RefCell::new(HashMap::new());
    }

    fn with_session<R>(
        handle: u64,
        operation: impl FnOnce(&mut FfiSession) -> R,
    ) -> Result<R, i32> {
        if handle == 0 {
            return Err(KHOR_MOBILE_INVALID_HANDLE);
        }
        SESSIONS.with(|sessions| {
            let mut sessions = sessions
                .try_borrow_mut()
                .map_err(|_| KHOR_MOBILE_INTERNAL_ERROR)?;
            let session = sessions
                .get_mut(&handle)
                .ok_or(KHOR_MOBILE_INVALID_HANDLE)?;
            Ok(operation(session))
        })
    }

    fn unpack_chunk(packed: u64, len: u8) -> Result<[u8; 8], i32> {
        if len > 8 {
            return Err(KHOR_MOBILE_INVALID_ARGUMENT);
        }
        let mut bytes = packed.to_le_bytes();
        bytes[len as usize..].fill(0);
        Ok(bytes)
    }

    fn check_authority(session: &FfiSession, authority: u64) -> Result<(), i32> {
        if authority == 0 {
            return Err(KHOR_MOBILE_INVALID_ARGUMENT);
        }
        if session.adapter.authority() != Some(authority) {
            return Err(KHOR_MOBILE_STALE_AUTHORITY);
        }
        Ok(())
    }

    fn with_authority(
        handle: u64,
        authority: u64,
        operation: impl FnOnce(&mut FfiSession) -> i32,
    ) -> Result<i32, i32> {
        with_session(handle, |session| {
            check_authority(session, authority)?;
            Ok(operation(session))
        })
        .flatten()
    }

    fn result_for_bool(accepted: bool) -> i32 {
        if accepted {
            KHOR_MOBILE_OK
        } else {
            KHOR_MOBILE_REJECTED
        }
    }

    fn status_for(session: &FfiSession, code: i32) -> KhorMobileStatus {
        let (columns, lines) = session.adapter.dimensions();
        let transport = session.adapter.transport();
        KhorMobileStatus {
            code,
            lifecycle: match session.adapter.lifecycle() {
                Lifecycle::Foreground => KHOR_MOBILE_FOREGROUND,
                Lifecycle::Background => KHOR_MOBILE_BACKGROUND,
            },
            connection: match session.adapter.connection_state() {
                MobileConnectionState::Detached => 0,
                MobileConnectionState::Ready => 1,
                MobileConnectionState::Suspended => 2,
                MobileConnectionState::Reconnecting => 3,
            },
            access: match session.adapter.access() {
                MobileAccess::Observe => KHOR_MOBILE_OBSERVE,
                MobileAccess::Control => KHOR_MOBILE_CONTROL,
            },
            reserved: 0,
            authority: session.adapter.authority().unwrap_or(0),
            columns: columns as u32,
            lines: lines as u32,
            pending_input: transport.input.len() as u32,
            pending_response: transport.responses.len() as u32,
            pending_resize: transport.resizes.len() as u32,
        }
    }

    fn queue_message(session: &FfiSession, queue: u8, index: u32) -> Option<&[u8]> {
        let index = usize::try_from(index).ok()?;
        match queue {
            KHOR_MOBILE_QUEUE_INPUT => session
                .adapter
                .transport()
                .input
                .get(index)
                .map(Vec::as_slice),
            KHOR_MOBILE_QUEUE_RESPONSE => session
                .adapter
                .transport()
                .responses
                .get(index)
                .map(Vec::as_slice),
            _ => None,
        }
    }

    /// Create a terminal host and return an opaque handle. A zero return means
    /// that the requested geometry is outside the engine's bounded contract.
    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_create(columns: u32, lines: u32) -> u64 {
        let Some(engine) = GhosttyEngine::new(columns as usize, lines as usize) else {
            return 0;
        };
        let session = FfiSession::new(engine);
        let Some(handle) = next_id(&NEXT_HANDLE) else {
            return 0;
        };
        SESSIONS.with(|sessions| {
            let Ok(mut sessions) = sessions.try_borrow_mut() else {
                return 0;
            };
            sessions.insert(handle, session);
            handle
        })
    }

    /// Destroy a host. Unknown handles are ignored to keep teardown idempotent.
    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_destroy(handle: u64) {
        SESSIONS.with(|sessions| {
            if let Ok(mut sessions) = sessions.try_borrow_mut() {
                sessions.remove(&handle);
            }
        });
    }

    /// Return lifecycle, connection, authority, geometry and queue counters.
    /// An invalid handle returns `code = KHOR_MOBILE_INVALID_HANDLE`.
    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_status(handle: u64) -> KhorMobileStatus {
        match with_session(handle, |session| status_for(session, KHOR_MOBILE_OK)) {
            Ok(status) => status,
            Err(code) => KhorMobileStatus {
                code,
                ..KhorMobileStatus::default()
            },
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_attach(handle: u64, authority: u64) -> i32 {
        with_session(handle, |session| {
            if authority == 0 {
                return KHOR_MOBILE_INVALID_ARGUMENT;
            }
            if session.adapter.lifecycle() != Lifecycle::Foreground {
                return KHOR_MOBILE_REJECTED;
            }
            if session.adapter.authority() == Some(authority) {
                return result_for_bool(
                    session.adapter.connection_state() == MobileConnectionState::Ready,
                );
            }
            if (session.reset_failed || session.adapter.authority().is_some())
                && session.reset().is_err()
            {
                return KHOR_MOBILE_INTERNAL_ERROR;
            }
            session.adapter.attach(authority);
            KHOR_MOBILE_OK
        })
        .unwrap_or_else(|code| code)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_detach_for(handle: u64, authority: u64) -> i32 {
        with_authority(handle, authority, |session| {
            session
                .reset()
                .map_or_else(|code| code, |()| KHOR_MOBILE_OK)
        })
        .unwrap_or_else(|code| code)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_set_lifecycle(handle: u64, lifecycle: u8) -> i32 {
        with_session(handle, |session| match lifecycle {
            KHOR_MOBILE_FOREGROUND => {
                session.adapter.set_lifecycle(Lifecycle::Foreground);
                KHOR_MOBILE_OK
            }
            KHOR_MOBILE_BACKGROUND => {
                session.invalidate();
                session.adapter.set_lifecycle(Lifecycle::Background);
                KHOR_MOBILE_OK
            }
            _ => KHOR_MOBILE_INVALID_ARGUMENT,
        })
        .unwrap_or_else(|code| code)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_set_access_for(handle: u64, authority: u64, access: u8) -> i32 {
        with_authority(handle, authority, |session| match access {
            KHOR_MOBILE_OBSERVE => {
                session.invalidate();
                session.adapter.set_access(MobileAccess::Observe);
                KHOR_MOBILE_OK
            }
            KHOR_MOBILE_CONTROL => {
                if session.adapter.connection_state() != MobileConnectionState::Ready {
                    return KHOR_MOBILE_REJECTED;
                }
                session.frame = None;
                session.adapter.set_access(MobileAccess::Control);
                KHOR_MOBILE_OK
            }
            _ => KHOR_MOBILE_INVALID_ARGUMENT,
        })
        .unwrap_or_else(|code| code)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_begin_reconnect_for(handle: u64, authority: u64) -> i32 {
        with_authority(handle, authority, |session| {
            session.invalidate();
            session.adapter.begin_reconnect();
            KHOR_MOBILE_OK
        })
        .unwrap_or_else(|code| code)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_finish_reconnect(handle: u64, authority: u64) -> i32 {
        with_session(handle, |session| {
            if authority == 0 {
                return KHOR_MOBILE_INVALID_ARGUMENT;
            }
            result_for_bool(session.adapter.finish_reconnect(authority))
        })
        .unwrap_or_else(|code| code)
    }

    /// Feed up to eight bytes of remote terminal output. Bytes are packed in
    /// little-endian order. The authority must still match the attached view.
    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_feed_chunk(
        handle: u64,
        authority: u64,
        packed: u64,
        len: u8,
    ) -> i32 {
        let Ok(bytes) = unpack_chunk(packed, len) else {
            return KHOR_MOBILE_INVALID_ARGUMENT;
        };
        with_session(handle, |session| {
            if let Err(code) = check_authority(session, authority) {
                return code;
            }
            session.frame = None;
            session
                .adapter
                .feed_output(&bytes[..len as usize])
                .map(result_for_bool)
                .unwrap_or(KHOR_MOBILE_REJECTED)
        })
        .unwrap_or_else(|code| code)
    }

    /// Forward up to eight bytes of user input through the attached authority.
    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_send_input(
        handle: u64,
        authority: u64,
        packed: u64,
        len: u8,
    ) -> i32 {
        let Ok(bytes) = unpack_chunk(packed, len) else {
            return KHOR_MOBILE_INVALID_ARGUMENT;
        };
        with_session(handle, |session| {
            if let Err(code) = check_authority(session, authority) {
                return code;
            }
            session
                .adapter
                .send_input(&bytes[..len as usize])
                .map(result_for_bool)
                .unwrap_or(KHOR_MOBILE_REJECTED)
        })
        .unwrap_or_else(|code| code)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_resize(
        handle: u64,
        authority: u64,
        columns: u32,
        lines: u32,
    ) -> i32 {
        with_session(handle, |session| {
            if let Err(code) = check_authority(session, authority) {
                return code;
            }
            session.frame = None;
            session
                .adapter
                .apply_touch(khor_mobile::TouchAction::Resize {
                    columns: columns as usize,
                    lines: lines as usize,
                })
                .map(result_for_bool)
                .unwrap_or(KHOR_MOBILE_REJECTED)
        })
        .unwrap_or_else(|code| code)
    }

    /// Return the length of a queued input or response message. Resize events
    /// are represented in the status counter and have no byte payload.
    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_pending_message_len_for(
        handle: u64,
        authority: u64,
        queue: u8,
        index: u32,
    ) -> i32 {
        with_authority(handle, authority, |session| {
            if !matches!(queue, KHOR_MOBILE_QUEUE_INPUT | KHOR_MOBILE_QUEUE_RESPONSE) {
                return KHOR_MOBILE_INVALID_ARGUMENT;
            }
            queue_message(session, queue, index)
                .and_then(|message| i32::try_from(message.len()).ok())
                .unwrap_or(KHOR_MOBILE_NOT_FOUND)
        })
        .unwrap_or_else(|code| code)
    }

    /// Return one byte from a queued input or response message. The caller
    /// drains the queue by calling `khor_mobile_clear_queue_for` after consuming it.
    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_pending_message_byte_for(
        handle: u64,
        authority: u64,
        queue: u8,
        message: u32,
        byte: u32,
    ) -> i32 {
        with_authority(handle, authority, |session| {
            if !matches!(queue, KHOR_MOBILE_QUEUE_INPUT | KHOR_MOBILE_QUEUE_RESPONSE) {
                return KHOR_MOBILE_INVALID_ARGUMENT;
            }
            queue_message(session, queue, message)
                .and_then(|message| message.get(usize::try_from(byte).ok()?))
                .map(|byte| i32::from(*byte))
                .unwrap_or(KHOR_MOBILE_NOT_FOUND)
        })
        .unwrap_or_else(|code| code)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn khor_mobile_clear_queue_for(handle: u64, authority: u64, queue: u8) -> i32 {
        with_authority(handle, authority, |session| {
            let transport = session.adapter.transport_mut();
            match queue {
                KHOR_MOBILE_QUEUE_INPUT => {
                    transport.input.clear();
                    transport.input_bytes = 0;
                }
                KHOR_MOBILE_QUEUE_RESPONSE => {
                    transport.responses.clear();
                    transport.response_bytes = 0;
                }
                KHOR_MOBILE_QUEUE_RESIZE => transport.resizes.clear(),
                _ => return KHOR_MOBILE_INVALID_ARGUMENT,
            }
            KHOR_MOBILE_OK
        })
        .unwrap_or_else(|code| code)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn attach_control(handle: u64, authority: u64) -> i32 {
            assert_eq!(khor_mobile_attach(handle, authority), KHOR_MOBILE_OK);
            assert_eq!(khor_mobile_status(handle).access, KHOR_MOBILE_OBSERVE);
            khor_mobile_set_access_for(handle, authority, KHOR_MOBILE_CONTROL)
        }

        fn packed(bytes: &[u8]) -> (u64, u8) {
            assert!(bytes.len() <= 8);
            let mut value = [0; 8];
            value[..bytes.len()].copy_from_slice(bytes);
            (u64::from_le_bytes(value), bytes.len() as u8)
        }

        #[test]
        fn native_host_lifecycle_revalidates_authority_before_writes() {
            let handle = khor_mobile_create(80, 24);
            assert_ne!(handle, 0);
            assert_eq!(
                khor_mobile_send_input(handle, 7, 0x61, 1),
                KHOR_MOBILE_STALE_AUTHORITY
            );
            assert_eq!(attach_control(handle, 7), KHOR_MOBILE_OK);
            let (packed, len) = packed(b"ls");
            assert_eq!(
                khor_mobile_send_input(handle, 7, packed, len),
                KHOR_MOBILE_OK
            );
            assert_eq!(khor_mobile_status(handle).pending_input, 1);
            assert_eq!(
                khor_mobile_set_lifecycle(handle, KHOR_MOBILE_BACKGROUND),
                KHOR_MOBILE_OK
            );
            assert_eq!(
                khor_mobile_send_input(handle, 7, packed, len),
                KHOR_MOBILE_REJECTED
            );
            assert_eq!(
                khor_mobile_set_lifecycle(handle, KHOR_MOBILE_FOREGROUND),
                KHOR_MOBILE_OK
            );
            assert_eq!(khor_mobile_status(handle).connection, 3);
            assert_eq!(
                khor_mobile_finish_reconnect(handle, 8),
                KHOR_MOBILE_REJECTED
            );
            assert_eq!(khor_mobile_finish_reconnect(handle, 7), KHOR_MOBILE_OK);
            assert_eq!(khor_mobile_status(handle).pending_input, 0);
            assert_eq!(
                khor_mobile_send_input(handle, 7, packed, len),
                KHOR_MOBILE_REJECTED
            );
            assert_eq!(
                khor_mobile_set_access_for(handle, 7, KHOR_MOBILE_CONTROL),
                KHOR_MOBILE_OK
            );
            assert_eq!(
                khor_mobile_send_input(handle, 7, packed, len),
                KHOR_MOBILE_OK
            );
            khor_mobile_destroy(handle);
            assert_eq!(khor_mobile_status(handle).code, KHOR_MOBILE_INVALID_HANDLE);
        }

        #[test]
        fn observe_mode_suppresses_input_and_terminal_replies() {
            let handle = khor_mobile_create(80, 24);
            assert_eq!(khor_mobile_attach(handle, 11), KHOR_MOBILE_OK);
            assert_eq!(
                khor_mobile_set_access_for(handle, 11, KHOR_MOBILE_OBSERVE),
                KHOR_MOBILE_OK
            );
            let (packed, len) = packed(b"x");
            assert_eq!(
                khor_mobile_send_input(handle, 11, packed, len),
                KHOR_MOBILE_REJECTED
            );
            assert_eq!(
                khor_mobile_feed_chunk(handle, 11, packed, len),
                KHOR_MOBILE_OK
            );
            assert_eq!(khor_mobile_status(handle).pending_response, 0);
            khor_mobile_destroy(handle);
        }

        #[test]
        fn terminal_output_and_resize_are_available_to_native_host() {
            let handle = khor_mobile_create(80, 24);
            assert_eq!(attach_control(handle, 13), KHOR_MOBILE_OK);
            let (packed, len) = packed(b"ok");
            assert_eq!(
                khor_mobile_feed_chunk(handle, 13, packed, len),
                KHOR_MOBILE_OK
            );
            assert_eq!(khor_mobile_resize(handle, 13, 100, 30), KHOR_MOBILE_OK);
            let status = khor_mobile_status(handle);
            assert_eq!((status.columns, status.lines), (100, 30));
            khor_mobile_destroy(handle);
        }

        #[test]
        fn replacing_authority_clears_old_transport_queues() {
            let handle = khor_mobile_create(80, 24);
            assert_eq!(attach_control(handle, 23), KHOR_MOBILE_OK);
            let (input, input_len) = packed(b"old");
            assert_eq!(
                khor_mobile_send_input(handle, 23, input, input_len),
                KHOR_MOBILE_OK
            );
            let (query, query_len) = packed(b"\x1b[6n");
            assert_eq!(
                khor_mobile_feed_chunk(handle, 23, query, query_len),
                KHOR_MOBILE_OK
            );
            let before = khor_mobile_status(handle);
            assert_eq!(before.pending_input, 1);
            assert_eq!(before.pending_response, 1);

            assert_eq!(attach_control(handle, 24), KHOR_MOBILE_OK);
            let after = khor_mobile_status(handle);
            assert_eq!(after.authority, 24);
            assert_eq!(after.pending_input, 0);
            assert_eq!(after.pending_response, 0);
            assert_eq!(after.pending_resize, 0);
            assert_eq!(
                khor_mobile_pending_message_len_for(handle, 24, KHOR_MOBILE_QUEUE_INPUT, 0),
                KHOR_MOBILE_NOT_FOUND
            );
            assert_eq!(
                khor_mobile_send_input(handle, 23, input, input_len),
                KHOR_MOBILE_STALE_AUTHORITY
            );
            assert_eq!(
                khor_mobile_send_input(handle, 24, input, input_len),
                KHOR_MOBILE_OK
            );
            khor_mobile_destroy(handle);
        }

        #[test]
        fn stale_callbacks_cannot_control_or_drain_another_binding() {
            let h = khor_mobile_create(24, 10);
            assert_eq!(attach_control(h, 17), KHOR_MOBILE_OK);
            assert_eq!(khor_mobile_attach(h, 18), KHOR_MOBILE_OK);
            assert_eq!(
                khor_mobile_set_access_for(h, 17, KHOR_MOBILE_CONTROL),
                KHOR_MOBILE_STALE_AUTHORITY
            );
            assert_eq!(khor_mobile_send_input(h, 18, 65, 1), KHOR_MOBILE_REJECTED);
            assert_eq!(
                khor_mobile_set_access_for(h, 18, KHOR_MOBILE_CONTROL),
                KHOR_MOBILE_OK
            );
            assert_eq!(khor_mobile_send_input(h, 18, 65, 1), KHOR_MOBILE_OK);
            for result in [
                khor_mobile_pending_message_byte_for(h, 17, KHOR_MOBILE_QUEUE_INPUT, 0, 0),
                khor_mobile_pending_message_len_for(h, 17, KHOR_MOBILE_QUEUE_INPUT, 0),
                khor_mobile_clear_queue_for(h, 17, KHOR_MOBILE_QUEUE_INPUT),
                khor_mobile_begin_reconnect_for(h, 17),
                khor_mobile_detach_for(h, 17),
            ] {
                assert_eq!(result, KHOR_MOBILE_STALE_AUTHORITY);
            }
            assert_eq!(
                khor_mobile_pending_message_byte_for(h, 18, KHOR_MOBILE_QUEUE_INPUT, 0, 0),
                65
            );
            assert_eq!(khor_mobile_begin_reconnect_for(h, 18), KHOR_MOBILE_OK);
            assert_eq!(
                khor_mobile_set_access_for(h, 18, KHOR_MOBILE_CONTROL),
                KHOR_MOBILE_REJECTED
            );
            assert_eq!(khor_mobile_finish_reconnect(h, 18), KHOR_MOBILE_OK);
            assert_eq!(khor_mobile_status(h).pending_input, 0);
            assert_eq!(khor_mobile_send_input(h, 18, 65, 1), KHOR_MOBILE_REJECTED);
            khor_mobile_destroy(h);
        }

        #[test]
        fn queues_reject_before_unbounded_growth() {
            let handle = khor_mobile_create(80, 24);
            assert_eq!(attach_control(handle, 31), KHOR_MOBILE_OK);
            let (input, input_len) = packed(b"x");
            for _ in 0..KHOR_MOBILE_MAX_QUEUE_MESSAGES {
                assert_eq!(
                    khor_mobile_send_input(handle, 31, input, input_len),
                    KHOR_MOBILE_OK
                );
            }
            assert_eq!(
                khor_mobile_send_input(handle, 31, input, input_len),
                KHOR_MOBILE_REJECTED
            );
            assert_eq!(
                khor_mobile_status(handle).pending_input,
                KHOR_MOBILE_MAX_QUEUE_MESSAGES as u32
            );
            assert_eq!(
                khor_mobile_clear_queue_for(handle, 31, KHOR_MOBILE_QUEUE_INPUT),
                KHOR_MOBILE_OK
            );

            let (query, query_len) = packed(b"\x1b[6n");
            for _ in 0..KHOR_MOBILE_MAX_QUEUE_MESSAGES {
                assert_eq!(
                    khor_mobile_feed_chunk(handle, 31, query, query_len),
                    KHOR_MOBILE_OK
                );
            }
            assert_eq!(
                khor_mobile_feed_chunk(handle, 31, query, query_len),
                KHOR_MOBILE_REJECTED
            );
            assert_eq!(
                khor_mobile_status(handle).pending_response,
                KHOR_MOBILE_MAX_QUEUE_MESSAGES as u32
            );
            assert_eq!(
                khor_mobile_clear_queue_for(handle, 31, KHOR_MOBILE_QUEUE_RESPONSE),
                KHOR_MOBILE_OK
            );

            for _ in 0..KHOR_MOBILE_MAX_QUEUE_MESSAGES {
                assert_eq!(khor_mobile_resize(handle, 31, 80, 24), KHOR_MOBILE_OK);
            }
            assert_eq!(khor_mobile_resize(handle, 31, 80, 24), KHOR_MOBILE_REJECTED);
            assert_eq!(
                khor_mobile_status(handle).pending_resize,
                KHOR_MOBILE_MAX_QUEUE_MESSAGES as u32
            );
            assert_eq!(
                khor_mobile_clear_queue_for(handle, 31, KHOR_MOBILE_QUEUE_RESIZE),
                KHOR_MOBILE_OK
            );
            assert_eq!(khor_mobile_status(handle).pending_resize, 0);
            khor_mobile_destroy(handle);
        }

        #[test]
        fn invalid_handle_chunk_and_queue_inputs_fail_closed() {
            let invalid = 0xfeed_u64;
            assert_eq!(khor_mobile_status(invalid).code, KHOR_MOBILE_INVALID_HANDLE);
            assert_eq!(
                khor_mobile_detach_for(invalid, 1),
                KHOR_MOBILE_INVALID_HANDLE
            );
            assert_eq!(
                khor_mobile_feed_chunk(invalid, 1, 0, 9),
                KHOR_MOBILE_INVALID_ARGUMENT
            );

            let handle = khor_mobile_create(80, 24);
            assert_ne!(handle, 0);
            assert_eq!(attach_control(handle, 19), KHOR_MOBILE_OK);
            assert_eq!(
                khor_mobile_send_input(handle, 19, 0, 9),
                KHOR_MOBILE_INVALID_ARGUMENT
            );
            assert_eq!(
                khor_mobile_pending_message_len_for(handle, 19, 99, 0),
                KHOR_MOBILE_INVALID_ARGUMENT
            );
            assert_eq!(
                khor_mobile_pending_message_byte_for(handle, 19, KHOR_MOBILE_QUEUE_INPUT, 0, 0),
                KHOR_MOBILE_NOT_FOUND
            );
            assert_eq!(
                khor_mobile_clear_queue_for(handle, 19, 99),
                KHOR_MOBILE_INVALID_ARGUMENT
            );

            let (packed, len) = packed(b"x");
            assert_eq!(
                khor_mobile_send_input(handle, 19, packed, len),
                KHOR_MOBILE_OK
            );
            assert_eq!(khor_mobile_status(handle).pending_input, 1);
            assert_eq!(
                khor_mobile_pending_message_len_for(handle, 19, KHOR_MOBILE_QUEUE_INPUT, 0),
                1
            );
            assert_eq!(
                khor_mobile_pending_message_byte_for(handle, 19, KHOR_MOBILE_QUEUE_INPUT, 0, 0),
                i32::from(b'x')
            );
            assert_eq!(
                khor_mobile_pending_message_byte_for(handle, 19, KHOR_MOBILE_QUEUE_INPUT, 0, 1),
                KHOR_MOBILE_NOT_FOUND
            );
            assert_eq!(
                khor_mobile_clear_queue_for(handle, 19, KHOR_MOBILE_QUEUE_INPUT),
                KHOR_MOBILE_OK
            );
            assert_eq!(khor_mobile_status(handle).pending_input, 0);
            khor_mobile_destroy(handle);
            khor_mobile_destroy(handle);
        }
    }
}

#[cfg(feature = "libghostty-vt")]
pub use host::*;
