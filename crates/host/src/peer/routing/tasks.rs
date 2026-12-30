//! One authoritative store with explicitly requested, bounded Host execution.
use super::*;
use durable::{ArtifactKind, ArtifactRef, Definition, Principal, RunPhase, TaskRef};
use khor_task_store::{Output, Store};
pub use khor_task_store::{SessionBinding, durable};
use serde_json::{Value, json};
mod activity;
#[cfg(unix)]
mod admin;
mod coordination;
mod delegation;
mod execution;
pub use coordination::CoordinationAction;
pub use delegation::{DelegationAction, EffectOffer};
#[cfg(all(test, unix))]
mod tests;
#[cfg(unix)]
pub use admin::TaskAdmin;

pub(in crate::peer) struct Service {
    store: Arc<Store>,
    blocking: Arc<Semaphore>,
    execution: Arc<Semaphore>,
    receipts: Arc<Semaphore>,
    jobs: std::sync::Mutex<JoinSet<()>>,
    #[cfg(unix)]
    admin: admin::Listener,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum TaskAction {
    Info,
    Discover {
        after: Option<TaskRef>,
    },
    BindSession {
        binding: SessionBinding,
    },
    Session {
        task: TaskRef,
        #[serde(default)]
        write: bool,
    },
    Delegation {
        action: DelegationAction,
    },
    Coordination {
        action: CoordinationAction,
    },
    Submit {
        store: String,
        request: String,
        definition: Definition,
    },
    Lookup {
        request: String,
    },
    Context {
        task: TaskRef,
    },
    Activity {
        task: TaskRef,
        run: String,
    },
    Inspect {
        task: TaskRef,
    },
    Revise {
        task: TaskRef,
        revision: u64,
        request: String,
        definition: Definition,
    },
    Start {
        task: TaskRef,
        revision: u64,
        request: String,
        operation: u64,
    },
    Run {
        task: TaskRef,
        run: String,
    },
    RunLookup {
        task: TaskRef,
        request: String,
    },
    Reconcile {
        task: TaskRef,
        run: String,
    },
    Abandon {
        task: TaskRef,
        run: String,
    },
    Body {
        reference: ArtifactRef,
    },
    BodyCheck {
        reference: ArtifactRef,
    },
    ProgressAccess {
        task: TaskRef,
        allowed: bool,
    },
    BodyAccess {
        reference: ArtifactRef,
        allowed: bool,
    },
    BodyGrant {
        reference: ArtifactRef,
        device: String,
        ttl_seconds: u64,
    },
}
impl TaskAction {
    /// Windows action files are restricted to client-side Task binding.
    /// The read-only result command never accepts an action file.
    #[cfg(windows)]
    pub fn terminal_file(path: &Path, target: &str) -> Result<Self> {
        use khor_protocol::private_records;
        use std::io::Read;
        const LIMIT: u64 = 128 * 1024;
        let _pins =
            private_records::pin_runtime(path.parent().ok_or("private directory required")?)?;
        let file = private_records::open(path, LIMIT)?;
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return error("task action file exceeded budget");
        }
        let action: Self =
            serde_json::from_slice(&bytes).map_err(|_| "invalid private task action")?;
        let allowed = match &action {
            Self::Info | Self::Lookup { .. } | Self::Session { .. } => true,
            Self::BindSession { binding } => binding.node == target,
            Self::Submit { definition, .. } => definition
                .execution
                .as_ref()
                .is_some_and(|e| e.node == target && e.capability == "terminal"),
            _ => false,
        };
        if !allowed {
            return error("Windows client supports only terminal task binding operations");
        }
        Ok(action)
    }

