//! Opt-in local setup observations. No identifiers, addresses, grants or replies.
use super::*;
use std::{future::Future, sync::Mutex, time::Instant};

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
    started: Instant,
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
        step.elapsed_ms += self.started.elapsed().as_secs_f64() * 1000.;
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
            state.overlapping |= state.current.is_some();
            state.sequence = state.sequence.wrapping_add(1);
            let sequence = state.sequence;
            state.current = Some((sequence, phase));
            state.last = Some(phase);
            state.steps[phase as usize].calls = state.steps[phase as usize].calls.saturating_add(1);
            sequence
        };
        let mut span = Span {
            report: report.clone(),
            sequence,
            phase,
            started: Instant::now(),
            completed: false,
        };
        let result = operation.await;
        span.completed = result.is_ok();
        drop(span);
        result
    }
    pub fn snapshot(&self) -> serde_json::Value {
        let state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        let steps: Vec<_> = PHASES
            .iter()
            .filter_map(|phase| {
                let step = state.steps[*phase as usize];
                (step.calls > 0).then(|| {
                    serde_json::json!({"phase":phase,"calls":step.calls,
                "completed":step.completed,"elapsed_ms":step.elapsed_ms})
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
