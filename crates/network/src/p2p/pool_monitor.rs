//! Explicit pool QA only: bounded collection, detached nonblocking publication.
//! No endpoint owner, identifier, payload, URL or address crosses the queue.
use super::*;
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Instant;

const EXCHANGES: u8 = 8;
const EVENTS: usize = 64;
static CLAIMS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static WRITER: OnceLock<Option<(Instant, mpsc::SyncSender<Batch>)>> = OnceLock::new();

#[derive(Clone, serde::Serialize)]
struct Event {
    at_ms: f64,
    stage: &'static str,
    outcome: &'static str,
    phase: u8,
    budget_ms: Option<f64>,
    delivery: u64,
}
#[derive(serde::Serialize)]
struct Batch {
    slot: u8,
    protocol: &'static str,
    complete: bool,
    events: Vec<Event>,
}
pub(super) struct Trace<'a> {
    original: &'a OpenedConnection,
    phase: &'a std::sync::atomic::AtomicU8,
    origin: Instant,
    sender: mpsc::SyncSender<Batch>,
    slot: u8,
    protocol: &'static str,
    rows: Mutex<Vec<Event>>,
    incomplete: AtomicBool,
    outcome: Mutex<&'static str>,
}
fn enabled(config: &NetworkConfig, monitor: bool) -> bool {
    monitor && config.relay_pool() && config.observes_discovery()
}
fn claim(counter: &std::sync::atomic::AtomicU8) -> Option<u8> {
    let mut current = counter.load(Ordering::Relaxed);
    while current < EXCHANGES {
        match counter.compare_exchange_weak(
            current,
            current + 1,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return Some(current),
            Err(actual) => current = actual,
        }
    }
    None
}
impl<'a> Trace<'a> {
    pub(super) fn new(
        original: &'a OpenedConnection,
        phase: &'a std::sync::atomic::AtomicU8,
        monitor: bool,
    ) -> Option<Self> {
        if !enabled(&original.config, monitor) {
            return None;
        }
        let protocol = match original.alpn() {
            ALPN | STATUS_PROGRESS_ALPN => "status",
            TERMINAL_ALPN => "terminal",
            _ => return None,
        };
        let slot = claim(&CLAIMS)?;
        let (origin, sender) = WRITER
            .get_or_init(|| {
                let (sender, receiver) = mpsc::sync_channel::<Batch>(usize::from(EXCHANGES));
                let origin = Instant::now();
                let _thread = std::thread::Builder::new()
                    .name("pool-qa-observation".into())
                    .spawn(move || {
                        use std::io::Write;
                        while let Ok(batch) = receiver.recv() {
                            let _ = writeln!(
                                std::io::stderr().lock(),
                                "{}",
                                serde_json::json!({"pool_monitor":batch})
                            );
                        }
                    })
                    .ok()?;
                Some((origin, sender))
            })
            .as_ref()?;
        let trace = Self {
            original,
            phase,
            origin: *origin,
            sender: sender.clone(),
            slot,
            protocol,
            rows: Mutex::new(Vec::with_capacity(EVENTS)),
            incomplete: AtomicBool::new(false),
            outcome: Mutex::new("cancelled"),
        };
        trace.mark("exchange_begin", "pending");
        Some(trace)
    }
    pub(super) fn mark(&self, stage: &'static str, outcome: &'static str) {
        self.record(stage, outcome, None);
    }
    fn record(&self, stage: &'static str, outcome: &'static str, budget_ms: Option<f64>) {
        let Ok(mut rows) = self.rows.try_lock() else {
            self.incomplete.store(true, Ordering::Relaxed);
            return;
        };
        if rows.len() == EVENTS {
            self.incomplete.store(true, Ordering::Relaxed);
            return;
        }
        rows.push(Event {
            at_ms: self.origin.elapsed().as_secs_f64() * 1000.0,
            stage,
            outcome,
            phase: self.phase.load(Ordering::Acquire),
            budget_ms,
            delivery: self.original.delivery_progress.load(Ordering::Acquire),
        });
    }
    pub(super) fn finish(&self, outcome: &'static str) {
        if let Ok(mut value) = self.outcome.try_lock() {
            *value = outcome;
        } else {
            self.incomplete.store(true, Ordering::Relaxed);
        }
    }
}
impl Drop for Trace<'_> {
    fn drop(&mut self) {
        // No lock wait, native read, flush/join or IO on cancellation/close.
        let Ok(rows) = self.rows.get_mut() else {
            return;
        };
        let Ok(outcome) = self.outcome.get_mut() else {
            return;
        };
        if let Some(mut last) = rows.last().cloned() {
            last.at_ms = self.origin.elapsed().as_secs_f64() * 1000.0;
            last.phase = self.phase.load(Ordering::Acquire);
            last.delivery = self.original.delivery_progress.load(Ordering::Acquire);
            last.stage = "exchange_end";
            last.outcome = *outcome;
            if rows.len() < EVENTS {
                rows.push(last);
            } else {
                self.incomplete.store(true, Ordering::Relaxed);
            }
        }
        let batch = Batch {
            slot: self.slot,
            protocol: self.protocol,
            complete: !self.incomplete.load(Ordering::Relaxed),
            events: std::mem::take(rows),
        };
        let _ = self.sender.try_send(batch);
    }
}
pub(super) fn mark(trace: Option<&Trace<'_>>, stage: &'static str, outcome: &'static str) {
    if let Some(trace) = trace {
        trace.mark(stage, outcome);
    }
}
pub(super) fn finish(trace: Option<&Trace<'_>>, outcome: &'static str) {
    if let Some(trace) = trace {
        trace.finish(outcome);
    }
}

pub(super) fn budget(
    trace: Option<&Trace<'_>>,
    stage: &'static str,
    outcome: &'static str,
    budget: Duration,
) {
    if let Some(trace) = trace {
        trace.record(stage, outcome, Some(budget.as_secs_f64() * 1000.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordinary_and_non_pool_observation_are_disabled() {
        let ordinary = NetworkConfig::default();
        assert!(!enabled(&ordinary, false));
        assert!(!enabled(&ordinary, true));
        assert!(!enabled(&ordinary.with_discovery_diagnostics(true), true));
    }
    #[test]
    fn claims_are_process_bounded_without_wrap() {
        let counter = std::sync::atomic::AtomicU8::new(0);
        for expected in 0..EXCHANGES {
            assert_eq!(claim(&counter), Some(expected));
        }
        for _ in 0..300 {
            assert_eq!(claim(&counter), None);
        }
        assert_eq!(counter.load(Ordering::Relaxed), EXCHANGES);
        assert_eq!(claim(&std::sync::atomic::AtomicU8::new(u8::MAX)), None);
    }
    #[test]
    fn detached_publication_full_queue_refuses_without_waiting() {
        let (sender, _receiver) = mpsc::sync_channel(1);
        let batch = || Batch {
            slot: 0,
            protocol: "terminal",
            complete: true,
            events: Vec::new(),
        };
        assert!(sender.try_send(batch()).is_ok());
        assert!(matches!(
            sender.try_send(batch()),
            Err(mpsc::TrySendError::Full(_))
        ));
    }
}