    fn requires_review(&self) -> bool {
        matches!(
            self,
            Self::Coordination {
                action: CoordinationAction::RequestApproval { .. }
                    | CoordinationAction::ApprovalInbox { .. }
                    | CoordinationAction::ReviewStatus { .. }
                    | CoordinationAction::ResolveReview { .. }
            }
        )
    }
    fn request(&self) -> Option<String> {
        let request = match self {
            Self::Delegation { action } => return action.request(),
            Self::Coordination { action } => return action.request(),
            Self::Submit { request, .. }
            | Self::Lookup { request }
            | Self::Revise { request, .. }
            | Self::Start { request, .. }
            | Self::RunLookup { request, .. } => request,
            _ => return None,
        };
        durable::valid_id(request).then(|| request.clone())
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskReply {
    pub state: String,
    pub request: Option<String>,
    pub value: Option<Value>,
    pub error: Option<durable::Error>,
}
impl TaskReply {
    /// Verify only the exact body selected from an authenticated run.
    /// The bytes cannot authorize a fresh read or another artifact.
    pub fn verified_artifact(&self, artifact: &durable::Artifact) -> Option<Vec<u8>> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        if self.state != "confirmed"
            || self.error.is_some()
            || self.request.is_some()
            || artifact.byte_len > durable::MAX_BODY as u64
        {
            return None;
        }
        let body = self.value.as_ref()?;
        if body.as_object()?.len() != 2 {
            return None;
        }
        let reference: ArtifactRef = serde_json::from_value(body.get("reference")?.clone()).ok()?;
        let text = body.get("bytes_base64")?.as_str()?;
        if reference != artifact.reference || text.len() > 4 * durable::MAX_BODY.div_ceil(3) {
            return None;
        }
        let output = Output {
            kind: artifact.kind,
            bytes: STANDARD.decode(text).ok()?,
        };
        if output.bytes.len() as u64 != artifact.byte_len
            || output
                .version(
                    &reference.task,
                    &artifact.run,
                    artifact.task_revision,
                    &artifact.input_version,
                )
                .ok()?
                != reference.version
        {
            return None;
        }
        Some(output.bytes)
    }

    /// Reject older authorities before sending any new operation.
    fn review_preflight(self, action: &TaskAction) -> Option<Self> {
        if self.state != "confirmed" {
            return Some(Self {
                request: action.request(),
                ..self
            });
        }
        match self
            .value
            .as_ref()
            .and_then(|v| v.get("approval_inbox"))
            .and_then(Value::as_u64)
        {
            Some(1) => None,
            _ => Some(Self::from_result(
                action.request(),
                Err(durable::Error::Unsupported.into()),
            )),
        }
    }
    fn unknown(request: Option<String>) -> Self {
        Self {
            state: "unknown".into(),
            request,
            value: None,
            error: None,
        }
    }
    fn from_result(request: Option<String>, result: Result<Value>) -> Self {
        match result {
            Ok(value) => Self {
                state: "confirmed".into(),
                request,
                value: Some(value),
                error: None,
            },
            Err(error) => {
                let error = error.downcast_ref::<durable::Error>().copied();
                let state = match error {
                    Some(durable::Error::NotVisible) => "denied",
                    Some(durable::Error::Storage) | None => "unknown",
                    _ => "rejected",
                };
                Self {
                    state: state.into(),
                    request,
                    value: None,
                    error,
                }
            }
        }
    }
}

/// The Task input pins an existing authorized P3.2 route and a relative GET path.
/// The external request number is chosen explicitly for each Run, never auto-retried.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpInput {
    pub route: RouteInfo,
    pub path: String,
}

/// Opaque local identity/pairing fence. It is never a grant or a wire credential.
#[derive(PartialEq, Eq)]
pub struct TaskAdmission(Principal);

