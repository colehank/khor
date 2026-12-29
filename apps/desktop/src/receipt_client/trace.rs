//! Opt-in development evidence only. No reference, address, grant or error text.
use super::*;

#[cfg(any(test, feature = "qa"))]
fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("KHOR_DIAG_TRACE").is_ok_and(|v| v == "1"))
}

#[cfg(any(test, feature = "qa"))]
fn line(stage: &str, outcome: &str, elapsed: Duration) -> String {
    let stage = match stage {
        "local-state"
        | "local-state-wait"
        | "progress-queued"
        | "progress-worker"
        | "progress-context"
        | "progress-result"
        | "progress-visible-expired"
        | "terminal-queue"
        | "terminal-operation"
        | "authorize-before"
        | "authorize-after"
        | "terminal-attach"
        | "terminal-renew"
        | "terminal-read"
        | "terminal-input"
        | "terminal-receipt"
        | "terminal-authority"
        | "terminal-visible-expired"
        | "terminal-port"
        | "test-progress"
        | "test-observe"
        | "test-granted"
        | "test-read-first"
        | "test-take-control"
        | "test-receipt"
        | "test-revoked"
        | "test-transfer"
        | "test-revoke"
        | "test-end"
        | "test-client-gate" => stage,
        _ => "unknown",
    };
    let outcome = match outcome {
        "started"
        | "ok"
        | "cancelled"
        | "denied"
        | "changed"
        | "unavailable"
        | "invalid"
        | "confirmed"
        | "rejected"
        | "unknown"
        | "expired"
        | "not-confirmed"
        | "closed"
        | "no-current-context"
        | "binding-mismatch"
        | "dequeued"
        | "authority-lost"
        | "session-not-visible"
        | "write-not-visible" => outcome,
        _ => "unknown",
    };
    let elapsed = elapsed.as_millis().min(60_000);
    format!("KHOR_TASK_VIEWER stage={stage} outcome={outcome} elapsed_ms={elapsed}")
}

pub(super) fn event(stage: &'static str, outcome: &'static str, elapsed: Duration) {
    #[cfg(any(test, feature = "qa"))]
    if enabled() {
        eprintln!("{}", line(stage, outcome, elapsed));
    }
    #[cfg(not(any(test, feature = "qa")))]
    let _ = (stage, outcome, elapsed);
}

pub(super) fn since(stage: &'static str, outcome: &'static str, sent: Instant) {
    #[cfg(any(test, feature = "qa"))]
    if enabled() {
        event(stage, outcome, sent.elapsed());
    }
    #[cfg(not(any(test, feature = "qa")))]
    let _ = (stage, outcome, sent);
}

pub(super) fn queued(deadline: Instant) {
    #[cfg(any(test, feature = "qa"))]
    if enabled()
        && let Some(sent) = deadline.checked_sub(BUDGET)
    {
        since("terminal-queue", "dequeued", sent);
    }
    #[cfg(not(any(test, feature = "qa")))]
    let _ = deadline;
}

pub(super) fn result<T>(value: &Result<T, Failure>) -> &'static str {
    match value {
        Ok(_) => "ok",
        Err(Failure::Denied) => "denied",
        Err(Failure::Changed) => "changed",
        Err(Failure::Unavailable) => "unavailable",
        Err(Failure::Invalid) => "invalid",
    }
}

pub(super) fn reply(stage: &'static str, reply: &TaskReply) -> &'static str {
    let outcome = match reply.state.as_str() {
        "confirmed" => "confirmed",
        "denied" => "denied",
        "rejected" => "rejected",
        _ => "unknown",
    };
    event(stage, outcome, Duration::ZERO);
    outcome
}

pub(super) struct Span {
    stage: &'static str,
    started: Option<Instant>,
}

impl Span {
    pub(super) fn start(stage: &'static str) -> Self {
        #[cfg(any(test, feature = "qa"))]
        if enabled() {
            let started = Instant::now();
            event(stage, "started", Duration::ZERO);
            return Self {
                stage,
                started: Some(started),
            };
        }
        Self {
            stage,
            started: None,
        }
    }
    pub(super) fn end(&mut self, outcome: &'static str) {
        if let Some(sent) = self.started.take() {
            since(self.stage, outcome, sent);
        }
    }
    pub(super) fn finish<T>(&mut self, value: &Result<T, Failure>) {
        self.end(result(value));
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        self.end("cancelled");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbitrary_stage_and_outcome_text_is_not_exported() {
        let private = "private-reference-or-credential";
        let evidence = line(private, private, Duration::from_secs(120));
        assert_eq!(
            evidence,
            "KHOR_TASK_VIEWER stage=unknown outcome=unknown elapsed_ms=60000"
        );
        assert!(!evidence.contains(private));
    }

    #[test]
    fn explicit_denial_and_expired_proof_remain_distinct() {
        assert_eq!(result::<()>(&Err(Failure::Denied)), "denied");
        assert_eq!(result::<()>(&Err(Failure::Changed)), "changed");
        assert_ne!(
            line("authorize-before", "denied", Duration::ZERO),
            line("progress-visible-expired", "expired", Duration::ZERO)
        );
    }
}
