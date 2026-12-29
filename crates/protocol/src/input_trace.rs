//! Opt-in bounded QA timings. Never accepts runtime text, identifiers or payloads.
#[derive(Clone, Copy)]
pub enum Operation {
    Read,
    WriteReady,
    Input,
    Receipt,
    Other,
}
#[derive(Clone, Copy)]
pub enum Event {
    ClientReauthorizeBegin,
    ClientReauthorizeEnd,
    AuthorityQueued,
    AuthorityWorkBegin,
    AuthorityIdentityBegin,
    AuthorityIdentityEnd,
    AuthorityRecordBegin,
    AuthorityRecordEnd,
    AuthorityWorkEnd,
    AuthorityReturned,
    ClientAuthorizeBegin,
    ClientAuthorizeEnd,
    ClientSend,
    ClientReply,
    ServerReceived,
    ServerLockBegin,
    ServerLockEnd,
    ServerAuthorizeBegin,
    ServerAuthorizeEnd,
    LocalBegin,
    LocalEnd,
    ResponseBegin,
    ResponseEnd,
    PreflightRecheckBegin,
    PreflightRecheckEnd,
    WriterScopeBegin,
    WriterScopeEnd,
    HighwaterBegin,
    HighwaterEnd,
    PendingBegin,
    PendingEnd,
    PtyBegin,
    PtyEnd,
    DeliveredBegin,
    DeliveredEnd,
}

// Disabled expansion does not evaluate its arguments or add a call on hot paths.
#[cfg(not(feature = "qa-input-trace"))]
#[macro_export]
macro_rules! qa_input_trace {
    ($operation:expr, $event:ident $(,)?) => {{}};
}
#[cfg(feature = "qa-input-trace")]
#[macro_export]
macro_rules! qa_input_trace {
    ($operation:expr, $event:ident $(,)?) => {
        $crate::input_trace::emit($operation, $crate::input_trace::Event::$event)
    };
}

#[cfg(not(feature = "qa-input-trace"))]
#[macro_export]
macro_rules! qa_input_trace_scope {
    ($name:ident, $operation:expr $(,)?) => {{}};
}
#[cfg(feature = "qa-input-trace")]
#[macro_export]
macro_rules! qa_input_trace_scope {
    ($name:ident, $operation:expr $(,)?) => {
        let $name = $operation;
    };
}
#[cfg(not(feature = "qa-input-trace"))]
#[macro_export]
macro_rules! qa_input_trace_future {
    ($operation:expr, $begin:ident, $end:ident, $future:expr $(,)?) => {
        $future
    };
}
#[cfg(feature = "qa-input-trace")]
#[macro_export]
macro_rules! qa_input_trace_future {
    ($operation:expr, $begin:ident, $end:ident, $future:expr $(,)?) => {
        async {
            $crate::qa_input_trace!($operation, $begin);
            let result = $future.await;
            $crate::qa_input_trace!($operation, $end);
            result
        }
    };
}
#[cfg(not(feature = "qa-input-trace"))]
#[macro_export]
macro_rules! qa_input_trace_host_stderr {
    ($command:expr $(,)?) => {{}};
}
#[cfg(feature = "qa-input-trace")]
#[macro_export]
macro_rules! qa_input_trace_host_stderr {
    ($command:expr $(,)?) => {
        if $crate::input_trace::is_enabled() {
            $command.stderr(std::process::Stdio::inherit());
        }
    };
}

#[cfg(feature = "qa-input-trace")]
mod enabled {
    use super::{Event, Operation};
    use std::{
        io::Write,
        sync::{
            OnceLock,
            atomic::{AtomicUsize, Ordering},
        },
        time::Instant,
    };
    const LIMIT: usize = 256;
    static CONFIG: OnceLock<Option<Instant>> = OnceLock::new();
    static USED: AtomicUsize = AtomicUsize::new(0);