impl PeerHost {
    pub fn task_admission(&self, peer: DeviceId) -> Result<TaskAdmission> {
        self.task_principal(Some(peer)).map(TaskAdmission)
    }
    pub fn initialize_tasks(&self, path: &Path) -> Result<()> {
        let store = Store::initialize(path, &self.id.to_string())?;
        store.close()?;
        Ok(())
    }
    #[cfg(unix)]
    pub fn with_tasks(mut self, path: &Path) -> Result<Self> {
        if self.routing_endpoint.is_none() {
            return error("task execution needs the selected routing endpoint");
        }
        let store = Arc::new(Store::open(path, &self.id.to_string())?);
        let admin = admin::Listener::bind(path)?;
        self.tasks = Some(Arc::new(Service {
            store,
            blocking: Arc::new(Semaphore::new(2)),
            execution: Arc::new(Semaphore::new(4)),
            receipts: Arc::new(Semaphore::new(2)),
            jobs: std::sync::Mutex::new(JoinSet::new()),
            admin,
        }));
        Ok(self)
    }
    pub(in crate::peer) fn stop_task_jobs(&self) -> Result<()> {
        if let Some(service) = &self.tasks {
            service
                .jobs
                .lock()
                .map_err(|_| "task jobs poisoned")?
                .abort_all();
        }
        Ok(())
    }
    fn task_owner(&self) -> Principal {
        Principal {
            device: self.id.to_string(),
            admission: "owner".into(),
        }
    }
    fn task_principal(&self, peer: Option<DeviceId>) -> Result<Principal> {
        if self.store.identity()?.id() != self.id {
            return Err(durable::Error::NotVisible.into());
        }
        match peer {
            None => Ok(self.task_owner()),
            Some(peer) if peer != self.id => Ok(Principal {
                device: peer.to_string(),
                admission: durable::fingerprint(&(
                    "task-admission-v1",
                    peer.to_string(),
                    self.paired_admission(peer)?
                        .ok_or(durable::Error::NotVisible)?,
                ))?,
            }),
            _ => Err(durable::Error::NotVisible.into()),
        }
    }
    fn task_now(&self) -> Result<u64> {
        Ok(self.catalog_minimum()? / 1000)
    }
    /// A task principal is bound to the admission epoch that created it. If a
    /// peer is revoked and paired again, its new admission must not inherit
    /// access to tasks created under the previous epoch.
    async fn validate_task_creator_admission(
        &self,
        peer: Option<DeviceId>,
        task: &TaskRef,
    ) -> Result<()> {
        let Some(peer) = peer else { return Ok(()) };
        let task = task.clone();
        self.task_blocking(move |store, host| {
            // Resolve the current peer admission first so an unpaired peer is
            // rejected even when the task creator was a different device.
            host.paired_admission(peer)?
                .ok_or(durable::Error::NotVisible)?;
            let creator = store.task_creator(&task)?;
            let creator_device: DeviceId = creator
                .device
                .parse()
                .map_err(|_| durable::Error::Corrupt)?;
            // The local owner has the stable `owner` principal rather than a
            // paired admission digest. Remote creators are fenced by their
            // current pairing admission epoch.
            if creator_device != host.id {
                let current_creator = durable::fingerprint(&(
                    "task-admission-v1",
                    creator_device.to_string(),
                    host.paired_admission(creator_device)?
                        .ok_or(durable::Error::NotVisible)?,
                ))?;
                if current_creator != creator.admission {
                    return Err(durable::Error::NotVisible.into());
                }
            }
            Ok(())
        })
        .await
    }
    async fn task_blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(Arc<Store>, PeerHost) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let service = self.tasks.as_ref().ok_or(durable::Error::NotReady)?;
        let permit = service
            .blocking
            .clone()
            .try_acquire_owned()
            .map_err(|_| durable::Error::Busy)?;
        let store = service.store.clone();
        let mut host = self.clone();
        host.tasks = None;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work(store, host)
        })
        .await?
    }
    pub(super) async fn task_http(
        &self,
        peer: DeviceId,
        request: Request<Incoming>,
        bulk: Arc<tokio::sync::Notify>,
    ) -> Result<Response<Body>> {
        self.authorize(peer).await?;
        if request.method() != hyper::Method::POST || request.uri().query().is_some() {
            return error("unsupported task operation");
        }
        if request.uri().path() == "/tasks/effect" {
            return self.effect_http(peer, request, bulk).await;
        }
        let bytes = Limited::new(request.into_body(), 128 * 1024)
            .collect()
            .await?
            .to_bytes();
        let action: TaskAction = serde_json::from_slice(&bytes)?;
        let tag = action.request();
        let reply = TaskReply::from_result(tag, self.task_action(Some(peer), action).await);
        Ok(response(StatusCode::OK, serde_json::to_vec(&reply)?))
    }
    async fn task_action(&self, peer: Option<DeviceId>, action: TaskAction) -> Result<Value> {
        let authority_task = match &action {
            TaskAction::BindSession {
                binding: SessionBinding { task, .. },
            }
            | TaskAction::Session { task, .. }
            | TaskAction::Context { task }
            | TaskAction::Activity { task, .. }
            | TaskAction::Inspect { task }
            | TaskAction::Revise { task, .. }
            | TaskAction::Start { task, .. }
            | TaskAction::Run { task, .. }
            | TaskAction::RunLookup { task, .. }
            | TaskAction::Reconcile { task, .. }
            | TaskAction::Abandon { task, .. }
            | TaskAction::ProgressAccess { task, .. } => Some(task),
            TaskAction::Body { reference }
            | TaskAction::BodyCheck { reference }
            | TaskAction::BodyAccess { reference, .. }
            | TaskAction::BodyGrant { reference, .. } => Some(&reference.task),
            _ => None,
        };
        if let Some(task) = authority_task {
            self.validate_task_creator_admission(peer, task).await?;
        }
        match action {
            TaskAction::Delegation { action } => return self.delegation_action(peer, action).await,
            TaskAction::Start {
                task,
                revision,
                request,
                operation,
            } => {
                return self
                    .start_task(peer, task, revision, request, operation)
                    .await;
            }
            TaskAction::Reconcile { task, run } => {
                return self.reconcile_task(peer, task, run).await;
            }
            _ => {}
        }
        self.task_blocking(move |store, host| {
            let principal = host.task_principal(peer)?;
            let result = match action {
                TaskAction::Discover { after } => {
                    let record: PairRecord = host.store.read_record()?.ok_or("pairing record missing")?;
                    record.validate(host.id)?;
                    let mut admitted = std::collections::BTreeMap::new();
                    admitted.insert(host.id.to_string(), "owner".to_string());
                    for device in &record.peers {
                        let admission = record.admissions.get(device).ok_or("routing admission missing")?;
                        admitted.insert(device.clone(), durable::fingerprint(&("task-admission-v1", device, admission))?);
                    }
                    let refs = store.discover(&principal, after.as_ref(), |creator| {
                        admitted.get(&creator.device) == Some(&creator.admission)
                    })?;
                    let current: PairRecord = host.store.read_record()?.ok_or("pairing record missing")?;
                    current.validate(host.id)?;
                    if current.peers != record.peers || current.admissions != record.admissions {
                        return Err(durable::Error::NotVisible.into());
                    }
                    serde_json::to_value(refs)?
                },
                TaskAction::BindSession { binding } => {
                    host.check_task_terminal(peer, &binding.node, &binding.session, &binding.generation, true)?;
                    let value = store.bind_session(&principal, &binding)?;
                    host.check_task_terminal(peer, &binding.node, &binding.session, &binding.generation, true)?;
                    serde_json::to_value(value)?
                },
                TaskAction::Session { task, write } => {
                    let value = store.task_session(&principal, &task)?;
                    if let Some(binding) = &value { host.check_task_terminal(peer, &binding.node, &binding.session, &binding.generation, write)?; }
                    serde_json::to_value(value)?
                },
                TaskAction::Info => json!({"identity":store.identity(),"delegation":1,"approval_inbox":1,"body_check":1,"task_activity":1,"task_context":1,"task_discovery":1,"fixture_publish":cfg!(feature="task-fixture"),"raw_effect":if cfg!(feature="task-fixture") {1}else{0}}),
                TaskAction::Coordination { action } => {
                    host.coordination_action(&store, &principal, action)?
                }
                TaskAction::Submit {
                    store: generation,
                    request,
                    definition,
                } => serde_json::to_value(store.submit(
                    &principal,
                    &generation,
                    &request,
                    &definition,
                )?)?,
                TaskAction::Lookup { request } => {
                    serde_json::to_value(store.lookup(&principal, &request)?)?
                }
                TaskAction::Context { task } => host.visible_task(&store, &principal, peer, &task)?,
                TaskAction::Activity { task, run } => host.task_activity(&store, &principal, peer, &task, &run)?,
                TaskAction::Inspect { task } => {
                    serde_json::to_value(store.inspect(&principal, &task)?)?
                }
                TaskAction::Revise {
                    task,
                    revision,
                    request,
                    definition,
                } => serde_json::to_value(store.revise(
                    &principal,
                    &task,
                    revision,
                    &request,
                    &definition,
                )?)?,
                TaskAction::Run { task, run } => {
                    serde_json::to_value(store.inspect_run(&principal, &task, &run)?)?
                }
                TaskAction::RunLookup { task, request } => {
                    serde_json::to_value(store.lookup_run(&principal, &task, &request)?)?
                }
                TaskAction::Abandon { task, run } => {
                    serde_json::to_value(store.abandon_pending(&principal, &task, &run)?)?
                }
                TaskAction::ProgressAccess { task, allowed } => {
                    store.set_progress_access(&principal, &task, allowed)?;
                    json!({"updated":true})
                }
                TaskAction::BodyAccess { reference, allowed } => {
                    store.set_body_access(&principal, &reference, allowed)?;
                    json!({"updated":true})
                }
                TaskAction::BodyGrant {
                    reference,
                    device,
                    ttl_seconds,
                } => {
                    let target = host.task_principal(Some(device.parse()?))?;
                    let now = host.task_now()?;
                    let until = if ttl_seconds == 0 {
                        None
                    } else {
                        Some(
                            now.checked_add(ttl_seconds)
                                .ok_or(durable::Error::Invalid)?,
                        )
                    };
                    store.grant_body(&principal, &target, &reference, now, until)?;
                    json!({"updated":true})
                }
                TaskAction::BodyCheck { reference } => host.task_body_check(&store, &principal, &reference)?,
                TaskAction::Body { reference } => host.task_body(&store, &principal, &reference)?,
                _ => return Err(durable::Error::Invalid.into()),
            };
            if host.task_principal(peer)? != principal {
                return Err(durable::Error::NotVisible.into());
            }
            Ok(result)
        })
        .await
    }
}
impl RoutingClient {
    /// A negative result requires a fresh dial. A positive result never
    /// substitutes for the authorization and policy checks in request().
    pub fn task_channel_open(&self, peer: DeviceId) -> bool {
        self.connection.remote_id() == peer
            && self.connection.close_reason().is_none()
            && self.connection.check_policy().is_ok()
    }
    // Keep exchange failures distinct from an authenticated application's reply.
    // The public client retains its established HTTP-denial presentation below.
    async fn task_reply(&self, action: &TaskAction) -> Result<TaskReply> {
        let bytes = self.request("/tasks", serde_json::to_vec(action)?).await?;
        let reply: TaskReply = serde_json::from_slice(&bytes)?;
        if reply.request != action.request() {
            return error("task reply request mismatch");
        }
        Ok(reply)
    }
    /// Strict read-only observation: only a validated application reply can
    /// establish a refusal. HTTP/transport/decoding failures stay unknown.
    /// The existing `task` method preserves its historical CLI presentation.
    pub async fn read_task(&self, action: &TaskAction) -> TaskReply {
        if !matches!(
            action,
            TaskAction::Info
                | TaskAction::Discover { .. }
                | TaskAction::Context { .. }
                | TaskAction::Inspect { .. }
                | TaskAction::Activity { .. }
                | TaskAction::Run { .. }
                | TaskAction::Body { .. }
                | TaskAction::BodyCheck { .. }
        ) {
            return TaskReply::unknown(action.request());
        }
        match self.task_reply(action).await {
            Ok(reply)
                if reply.state != "denied"
                    || (reply.value.is_none()
                        && reply.error == Some(durable::Error::NotVisible)) =>
            {
                reply
            }
            _ => TaskReply::unknown(action.request()),
        }
    }
    /// One send; uncertainty preserves the original caller request number. No business retry.
    pub async fn task(&self, action: &TaskAction) -> TaskReply {
        if action.requires_review()
            && let Some(reply) = self
                .task_once(&TaskAction::Info)
                .await
                .review_preflight(action)
        {
            return reply;
        }
        self.task_once(action).await
    }
    async fn task_once(&self, action: &TaskAction) -> TaskReply {
        let tag = action.request();
        let result = self.task_reply(action).await;
        match result {
            Ok(reply) if reply.request == tag => reply,
            Err(error) if error.downcast_ref::<Denied>().is_some() => TaskReply {
                state: "denied".into(),
                request: tag,
                value: None,
                error: Some(durable::Error::NotVisible),
            },
            _ => TaskReply::unknown(tag),
        }
    }
}
