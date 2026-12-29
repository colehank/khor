//! One explicitly selected, authorized carrier; no ranking or background race.
use super::*;
use crate::peer::peer_relay::{self, RelayedTerminal};
use khor_network::p2p::RecoveryObserver;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SinglePeerFallback {
    pub enabled: bool,
    pub middle: String,
    pub hint: String,
    pub grant: String,
}
impl SinglePeerFallback {
    pub fn validate(&self) -> Result<()> {
        let middle: DeviceId = self.middle.parse()?;
        if !self.enabled || middle.to_string() != self.middle || !local::valid_id(&self.grant) {
            return error("explicit Peer Relay fallback permission required");
        }
        let _: Address = self.hint.parse()?;
        Ok(())
    }
}

pub struct FallbackTerminal {
    primary: TerminalClient,
    endpoint: Arc<DirectEndpoint>,
    plan: SinglePeerFallback,
    active: Option<RelayedTerminal>,
    read_choice: super::read_choice::Choice,
}

// A replacement Peer Relay can require a fresh authenticated carrier and a
// target writer cleanup. Keep this bounded, while leaving enough room for the
// new route to become usable before restoring the original view.
fn trace_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("KHOR_DIAG_TRACE").is_ok_and(|value| value == "1"))
}
fn trace_stage(stage: &'static str) {
    if trace_enabled() {
        eprintln!("{}", json!({"peer_candidate":{"stage":stage}}));
    }
}
struct CandidateTrace {
    report: Option<peer_relay::SetupDiagnostics>,
    outcome: &'static str,
    failure: Option<khor_network::p2p::CandidateSetupFailure>,
}
impl CandidateTrace {
    fn begin() -> Self {
        trace_stage("candidate_started");
        Self {
            report: trace_enabled().then(peer_relay::SetupDiagnostics::default),
            outcome: "cancelled_primary_or_drop",
            failure: None,
        }
    }
}
impl Drop for CandidateTrace {
    fn drop(&mut self) {
        if let Some(report) = &self.report {
            eprintln!(
                "{}",
                json!({"peer_candidate":{"stage":self.outcome,"setup":report.snapshot(),"failure":self.failure}})
            );
        }
    }
}

const HANDOFF_GRACE: Duration = Duration::from_secs(5);
const HANDOFF_OUTER_SLACK: Duration = Duration::from_millis(250);

/// A candidate is only allowed to take over after the original operation has
/// produced no business result. The recovery layer normally reports this as
/// `Unresponsive`, but an outer deadline can surface as Tokio's `Elapsed` when
/// the handoff watch loses the last scheduling slice. Treating that timeout as
/// recoverable is safe here because this branch is reached only after an
/// authenticated candidate reached Ready and the original operation is still
/// outstanding. It also keeps the original request from being replayed.
fn recoverable_handoff_failure(error: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    error.is::<Unresponsive>()
        || error.is::<tokio::time::error::Elapsed>()
        || khor_network::p2p::is_transport_failure(error)
}

pub(super) async fn candidate_within_deadline<T, F, Fut>(
    deadline: tokio::time::Instant,
    prepare: F,
) -> Result<T>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    use std::{future::Future, task::Poll};
    // Defer even the factory until the budget gate is polled before deadline.
    let candidate = async { prepare().await };
    tokio::pin!(candidate);
    let gated = std::future::poll_fn(|cx| {
        if tokio::time::Instant::now() >= deadline {
            return Poll::Pending;
        }
        match Future::poll(candidate.as_mut(), cx) {
            Poll::Ready(Ok(value)) if tokio::time::Instant::now() >= deadline => {
                drop(value);
                Poll::Pending
            }
            // A refusal observed by a poll begun before deadline stays the
            // original refusal, even if that poll used its final scheduling slice.
            result => result,
        }
    });
    // The single original timer supplies Elapsed. No past-deadline poll may
    // advance the candidate, and no replacement timer or budget is allocated.
    tokio::time::timeout_at(deadline, gated).await?
}

