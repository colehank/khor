//! Opt-in request-local timing; never network RTT, ACK, identity or authority.
use std::{
    io::Write,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};
const LIMIT: usize = 256;
static USED: AtomicUsize = AtomicUsize::new(0);
fn reserve(used: &AtomicUsize) -> Option<bool> {
    let mut current = used.load(Ordering::Relaxed);
    loop {
        if current > LIMIT {
            return None;
        }
        match used.compare_exchange_weak(current, current + 1, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => return Some(current < LIMIT),
            Err(observed) => current = observed,
        }
    }
}

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Outcome {
    CancelledOrEarlyExit,
    PreReplyError,
    PreReplyDeadline,
    PermissionError,
    PermissionDeadline,
    ReplyExpired,
    PermissionCompletedTooLate,
    Complete,
    Unresponsive,
}
pub(super) struct Spans {
    started: Instant,
    reply: Option<u64>,
    permission_begin: Option<u64>,
    permission_end: Option<u64>,
    pub outcome: Outcome,
}
impl Spans {
    pub fn begin() -> Option<Self> {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        if !*ENABLED.get_or_init(|| std::env::var("KHOR_QA_RECOVERY_SPANS").is_ok_and(|v| v == "1"))
        {
            return None;
        }
        match reserve(&USED) {
            Some(true) => Some(Self {
                started: Instant::now(),
                reply: None,
                permission_begin: None,
                permission_end: None,
                outcome: Outcome::CancelledOrEarlyExit,
            }),
            Some(false) => {
                let _ = std::io::stderr()
                    .lock()
                    .write_all(b"{\"qa_recovery_spans\":{\"incomplete\":true}}\n");
                None
            }
            None => None,
        }
    }
    fn elapsed(&self) -> u64 {
        self.started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
    }
    pub fn reply(&mut self) {
        self.reply = Some(self.elapsed());
    }
    pub fn permission_begin(&mut self) {
        self.permission_begin = Some(self.elapsed());
    }
    pub fn permission_end(&mut self) {
        self.permission_end = Some(self.elapsed());
    }
    fn snapshot(&self, elapsed: u64) -> serde_json::Value {
        serde_json::json!({"qa_recovery_spans": {
            "elapsed_us": elapsed, "reply_available_us": self.reply,
            "permission_begin_us": self.permission_begin,
            "permission_end_us": self.permission_end, "outcome": self.outcome,
        }})
    }
}
impl Drop for Spans {
    fn drop(&mut self) {
        // Sink failures never replace the original business result. Missing,
        // saturated or truncated observations must remain incomplete in QA.
        let line = self.snapshot(self.elapsed()).to_string() + "\n";
        let _ = std::io::stderr().lock().write_all(line.as_bytes());
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cap_is_bounded_and_saturation_is_announced_once() {
        let used = AtomicUsize::new(0);
        for _ in 0..LIMIT {
            assert_eq!(reserve(&used), Some(true));
        }
        assert_eq!(reserve(&used), Some(false));
        assert_eq!(reserve(&used), None);
        assert_eq!(used.load(Ordering::Relaxed), LIMIT + 1);
        assert_eq!(reserve(&AtomicUsize::new(usize::MAX)), None);
    }
    #[test]
    fn missing_stages_are_null_and_schema_contains_no_external_text() {
        let span = Spans {
            started: Instant::now(),
            reply: Some(10),
            permission_begin: Some(11),
            permission_end: None,
            outcome: Outcome::PermissionDeadline,
        };
        let value = span.snapshot(50);
        let row = &value["qa_recovery_spans"];
        assert_eq!(row.as_object().unwrap().len(), 5);
        assert_eq!(row["reply_available_us"], 10);
        assert_eq!(row["permission_begin_us"], 11);
        assert!(row["permission_end_us"].is_null());
        assert_eq!(row["outcome"], "permission_deadline");
        // This test inspects the pure record and must not emit diagnostic IO.
        std::mem::forget(span);
    }
}
