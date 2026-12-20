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
        })
    }
}
impl FallbackTerminal {
    fn current(&self) -> &TerminalClient {
        self.active
            .as_ref()
            .map_or(&self.primary, |flow| flow.client_ref())
    }
    pub fn diagnostics(&self) -> khor_network::p2p::TransportInfo {
        self.current().diagnostics()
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
        match self.active.as_mut() {
            Some(flow) => flow.client().keep_alive().await,
            None => self.primary.keep_alive().await,
        }
    }
    pub async fn act_foreground(&mut self, action: Action) -> Result<Reply> {
        let deadline = Instant::now() + REQUEST;
        tokio::time::timeout_at(deadline.into(), self.act_until(action, deadline)).await?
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
        if let Some(flow) = self.active.as_mut() {
            let detach = matches!(action, Action::Detach);
            let reply = flow
                .client()
                .act_observed(action, deadline, false, None, step)
                .await?;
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
        let mut changes = signal.subscribe();
        let prepare = async {
            loop {
                if changes.borrow_and_update().stalled {
                    break;
                }
                changes
                    .changed()
                    .await
                    .map_err(|_| "fallback observation closed")?;
            }
            let revision = signal.state().revision;
            let cancel_on_progress = async {
                loop {
                    if signal.state().revision != revision {
                        return;
                    }
                    if changes.changed().await.is_err() {
                        return;
                    }
                }
            };
            let candidate = host.terminal_via_with_options(
                &self.endpoint,
                self.plan.middle.parse()?,
                self.plan.hint.parse()?,
                &self.plan.grant,
                scope,
                peer_relay::ConnectOptions::default(),
            );
            tokio::pin!(candidate);
            tokio::select! {
                biased;
                _=cancel_on_progress => Ok(None),
                flow=&mut candidate => flow.map(|flow| Some((flow, revision))),
            }
        };
        tokio::pin!(prepare);
        let operation = self
            .primary
            .act_observed(action, deadline, false, Some(&signal), step);
        tokio::pin!(operation);
        let ready = tokio::select! {
            biased;
            result=&mut operation => return result,
            candidate=&mut prepare => candidate,
        };
        let Ok(Some((mut candidate, revision))) = ready else {
            return operation.await;
        };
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
            result=&mut operation => result,
            _=cancel_candidate => {
                drop(candidate);
                return operation.await;
            }
        };
        // End the exclusive borrow before restoring a different owned client.
        if !result
            .as_ref()
            .is_err_and(|error| error.is::<Unresponsive>())
        {
            return result;
        }
        let restored = candidate
            .client()
            .restore_bound_view(&binding, deadline)
            .await?;
        if !restored.ok {
            return Ok(restored);
        }
        eprintln!("{{\"peer_fallback\":{{\"stage\":\"restored_original_binding\"}}}}");
        let reply = candidate
            .client()
            .act_within(retry, deadline, false)
            .await?;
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
    pub async fn close(mut self) -> Result<()> {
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