// Keep the observation and candidate future independently injectable so the
// foreground race can be verified without a live transport or timing fixture.
async fn prepare_candidates<T, F, Fut>(
    mut changes: tokio::sync::watch::Receiver<khor_network::p2p::DeliveryState>,
    attempts: &mut u8,
    mut after_revision: Option<u64>,
    deadline: tokio::time::Instant,
    mut prepare: F,
) -> Result<Option<(T, u64)>>
where
    F: FnMut(Option<peer_relay::SetupDiagnostics>) -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    use khor_network::p2p::{CandidateSetupFailure, candidate_setup_failure};
    while *attempts < 2 && tokio::time::Instant::now() < deadline {
        loop {
            let state = *changes.borrow_and_update();
            if state.stalled && Some(state.revision) != after_revision {
                break;
            }
            tokio::time::timeout_at(deadline, changes.changed())
                .await?
                .map_err(|_| "fallback observation closed")?;
        }
        if *attempts > 0 {
            // Give the outer biased original operation the next poll before
            // starting another network attempt after an immediately ready error.
            tokio::task::yield_now().await;
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(None);
        }
        let state = *changes.borrow();
        if !state.stalled || Some(state.revision) == after_revision {
            continue;
        }
        *attempts += 1;
        let revision = state.revision;
        let mut diagnostic = CandidateTrace::begin();
        let cancel_on_progress = async {
            loop {
                if changes.borrow().revision != revision {
                    return;
                }
                if changes.changed().await.is_err() {
                    return;
                }
            }
        };
        let report = diagnostic.report.clone();
        let candidate = candidate_within_deadline(deadline, || prepare(report));
        tokio::pin!(candidate);
        let flow = tokio::select! {
            biased;
            _=cancel_on_progress => {
                diagnostic.outcome = "cancelled_progress";
                after_revision = Some(revision);
                continue;
            },
            flow=&mut candidate => flow,
        };
        diagnostic.outcome = if flow.is_ok() {
            "setup_completed"
        } else {
            "setup_failed"
        };
        match flow {
            Ok(flow) => return Ok(Some((flow, revision))),
            Err(error) => {
                let failure = candidate_setup_failure(error.as_ref());
                diagnostic.failure = Some(failure);
                if !matches!(
                    failure,
                    CandidateSetupFailure::ConnectionUnavailable
                        | CandidateSetupFailure::LocalContention
                ) {
                    return Err(error);
                }
            }
        }
    }
    trace_stage("candidate_budget_exhausted");
    Ok(None)
}

