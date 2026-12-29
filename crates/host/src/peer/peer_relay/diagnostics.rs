//! Opt-in local setup observations. No identifiers, addresses, grants or replies.
use super::*;
use std::{future::Future, sync::Mutex, time::Instant};

/// Fixed refusal vocabulary only. Observations never replace or wrap errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Refusal {
    RequestShape,
    ScopeShape,
    ServiceDisabled,
    IdentityRead,
    IdentityChanged,
    RecordRead,
    RecordMissing,
    RecordInvalid,
    ClockCheck,
    GrantMissing,
    ActorMismatch,
    ScopeMismatch,
    GrantNotYetValid,
    GrantExpired,
    AdmissionChanged,
    TerminalGrantChanged,
    TerminalServiceDisabled,
    SessionRead,
    SessionGeneration,
    NodeRecordRead,
    NodeCall,
    NodeRefused,
    NodeOutputInvalid,
    SessionExited,
    ClockEvidenceRead,
    ClockEvidenceMissing,
    ClockEpochMismatch,
    ClockDigestMismatch,
    ClockSampling,
    ClockBootRead,
    ClockBootMismatch,
    ClockElapsedRegressed,
    ClockOverflow,
    ClockDrift,
    ClockFenced,
    ClockReplacementRace,
    ClockOwnerAbsent,
    ClockOwnerProbeError,
    ClockRetire,
    ClockMutex,
}
pub(super) fn refusal(reason: Refusal) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static USED: AtomicUsize = AtomicUsize::new(0);
    if !*ENABLED.get_or_init(|| std::env::var("KHOR_DIAG_TRACE").is_ok_and(|value| value == "1")) {
        return;
    }
    if USED
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            if n < 256 { Some(n + 1) } else { None }
        })
        .is_ok()
    {
        eprintln!("{}", serde_json::json!({"peer_refusal":{"check":reason}}));
    }
}
pub(super) fn checked<T>(reason: Refusal, result: Result<T>) -> Result<T> {
    result.inspect_err(|_| refusal(reason))
}
pub(super) fn allowed(reason: Refusal, result: bool) -> bool {
    if !result {
        refusal(reason);
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupPhase {
    EndpointBind,
    LocalAdmission,
    CarrierPrepare,
    OuterConnect,
    UpstreamReady,
    InnerConnect,
    TerminalAttach,
}
const PHASES: [SetupPhase; 7] = [
    SetupPhase::EndpointBind,
    SetupPhase::LocalAdmission,
    SetupPhase::CarrierPrepare,
    SetupPhase::OuterConnect,
    SetupPhase::UpstreamReady,
    SetupPhase::InnerConnect,
    SetupPhase::TerminalAttach,
];
#[derive(Clone, Copy, Default)]
struct Step {
    calls: u32,
    completed: u32,
    elapsed_ms: f64,
    active: u32,
    since: Option<Instant>,
}
impl Step {
    fn elapsed_at(&self, now: Instant) -> f64 {
        self.elapsed_ms
            + self.since.map_or(0., |since| {
                now.saturating_duration_since(since).as_secs_f64() * 1000. * f64::from(self.active)
            })
    }
    fn settle(&mut self, now: Instant) {
        self.elapsed_ms = self.elapsed_at(now);
        self.since = Some(now);
    }
}
struct State {
    sequence: u64,
    current: Option<(u64, SetupPhase)>,
    last: Option<SetupPhase>,
    steps: [Step; 7],
    overlapping: bool,
}
struct Inner {
    started: Instant,
    state: Mutex<State>,
}
#[derive(Clone)]
pub struct SetupDiagnostics(Arc<Inner>);
impl Default for SetupDiagnostics {
    fn default() -> Self {
        Self::starting_at(Instant::now())
    }
}
impl SetupDiagnostics {
    pub fn starting_at(started: Instant) -> Self {
        Self(Arc::new(Inner {
            started,
            state: Mutex::new(State {
                sequence: 0,
                current: None,
                last: None,
                steps: [Step::default(); 7],
                overlapping: false,
            }),
        }))
    }
}
struct Span {
    report: SetupDiagnostics,
    sequence: u64,
    phase: SetupPhase,
    completed: bool,
}
impl Drop for Span {
    fn drop(&mut self) {
        let mut state = self
            .report
            .0
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let step = &mut state.steps[self.phase as usize];
        step.settle(Instant::now());
        step.active = step.active.saturating_sub(1);
        if step.active == 0 {
            step.since = None;
        }
        if self.completed {
            step.completed = step.completed.saturating_add(1);
        }
        if state.current == Some((self.sequence, self.phase)) {
            state.current = None;
        }
    }
}
impl SetupDiagnostics {
    pub async fn measure<T>(
        report: Option<&Self>,
        phase: SetupPhase,
        operation: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let Some(report) = report else {
            return operation.await;
        };
        let sequence = {
            let mut state = report.0.state.lock().unwrap_or_else(|e| e.into_inner());
            state.overlapping |= state.steps.iter().any(|step| step.active > 0);
            state.sequence = state.sequence.wrapping_add(1);
            let sequence = state.sequence;
            state.current = Some((sequence, phase));
            state.last = Some(phase);
            let step = &mut state.steps[phase as usize];
            step.settle(Instant::now());
            step.active = step.active.saturating_add(1);
            step.calls = step.calls.saturating_add(1);
            sequence
        };
        let mut span = Span {
            report: report.clone(),
            sequence,
            phase,
            completed: false,
        };
        let result = operation.await;
        span.completed = result.is_ok();
        drop(span);
        result
    }
    pub fn snapshot(&self) -> serde_json::Value {
        let state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let steps: Vec<_> = PHASES
            .iter()
            .filter_map(|phase| {
                let step = state.steps[*phase as usize];
                (step.calls > 0).then(|| {
                    serde_json::json!({"phase":phase,"calls":step.calls,
                "completed":step.completed,"in_flight":step.active,"elapsed_ms":step.elapsed_at(now)})
                })
            })
            .collect();
        let incomplete = PHASES.iter().copied().find(|phase| {
            let step = state.steps[*phase as usize];
            step.calls > step.completed
        });
        serde_json::json!({"phase":incomplete.or(state.current.map(|(_,p)|p)).or(state.last),
            "total_ms":self.0.started.elapsed().as_secs_f64()*1000.,"steps":steps,"timings_overlap":state.overlapping,
            "attach_response_received":state.steps[SetupPhase::TerminalAttach as usize].completed>0})
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refusal_observers_preserve_authority_results_and_error_types() {
        assert!(!allowed(Refusal::GrantExpired, false));
        assert!(allowed(Refusal::ScopeMismatch, true));
        let error = checked::<()>(
            Refusal::NodeCall,
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into()),
        )
        .unwrap_err();
        assert_eq!(
            error.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            serde_json::to_value(Refusal::ClockDrift).unwrap(),
            "clock_drift"
        );
        assert_eq!(
            serde_json::to_value(Refusal::GrantExpired).unwrap(),
            "grant_expired"
        );
    }

    #[tokio::test]
    async fn live_snapshots_include_pending_time_without_accumulating_observations() {
        let report = SetupDiagnostics::default();
        let copy = report.clone();
        let (started, waiting) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            SetupDiagnostics::measure(Some(&copy), SetupPhase::UpstreamReady, async move {
                let _ = started.send(());
                std::future::pending::<Result<()>>().await
            })
            .await
        });
        waiting.await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let first = report.snapshot();
        assert!(first["steps"][0]["elapsed_ms"].as_f64().unwrap() > 10.);
        assert_eq!(first["steps"][0]["in_flight"], 1);
        for _ in 0..32 {
            let value = report.snapshot();
            assert!(
                value["steps"][0]["elapsed_ms"].as_f64().unwrap()
                    <= value["total_ms"].as_f64().unwrap() + 1.
            );
        }
        task.abort();
        let _ = task.await;
        let stopped = report.snapshot();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let final_value = report.snapshot();
        assert_eq!(
            stopped["steps"][0]["elapsed_ms"],
            final_value["steps"][0]["elapsed_ms"]
        );
        assert_eq!(final_value["steps"][0]["completed"], 0);
        assert_eq!(final_value["steps"][0]["in_flight"], 0);
    }
    #[test]
    fn phase_clock_sums_concurrent_work_but_snapshot_never_commits_it() {
        let now = Instant::now();
        let mut step = Step {
            active: 1,
            since: Some(now),
            ..Step::default()
        };
        for _ in 0..32 {
            assert_eq!(step.elapsed_at(now + Duration::from_secs(1)), 1000.);
        }
        step.settle(now + Duration::from_secs(2));
        step.active += 1;
        assert_eq!(step.elapsed_at(now + Duration::from_secs(3)), 4000.);
        step.settle(now + Duration::from_secs(4));
        step.active -= 1;
        assert_eq!(step.elapsed_at(now + Duration::from_secs(5)), 7000.);
        step.settle(now + Duration::from_secs(5));
        step.active -= 1;
        step.since = None;
        assert_eq!(step.elapsed_at(now + Duration::from_secs(20)), 7000.);
    }
    #[tokio::test]
    async fn cancelling_one_of_two_same_phase_calls_preserves_the_other_live_clock() {
        let report = SetupDiagnostics::default();
        let barrier = Arc::new(tokio::sync::Barrier::new(3));
        let mut tasks = Vec::new();
        for _ in 0..2 {
            let copy = report.clone();
            let started = barrier.clone();
            tasks.push(tokio::spawn(async move {
                SetupDiagnostics::measure(Some(&copy), SetupPhase::UpstreamReady, async move {
                    started.wait().await;
                    std::future::pending::<Result<()>>().await
                })
                .await
            }));
        }
        barrier.wait().await;
        assert_eq!(report.snapshot()["steps"][0]["in_flight"], 2);
        let first = tasks.pop().unwrap();
        first.abort();
        let _ = first.await;
        let one = report.snapshot();
        assert_eq!(one["steps"][0]["in_flight"], 1);
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(
            report.snapshot()["steps"][0]["elapsed_ms"]
                .as_f64()
                .unwrap()
                > one["steps"][0]["elapsed_ms"].as_f64().unwrap()
        );
        let second = tasks.pop().unwrap();
        second.abort();
        let _ = second.await;
        assert_eq!(report.snapshot()["steps"][0]["in_flight"], 0);
    }
    #[tokio::test]
    async fn overlapping_setup_reports_incomplete_ready_without_summing_wall_time() {
        let report = SetupDiagnostics::default();
        let _ = tokio::time::timeout(Duration::from_millis(10), async {
            let _ = tokio::join!(
                SetupDiagnostics::measure(
                    Some(&report),
                    SetupPhase::UpstreamReady,
                    std::future::pending::<Result<()>>()
                ),
                SetupDiagnostics::measure(
                    Some(&report),
                    SetupPhase::InnerConnect,
                    std::future::pending::<Result<()>>()
                ),
            );
        })
        .await;
        let value = report.snapshot();
        assert_eq!(value["timings_overlap"], true);
        assert_eq!(value["phase"], "upstream_ready");
        assert_eq!(value["steps"].as_array().unwrap().len(), 2);
        assert!(
            value["steps"]
                .as_array()
                .unwrap()
                .iter()
                .all(|step| step["completed"] == 0)
        );
    }
    #[tokio::test]
    async fn cancellation_keeps_the_actual_incomplete_phase_without_private_error_text() {
        let report = SetupDiagnostics::default();
        let result = tokio::time::timeout(
            Duration::from_millis(10),
            SetupDiagnostics::measure(
                Some(&report),
                SetupPhase::UpstreamReady,
                std::future::pending::<Result<()>>(),
            ),
        )
        .await;
        assert!(result.is_err());
        let value = report.snapshot();
        assert_eq!(value["phase"], "upstream_ready");
        assert_eq!(value["steps"][0]["completed"], 0);
        assert_eq!(value["attach_response_received"], false);
        let _ = SetupDiagnostics::measure(Some(&report), SetupPhase::InnerConnect, async {
            error::<()>("private identity/address/token/reply must not be reported")
        })
        .await;
        assert!(!report.snapshot().to_string().contains("private identity"));
    }
    #[tokio::test]
    async fn successful_phases_are_bounded_and_do_not_imply_attach_succeeded() {
        let report = SetupDiagnostics::default();
        for _ in 0..32 {
            assert_eq!(
                SetupDiagnostics::measure(Some(&report), SetupPhase::OuterConnect, async {
                    Ok(42)
                })
                .await
                .unwrap(),
                42
            );
        }
        let value = report.snapshot();
        assert_eq!(value["steps"].as_array().unwrap().len(), 1);
        assert_eq!(value["steps"][0]["completed"], 32);
        assert_eq!(value["attach_response_received"], false);
        let plain = SetupDiagnostics::measure(None, SetupPhase::OuterConnect, async { Ok(7) })
            .await
            .unwrap();
        assert_eq!(plain, 7);
    }
}
