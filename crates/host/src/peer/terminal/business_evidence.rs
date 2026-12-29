//! One local terminal-view observation; never an RTT or path-quality estimate.
use super::*;
use khor_network::p2p::BusinessReplyInfo;
use std::sync::OnceLock;
static ORIGIN: OnceLock<Instant> = OnceLock::new();
fn micros(at: Instant) -> u64 {
    at.saturating_duration_since(*ORIGIN.get_or_init(Instant::now))
        .as_micros()
        .min(u128::from(u64::MAX)) as u64
}
#[cfg(feature = "peer-relay")]
pub(super) fn timestamp() -> u64 {
    micros(Instant::now())
}
pub(super) fn start() -> Instant {
    ORIGIN.get_or_init(Instant::now);
    Instant::now()
}
pub(super) fn operation(action: &Action) -> Option<&'static str> {
    match action {
        Action::Read { .. } => Some("read"),
        Action::WriteReady => Some("write_ready"),
        Action::Input { .. } => Some("input"),
        Action::Receipt { .. } => Some("receipt"),
        _ => None,
    }
}
pub(super) struct Sample {
    pub scope: Scope,
    pub grant: Option<String>,
    pub epoch: Option<String>,
    pub connection: usize,
    pub generation: u64,
    pub operation: &'static str,
    pub started: Instant,
    pub completed: Instant,
}
impl Sample {
    pub fn info(&self, client: &TerminalClient) -> Option<BusinessReplyInfo> {
        let scope = client.scope.as_ref()?;
        if client.connection.close_reason().is_some() {
            return None;
        }
        if scope.session != self.scope.session
            || scope.generation != self.scope.generation
            || scope.attachment != self.scope.attachment
            || client.grant != self.grant
            || client.write_epoch != self.epoch
            || client.connection.stable_id() != self.connection
            || client.business_generation != self.generation
        {
            return None;
        }
        Some(BusinessReplyInfo {
            connection_type: client.connection.transport().mode,
            operation: self.operation,
            connection_generation: self.generation,
            completed_sample: client
                .business_completed
                .load(std::sync::atomic::Ordering::Relaxed),
            request_started_us: micros(self.started),
            completed_us: micros(self.completed),
            observed_at_us: micros(Instant::now()),
        })
    }
}