fn active_recovery_action(action: &Action) -> Option<Action> {
    match action {
        Action::Read { cursor } => Some(Action::Read { cursor: *cursor }),
        Action::Receipt { request } => Some(Action::Receipt {
            request: request.clone(),
        }),
        Action::WriteReady => Some(Action::WriteReady),
        // An Input has a side effect and must never be replayed after an
        // active carrier may have accepted it. The write preflight is the
        // safe boundary that can trigger a fresh candidate instead.
        Action::Attach { .. } | Action::Input { .. } | Action::Detach | Action::KeepAlive => None,
    }
}
impl TerminalClient {
    /// Consumes one foreground view and its explicit carrier choice. Strict
    /// Relay, direct-private and existing carrier clients cannot enable this.
    pub fn with_single_peer_fallback(
        self,
        endpoint: Arc<DirectEndpoint>,
        plan: SinglePeerFallback,
    ) -> Result<FallbackTerminal> {
        let admission = (|| {
            plan.validate()?;
            if !self.host.network.automatic()
                || !self.connection.automatic_recovery()
                || endpoint.id() != self.host.id
                || !endpoint.policy_matches(&self.host.network)
            {
                return error(
                    "Peer Relay fallback requires the original auto_direct_relay endpoint",
                );
            }
            self.recovery_binding()?;
            let middle: DeviceId = plan.middle.parse()?;
            if middle == self.host.id || middle == self.connection.remote_id() {
                return error("Peer Relay fallback requires a distinct middle device");
            }
            Ok(())
        })();
        if let Err(error) = admission {
            self.close();
            return Err(error);
        }
        Ok(FallbackTerminal {
            primary: self,
            endpoint,
            plan,
            active: None,
            read_choice: Default::default(),
        })
    }
}
impl FallbackTerminal {
    /// Enable the bounded foreground read-only experiment for this controller.
    /// The explicitly authorized fallback plan remains the only candidate.
    pub fn with_foreground_read_choice(mut self) -> Self {
        self.read_choice.enabled = true;
        self
    }
    fn current(&self) -> &TerminalClient {
        self.active
            .as_ref()
            .map_or(&self.primary, |flow| flow.client_ref())
    }
    pub fn diagnostics(&self) -> khor_network::p2p::TransportInfo {
        self.read_choice
            .diagnostics(&self.primary, &self.plan)
            .unwrap_or_else(|| self.current().diagnostics())
    }
    pub fn route_evidence(&self) -> khor_network::p2p::RouteEvidence {
        self.read_choice
            .route(&self.primary, &self.plan)
            .unwrap_or_else(|| self.current().route_evidence())
    }
    pub fn failure_context(&self) -> Option<Value> {
        self.current().failure_context()
    }
    pub fn supports_renewal(&self) -> bool {
        self.current().supports_renewal()
    }
    pub fn keep_alive_at(&self) -> Option<tokio::time::Instant> {
        self.current().keep_alive_at()
    }
    pub async fn keep_alive(&mut self) -> Result<bool> {
        self.keep_alive_inner(None).await
    }
    pub async fn keep_alive_with_ack(&mut self, ack: &super::super::RequestAck) -> Result<bool> {
        self.keep_alive_inner(Some(ack)).await
    }
    async fn keep_alive_inner(&mut self, ack: Option<&super::super::RequestAck>) -> Result<bool> {
        let result = match self.active.as_mut() {
            Some(flow) => match ack {
                Some(ack) => flow.client().keep_alive_with_ack(ack).await,
                None => flow.client().keep_alive().await,
            },
            None => match ack {
                Some(ack) => self.primary.keep_alive_with_ack(ack).await,
                None => self.primary.keep_alive().await,
            },
        };
        if !matches!(result, Ok(true)) {
            self.read_choice.reset();
        }
        result
    }
    pub async fn act_foreground(&mut self, action: Action) -> Result<Reply> {
        self.act_before(action, Instant::now() + REQUEST).await
    }
    pub async fn act_before(&mut self, action: Action, deadline: Instant) -> Result<Reply> {
        // Cancellation of any foreground action invalidates observational work,
        // without touching the original operation's write/receipt semantics.
        struct Operation<'a>(&'a mut FallbackTerminal, bool);
        impl Drop for Operation<'_> {
            fn drop(&mut self) {
                if !self.1 {
                    self.0.read_choice.reset();
                }
            }
        }
        let deadline = deadline.min(Instant::now() + REQUEST);
        if Instant::now() >= deadline {
            return error("terminal request expired");
        }
        let mut operation = Operation(self, false);
        let result = tokio::time::timeout_at(
            (deadline + HANDOFF_GRACE + HANDOFF_OUTER_SLACK).into(),
            operation.0.act_read_choice(action, deadline),
        )
        .await;
        operation.1 = true;
        match result {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(error)) => {
                operation.0.read_choice.reset();
                Err(error)
            }
            Err(error) => {
                operation.0.read_choice.reset();
                Err(error.into())
            }
        }
    }
    async fn act_read_choice(&mut self, action: Action, deadline: Instant) -> Result<Reply> {
        let cursor = match &action {
            Action::Read { cursor } => Some(*cursor),
            _ => None,
        };
        if let Some(cursor) = cursor.filter(|_| self.active.is_none()) {
            if let Some(result) = self
                .read_choice
                .selected_read(&self.primary, &self.plan, cursor, deadline)
                .await
            {
                return result;
            }
        } else {
            // Input/Receipt and control commands retain their original route,
            // epoch and G2 behavior. A speed candidate never becomes a writer.
            self.read_choice.reset();
        }
        let result = self.act_until(action, deadline).await;
        match (&result, cursor) {
            (Ok(reply), Some(cursor)) if self.active.is_none() => self.read_choice.observe(
                &self.primary,
                &self.plan,
                self.endpoint.clone(),
                cursor,
                deadline,
                reply,
            ),
            _ => self.read_choice.reset(),
        }
        result
    }
    async fn act_until(&mut self, action: Action, deadline: Instant) -> Result<Reply> {
        if matches!(action, Action::Input { .. }) {
            if !self.current().write_view {
                return error("view is not writable");
            }
            let native_preflight = self.active.is_none();
            let ready = self
                .act_once(Action::WriteReady, deadline, ClientStep::PrepareInput)
                .await?;
            if !ready.ok
                || ready.value["writable"] != true
                || (native_preflight && self.active.is_some())
            {
                // No Input exchange was started. An old same-number receipt
                // cannot turn an interrupted preflight into a successful input.
                return Ok(Reply {
                    ok: false,
                    value: json!({"state":"not_dispatched","reason":"write_preflight_not_confirmed_on_original_path"}),
                    ..ready
                });
            }
            return self
                .act_once(action, deadline, ClientStep::InputAfterReady)
                .await;
        }
        self.act_once(action, deadline, ClientStep::Normal).await
    }
    async fn act_once(
        &mut self,
        action: Action,
        deadline: Instant,
        step: ClientStep,
    ) -> Result<Reply> {
        if self.active.is_some() {
            let detach = matches!(action, Action::Detach);
            let result = {
                let flow = self.active.as_mut().expect("active carrier disappeared");
                let outer = flow.outer_connection();
                let operation = flow.client().act_observed_without_redial(
                    action.clone(),
                    deadline,
                    false,
                    None,
                    step,
                );
                tokio::pin!(operation);
                let carrier_closed = outer.closed();
                tokio::pin!(carrier_closed);
                tokio::select! {
                    biased;
                    result = &mut operation => result,
                    _ = &mut carrier_closed => Err(Box::new(Unresponsive) as _),
                }
            };
            let reply = match result {
                Ok(reply) => reply,
                Err(error)
                    if active_recovery_action(&action).is_some()
                        && recoverable_handoff_failure(error.as_ref()) =>
                {
                    return self.replace_active_candidate(action, deadline, error).await;
                }
                Err(error) => return Err(error),
            };
            if detach && reply.ok {
                // End the owned carrier immediately, not at the next CLI EOF.
                drop(self.active.take());
                self.primary.scope = None;
                self.primary.grant = None;
                self.primary.write_epoch = None;
                self.primary.write_view = false;
                self.primary.writable = false;
                *self
                    .primary
                    .lease
                    .lock()
                    .map_err(|_| "lease state poisoned")? = None;
            }
            return Ok(reply);
        }
        let input_digest = match &action {
            Action::Input { bytes, .. } => Some(local::digest(bytes)),
            _ => None,
        };
        let retry = match &action {
            Action::Read { cursor } => Action::Read { cursor: *cursor },
            Action::Receipt { request } | Action::Input { request, .. } => Action::Receipt {
                request: request.clone(),
            },
            Action::WriteReady => Action::WriteReady,
            _ => return self.primary.act_within(action, deadline, false).await,
        };
        let binding = self.primary.recovery_binding()?;
        let host = self.primary.host.clone();
        let scope = peer_relay::Scope {
            source: binding.subject.to_string(),
            target: binding.target.to_string(),
            session: binding.scope.session.clone(),
            generation: binding.scope.generation.clone(),
        };
        let signal = RecoveryObserver::default();
        let middle = self.plan.middle.parse()?;
        let hint = self.plan.hint.parse()?;
        let operation = self
            .primary
            .act_observed(action, deadline, false, Some(&signal), step);
        tokio::pin!(operation);
        let mut attempts = 0;
        let mut after_revision = None;
        let (mut candidate, result) = loop {
            let prepare = prepare_candidates(
                signal.subscribe(),
                &mut attempts,
                after_revision,
                deadline.into(),
                |diagnostics| {
                    host.terminal_via_with_options(
                        &self.endpoint,
                        middle,
                        hint,
                        &self.plan.grant,
                        scope.clone(),
                        peer_relay::ConnectOptions {
                            diagnostics,
                            prefetch_initial: false,
                        },
                    )
                },
            );
            tokio::pin!(prepare);
            let ready = tokio::select! {
                biased;
                result=&mut operation => { trace_stage("primary_priority_during_prepare"); return result; },
                candidate=&mut prepare => candidate,
            };
            let Ok(Some((candidate, revision))) = ready else {
                trace_stage("primary_only_after_prepare");
                return operation.await;
            };
            // Keep the handoff observable without exposing identities, grants, or
            // addresses. The recovery fixture uses this fixed local marker to
            // release its deterministic fault at the Ready boundary.
            eprintln!("{{\"peer_fallback\":{{\"stage\":\"candidate_ready\"}}}}");
            signal.request_handoff(revision);
            let mut restored_progress = signal.subscribe();
            let cancel_candidate = async {
                loop {
                    let state = *restored_progress.borrow_and_update();
                    if !state.stalled || state.revision != revision {
                        return;
                    }
                    if restored_progress.changed().await.is_err() {
                        return;
                    }
                }
            };
            let result = tokio::select! {
                biased;
                result=&mut operation => { trace_stage("primary_priority_after_ready"); result },
                _=cancel_candidate => {
                    trace_stage("ready_cancelled_progress");
                    drop(candidate);
                    trace_stage("prepare_rearmed_after_progress");
                    after_revision = Some(revision);
                    continue;
                }
            };
            break (candidate, result);
        };
        // End the exclusive borrow before restoring a different owned client.
        if !result
            .as_ref()
            .is_err_and(|error| recoverable_handoff_failure(error.as_ref()))
        {
            return result;
        }
        // The primary exchange consumed its request budget. Give the already
        // authenticated candidate a bounded window to restore the original
        // view and complete the same request without replaying it.
        let handoff_deadline = Instant::now() + HANDOFF_GRACE;
        trace_stage("binding_restore_started");
        let restored = candidate
            .client()
            .restore_bound_view(&binding, handoff_deadline)
            .await?;
        if !restored.ok {
            return Ok(restored);
        }
        eprintln!("{{\"peer_fallback\":{{\"stage\":\"restored_original_binding\"}}}}");
        trace_stage("peer_business_started");
        let reply = candidate
            .client()
            .act_within(retry, handoff_deadline, false)
            .await?;
        trace_stage("peer_business_completed");
        if let Some(digest) = input_digest
            && reply.ok
            && (reply.value["digest"] != digest
                || reply.value["generation"] != binding.scope.generation)
        {
            return error("input receipt does not match this input and generation");
        }
        self.active = Some(candidate);
        Ok(reply)
    }

    async fn replace_active_candidate(
        &mut self,
        action: Action,
        _deadline: Instant,
        original: Box<dyn std::error::Error + Send + Sync>,
    ) -> Result<Reply> {
        let Some(retry) = active_recovery_action(&action) else {
            return Err(original);
        };
        // The active carrier may already have rotated the writer epoch during
        // its initial restore. The primary client retains the pre-handoff
        // epoch, so prefer the currently active binding before dropping it.
        let binding_result = match self.active.as_ref() {
            Some(flow) => flow.client_ref().recovery_binding(),
            None => self.primary.recovery_binding(),
        };
        let binding = match binding_result {
            Ok(binding) => binding,
            Err(_) => return Err(original),
        };
        let host = self.primary.host.clone();
        let scope = peer_relay::Scope {
            source: binding.subject.to_string(),
            target: binding.target.to_string(),
            session: binding.scope.session.clone(),
            generation: binding.scope.generation.clone(),
        };
        // The failed carrier already consumed the foreground request budget.
        // Recovery is bounded by the outer act_foreground slack, so give the
        // authenticated replacement its own short window instead of passing
        // the expired business deadline through redial and restore.
        let handoff_deadline = Instant::now() + HANDOFF_GRACE;
        drop(self.active.take());
        eprintln!("{{\"peer_fallback\":{{\"stage\":\"active_path_failed\"}}}}");
        // The failed carrier may have left the DirectEndpoint's isolated
        // generation alive. Drop that generation before redialing, otherwise
        // the replacement can reuse the same stale outer route indefinitely.
        if self
            .endpoint
            .reset_peer_relay_route(self.plan.middle.parse()?)
            .await
            .is_err()
        {
            return Err(original);
        }
        let candidate = host.terminal_via_with_options(
            &self.endpoint,
            match self.plan.middle.parse() {
                Ok(middle) => middle,
                Err(_) => return Err(original),
            },
            match self.plan.hint.parse() {
                Ok(hint) => hint,
                Err(_) => return Err(original),
            },
            &self.plan.grant,
            scope,
            peer_relay::ConnectOptions::default(),
        );
        let mut candidate = match tokio::time::timeout_at(handoff_deadline.into(), candidate).await
        {
            Ok(Ok(candidate)) => candidate,
            Ok(Err(_)) => {
                return Err(original);
            }
            Err(_) => {
                return Err(original);
            }
        };
        eprintln!("{{\"peer_fallback\":{{\"stage\":\"replacement_ready\"}}}}");
        let restored = match candidate
            .client()
            .restore_bound_view(&binding, handoff_deadline)
            .await
        {
            Ok(restored) => restored,
            Err(_) => return Err(original),
        };
        if !restored.ok {
            return Ok(restored);
        }
        let reply = match candidate
            .client()
            .act_within(retry, handoff_deadline, false)
            .await
        {
            Ok(reply) => reply,
            Err(_) => return Err(original),
        };
        self.active = Some(candidate);
        Ok(reply)
    }
    pub async fn close(mut self) -> Result<()> {
        self.read_choice.reset();
        self.primary.close();
        match self.active.take() {
            Some(flow) => flow.close().await,
            None => Ok(()),
        }
    }
}
impl Drop for FallbackTerminal {
    fn drop(&mut self) {
        self.primary.close();
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn transient_candidate_failure_does_not_abandon_remaining_request() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut state = khor_network::p2p::DeliveryState::default();
        state.stalled = true;
        let (_sender, changes) = tokio::sync::watch::channel(state);
        let calls = AtomicUsize::new(0);
        let mut attempts = 0;
        let result = prepare_candidates(
            changes,
            &mut attempts,
            None,
            tokio::time::Instant::now() + REQUEST,
            |_| async {
                if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    return Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset).into());
                }
                Ok(42u8)
            },
        )
        .await;
        assert!(
            matches!(result, Ok(Some((42, 0)))),
            "first transient setup failure abandoned the candidate"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    use super::*;

    #[tokio::test]
    async fn candidate_retry_is_bounded_and_refusal_is_not_retried() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for (kind, expected) in [
            (std::io::ErrorKind::ConnectionReset, 2),
            (std::io::ErrorKind::PermissionDenied, 1),
            (std::io::ErrorKind::InvalidData, 1),
        ] {
            let mut state = khor_network::p2p::DeliveryState::default();
            state.stalled = true;
            let (_sender, changes) = tokio::sync::watch::channel(state);
            let calls = AtomicUsize::new(0);
            let mut attempts = 0;
            let result = prepare_candidates(
                changes,
                &mut attempts,
                None,
                tokio::time::Instant::now() + REQUEST,
                |_| async {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Err::<u8, _>(std::io::Error::from(kind).into())
                },
            )
            .await;
            assert!(result.is_err() || matches!(result, Ok(None)));
            assert_eq!(calls.load(Ordering::SeqCst), expected);
            assert_eq!(usize::from(attempts), expected);
        }
    }

    #[tokio::test]
    async fn original_completion_wins_before_a_second_candidate_is_started() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut state = khor_network::p2p::DeliveryState::default();
        state.stalled = true;
        let (_sender, changes) = tokio::sync::watch::channel(state);
        let (notify, received) = tokio::sync::oneshot::channel::<()>();
        let mut notify = Some(notify);
        let calls = AtomicUsize::new(0);
        let mut attempts = 0;
        let prepare = prepare_candidates(
            changes,
            &mut attempts,
            None,
            tokio::time::Instant::now() + REQUEST,
            |_| {
                calls.fetch_add(1, Ordering::SeqCst);
                let notify = notify.take();
                async move {
                    if let Some(notify) = notify {
                        let _ = notify.send(());
                    }
                    Err::<u8, _>(std::io::Error::from(std::io::ErrorKind::ConnectionReset).into())
                }
            },
        );
        tokio::pin!(prepare);
        let original_won = tokio::select! {
            biased;
            _ = received => true,
            _ = &mut prepare => false,
        };
        assert!(original_won);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn cancelled_preparation_waits_for_a_new_stalled_revision() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut state = khor_network::p2p::DeliveryState::default();
        state.stalled = true;
        let (sender, changes) = tokio::sync::watch::channel(state);
        let started = tokio::sync::Notify::new();
        let calls = AtomicUsize::new(0);
        let mut attempts = 0;
        let prepare = prepare_candidates(
            changes,
            &mut attempts,
            None,
            tokio::time::Instant::now() + REQUEST,
            |_| async {
                if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    started.notify_one();
                    std::future::pending::<()>().await;
                }
                Ok(7u8)
            },
        );
        let change = async {
            started.notified().await;
            state.revision = 1;
            state.stalled = false;
            sender.send_replace(state);
            tokio::task::yield_now().await;
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            state.stalled = true;
            sender.send_replace(state);
        };
        let (result, ()) = tokio::time::timeout(REQUEST, async { tokio::join!(prepare, change) })
            .await
            .unwrap();
        assert!(matches!(result, Ok(Some((7, 1)))));
        assert_eq!(attempts, 2);
    }

    #[tokio::test]
    async fn ready_cancellation_cannot_reuse_its_old_revision_or_budget() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut state = khor_network::p2p::DeliveryState::default();
        state.stalled = true;
        let (sender, changes) = tokio::sync::watch::channel(state);
        let calls = AtomicUsize::new(0);
        let mut attempts = 1;
        let prepare = prepare_candidates(
            changes,
            &mut attempts,
            Some(0),
            tokio::time::Instant::now() + REQUEST,
            |_| async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(8u8)
            },
        );
        tokio::pin!(prepare);
        tokio::select! {
            biased;
            _ = &mut prepare => panic!("old Ready revision reused"),
            _ = tokio::task::yield_now() => {},
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        state.revision = 1;
        sender.send_replace(state);
        assert!(matches!(prepare.await, Ok(Some((8, 1)))));
    }

    #[tokio::test(start_paused = true)]
    async fn preparation_cannot_start_or_continue_past_the_original_deadline() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let mut state = khor_network::p2p::DeliveryState::default();
        state.stalled = true;
        let (_sender, changes) = tokio::sync::watch::channel(state);
        let mut attempts = 0;
        let result = prepare_candidates(
            changes.clone(),
            &mut attempts,
            None,
            tokio::time::Instant::now(),
            |_| async { Ok(0u8) },
        )
        .await;
        assert!(matches!(result, Ok(None)));
        assert_eq!(attempts, 0);
        let deadline = tokio::time::Instant::now() + Duration::from_millis(10);
        let entered = AtomicBool::new(false);
        let result = {
            let candidate = prepare_candidates(changes, &mut attempts, None, deadline, |_| {
                entered.store(true, Ordering::SeqCst);
                std::future::pending::<Result<u8>>()
            });
            tokio::pin!(candidate);
            tokio::select! {
                biased;
                _ = &mut candidate => panic!("pending candidate completed before its deadline"),
                _ = tokio::task::yield_now() => {},
            }
            assert!(entered.load(Ordering::SeqCst));
            tokio::time::advance(Duration::from_millis(10)).await;
            candidate.await
        };
        assert!(result.is_err_and(|error| error.is::<tokio::time::error::Elapsed>()));
        assert_eq!(attempts, 1);
        assert_eq!(tokio::time::Instant::now(), deadline);
    }

    #[tokio::test(start_paused = true)]
    async fn pending_candidate_is_not_polled_again_at_the_deadline() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let polls = AtomicUsize::new(0);
        let deadline = tokio::time::Instant::now() + Duration::from_millis(10);
        let result = candidate_within_deadline(deadline, || {
            std::future::poll_fn(|_| {
                polls.fetch_add(1, Ordering::SeqCst);
                std::task::Poll::<Result<u8>>::Pending
            })
        })
        .await;
        assert!(result.is_err_and(|error| error.is::<tokio::time::error::Elapsed>()));
        assert_eq!(polls.load(Ordering::SeqCst), 1);
        assert_eq!(tokio::time::Instant::now(), deadline);
    }

    #[tokio::test(start_paused = true)]
    async fn candidate_refusal_before_deadline_retains_its_original_error() {
        let started = tokio::time::Instant::now();
        let result = candidate_within_deadline(started + Duration::from_millis(10), || async {
            tokio::time::sleep(Duration::from_millis(9)).await;
            Err::<u8, _>(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into())
        })
        .await;
        assert_eq!(
            result
                .unwrap_err()
                .downcast_ref::<std::io::Error>()
                .unwrap()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            tokio::time::Instant::now(),
            started + Duration::from_millis(9)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn expired_candidate_deadline_never_invokes_the_factory() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = AtomicUsize::new(0);
        let result = candidate_within_deadline(tokio::time::Instant::now(), || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Ok(1u8) }
        })
        .await;
        assert!(result.is_err_and(|error| error.is::<tokio::time::error::Elapsed>()));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn candidate_ready_on_deadline_tick_cannot_escape_total_budget() {
        let mut state = khor_network::p2p::DeliveryState::default();
        state.stalled = true;
        let (_sender, changes) = tokio::sync::watch::channel(state);
        let mut attempts = 0;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(10);
        let result = prepare_candidates(changes, &mut attempts, None, deadline, |_| async {
            tokio::time::sleep_until(deadline).await;
            Ok(9u8)
        })
        .await;
        assert!(
            result.is_err_and(|error| error.is::<tokio::time::error::Elapsed>()),
            "candidate completed at the deadline was accepted"
        );
        assert_eq!(attempts, 1);
        assert_eq!(tokio::time::Instant::now(), deadline);
    }

    #[test]
    fn active_recovery_only_replays_idempotent_actions() {
        assert!(matches!(
            active_recovery_action(&Action::Read { cursor: 7 }),
            Some(Action::Read { cursor: 7 })
        ));
        assert!(matches!(
            active_recovery_action(&Action::Receipt {
                request: "42".into()
            }),
            Some(Action::Receipt { request }) if request == "42"
        ));
        assert!(matches!(
            active_recovery_action(&Action::WriteReady),
            Some(Action::WriteReady)
        ));
        assert!(
            active_recovery_action(&Action::Input {
                request: "43".into(),
                bytes: b"echo unsafe\n".to_vec(),
            })
            .is_none()
        );
        assert!(active_recovery_action(&Action::Detach).is_none());
        assert!(active_recovery_action(&Action::KeepAlive).is_none());
    }

    #[test]
    fn only_unresponsive_or_outer_deadline_can_trigger_handoff() {
        let unresponsive = Box::new(Unresponsive) as Box<dyn std::error::Error + Send + Sync>;
        assert!(recoverable_handoff_failure(unresponsive.as_ref()));

        let elapsed = tokio::runtime::Runtime::new().unwrap().block_on(async {
            tokio::time::timeout(Duration::ZERO, std::future::pending::<()>())
                .await
                .unwrap_err()
        });
        let elapsed = Box::new(elapsed) as Box<dyn std::error::Error + Send + Sync>;
        assert!(recoverable_handoff_failure(elapsed.as_ref()));

        let unrelated = std::io::Error::other("business response");
        let unrelated = Box::new(unrelated) as Box<dyn std::error::Error + Send + Sync>;
        assert!(!recoverable_handoff_failure(unrelated.as_ref()));
    }
}