    fn reserve(used: &AtomicUsize) -> bool {
        let mut current = used.load(Ordering::Relaxed);
        loop {
            if current >= LIMIT {
                return false;
            }
            // Only values below LIMIT reach the addition, including after a
            // failed CAS. Never increment a saturated or arbitrary high value.
            match used.compare_exchange_weak(
                current,
                current + 1,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(observed) => current = observed,
            }
        }
    }
    fn line(operation: Operation, event: Event, elapsed: u128) -> Option<String> {
        let operation = match operation {
            Operation::Read => "read",
            Operation::WriteReady => "write_ready",
            Operation::Input => "input",
            Operation::Receipt => "receipt",
            Operation::Other => return None,
        };
        let event = match event {
            Event::ClientReauthorizeBegin => "client_reauthorize_begin",
            Event::ClientReauthorizeEnd => "client_reauthorize_end",
            Event::AuthorityQueued => "authority_queued",
            Event::AuthorityWorkBegin => "authority_work_begin",
            Event::AuthorityIdentityBegin => "authority_identity_begin",
            Event::AuthorityIdentityEnd => "authority_identity_end",
            Event::AuthorityRecordBegin => "authority_record_begin",
            Event::AuthorityRecordEnd => "authority_record_end",
            Event::AuthorityWorkEnd => "authority_work_end",
            Event::AuthorityReturned => "authority_returned",
            Event::ClientAuthorizeBegin => "client_authorize_begin",
            Event::ClientAuthorizeEnd => "client_authorize_end",
            Event::ClientSend => "client_send",
            Event::ClientReply => "client_reply",
            Event::ServerReceived => "server_received",
            Event::ServerLockBegin => "server_lock_begin",
            Event::ServerLockEnd => "server_lock_end",
            Event::ServerAuthorizeBegin => "server_authorize_begin",
            Event::ServerAuthorizeEnd => "server_authorize_end",
            Event::LocalBegin => "local_begin",
            Event::LocalEnd => "local_end",
            Event::ResponseBegin => "response_begin",
            Event::ResponseEnd => "response_end",
            Event::PreflightRecheckBegin => "preflight_recheck_begin",
            Event::PreflightRecheckEnd => "preflight_recheck_end",
            Event::WriterScopeBegin => "writer_scope_begin",
            Event::WriterScopeEnd => "writer_scope_end",
            Event::HighwaterBegin => "highwater_begin",
            Event::HighwaterEnd => "highwater_end",
            Event::PendingBegin => "pending_begin",
            Event::PendingEnd => "pending_end",
            Event::PtyBegin => "pty_begin",
            Event::PtyEnd => "pty_end",
            Event::DeliveredBegin => "delivered_begin",
            Event::DeliveredEnd => "delivered_end",
        };
        Some(format!(
            "{{\"qa_input\":{{\"operation\":\"{operation}\",\"event\":\"{event}\",\"elapsed_us\":{}}}}}\n",
            elapsed.min(u128::from(u64::MAX))
        ))
    }
    fn requested(value: Option<&str>) -> bool {
        value == Some("1")
    }
    pub fn is_enabled() -> bool {
        CONFIG
            .get_or_init(|| {
                requested(std::env::var("KHOR_QA_INPUT_TRACE").ok().as_deref()).then(Instant::now)
            })
            .is_some()
    }
    fn recovery_only(operation: Operation, event: Event) -> bool {
        matches!(operation, Operation::Read)
            || matches!(
                event,
                Event::ClientReauthorizeBegin
                    | Event::ClientReauthorizeEnd
                    | Event::AuthorityQueued
                    | Event::AuthorityWorkBegin
                    | Event::AuthorityIdentityBegin
                    | Event::AuthorityIdentityEnd
                    | Event::AuthorityRecordBegin
                    | Event::AuthorityRecordEnd
                    | Event::AuthorityWorkEnd
                    | Event::AuthorityReturned
            )
    }
    pub fn emit(operation: Operation, event: Event) {
        static RECOVERY: OnceLock<bool> = OnceLock::new();
        if recovery_only(operation, event)
            && !*RECOVERY
                .get_or_init(|| requested(std::env::var("KHOR_QA_RECOVERY_SPANS").ok().as_deref()))
        {
            return;
        }
        if matches!(operation, Operation::Other) {
            return;
        }
        let Some(start) = CONFIG.get_or_init(|| {
            requested(std::env::var("KHOR_QA_INPUT_TRACE").ok().as_deref()).then(Instant::now)
        }) else {
            return;
        };
        if !reserve(&USED) {
            return;
        }
        if let Some(line) = line(operation, event, start.elapsed().as_micros()) {
            // Ignore diagnostics sink errors; never change the business result.
            let _ = std::io::stderr().lock().write_all(line.as_bytes());
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn budget_handles_extremes_and_concurrent_reservations() {
            for initial in [LIMIT, LIMIT + 1, usize::MAX] {
                let used = AtomicUsize::new(initial);
                assert!(!reserve(&used));
                assert_eq!(used.load(Ordering::Relaxed), initial);
            }
            let boundary = AtomicUsize::new(LIMIT - 1);
            assert!(reserve(&boundary));
            assert!(!reserve(&boundary));
            assert_eq!(boundary.load(Ordering::Relaxed), LIMIT);

            let used = AtomicUsize::new(0);
            let accepted = AtomicUsize::new(0);
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| {
                        for _ in 0..LIMIT {
                            if reserve(&used) {
                                accepted.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    });
                }
            });
            assert_eq!(used.load(Ordering::Relaxed), LIMIT);
            assert_eq!(accepted.load(Ordering::Relaxed), LIMIT);
        }

        #[test]
        fn recovery_extensions_do_not_change_legacy_input_events() {
            assert!(recovery_only(Operation::Read, Event::ClientSend));
            assert!(recovery_only(Operation::Input, Event::AuthorityQueued));
            assert!(recovery_only(
                Operation::Receipt,
                Event::ClientReauthorizeBegin
            ));
            assert!(!recovery_only(
                Operation::Input,
                Event::ClientAuthorizeBegin
            ));
            assert!(!recovery_only(Operation::Input, Event::ClientSend));
            let row = line(Operation::Read, Event::AuthorityRecordEnd, 7).unwrap();
            let row: serde_json::Value = serde_json::from_str(&row).unwrap();
            assert_eq!(row["qa_input"]["operation"], "read");
            assert_eq!(row["qa_input"]["event"], "authority_record_end");
        }
        #[test]
        fn bounded_fixed_schema_and_budget() {
            assert!(!requested(None));
            assert!(!requested(Some("0")));
            assert!(!requested(Some("true")));
            assert!(requested(Some("1")));
            let used = AtomicUsize::new(0);
            for _ in 0..LIMIT {
                assert!(reserve(&used));
            }
            assert!(!reserve(&used));
            assert_eq!(used.load(Ordering::Relaxed), LIMIT);
            let output = line(Operation::Input, Event::PendingEnd, u128::MAX).unwrap();
            assert!(output.len() < 160);
            let value: serde_json::Value = serde_json::from_str(&output).unwrap();
            assert_eq!(value["qa_input"]["operation"], "input");
            assert_eq!(value["qa_input"]["event"], "pending_end");
            assert_eq!(value["qa_input"]["elapsed_us"].as_u64(), Some(u64::MAX));
            assert_eq!(value["qa_input"].as_object().unwrap().len(), 3);
            assert!(line(Operation::Other, Event::ClientSend, 0).is_none());
        }
    }
}
#[cfg(feature = "qa-input-trace")]
pub use enabled::{emit, is_enabled};
#[cfg(all(test, not(feature = "qa-input-trace")))]
mod tests {
    #[test]
    fn disabled_does_not_evaluate_arguments() {
        crate::qa_input_trace!(panic!("disabled arguments evaluated"), ClientSend);
        crate::qa_input_trace_scope!(unused, panic!("disabled scope evaluated"));
        crate::qa_input_trace_host_stderr!(panic!("disabled stdio evaluated"));
        let original = crate::qa_input_trace_future!(
            panic!("disabled timing evaluated"),
            ClientSend,
            ClientReply,
            17
        );
        assert_eq!(original, 17);
    }
}
