//! Narrow authenticated gateway to an existing P1 PTY. No remote control-plane forwarding.
use super::*;
mod business_evidence;
#[cfg(feature = "peer-relay")]
mod fallback;
mod lease;
#[cfg(all(test, unix))]
mod metadata_test_probe;
#[cfg(feature = "peer-relay")]
mod read_choice;
mod read_completion;
#[cfg(any(feature = "peer-relay", feature = "ssh-carrier"))]
mod read_delivery;
#[cfg(all(test, unix))]
mod readonly_resume_probe;
#[cfg(feature = "peer-relay")]
pub use fallback::{FallbackTerminal, SinglePeerFallback};
use khor_protocol as local;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs::File, path::PathBuf, sync::Mutex, time::Instant};

// Only the opt-in protocol macro evaluates this classifier.
#[allow(dead_code)]
fn trace_operation(action: &Action) -> local::input_trace::Operation {
    match action {
        Action::Read { .. } => local::input_trace::Operation::Read,
        Action::WriteReady => local::input_trace::Operation::WriteReady,
        Action::Input { .. } => local::input_trace::Operation::Input,
        Action::Receipt { .. } => local::input_trace::Operation::Receipt,
        _ => local::input_trace::Operation::Other,
    }
}

#[cfg(feature = "peer-relay")]
fn candidate_connection_allowed(
    mut writers: impl Iterator<Item = usize>,
    connection: usize,
) -> bool {
    !writers.any(|owner| owner == connection)
}

const FRAME: usize = 8192;
const REPLY: usize = 128 * 1024;
const INPUT: usize = 1024;

async fn input_deadline(deadline: Instant) -> Result<()> {
    if tokio::time::Instant::now() >= deadline.into() {
        // Construct the same typed timeout as the existing request budget,
        // without polling an expired observer or allocating a new deadline.
        tokio::time::timeout_at(deadline.into(), std::future::pending::<()>()).await?;
    }
    Ok(())
}

async fn input_observer_within(
    deadline: Instant,
    request: u64,
    bytes: &[u8],
    fence: impl std::ops::AsyncFnOnce(u64, &[u8]) -> Result<()>,
) -> Result<()> {
    input_deadline(deadline).await?;
    tokio::time::timeout_at(deadline.into(), fence(request, bytes)).await??;
    input_deadline(deadline).await
}

#[cfg(test)]
mod input_observer_tests {
    use super::*;
    use std::cell::Cell;

    #[tokio::test(start_paused = true)]
    async fn original_deadline_covers_observer_completion_and_cancellation() {
        let calls = Cell::new(0);
        let deadline = (tokio::time::Instant::now() + REQUEST).into_std();
        let result = input_observer_within(deadline, 17, b"one\r", async |id, data| {
            assert_eq!(id, 17);
            assert_eq!(data, b"one\r");
            calls.set(calls.get() + 1);
            tokio::time::advance(REQUEST).await;
            Ok(())
        })
        .await;
        assert!(result.is_err_and(|error| error.is::<tokio::time::error::Elapsed>()));
        assert_eq!(calls.get(), 1);
        let expired = input_observer_within(deadline, 17, b"one\r", async |_, _| {
            calls.set(calls.get() + 1);
            Ok(())
        })
        .await;
        assert!(expired.is_err_and(|error| error.is::<tokio::time::error::Elapsed>()));
        assert_eq!(calls.get(), 1, "an expired observer was polled again");
    }

    #[tokio::test(start_paused = true)]
    async fn observer_is_awaited_once_and_its_original_refusal_is_not_dispatched() {
        let calls = Cell::new(0);
        let deadline = (tokio::time::Instant::now() + REQUEST).into_std();
        assert!(
            input_observer_within(deadline, 17, b"one\r", async |id, data| {
                assert_eq!((id, data), (17, b"one\r".as_slice()));
                calls.set(calls.get() + 1);
                tokio::task::yield_now().await;
                Ok(())
            })
            .await
            .is_ok()
        );
        assert_eq!(calls.get(), 1);
        let denied = input_observer_within(deadline, 18, b"two\r", async |_, _| {
            calls.set(calls.get() + 1);
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into())
        })
        .await;
        assert!(denied.is_err_and(|error| {
            error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied)
        }));
        assert_eq!(calls.get(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_pending_observer_is_dropped_at_the_original_deadline() {
        struct Observer<'a>(&'a Cell<bool>);
        impl Drop for Observer<'_> {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let dropped = Cell::new(false);
        let deadline = (tokio::time::Instant::now() + REQUEST).into_std();
        let result = input_observer_within(deadline, 17, b"one\r", async |_, _| {
            let _observer = Observer(&dropped);
            std::future::pending::<()>().await;
            Ok(())
        })
        .await;
        assert!(result.is_err_and(|error| error.is::<tokio::time::error::Elapsed>()));
        assert!(dropped.get());
    }
}

pub(super) fn contended(error: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    matches!(
        error.downcast_ref::<std::fs::TryLockError>(),
        Some(std::fs::TryLockError::WouldBlock)
    ) || error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::WouldBlock)
}
pub(super) fn admin_session_lock(
    store: &PrivateStore,
    session: &str,
) -> Result<khor_network::p2p::RecordLock> {
    let deadline = Instant::now() + REQUEST;
    loop {
        if Instant::now() >= deadline {
            return error("session administration lock deadline");
        }
        match store.session_lock(session) {
            Ok(file) => return Ok(file),
            Err(error) if contended(error.as_ref()) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(error),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    pub subject: String,
    pub session: String,
    pub generation: String,
    pub writable: bool,
    pub id: String,
    pub attachment: Option<String>,
}
impl Grant {
    pub fn validate(&self, peers: &BTreeSet<String>) -> Result<()> {
        if !peers.contains(&self.subject)
            || !local::valid_id(&self.session)
            || !local::valid_id(&self.generation)
            || !local::valid_id(&self.id)
            || self
                .attachment
                .as_ref()
                .is_some_and(|a| !local::valid_id(a))
        {
            return error("invalid terminal grant");
        }
        Ok(())
    }
    fn allows(&self, peer: DeviceId, scope: &Scope, write: bool) -> bool {
        khor_trust::SessionAccess {
            subject: &self.subject,
            session: &self.session,
            generation: &self.generation,
            writable: self.writable,
        }
        .allows(&peer.to_string(), &scope.session, &scope.generation, write)
    }
}

pub(super) struct Gateway {
    pub(super) runtime: PathBuf,
    _owner: File,
    active: Mutex<Registry>,
}
impl Drop for Gateway {
    fn drop(&mut self) {
        // Gateway is Arc-owned; only its final owner may release this lock.
        // Do not wait for unrelated fork children to exec or close their copy.
        #[cfg(unix)]
        let _ = self._owner.unlock();
    }
}
impl Gateway {
    pub(super) fn catalog_writer_attached(&self, session: &str) -> Result<bool> {
        Ok(self
            .active
            .lock()
            .map_err(|_| "writer registry poisoned")?
            .writers
            .contains_key(session))
    }
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct View {
    subject: DeviceId,
    session: String,
    generation: String,
    attachment: String,
    grant: String,
    write: bool,
}
impl View {
    fn new(scope: &Scope, grant: &str, subject: DeviceId, write: bool) -> Self {
        Self {
            subject,
            session: scope.session.clone(),
            generation: scope.generation.clone(),
            attachment: scope.attachment.clone(),
            grant: grant.into(),
            write,
        }
    }
    fn same_scope(&self, other: &Self) -> bool {
        self.subject == other.subject
            && self.session == other.session
            && self.generation == other.generation
            && self.attachment == other.attachment
            && self.grant == other.grant
    }
}
struct Writer {
    connection: usize,
    view: View,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ViewLease {
    until: Instant,
    instance: u64,
}
struct TrackedConnection {
    connection: khor_network::p2p::Connection,
    views: BTreeMap<View, ViewLease>,
    pending: bool,
    retiring: bool,
}
struct WriteEpoch {
    view: View,
    value: String,
    at: Instant,
    until: Instant,
}
#[derive(Default)]
struct Registry {
    // Allocator only: freshness compares the individual view, never this counter.
    next_view_instance: u64,
    #[cfg(all(test, unix))]
    readonly_resume_probe: Option<std::sync::Arc<readonly_resume_probe::Probe>>,
    writers: BTreeMap<String, Writer>,
    connections: BTreeMap<usize, TrackedConnection>,
    // Bounded by current grants. Retained after disconnect, cleared on detach.
    write_epochs: BTreeMap<String, WriteEpoch>,
}
impl Registry {
    fn add_view(&mut self, connection: usize, view: View, implicit_read: bool) -> Result<()> {
        let tracked = self
            .connections
            .get_mut(&connection)
            .ok_or("terminal connection closed")?;
        if implicit_read && tracked.views.keys().any(|v| v.same_scope(&view)) {
            return Ok(());
        }
        if tracked.views.len() == 256 && !tracked.views.contains_key(&view) {
            return error("terminal view capacity reached");
        }
        let instance = self
            .next_view_instance
            .checked_add(1)
            .ok_or("view instance space exhausted")?;
        self.next_view_instance = instance;
        tracked.views.insert(
            view,
            ViewLease {
                until: Instant::now() + lease::LIFETIME,
                instance,
            },
        );
        Ok(())
    }
    fn prune_expired(&mut self, now: Instant) {
        let mut expired = Vec::new();
        for (id, connection) in &mut self.connections {
            connection.views.retain(|view, lease| {
                if lease.until > now {
                    true
                } else {
                    expired.push((*id, view.clone()));
                    false
                }
            });
        }
        for (id, view) in expired {
            if self
                .writers
                .get(&view.session)
                .is_some_and(|w| w.connection == id && w.view == view)
            {
                self.writers.remove(&view.session);
                self.write_epochs.remove(&view.grant);
            }
        }
    }
    fn scope_due(&self, connection: usize, scope: &Scope, grant: Option<&str>) -> bool {
        self.connections.get(&connection).is_some_and(|c| {
            c.views.iter().any(|(view, lease)| {
                view.session == scope.session
                    && view.generation == scope.generation
                    && view.attachment == scope.attachment
                    && Some(view.grant.as_str()) == grant
                    && lease.until.saturating_duration_since(Instant::now())
                        <= Duration::from_secs(60)
            })
        })
    }
    fn write_deadline(
        &self,
        connection: usize,
        scope: &Scope,
        grant: Option<&str>,
    ) -> Option<Instant> {
        self.connections.get(&connection).and_then(|c| {
            c.views
                .iter()
                .find(|(view, _)| {
                    view.write
                        && view.session == scope.session
                        && view.generation == scope.generation
                        && view.attachment == scope.attachment
                        && Some(view.grant.as_str()) == grant
                })
                .map(|(_, lease)| lease.until)
        })
    }
    fn retire(&mut self, previous: Writer) -> Option<khor_network::p2p::Connection> {
        let tracked = self.connections.get_mut(&previous.connection)?;
        tracked.views.remove(&previous.view);
        tracked.retiring = true;
        (tracked.views.is_empty() && !tracked.pending).then(|| tracked.connection.clone())
    }
}
fn close_superseded(connection: Option<khor_network::p2p::Connection>) {
    if let Some(connection) = connection {
        connection.close(
            1u32.into(),
            b"terminal writer resumed on another connection",
        );
    }
}
struct Pending {
    gateway: Arc<Gateway>,
    connection: usize,
}
impl Pending {
    fn start(gateway: Arc<Gateway>, connection: usize) -> Result<Self> {
        {
            let mut registry = gateway
                .active
                .lock()
                .map_err(|_| "writer registry poisoned")?;
            let tracked = registry
                .connections
                .get_mut(&connection)
                .ok_or("terminal connection closed")?;
            if tracked.retiring && tracked.views.is_empty() {
                return error("terminal connection superseded");
            }
            tracked.pending = true;
        }
        Ok(Self {
            gateway,
            connection,
        })
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        let close = self.gateway.active.lock().ok().and_then(|mut registry| {
            let tracked = registry.connections.get_mut(&self.connection)?;
            tracked.pending = false;
            (tracked.retiring && tracked.views.is_empty()).then(|| tracked.connection.clone())
        });
        close_superseded(close);
    }
}
struct Cleanup {
    gateway: Arc<Gateway>,
    connection: usize,
    live: Arc<std::sync::atomic::AtomicBool>,
}
impl Drop for Cleanup {
    fn drop(&mut self) {
        self.live.store(false, std::sync::atomic::Ordering::Release);
        if let Ok(mut registry) = self.gateway.active.lock() {
            registry.connections.remove(&self.connection);
            registry
                .writers
                .retain(|_, writer| writer.connection != self.connection);
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub session: String,
    pub generation: String,
    pub attachment: String,
}
impl Scope {
    fn validate(&self) -> Result<()> {
        if !local::valid_id(&self.session)
            || !local::valid_id(&self.generation)
            || !local::valid_id(&self.attachment)
        {
            return error("invalid terminal scope");
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Attach {
        write: bool,
        #[serde(default)]
        resume: bool,
    },
    Read {
        cursor: u64,
    },
    Input {
        request: String,
        bytes: Vec<u8>,
    },
    Receipt {
        request: String,
    },
    Detach,
    WriteReady,
    KeepAlive,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u32,
    scope: Scope,
    grant: Option<String>,
    action: Action,
    within_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resume_epoch: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    progress: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    renew: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    candidate_lease_ms: Option<u64>,
}
struct ResponseCheck {
    scope: Scope,
    grant: Option<String>,
    write: bool,
}
impl ResponseCheck {
    fn of(request: &Request) -> Self {
        Self {
            scope: request.scope.clone(),
            grant: request.grant.clone(),
            write: matches!(
                request.action,
                Action::Input { .. } | Action::Receipt { .. } | Action::WriteReady
            ),
        }
    }
}
struct RenewalProof {
    scope: Scope,
    grant: Option<String>,
    write: bool,
    extend: bool,
}
struct Cancellation(Arc<std::sync::atomic::AtomicBool>);
impl Drop for Cancellation {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub version: u32,
    pub node: String,
    pub subject: String,
    pub ok: bool,
    pub value: Value,
}

/// Positive loss of a previously established authority. A generic refusal,
/// a timeout or an old peer's negative reply is never proof of revocation.
#[derive(Debug)]
pub struct AuthorityLost;
impl std::fmt::Display for AuthorityLost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("terminal authority no longer valid")
    }
}
impl std::error::Error for AuthorityLost {}
impl Reply {
    pub fn check_authority(&self) -> Result<()> {
        if !self.ok && self.value["terminal_status"] == "authority_lost" {
            return Err(AuthorityLost.into());
        }
        Ok(())
    }
}

pub(super) fn session(runtime: &Path, id: &str) -> Result<local::Session> {
    if !local::valid_id(id) {
        return error("invalid session ID");
    }
    PrivateStore::open(runtime)?;
    let directory = runtime.join("sessions").join(id);
    PrivateStore::open(&directory)?;
    let session: local::Session = local::load(&directory.join("session.json"))?;
    if session.id != id {
        return error("session identity mismatch");
    }
    Ok(session)
}

// A single nonblocking poll, only after an identified safe renewal's actual
// response/progress write failed. No protocol, business or timeout error enters
// this exception; unknown/unparsed requests retain the original close behavior.
fn cancelled_renewal_reply(send: &khor_network::p2p::SendStream) -> bool {
    let mut stopped = std::pin::pin!(send.stopped());
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    matches!(stopped.as_mut().poll(&mut cx),std::task::Poll::Ready(Ok(Some(code))) if u64::from(code)==1)
}
impl PeerHost {
    /// Explicit local administration. This does not grant arbitrary Runtime access.
    /// A task reference is only a locator; current terminal authority remains mandatory.
    #[cfg(feature = "tasks")]
    pub(in crate::peer) fn check_task_terminal(
        &self,
        peer: Option<DeviceId>,
        node: &str,
        id: &str,
        generation: &str,
        write: bool,
    ) -> Result<()> {
        if node != self.id.to_string() {
            return Err(super::routing::tasks::durable::Error::NotVisible.into());
        }
        if let Some(peer) = peer {
            let record: PairRecord = self.store.read_record()?.ok_or("not paired")?;
            record.validate(self.id)?;
            if !record.peers.contains(&peer.to_string()) {
                return Err(super::routing::tasks::durable::Error::NotVisible.into());
            }
            let scope = Scope {
                session: id.into(),
                generation: generation.into(),
                attachment: String::new(),
            };
            if !record
                .terminals
                .iter()
                .any(|g| g.allows(peer, &scope, write))
            {
                return Err(super::routing::tasks::durable::Error::NotVisible.into());
            }
        }
        let gateway = self
            .terminal
            .as_ref()
            .ok_or("terminal runtime unavailable")?;
        let current = session(&gateway.runtime, id)?;
        if current.generation != generation {
            return Err(super::routing::tasks::durable::Error::NotVisible.into());
        }
        Ok(())
    }
    pub fn with_terminal(mut self, runtime: &Path) -> Result<Self> {
        PrivateStore::open(runtime)?;
        let owner = local::lock(&runtime.join("remote-terminal.lock"))?;
        self.terminal = Some(Arc::new(Gateway {
            runtime: runtime.canonicalize()?,
            _owner: owner,
            active: Default::default(),
        }));
        Ok(self)
    }
    pub fn grant_terminal(
        &self,
        runtime: &Path,
        peer: DeviceId,
        id: &str,
        write: bool,
    ) -> Result<Scope> {
        let _lock = admin_session_lock(&self.store, id)?;
        let current = session(runtime, id)?;
        let generation = current.generation.clone();
        let grant_id = local::token()?;
        self.store.update_record::<PairRecord>(|record| {
            record.validate(self.id)?;
            if !record.peers.contains(&peer.to_string()) {
                return error("device is not paired");
            }
            if write
                && record.terminals.iter().any(|g| {
                    g.session == id
                        && g.generation == generation
                        && g.writable
                        && g.subject != peer.to_string()
                })
            {
                return error("session already has another authorized writer; revoke explicitly");
            }
            record.terminals.retain(|g| {
                g.session != id || (g.generation == generation && g.subject != peer.to_string())
            });
            record.terminals.push(Grant {
                subject: peer.to_string(),
                session: id.into(),
                generation: generation.clone(),
                writable: write,
                id: grant_id,
                attachment: None,
            });
            record.validate(self.id)
        })?;
        Ok(Scope {
            session: id.into(),
            generation,
            attachment: String::new(),
        })
    }
    pub fn revoke_terminal(&self, peer: DeviceId, id: &str) -> Result<()> {
        let _lock = admin_session_lock(&self.store, id)?;
        self.store.update_record::<PairRecord>(|record| {
            record.validate(self.id)?;
            record
                .terminals
                .retain(|g| g.subject != peer.to_string() || g.session != id);
            Ok(())
        })
    }
    pub async fn terminal_connect(
        &self,
        endpoint: &DirectEndpoint,
        peer: DeviceId,
        address: SocketAddr,
    ) -> Result<TerminalClient> {
        self.terminal_connect_address(endpoint, peer, Address::Ip(address))
            .await
    }
    pub async fn terminal_connect_address(
        &self,
        endpoint: &DirectEndpoint,
        peer: DeviceId,
        address: Address,
    ) -> Result<TerminalClient> {
        if endpoint.id() != self.id || !endpoint.policy_matches(&self.network) {
            return error("endpoint identity or network policy mismatch");
        }
        tokio::time::timeout(REQUEST, async {
            self.authorize(peer).await?;
            Ok(TerminalClient {
                host: self.clone(),
                connection: endpoint.connect_terminal_address(peer, address).await?,
                scope: None,
                grant: None,
                writable: false,
                write_view: false,
                recovery_version: false,
                #[cfg(feature = "peer-relay")]
                read_candidate_lease_supported: false,
                write_epoch: None,
                phase: "connected",
                lease: Mutex::new(None),
                business_evidence: Mutex::new(None),
                business_generation: 0,
                business_completed: std::sync::atomic::AtomicU64::new(0),
            })
        })
        .await
        .map_err(|_| std::io::Error::other("network deadline at peer_connect"))?
    }
    #[cfg(any(feature = "peer-relay", all(feature = "ssh-carrier", unix)))]
    pub(super) async fn terminal_connect_carrier(
        &self,
        endpoint: &khor_network::p2p::carrier::CarrierEndpoint,
        peer: DeviceId,
    ) -> Result<TerminalClient> {
        if endpoint.id() != self.id {
            return error("carrier endpoint identity mismatch");
        }
        self.authorize(peer).await?;
        Ok(TerminalClient {
            host: self.clone().with_network(NetworkConfig::default()),
            connection: endpoint.connect_terminal(peer).await?,
            scope: None,
            grant: None,
            writable: false,
            write_view: false,
            recovery_version: false,
            #[cfg(feature = "peer-relay")]
            read_candidate_lease_supported: false,
            write_epoch: None,
            phase: "connected",
            lease: Mutex::new(None),
            business_evidence: Mutex::new(None),
            business_generation: 0,
            business_completed: std::sync::atomic::AtomicU64::new(0),
        })
    }
    pub(super) async fn serve_terminal_connection(
        &self,
        connection: &khor_network::p2p::Connection,
        peer: DeviceId,
    ) -> Result<()> {
        let gateway = self.terminal.clone().ok_or("terminal service disabled")?;
        let mut budget = lease::Budget::new(Instant::now());
        let live = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let _cleanup = Cleanup {
            gateway: gateway.clone(),
            connection: connection.stable_id(),
            live: live.clone(),
        };
        tokio::time::timeout(REQUEST, self.authorize(peer)).await??;
        gateway
            .active
            .lock()
            .map_err(|_| "writer registry poisoned")?
            .connections
            .insert(
                connection.stable_id(),
                TrackedConnection {
                    connection: connection.clone(),
                    views: BTreeMap::new(),
                    pending: false,
                    retiring: false,
                },
            );
        #[cfg(any(feature = "peer-relay", feature = "ssh-carrier"))]
        let mut read_delivery: Option<read_delivery::Observer> = None;
        loop {
            self.network.check_connection(connection)?;
            let (mut send, mut recv) = tokio::time::timeout_at(
                budget.deadline.into(),
                tokio::time::timeout(IDLE, connection.accept_bi()),
            )
            .await???;
            let inactive = budget.accept(Instant::now())?;
            let _pending = Pending::start(gateway.clone(), connection.stable_id())?;
            let started = Instant::now();
            let live = Arc::new(std::sync::atomic::AtomicBool::new(true));
            let _cancel = Cancellation(live.clone());
            let operation_deadline = budget.deadline.min(started + REQUEST);
            #[cfg(feature = "peer-relay")]
            let operation_deadline = self
                .forward_deadline()
                .map_or(operation_deadline, |until| operation_deadline.min(until));
            #[cfg(all(feature = "ssh-carrier", unix))]
            let operation_deadline = self.ssh_scope.as_ref().map_or(operation_deadline, |scope| {
                operation_deadline.min(scope.until)
            });
            let mut safe_renewal = false;
            let mut cancelled_response_write = false;
            let stream_result = tokio::time::timeout_at(operation_deadline.into(), async {
                let bytes = recv.read_to_end(FRAME).await?;
                let request: Request = serde_json::from_slice(&bytes)?;
                if request.version != VERSION {
                    return error("unsupported terminal version");
                }
                request.scope.validate()?;
                local::qa_input_trace!(trace_operation(&request.action), ServerReceived);
                local::qa_input_trace_scope!(server_trace_kind, trace_operation(&request.action));
                #[cfg(feature = "peer-relay")]
                self.check_forward_scope(peer, &request.scope)?;
                #[cfg(all(feature = "ssh-carrier", unix))]
                self.check_ssh_scope(peer, &request.scope)?;
                let detach = matches!(request.action, Action::Detach);
                let attach = matches!(request.action, Action::Attach { .. });
                let renewing = request.renew;
                if renewing.is_some()
                    && matches!(
                        request.action,
                        Action::Attach { .. } | Action::Detach | Action::Input { .. }
                    )
                {
                    return error("renewal must use a safe operation");
                }
                safe_renewal = matches!(request.action, Action::KeepAlive) && renewing.is_some();
                let scope_due = gateway
                    .active
                    .lock()
                    .map_err(|_| "writer registry poisoned")?
                    .scope_due(
                        connection.stable_id(),
                        &request.scope,
                        request.grant.as_deref(),
                    );
                let renewal =
                    renewing.is_some() && (budget.eligible(Instant::now(), inactive) || scope_due);
                let proof = renewing.map(|write| RenewalProof {
                    scope: request.scope.clone(),
                    grant: request.grant.clone(),
                    write,
                    extend: renewal,
                });
                let mut deadline = (started + Duration::from_millis(request.within_ms.min(5000)))
                    .min(operation_deadline);
                if matches!(
                    request.action,
                    Action::Input { .. } | Action::WriteReady | Action::Receipt { .. }
                ) && let Some(view_deadline) = gateway
                    .active
                    .lock()
                    .map_err(|_| "writer registry poisoned")?
                    .write_deadline(
                        connection.stable_id(),
                        &request.scope,
                        request.grant.as_deref(),
                    )
                {
                    deadline = deadline.min(view_deadline);
                }
                if renewal {
                    tokio::time::sleep_until(budget.not_before().into()).await;
                }
                let framed = request.progress;
                if framed && matches!(request.action, Action::Attach { .. } | Action::Detach) {
                    return error("progress requires an established view");
                }
                let read_check = matches!(&request.action, Action::Read { .. })
                    .then(|| ResponseCheck::of(&request));
                let check = framed.then(|| ResponseCheck::of(&request));
                // A guessed scope, a fresh attach or a random grant must get
                // the same opaque failure, including for a missing session.
                let prior = request.grant.as_ref().and_then(|grant| {
                    let active = gateway.active.lock().ok()?;
                    let view = View::new(&request.scope, grant, peer, false);
                    let known = active
                        .connections
                        .get(&connection.stable_id())
                        .is_some_and(|c| c.views.keys().any(|v| v.same_scope(&view)));
                    let recovery = request.resume_epoch.as_ref().is_some_and(|epoch| {
                        active
                            .write_epochs
                            .get(grant)
                            .is_some_and(|e| &e.value == epoch && e.view.same_scope(&view))
                    });
                    (known || recovery).then(|| ResponseCheck::of(&request))
                });
                #[cfg(any(feature = "peer-relay", feature = "ssh-carrier"))]
                if prior.is_some()
                    && let Some(observer) = &read_delivery
                {
                    observer.progress();
                }
                #[cfg(feature = "peer-relay")]
                let forward_scope = self.forward_context.as_ref().map(|_| request.scope.clone());
                let value = match tokio::time::timeout_at(
                    deadline.into(),
                    progress_while(&mut send, framed, async {
                        if let Some(check) = &check {
                            local::qa_input_trace!(server_trace_kind, ResponseBegin);
                            self.terminal_response_allowed(
                                peer,
                                connection.stable_id(),
                                check,
                                deadline,
                                &live,
                                false,
                            )
                            .await?;
                            local::qa_input_trace!(server_trace_kind, ResponseEnd);
                        }
                        let value = self
                            .terminal_dispatch(
                                peer,
                                connection.stable_id(),
                                request,
                                deadline,
                                live.clone(),
                            )
                            .await;
                        // No late protected data after revocation or writer takeover.
                        if let Some(check) = &check {
                            local::qa_input_trace!(server_trace_kind, ResponseBegin);
                            self.terminal_response_allowed(
                                peer,
                                connection.stable_id(),
                                check,
                                deadline,
                                &live,
                                false,
                            )
                            .await?;
                            local::qa_input_trace!(server_trace_kind, ResponseEnd);
                        }
                        value
                    }),
                )
                .await
                {
                    Ok(Ok(value)) => value,
                    Ok(Err(error)) => {
                        cancelled_response_write = safe_renewal && cancelled_renewal_reply(&send);
                        return Err(error);
                    }
                    Err(_) => error("terminal operation expired; input outcome may be unknown"),
                };
                let value = match value {
                    Ok(value) if renewing.is_some() => {
                        match self
                            .renewal_allowed(
                                peer,
                                connection.stable_id(),
                                proof.ok_or("renewal proof missing")?,
                                deadline,
                                live.clone(),
                            )
                            .await
                        {
                            Ok(()) => {
                                if renewal {
                                    budget.renew(Instant::now())?;
                                }
                                Ok(value)
                            }
                            Err(error) => Err(error),
                        }
                    }
                    other => other,
                };
                #[cfg(feature = "peer-relay")]
                if let Some(scope) = forward_scope {
                    self.forward_response_allowed(peer, scope, deadline, live.clone())
                        .await?;
                }
                let value = if value.is_ok()
                    && let Some(check) = &read_check
                {
                    match self
                        .terminal_response_allowed(
                            peer,
                            connection.stable_id(),
                            check,
                            deadline,
                            &live,
                            true,
                        )
                        .await
                    {
                        Ok(()) => value,
                        Err(error) => Err(error),
                    }
                } else {
                    value
                };
                #[cfg(all(feature = "ssh-carrier", unix))]
                if let Some(check) = &read_check {
                    self.check_ssh_scope(peer, &check.scope)?;
                }
                let reply = match value {
                    Ok(mut value) => {
                        if attach || renewing.is_some() {
                            value
                                .as_object_mut()
                                .ok_or("invalid lease response")?
                                .insert(
                                    "_lease".into(),
                                    serde_json::to_value(budget.info(Instant::now()))?,
                                );
                        }
                        Reply {
                            version: VERSION,
                            node: self.id.to_string(),
                            subject: peer.to_string(),
                            ok: true,
                            value,
                        }
                    }
                    Err(_) => Reply {
                        version: VERSION,
                        node: self.id.to_string(),
                        subject: peer.to_string(),
                        ok: false,
                        value: if let Some(prior) = prior
                            && self.confirm_lost_grant(peer, prior).await.unwrap_or(false)
                        {
                            json!({"terminal_status": "authority_lost"})
                        } else {
                            json!("terminal denied, busy, or outcome unknown; do not replay input")
                        },
                    },
                };
                let bytes = serde_json::to_vec(&reply)?;
                if bytes.len() > REPLY {
                    return error("terminal reply oversized");
                }
                if framed {
                    let sent = send.write_all(&(bytes.len() as u32).to_be_bytes()).await;
                    if let Err(error) = sent {
                        cancelled_response_write = safe_renewal && cancelled_renewal_reply(&send);
                        return Err(error.into());
                    }
                }
                let sent = send.write_all(&bytes).await;
                if let Err(error) = sent {
                    cancelled_response_write = safe_renewal && cancelled_renewal_reply(&send);
                    return Err(error.into());
                }
                if let Err(error) = send.finish() {
                    cancelled_response_write = safe_renewal && cancelled_renewal_reply(&send);
                    return Err(error.into());
                }
                // Detach can remove the final surviving view of a multiplexed
                // connection. Keep Pending until that reply is acknowledged,
                // before it can close the otherwise superseded connection.
                if (budget.exhausted() || detach) && send.stopped().await?.is_some() {
                    return error("reply stopped");
                }
                #[cfg(any(feature = "peer-relay", feature = "ssh-carrier"))]
                if read_delivery::observes(
                    self.scoped_read_transport(),
                    reply.ok && read_check.is_some(),
                ) {
                    let observer = read_delivery.get_or_insert_with(|| {
                        let original = connection.clone();
                        let reason = self.scoped_read_close_reason();
                        read_delivery::Observer::new(move || {
                            original.close(1u32.into(), reason);
                        })
                    });
                    observer.arm(deadline, async move {
                        // QUIC ACK/STOP/reset is transport evidence only.
                        let _ = send.stopped().await;
                    });
                }
                Result::Ok(())
            })
            .await;
            match stream_result {
                Ok(Ok(())) => {}
                Ok(Err(_)) if safe_renewal && cancelled_response_write && !budget.exhausted() => {}
                Ok(Err(error)) => return Err(error),
                Err(error) => return Err(error.into()),
            }
            if budget.exhausted() {
                break;
            }
        }
        Ok(())
    }
    #[cfg(any(feature = "peer-relay", feature = "ssh-carrier"))]
    fn scoped_read_transport(&self) -> bool {
        #[cfg(all(feature = "peer-relay", feature = "ssh-carrier", unix))]
        {
            self.forward_context.is_some() || self.ssh_scope.is_some()
        }
        #[cfg(all(feature = "peer-relay", not(all(feature = "ssh-carrier", unix))))]
        {
            self.forward_context.is_some()
        }
        #[cfg(all(not(feature = "peer-relay"), feature = "ssh-carrier", unix))]
        {
            self.ssh_scope.is_some()
        }
        #[cfg(all(not(feature = "peer-relay"), not(all(feature = "ssh-carrier", unix))))]
        {
            false
        }
    }
    #[cfg(any(feature = "peer-relay", feature = "ssh-carrier"))]
    fn scoped_read_close_reason(&self) -> &'static [u8] {
        #[cfg(all(feature = "ssh-carrier", unix))]
        if self.ssh_scope.is_some() {
            return b"SSH read response unacknowledged";
        }
        b"forwarded read response unacknowledged"
    }
    async fn confirm_lost_grant(&self, peer: DeviceId, prior: ResponseCheck) -> Result<bool> {
        let permit = self.io.clone().acquire_owned().await?;
        let store = self.store.clone();
        let node = self.id;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let record: PairRecord = store.read_record()?.ok_or("pairing unavailable")?;
            record.validate(node)?;
            Ok(!record.peers.contains(&peer.to_string())
                || !record.terminals.iter().any(|g| {
                    Some(&g.id) == prior.grant.as_ref() && g.allows(peer, &prior.scope, prior.write)
                }))
        })
        .await?
    }

    async fn terminal_dispatch(
        &self,
        peer: DeviceId,
        connection: usize,
        request: Request,
        deadline: Instant,
        live: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Value> {
        if !matches!(request.action, Action::WriteReady) {
            return self
                .terminal_dispatch_once(peer, connection, request, deadline, live)
                .await;
        }
        loop {
            let value = self
                .terminal_dispatch_once(peer, connection, request.clone(), deadline, live.clone())
                .await?;
            if value["input_ready"] != false {
                return Ok(value);
            }
            // Safe Read only. No Input is submitted or replayed here. Release
            // the per-session lock and blocking IO permit between bounded polls.
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    async fn terminal_response_allowed(
        &self,
        peer: DeviceId,
        connection: usize,
        request: &ResponseCheck,
        deadline: Instant,
        live: &Arc<std::sync::atomic::AtomicBool>,
        require_read_view: bool,
    ) -> Result<()> {
        let permit = if require_read_view {
            tokio::time::timeout_at(deadline.into(), self.io.clone().acquire_owned()).await??
        } else {
            self.io.clone().acquire_owned().await?
        };
        let store = self.store.clone();
        let node = self.id;
        let gateway = self.terminal.clone().ok_or("terminal disabled")?;
        let scope = request.scope.clone();
        let grant = request.grant.clone();
        let live = live.clone();
        let write = request.write;
        #[cfg(feature = "peer-relay")]
        let forwarding = self.forward_enforcement()?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let record: PairRecord = store.read_record()?.ok_or("not paired")?;
            record.validate(node)?;
            #[cfg(feature = "peer-relay")]
            if let Some(check) = &forwarding {
                check.check(&record, peer, &scope)?;
            }
            #[cfg(feature = "peer-relay")]
            if let (Some(check), Some(id)) = (&forwarding, &grant) {
                check.check_terminal(id)?;
            }
            if Instant::now() >= deadline
                || !live.load(std::sync::atomic::Ordering::Acquire)
                || store.identity()?.id() != node
                || !record.peers.contains(&peer.to_string())
                || !record
                    .terminals
                    .iter()
                    .any(|g| Some(&g.id) == grant.as_ref() && g.allows(peer, &scope, write))
                || session(&gateway.runtime, &scope.session)?.generation != scope.generation
            {
                return error("terminal authorization changed");
            }
            if write || require_read_view {
                let active = gateway
                    .active
                    .lock()
                    .map_err(|_| "writer registry poisoned")?;
                if require_read_view {
                    read_completion::current_view(
                        &active,
                        connection,
                        &View::new(
                            &scope,
                            grant.as_deref().ok_or("read grant missing")?,
                            peer,
                            false,
                        ),
                        Instant::now(),
                    )?;
                }
                if write
                    && !active.writers.get(&scope.session).is_some_and(|w| {
                        w.connection == connection
                            && w.view.attachment == scope.attachment
                            && Some(&w.view.grant) == grant.as_ref()
                    })
                {
                    return error("writer superseded");
                }
            }
            if require_read_view
                && (Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire))
            {
                return error("read response expired or cancelled");
            }
            Ok(())
        })
        .await?
    }

    async fn renewal_allowed(
        &self,
        peer: DeviceId,
        connection: usize,
        proof: RenewalProof,
        deadline: Instant,
        live: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<()> {
        let RenewalProof {
            scope,
            grant,
            write,
            extend,
        } = proof;
        let permit = self.io.clone().acquire_owned().await?;
        let store = self.store.clone();
        let node = self.id;
        let gateway = self.terminal.clone().ok_or("terminal disabled")?;
        #[cfg(feature = "peer-relay")]
        let forwarding = self.forward_enforcement()?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let record: PairRecord = store.read_record()?.ok_or("not paired")?;
            record.validate(node)?;
            #[cfg(feature = "peer-relay")]
            if let Some(check) = &forwarding {
                check.check(&record, peer, &scope)?;
            }
            #[cfg(feature = "peer-relay")]
            if let (Some(check), Some(id)) = (&forwarding, &grant) {
                check.check_terminal(id)?;
            }
            if Instant::now() >= deadline
                || !live.load(std::sync::atomic::Ordering::Acquire)
                || store.identity()?.id() != node
                || !record.peers.contains(&peer.to_string())
                || session(&gateway.runtime, &scope.session)?.generation != scope.generation
            {
                return error("lease authority changed");
            }
            let current = record
                .terminals
                .iter()
                .find(|g| Some(&g.id) == grant.as_ref() && g.allows(peer, &scope, false))
                .ok_or("lease grant ended")?;
            let mut registry = gateway
                .active
                .lock()
                .map_err(|_| "writer registry poisoned")?;
            registry.prune_expired(Instant::now());
            let wanted = View::new(
                &scope,
                grant.as_deref().ok_or("lease grant missing")?,
                peer,
                true,
            );
            let owned = write
                && current.allows(peer, &scope, true)
                && current.attachment.as_deref() == Some(&scope.attachment)
                && registry
                    .writers
                    .get(&scope.session)
                    .is_some_and(|w| w.connection == connection && w.view == wanted);
            // A valid existing read view may keep reading after writer fencing.
            // It cannot renew the expired or replaced write view.
            let view = View::new(&scope, &current.id, peer, owned);
            let lease = registry
                .connections
                .get_mut(&connection)
                .and_then(|c| c.views.get_mut(&view))
                .ok_or("lease view ended or writer replaced")?;
            if extend {
                lease.until = Instant::now() + lease::LIFETIME;
            }
            let renewed_until = lease.until;
            if extend
                && owned
                && let Some(epoch) = registry.write_epochs.get_mut(&current.id)
            {
                epoch.until = renewed_until;
            }
            Ok(())
        })
        .await?
    }

    async fn terminal_lock(
        &self,
        peer: DeviceId,
        scope: &Scope,
        deadline: Instant,
        live: &Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<khor_network::p2p::RecordLock> {
        loop {
            let permit =
                tokio::time::timeout_at(deadline.into(), self.io.clone().acquire_owned()).await??;
            let store = self.store.clone();
            let scope = scope.clone();
            let live = live.clone();
            let node = self.id;
            #[cfg(feature = "peer-relay")]
            let forwarding = self.forward_enforcement()?;
            #[cfg(all(test, unix))]
            let metadata_probe = metadata_test_probe::current();
            let result = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                if Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire) {
                    return error("session lock wait expired or cancelled");
                }
                let record: PairRecord = store.read_record()?.ok_or("not paired")?;
                #[cfg(all(test, unix))]
                if let Some(probe) = &metadata_probe {
                    probe.block(metadata_test_probe::Stage::Record);
                }
                record.validate(node)?;
                #[cfg(feature = "peer-relay")]
                if let Some(check) = &forwarding {
                    check.check(&record, peer, &scope)?;
                }
                // Never create files for arbitrary remote session names.
                if !record
                    .terminals
                    .iter()
                    .any(|g| g.allows(peer, &scope, false))
                {
                    return error("terminal denied");
                }
                if Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire) {
                    return error("session lock wait expired or cancelled");
                }
                store.session_lock(&scope.session)
            })
            .await?;
            match result {
                Ok(file) => return Ok(file),
                Err(error) if contended(error.as_ref()) => {
                    // Retry only lock acquisition, never a business operation.
                    // The blocking IO permit has already been released.
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(error) => return Err(error),
            }
        }
    }
    async fn recheck_preflight(
        &self,
        peer: DeviceId,
        connection: usize,
        scope: Scope,
        grant: Option<String>,
        deadline: Instant,
        live: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<()> {
        let session_lock = self.terminal_lock(peer, &scope, deadline, &live).await?;
        let permit = self.io.clone().acquire_owned().await?;
        let store = self.store.clone();
        let node = self.id;
        let gateway = self.terminal.clone().ok_or("terminal service disabled")?;
        #[cfg(feature = "peer-relay")]
        let forwarding = self.forward_enforcement()?;
        tokio::task::spawn_blocking(move || {
            let (_session, _permit) = (session_lock, permit);
            let latest: PairRecord = store.read_record()?.ok_or("not paired")?;
            latest.validate(node)?;
            #[cfg(feature = "peer-relay")]
            if let Some(check) = &forwarding {
                check.check(&latest, peer, &scope)?;
            }
            #[cfg(feature = "peer-relay")]
            if let (Some(check), Some(id)) = (&forwarding, &grant) {
                check.check_terminal(id)?;
            }
            if Instant::now() >= deadline
                || !live.load(std::sync::atomic::Ordering::Acquire)
                || store.identity()?.id() != node
                || !latest.peers.contains(&peer.to_string())
                || !latest.terminals.iter().any(|g| {
                    Some(&g.id) == grant.as_ref()
                        && g.allows(peer, &scope, true)
                        && g.attachment.as_deref() == Some(&scope.attachment)
                })
            {
                return error("preflight authorization changed or expired");
            }
            let active = gateway
                .active
                .lock()
                .map_err(|_| "writer registry poisoned")?;
            if !active.writers.get(&scope.session).is_some_and(|w| {
                w.connection == connection
                    && w.view.attachment == scope.attachment
                    && Some(&w.view.grant) == grant.as_ref()
            }) {
                return error("writer superseded");
            }
            Ok(())
        })
        .await?
    }
    async fn terminal_dispatch_once(
        &self,
        peer: DeviceId,
        connection: usize,
        request: Request,
        deadline: Instant,
        live: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Value> {
        let gateway = self.terminal.clone().ok_or("terminal service disabled")?;
        let store = self.store.clone();
        let node = self.id;
        local::qa_input_trace!(trace_operation(&request.action), ServerLockBegin);
        let session_lock = self
            .terminal_lock(peer, &request.scope, deadline, &live)
            .await?;
        local::qa_input_trace!(trace_operation(&request.action), ServerLockEnd);
        let recheck = matches!(request.action, Action::WriteReady)
            .then(|| (request.scope.clone(), request.grant.clone(), live.clone()));
        let permit = self.io.clone().acquire_owned().await?;
        #[cfg(feature = "peer-relay")]
        let forwarding = self.forward_enforcement()?;
        let pure_read = matches!(&request.action, Action::Read { .. });
        let read_completion = if pure_read {
            let active = gateway
                .active
                .lock()
                .map_err(|_| "writer registry poisoned")?;
            Some(read_completion::Completion::capture(
                &active,
                peer,
                connection,
                request.scope.clone(),
                request.grant.clone().ok_or("stale grant")?,
                deadline,
                live.clone(),
            )?)
        } else {
            None
        };
        let candidate_supported = {
            #[cfg(feature = "peer-relay")]
            {
                self.read_candidate_leases_enabled()
            }
            #[cfg(not(feature = "peer-relay"))]
            {
                false
            }
        };
        #[cfg(all(test, unix))]
        let metadata_probe = metadata_test_probe::current();
        let value = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let _session = session_lock;
            if Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire) {
                return error("request expired before execution");
            }
            local::qa_input_trace!(trace_operation(&request.action), ServerAuthorizeBegin);
            if store.identity()?.id() != node {
                return error("identity changed");
            }
            #[cfg(all(test, unix))]
            if let Some(probe) = &metadata_probe {
                probe.block(metadata_test_probe::Stage::Identity);
            }
            if Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire) {
                return error("request expired before metadata continuation");
            }
            #[cfg(all(test, unix))]
            if let Some(probe) = &metadata_probe {
                probe.next_io(metadata_test_probe::Stage::Identity);
            }
            let snapshot_started = Instant::now();
            let record: PairRecord = store.read_record()?.ok_or("not paired")?;
            record.validate(node)?;
            #[cfg(feature = "peer-relay")]
            if let Some(check) = &forwarding { check.check(&record, peer, &request.scope)?; }
            if !record.peers.contains(&peer.to_string()) {
                return error("not paired");
            }
            let index = record
                .terminals
                .iter()
                .position(|g| g.allows(peer, &request.scope, false))
                .ok_or("terminal denied")?;
            let grant = record.terminals[index].clone();
            #[cfg(feature = "peer-relay")]
            if let Some(check) = &forwarding { check.check_terminal(&grant.id)?; }
            #[cfg(all(test, unix))]
            if let Some(probe) = &metadata_probe {
                probe.block(metadata_test_probe::Stage::Grant);
            }
            if Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire) {
                return error("request expired before metadata continuation");
            }
            #[cfg(all(test, unix))]
            if let Some(probe) = &metadata_probe {
                probe.next_io(metadata_test_probe::Stage::Grant);
            }
            let current = session(&gateway.runtime, &request.scope.session)?;
            if current.generation != request.scope.generation {
                return error("stale generation");
            }
            #[cfg(feature = "peer-relay")]
            if request.candidate_lease_ms.is_some() {
                let active = gateway.active.lock().map_err(|_| "writer registry poisoned")?;
                if !candidate_connection_allowed(active.writers.values().map(|v| v.connection), connection) {
                    return error("an existing writer carrier cannot become a read candidate");
                }
            }
            let _candidate_validation: Option<Value> = {
                #[cfg(feature = "peer-relay")]
                {
                    match &forwarding {
                        Some(check) => check.candidate_request(connection, &request.scope, &grant.id, &request.action, request.candidate_lease_ms)?.map(|ack| ack.value()),
                        None => {
                            if request.candidate_lease_ms.is_some() { return error("read candidate requires explicit forwarding"); }
                            None
                        }
                    }
                }
                #[cfg(not(feature = "peer-relay"))]
                {
                    if request.candidate_lease_ms.is_some() { return error("read candidate lease unsupported"); }
                    None
                }
            };
            gateway
                .active
                .lock()
                .map_err(|_| "writer registry poisoned")?
                .prune_expired(Instant::now());
            if let Action::Attach { write, resume } = request.action {
                if request.grant.as_deref().is_some_and(|id| id != grant.id) {
                    return error("stale recovery grant");
                }
                if request.resume_epoch.is_some() && (!write || !resume) {
                    return error("recovery epoch requires the original writer");
                }
                let mut write_epoch = None;
                if write && !grant.writable {
                    return error("read-only grant");
                }
                #[cfg(feature = "peer-relay")]
                let mut candidate_ack: Option<Value> = None;
                #[cfg(not(feature = "peer-relay"))]
                let candidate_ack: Option<Value> = None;
                if write {
                    if grant
                        .attachment
                        .as_ref()
                        .is_some_and(|a| *a != request.scope.attachment)
                    {
                        return error("writer owned by another attachment");
                    }
                    let view = View::new(&request.scope, &grant.id, peer, true);
                    let verify_epoch = |active: &Registry| -> Result<Option<Instant>> {
                        let Some(value) = request.resume_epoch.as_ref() else { return Ok(None); };
                        if request.grant.as_ref() != Some(&grant.id)
                            || grant.attachment.as_ref() != Some(&request.scope.attachment)
                        {
                            return error("writer recovery binding changed");
                        }
                        let epoch = active.write_epochs.get(&grant.id)
                            .filter(|e| &e.value == value && e.view == view && e.until > Instant::now())
                            .ok_or("writer recovery epoch changed or expired")?;
                        Ok(Some(epoch.until))
                    };
                    let inherited_until = {
                        let active = gateway
                            .active
                            .lock()
                            .map_err(|_| "writer registry poisoned")?;
                        let until = verify_epoch(&active)?;
                        if active
                            .writers
                            .get(&request.scope.session)
                            .is_some_and(|w| w.view.grant == grant.id && w.connection != connection)
                            && !resume
                        {
                            return error("writer connected; resume must be explicit");
                        }
                        until
                    };
                    if Instant::now() >= deadline
                        || !live.load(std::sync::atomic::Ordering::Acquire)
                    {
                        return error("attachment cancelled");
                    }
                    let next_epoch = local::token()?;
                    let check = |latest: &PairRecord| -> Result<usize> {
                        latest.validate(node)?;
                        #[cfg(feature = "peer-relay")]
                        if let Some(enforcement) = &forwarding {
                            enforcement.check(latest, peer, &request.scope)?;
                        }
                        latest.terminals.iter().position(|g| g == &grant)
                            .ok_or_else(|| "grant changed".into())
                    };
                    if inherited_until.is_some() {
                        // This epoch was issued only after the bound view was committed.
                        // Revalidate the exact durable binding under both locks. Rotating
                        // the in-memory writer epoch changes no fields on disk.
                        store.check_record_locked(|latest| check(latest).map(|_| ()))?;
                    } else {
                        store.update_record::<PairRecord>(|latest| {
                            let position = check(latest)?;
                            latest.terminals[position].attachment = Some(request.scope.attachment.clone());
                            Ok(())
                        })?;
                    }
                    let mut active = gateway
                        .active
                        .lock()
                        .map_err(|_| "writer registry poisoned")?;
                    if Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire) {
                        return error("attachment cancelled");
                    }
                    if verify_epoch(&active)? != inherited_until {
                        return error("writer recovery lease changed");
                    }
                    active.add_view(connection, view.clone(), false)?;
                    if let Some(until)=inherited_until {
                        active.connections.get_mut(&connection).and_then(|c|c.views.get_mut(&view)).ok_or("recovery view missing")?.until=until;
                    }
                    let epoch_until=active.write_deadline(connection,&request.scope,Some(&grant.id)).ok_or("writer recovery lease missing")?;
                    // The per-session lock protects the check and commit. No
                    // authorization filesystem IO runs under this memory lock.
                    let valid: BTreeSet<_> = record.terminals.iter().map(|g|g.id.clone()).collect();
                    active.write_epochs.retain(|id,epoch|valid.contains(id) || epoch.at >= snapshot_started);
                    if active.write_epochs.len() == 128 && !active.write_epochs.contains_key(&grant.id) {
                        return error("writer recovery epoch capacity reached");
                    }
                    active.write_epochs.insert(grant.id.clone(),WriteEpoch { view: view.clone(), value: next_epoch.clone(), at: Instant::now(), until:epoch_until });
                    write_epoch = Some(next_epoch);
                    let previous = active.writers.insert(
                        request.scope.session.clone(),
                        Writer {
                            connection,
                            view: view.clone(),
                        },
                    );
                    let close = previous
                        .filter(|old| resume && old.connection != connection && old.view == view)
                        .and_then(|old| active.retire(old));
                    drop(active);
                    close_superseded(close);
                } else {
                    let mut active = gateway.active.lock().map_err(|_| "writer registry poisoned")?;
                    let view = View::new(&request.scope, &grant.id, peer, false);
                    let mut publish_view = || {
                        if request.candidate_lease_ms.is_some() && (Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire)) {
                            return error("attachment cancelled before publication");
                        }
                        #[cfg(feature = "peer-relay")]
                        if request.candidate_lease_ms.is_some() && !candidate_connection_allowed(active.writers.values().map(|v| v.connection), connection) {
                            return error("an existing writer carrier cannot become a read candidate");
                        }
                        active.add_view(connection, view.clone(), false)
                    };
                    #[cfg(feature = "peer-relay")]
                    if let Some(check) = &forwarding {
                        candidate_ack = check.publish_candidate(connection, &request.scope, &grant.id, request.candidate_lease_ms, publish_view)?.map(|ack| ack.value());
                    } else { publish_view()?; }
                    #[cfg(not(feature = "peer-relay"))]
                    publish_view()?;
                }
                let mut reply = json!({"session":current.public(),"grant":grant.id,"writable":write,"recovery_version":1,"write_epoch":write_epoch});
                if candidate_supported { reply["read_candidate_lease_version"] = json!(1); }
                if let Some(ack) = candidate_ack { reply["read_candidate_lease"] = ack; }
                return Ok(reply);
            }
            if request.grant.as_deref() != Some(&grant.id) {
                return error("stale grant");
            }
            if matches!(request.action, Action::KeepAlive) {
                let active = gateway
                    .active
                    .lock()
                    .map_err(|_| "writer registry poisoned")?;
                if !active.connections.get(&connection).is_some_and(|c| {
                    c.views
                        .keys()
                        .any(|v| v.same_scope(&View::new(&request.scope, &grant.id, peer, false)))
                }) {
                    return error("no active terminal view");
                }
                return Ok(json!({"alive":true}));
            }
            let write = matches!(
                request.action,
                Action::Input { .. } | Action::Receipt { .. } | Action::Detach | Action::WriteReady
            );
            if write {
                if !grant.writable || grant.attachment.as_deref() != Some(&request.scope.attachment)
                {
                    return error("not writer");
                }
                let active = gateway
                    .active
                    .lock()
                    .map_err(|_| "writer registry poisoned")?;
                if !active.writers.get(&request.scope.session).is_some_and(|w| {
                    w.connection == connection
                        && w.view.attachment == request.scope.attachment
                        && w.view.grant == grant.id
                }) {
                    return error("writer superseded");
                }
            }
            if matches!(request.action, Action::Detach) {
                store.update_record::<PairRecord>(|latest| {
                    let g = latest
                        .terminals
                        .iter_mut()
                        .find(|g| g.id == grant.id)
                        .ok_or("grant changed")?;
                    g.attachment = None;
                    Ok(())
                })?;
                let mut registry = gateway
                    .active
                    .lock()
                    .map_err(|_| "writer registry poisoned")?;
                registry.writers.remove(&request.scope.session);
                registry.write_epochs.remove(&grant.id);
                if let Some(tracked) = registry.connections.get_mut(&connection) {
                    tracked
                        .views
                        .remove(&View::new(&request.scope, &grant.id, peer, true));
                }
                return Ok(json!({"detached":true}));
            }
            local::qa_input_trace!(trace_operation(&request.action), ServerAuthorizeEnd);
            let scope = &request.scope;
            let preflight = matches!(request.action, Action::WriteReady);
            local::qa_input_trace_scope!(trace_kind, trace_operation(&request.action));
            let op = match request.action {
                Action::WriteReady => local::Op::Read {
                    session: scope.session.clone(),
                    generation: scope.generation.clone(),
                    cursor: u64::MAX,
                },
                Action::Read { cursor } => local::Op::Read {
                    session: scope.session.clone(),
                    generation: scope.generation.clone(),
                    cursor,
                },
                Action::Input { request, bytes } => {
                    if bytes.len() > INPUT || request.parse::<u64>().is_err() {
                        return error("input limit or request ID invalid");
                    }
                    local::Op::Input {
                        session: scope.session.clone(),
                        generation: scope.generation.clone(),
                        request,
                        bytes,
                    }
                }
                Action::Receipt { request } => local::Op::Receipt {
                    session: scope.session.clone(),
                    generation: scope.generation.clone(),
                    request,
                },
                _ => return error("unsupported terminal action"),
            };
            local::qa_input_trace!(trace_kind, LocalBegin);
            let endpoint: local::Endpoint = local::load(&gateway.runtime.join("node.json"))?;
            if Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire) {
                return error("request expired before local dispatch");
            }
            let output = matches!(op, local::Op::Read { .. });
            // Capacity may be occupied by a slow durable receipt publication.
            // Do not hold authorization serialization across this readonly IPC.
            let _session = if preflight || pure_read {
                drop(_session);
                None
            } else {
                Some(_session)
            };
            // The executor owns the durable input high-water mark. Return
            // only its next sequence to the authorized writer, never the
            // local offer nonce. Older Hosts still use sentinel Read.
            if preflight
                && let Ok(answer) = local::call(&endpoint, local::Op::WriteOffer {
                    session: scope.session.clone(),
                    generation: scope.generation.clone(),
                })
                && answer.ok
            {
                local::qa_input_trace!(trace_kind, LocalEnd);
                let offer: local::WriteOffer = serde_json::from_value(answer.value)?;
                return Ok(json!({"writable": true, "input_ready": offer.input_ready,
                    "next_request": offer.offer.map(|value| value.sequence)}));
            }
            let reply = local::call(&endpoint, op)?;
            local::qa_input_trace!(trace_kind, LocalEnd);
            if !reply.ok {
                return error("local Runtime rejected request");
            }
            // Re-encode only safe P1 DTOs; never forward a cookie or raw control reply.
            if output {
                let mut output: local::Output = serde_json::from_value(reply.value)?;
                if preflight {
                    if output.exited {
                        return error("host exited");
                    }
                    // Missing capacity on an old Host keeps the old best-effort
                    // readiness semantics; its authoritative Input may refuse busy.
                    return Ok(
                        json!({"writable":true,"input_ready":output.input_ready.unwrap_or(true)}),
                    );
                }
                if !live.load(std::sync::atomic::Ordering::Acquire) {
                    return error("read cancelled");
                }
                output.input_ready = None;
                Ok(serde_json::to_value(output)?)
            } else {
                Ok(serde_json::to_value(serde_json::from_value::<
                    local::InputReceipt,
                >(reply.value)?)?)
            }
        })
        .await??;
        if let Some(proof) = read_completion {
            self.complete_observed_read(proof).await?;
            #[cfg(all(test, unix))]
            {
                let probe = self
                    .terminal
                    .as_ref()
                    .and_then(|gateway| gateway.active.lock().ok()?.readonly_resume_probe.clone());
                if let Some(probe) = probe {
                    probe.completed().await;
                }
            }
        }
        if let Some((scope, grant, live)) = recheck {
            local::qa_input_trace!(
                local::input_trace::Operation::WriteReady,
                PreflightRecheckBegin,
            );
            self.recheck_preflight(peer, connection, scope, grant, deadline, live)
                .await?;
            local::qa_input_trace!(
                local::input_trace::Operation::WriteReady,
                PreflightRecheckEnd
            );
        }
        Ok(value)
    }
}

#[derive(Debug)]
struct Unresponsive;
impl std::fmt::Display for Unresponsive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("unresponsive business delivery; input must not be replayed")
    }
}
impl std::error::Error for Unresponsive {}

// A local, non-serializable recovery capability. Only an already attached
// authenticated view can create it; transport selection cannot enlarge it.
#[derive(Clone)]
pub(super) struct RecoveryBinding {
    subject: DeviceId,
    target: DeviceId,
    scope: Scope,
    grant: String,
    write_view: bool,
    writable: bool,
    write_epoch: Option<String>,
}
impl RecoveryBinding {
    fn check_reply(&self, reply: &Reply) -> Result<Option<String>> {
        if reply.value["grant"] != self.grant
            || reply.value["session"]["id"] != self.scope.session
            || reply.value["session"]["generation"] != self.scope.generation
            || reply.value["writable"].as_bool() != Some(self.write_view)
            || reply.value["recovery_version"] != 1
        {
            return error("recovery target, grant or capability changed");
        }
        let epoch = reply.value["write_epoch"].as_str().map(str::to_owned);
        if self.write_view && !epoch.as_deref().is_some_and(local::valid_id) {
            return error("writer recovery epoch missing");
        }
        Ok(epoch)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClientStep {
    Normal,
    PrepareInput,
    InputAfterReady,
}

pub struct TerminalClient {
    host: PeerHost,
    connection: khor_network::p2p::OpenedConnection,
    scope: Option<Scope>,
    grant: Option<String>,
    writable: bool,
    write_view: bool,
    recovery_version: bool,
    #[cfg(feature = "peer-relay")]
    read_candidate_lease_supported: bool,
    write_epoch: Option<String>,
    phase: &'static str,
    lease: Mutex<Option<lease::Client>>,
    business_evidence: Mutex<Option<business_evidence::Sample>>,
    business_generation: u64,
    business_completed: std::sync::atomic::AtomicU64,
}
impl TerminalClient {
    pub fn failure_context(&self) -> Option<Value> {
        self.connection
            .recovery_snapshot()
            .map(|snapshot| json!({"operation_stage":self.phase,"transport":snapshot}))
    }

    pub fn supports_renewal(&self) -> bool {
        self.lease.lock().is_ok_and(|lease| lease.is_some())
    }
    pub fn keep_alive_at(&self) -> Option<tokio::time::Instant> {
        self.lease.lock().ok().and_then(|lease| {
            lease
                .as_ref()
                .filter(|l| l.heartbeat && self.scope.is_some())
                .map(|l| (l.last_activity + lease::HEARTBEAT).into())
        })
    }
    fn renewal_request(&self, cost: usize) -> Option<bool> {
        self.lease.lock().ok().and_then(|lease| {
            lease
                .as_ref()
                .filter(|l| l.needs_renewal(cost))
                .map(|_| self.write_view)
        })
    }
    pub async fn keep_alive(&mut self) -> Result<bool> {
        self.keep_alive_inner(None).await
    }
    pub async fn keep_alive_with_ack(&mut self, ack: &super::RequestAck) -> Result<bool> {
        self.keep_alive_inner(Some(ack)).await
    }
    async fn keep_alive_inner(&mut self, ack: Option<&super::RequestAck>) -> Result<bool> {
        let scope = self.scope.clone().ok_or("not attached")?;
        let reply = self
            .exchange_observed_with_ack(
                Request {
                    resume_epoch: None,
                    progress: false,

                    version: VERSION,
                    scope,
                    grant: self.grant.clone(),
                    action: Action::KeepAlive,
                    within_ms: 5000,
                    renew: Some(self.write_view),
                    candidate_lease_ms: None,
                },
                Instant::now() + REQUEST,
                None,
                false,
                ack,
            )
            .await?;
        if !reply.ok
            && let Ok(mut lease) = self.lease.lock()
            && let Some(lease) = lease.as_mut()
        {
            lease.heartbeat = false;
        }
        Ok(reply.ok)
    }
    #[cfg(all(test, feature = "ssh-carrier", unix))]
    pub(in crate::peer) fn component_connection_marker(&self) -> usize {
        self.connection.stable_id()
    }
    pub fn diagnostics(&self) -> khor_network::p2p::TransportInfo {
        let mut diagnostics = self.connection.diagnostics();
        diagnostics.business_reply = self
            .business_evidence
            .lock()
            .ok()
            .and_then(|sample| sample.as_ref().and_then(|sample| sample.info(self)));
        diagnostics
    }
    pub fn route_evidence(&self) -> khor_network::p2p::RouteEvidence {
        self.connection.route_evidence()
    }
    pub fn transport(&self) -> khor_network::p2p::TransportInfo {
        self.connection.transport()
    }
    pub async fn attach(&mut self, scope: Scope, write: bool, resume: bool) -> Result<Reply> {
        self.attach_inner(scope, write, resume, None, Instant::now() + REQUEST)
            .await
    }
    async fn attach_inner(
        &mut self,
        scope: Scope,
        write: bool,
        resume: bool,
        candidate_lease_ms: Option<u64>,
        deadline: Instant,
    ) -> Result<Reply> {
        scope.validate()?;
        #[cfg(feature = "peer-relay")]
        {
            self.read_candidate_lease_supported = false;
        }
        self.scope = None;
        self.grant = None;
        self.writable = false;
        self.write_view = false;
        *self.lease.lock().map_err(|_| "lease state poisoned")? = None;
        let reply = self
            .exchange(
                Request {
                    version: VERSION,
                    scope: scope.clone(),
                    grant: None,
                    action: Action::Attach { write, resume },
                    within_ms: 5000,
                    resume_epoch: None,
                    progress: false,
                    renew: None,
                    candidate_lease_ms,
                },
                deadline,
            )
            .await?;
        if reply.ok {
            let metadata = &reply.value["session"];
            if metadata["id"] != scope.session || metadata["generation"] != scope.generation {
                return error("terminal target mismatch");
            }
            self.grant = Some(reply.value["grant"].as_str().ok_or("missing grant")?.into());
            self.writable = reply.value["writable"].as_bool().unwrap_or(false) && write;
            self.write_view = self.writable;
            self.scope = Some(scope);
            self.recovery_version = reply.value["recovery_version"] == 1;
            #[cfg(feature = "peer-relay")]
            {
                self.read_candidate_lease_supported =
                    reply.value["read_candidate_lease_version"] == 1;
            }
            self.write_epoch = reply.value["write_epoch"].as_str().map(str::to_owned);
        }
        Ok(reply)
    }
    #[cfg(feature = "peer-relay")]
    pub(super) async fn attach_read_candidate(
        &mut self,
        scope: Scope,
        deadline: Instant,
        lease_until: Instant,
    ) -> Result<(Reply, Instant)> {
        let started = Instant::now();
        let requested = lease_until
            .saturating_duration_since(started)
            .as_millis()
            .min(u128::from(peer_relay::read_lease::MAX_MS)) as u64;
        if requested == 0 || started >= deadline {
            return error("read candidate lease expired before Attach");
        }
        let reply = self
            .attach_inner(scope, false, false, Some(requested), deadline)
            .await?;
        let ack = &reply.value["read_candidate_lease"];
        let remaining = ack["within_ms"]
            .as_u64()
            .ok_or("read candidate lease acknowledgement missing")?;
        if !reply.ok
            || reply.value["writable"] != false
            || self.write_view
            || self.write_epoch.is_some()
            || ack["version"] != 1
            || ack["readonly"] != true
            || remaining == 0
            || remaining > requested
            || !self.read_candidate_lease_supported
        {
            return error("read candidate lease acknowledgement invalid");
        }
        let until = lease_until.min(started + Duration::from_millis(remaining));
        if Instant::now() >= until || Instant::now() >= deadline {
            return error("read candidate lease acknowledgement expired");
        }
        Ok((reply, until))
    }
    /// Prepare once using the executor's current high-water mark. Fence
    /// locally before the only write attempt. The closure must never send.
    pub(super) async fn input_next(
        &mut self,
        bytes: Vec<u8>,
        fence: impl FnOnce(u64, &[u8]) -> Result<()>,
    ) -> Result<Reply> {
        self.input_next_within(bytes, Instant::now() + REQUEST, async move |id, data| {
            fence(id, data)
        })
        .await
    }
    /// One original deadline covers readiness, the asynchronous local observer
    /// and the only Input. The observer must never send or replay bytes.
    pub(super) async fn input_next_within(
        &mut self,
        bytes: Vec<u8>,
        deadline: Instant,
        fence: impl std::ops::AsyncFnOnce(u64, &[u8]) -> Result<()>,
    ) -> Result<Reply> {
        let deadline = deadline.min(Instant::now() + REQUEST);
        input_deadline(deadline).await?;
        let ready = self
            .act_observed(
                Action::WriteReady,
                deadline,
                true,
                None,
                ClientStep::PrepareInput,
            )
            .await?;
        ready.check_authority()?;
        let request = ready.value["next_request"]
            .as_u64()
            .filter(|n| ready.ok && self.writable && *n > 0)
            .ok_or("no input offer available")?;
        input_observer_within(deadline, request, &bytes, fence).await?;
        self.act_observed(
            Action::Input {
                request: request.to_string(),
                bytes,
            },
            deadline,
            true,
            None,
            ClientStep::InputAfterReady,
        )
        .await
    }
    pub async fn act(&mut self, action: Action) -> Result<Reply> {
        self.act_mode(action, false).await
    }
    /// Explicit foreground activity. Passive refresh and idle renewal use act.
    pub async fn act_foreground(&mut self, action: Action) -> Result<Reply> {
        self.act_mode(action, true).await
    }
    async fn act_mode(&mut self, action: Action, foreground: bool) -> Result<Reply> {
        self.act_before(action, foreground, Instant::now() + REQUEST)
            .await
    }
    /// A caller may only shorten the ordinary request budget, never extend it.
    pub async fn act_before(
        &mut self,
        action: Action,
        foreground: bool,
        deadline: Instant,
    ) -> Result<Reply> {
        let deadline = deadline.min(Instant::now() + REQUEST);
        if Instant::now() >= deadline {
            return error("terminal request expired");
        }
        tokio::time::timeout_at(
            deadline.into(),
            self.act_within(action, deadline, foreground),
        )
        .await?
    }
    async fn act_within(
        &mut self,
        action: Action,
        deadline: Instant,
        foreground: bool,
    ) -> Result<Reply> {
        self.act_observed(action, deadline, foreground, None, ClientStep::Normal)
            .await
    }
    async fn act_observed(
        &mut self,
        action: Action,
        deadline: Instant,
        foreground: bool,
        observer: Option<&khor_network::p2p::RecoveryObserver>,
        step: ClientStep,
    ) -> Result<Reply> {
        self.act_observed_mode(action, deadline, foreground, observer, step, true)
            .await
    }
    /// The outer Peer Relay fallback owns carrier replacement. Avoid an inner
    /// redial here so a failed active carrier is surfaced to that controller
    /// as `Unresponsive` instead of being converted into a lower-level dial
    /// error after retrying the stale route.
    #[cfg(feature = "peer-relay")]
    async fn act_observed_without_redial(
        &mut self,
        action: Action,
        deadline: Instant,
        foreground: bool,
        observer: Option<&khor_network::p2p::RecoveryObserver>,
        step: ClientStep,
    ) -> Result<Reply> {
        self.act_observed_mode(action, deadline, foreground, observer, step, false)
            .await
    }
    async fn act_observed_mode(
        &mut self,
        action: Action,
        deadline: Instant,
        foreground: bool,
        observer: Option<&khor_network::p2p::RecoveryObserver>,
        step: ClientStep,
        allow_redial: bool,
    ) -> Result<Reply> {
        if matches!(action, Action::Attach { .. }) {
            return error("use attach for a new view");
        }
        // Attach fixes the capability ceiling. A prior negative business
        // result is not a revocation; current ownership is checked below.
        if matches!(action, Action::Input { .. }) && !self.write_view {
            return error("view is not writable");
        }
        if matches!(action, Action::Receipt { .. }) && !self.write_view {
            return error("view is read-only");
        }
        let scope = self.scope.clone().ok_or("not attached")?;
        if matches!(action, Action::Input { .. }) && step != ClientStep::InputAfterReady {
            self.phase = "preflight";
            let ready = self
                .exchange_recovering_observed(
                    Request {
                        version: VERSION,
                        scope: scope.clone(),
                        grant: self.grant.clone(),
                        action: Action::WriteReady,
                        within_ms: 5000,
                        resume_epoch: None,
                        progress: false,
                        renew: self.renewal_request(2),
                        candidate_lease_ms: None,
                    },
                    deadline,
                    observer,
                    allow_redial,
                )
                .await?;
            self.writable = ready.ok && self.write_view && ready.value["writable"] == true;
            if !ready.ok {
                return Ok(ready);
            }
            if !self.writable {
                return error("write readiness did not confirm ownership");
            }
        }
        let renewal = if step == ClientStep::PrepareInput {
            self.renewal_request(2)
        } else if matches!(action, Action::Input { .. } | Action::Detach) {
            None
        } else {
            self.renewal_request(1)
        };
        let readiness = matches!(action, Action::WriteReady);
        let detach = matches!(action, Action::Detach);
        self.phase = if step == ClientStep::PrepareInput {
            "preflight"
        } else {
            "request"
        };
        let reply = self
            .exchange_recovering_observed(
                Request {
                    version: VERSION,
                    scope,
                    grant: self.grant.clone(),
                    action,
                    within_ms: 5000,
                    resume_epoch: None,
                    progress: false,
                    renew: renewal,
                    candidate_lease_ms: None,
                },
                deadline,
                observer,
                allow_redial,
            )
            .await?;
        if !reply.ok {
            self.writable = false;
        } else if readiness {
            self.writable = self.write_view && reply.value["writable"] == true;
        }
        if foreground && reply.ok && !detach {
            // Idle renewal and passive/background readers never opt in.
            self.connection.reprobe_after_activity(deadline.into());
        }
        if detach && reply.ok {
            self.scope = None;
            self.writable = false;
            self.write_view = false;
            self.grant = None;
            self.write_epoch = None;
            *self.lease.lock().map_err(|_| "lease state poisoned")? = None;
        }
        Ok(reply)
    }
    async fn exchange_recovering_observed(
        &mut self,
        request: Request,
        deadline: Instant,
        observer: Option<&khor_network::p2p::RecoveryObserver>,
        allow_redial: bool,
    ) -> Result<Reply> {
        let retry = match &request.action {
            Action::Read { cursor } => Some(Action::Read { cursor: *cursor }),
            Action::WriteReady => Some(Action::WriteReady),
            Action::Receipt { request } | Action::Input { request, .. } => Some(Action::Receipt {
                request: request.clone(),
            }),
            _ => None,
        };
        let scope = request.scope.clone();
        let result = self
            .exchange_observed(request, deadline, observer, !allow_redial)
            .await;
        let Err(failure) = &result else {
            return result;
        };
        if !allow_redial
            || observer.is_some()
            || !self.recovery_version
            || !failure.is::<Unresponsive>()
            || retry.is_none()
        {
            return result;
        }
        let binding = self.recovery_binding()?;
        self.host.authorize(binding.target).await?;
        self.phase = "redial";
        let next = self.connection.redial_until(deadline.into()).await?;
        self.host.authorize(next.remote_id()).await?;
        self.connection = next;
        #[cfg(feature = "peer-relay")]
        {
            self.read_candidate_lease_supported = false;
        }
        self.business_generation = self.business_generation.saturating_add(1);
        if let Ok(mut sample) = self.business_evidence.lock() {
            *sample = None;
        }
        let restored = self.restore_bound_view(&binding, deadline).await?;
        if !restored.ok {
            return Ok(restored);
        }
        self.phase = "safe_reconciliation";
        self.exchange(
            Request {
                renew: None,
                candidate_lease_ms: None,

                version: VERSION,
                scope,
                grant: Some(binding.grant),
                action: retry.ok_or("unsafe recovery action")?,
                within_ms: 5000,
                resume_epoch: None,
                progress: false,
            },
            deadline,
        )
        .await
    }
    pub(super) fn recovery_binding(&self) -> Result<RecoveryBinding> {
        if !self.recovery_version {
            return error("terminal recovery was not negotiated");
        }
        let scope = self.scope.clone().ok_or("recovery view missing")?;
        scope.validate()?;
        let grant = self.grant.clone().ok_or("recovery grant missing")?;
        if !local::valid_id(&grant)
            || (self.write_view && !self.write_epoch.as_deref().is_some_and(local::valid_id))
        {
            return error("invalid recovery grant or writer epoch");
        }
        Ok(RecoveryBinding {
            subject: self.host.id,
            target: self.connection.remote_id(),
            scope,
            grant,
            write_view: self.write_view,
            writable: self.writable,
            write_epoch: self.write_epoch.clone(),
        })
    }

    // Uses the original writer epoch, never the manual resume entry point.
    // The candidate retains its own Host and carrier admission, so each
    // exchange still rechecks all current pairing and forwarding permissions.
    pub(super) async fn restore_bound_view(
        &mut self,
        binding: &RecoveryBinding,
        deadline: Instant,
    ) -> Result<Reply> {
        if self.host.id != binding.subject || self.connection.remote_id() != binding.target {
            return error("recovery authenticated subject or target changed");
        }
        self.writable = false;
        #[cfg(feature = "peer-relay")]
        {
            self.read_candidate_lease_supported = false;
        }
        self.phase = "restore";
        // A retired carrier can need a short window to unregister its writer.
        // Keep that handoff retry bounded independently of the outer request
        // deadline so malformed or stale bindings fail promptly.
        let retry_until = deadline.min(Instant::now() + Duration::from_millis(250));
        loop {
            let reply = self
                .exchange(
                    Request {
                        version: VERSION,
                        scope: binding.scope.clone(),
                        grant: Some(binding.grant.clone()),
                        action: Action::Attach {
                            write: binding.write_view,
                            resume: binding.write_view,
                        },
                        within_ms: 5000,
                        resume_epoch: binding.write_epoch.clone(),
                        progress: false,
                        renew: None,
                        candidate_lease_ms: None,
                    },
                    deadline,
                )
                .await?;
            if reply.ok {
                let epoch = binding.check_reply(&reply)?;
                self.scope = Some(binding.scope.clone());
                self.grant = Some(binding.grant.clone());
                self.write_view = binding.write_view;
                self.writable = binding.writable && binding.write_view;
                self.recovery_version = true;
                #[cfg(feature = "peer-relay")]
                {
                    self.read_candidate_lease_supported =
                        reply.value["read_candidate_lease_version"] == 1;
                }
                self.write_epoch = epoch;
                return Ok(reply);
            }
            if reply.check_authority().is_err()
                || !binding.write_view
                || Instant::now() >= retry_until
            {
                return Ok(reply);
            }
            // The retired carrier may still be unregistering its writer on
            // the target. Attach/resume is idempotent and carries no user
            // input, so retry within the original request budget rather than
            // turning this short cleanup window into a failed recovery.
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn exchange(&self, request: Request, deadline: Instant) -> Result<Reply> {
        self.exchange_observed(request, deadline, None, false).await
    }
    async fn exchange_observed(
        &self,
        request: Request,
        deadline: Instant,
        observer: Option<&khor_network::p2p::RecoveryObserver>,
        handoff_on_stall: bool,
    ) -> Result<Reply> {
        self.exchange_observed_with_ack(request, deadline, observer, handoff_on_stall, None)
            .await
    }
    async fn exchange_observed_with_ack(
        &self,
        mut request: Request,
        deadline: Instant,
        observer: Option<&khor_network::p2p::RecoveryObserver>,
        handoff_on_stall: bool,
        request_ack: Option<&super::RequestAck>,
    ) -> Result<Reply> {
        let started = business_evidence::start();
        // Dropped/cancelled futures cannot leave the previous reply looking
        // like evidence for the in-flight operation.
        if let Ok(mut sample) = self.business_evidence.lock() {
            *sample = None;
        }
        let operation = business_evidence::operation(&request.action);
        let sample_scope = request.scope.clone();
        let sample_grant = request.grant.clone();
        let sample_epoch = self.write_epoch.clone();
        let result: Result<Reply> = match tokio::time::timeout_at(deadline.into(), async {
            self.connection.check_policy()?;
            let peer = self.connection.remote_id();
            local::qa_input_trace!(trace_operation(&request.action), ClientAuthorizeBegin);
            self.host
                .authorize_observed(peer, trace_operation(&request.action))
                .await?;
            local::qa_input_trace!(trace_operation(&request.action), ClientAuthorizeEnd);
            if let Ok(mut lease) = self.lease.lock()
                && let Some(lease) = lease.as_mut()
            {
                lease.remaining = lease.remaining.saturating_sub(1);
            }
            request.within_ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(5000) as u64;
            if request.within_ms == 0 {
                return error("terminal request expired");
            }
            request.progress = self.connection.automatic_recovery()
                && self.recovery_version
                && !matches!(request.action, Action::Attach { .. } | Action::Detach);
            let bytes = serde_json::to_vec(&request)?;
            if bytes.len() > FRAME {
                return error("terminal request too large");
            }
            let monitor = self.recovery_version
                && !matches!(request.action, Action::Attach { .. } | Action::Detach);
            local::qa_input_trace!(trace_operation(&request.action), ClientSend);
            let bytes = match self
                .connection
                .exchange_until_observed(
                    &bytes,
                    REPLY,
                    deadline.into(),
                    monitor,
                    request.progress,
                    || {
                        local::qa_input_trace_future!(
                            trace_operation(&request.action),
                            ClientAuthorizeBegin,
                            ClientAuthorizeEnd,
                            async {
                                local::qa_input_trace!(
                                    trace_operation(&request.action),
                                    ClientReauthorizeBegin
                                );
                                let result = self
                                    .host
                                    .authorize_observed(peer, trace_operation(&request.action))
                                    .await;
                                local::qa_input_trace!(
                                    trace_operation(&request.action),
                                    ClientReauthorizeEnd
                                );
                                result
                            }
                        )
                    },
                    observer,
                    handoff_on_stall,
                    request_ack,
                )
                .await?
            {
                khor_network::p2p::Exchange::Reply(bytes) => bytes,
                khor_network::p2p::Exchange::Unresponsive => {
                    return Err(Box::new(Unresponsive) as _);
                }
            };
            local::qa_input_trace!(trace_operation(&request.action), ClientReply);
            let mut reply: Reply = serde_json::from_slice(&bytes)?;
            if reply.version != VERSION
                || reply.node != peer.to_string()
                || reply.subject != self.host.id.to_string()
            {
                return error("terminal response identity mismatch");
            }
            let mut lease = self.lease.lock().map_err(|_| "lease state poisoned")?;
            if let Some(info) = reply.value.as_object_mut().and_then(|v| v.remove("_lease")) {
                *lease = Some(lease::Client::from_info(
                    serde_json::from_value(info)?,
                    started.elapsed(),
                )?);
            } else if let Some(lease) = lease.as_mut() {
                lease.last_activity = Instant::now();
                if reply.ok {
                    lease.heartbeat = true;
                }
            }
            Ok(reply)
        })
        .await
        {
            Ok(result) => result,
            Err(error) => Err(error.into()),
        };
        if let Ok(mut sample) = self.business_evidence.lock() {
            *sample = match (&result, operation) {
                (Ok(reply), Some(operation)) if reply.ok => {
                    self.business_completed
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    Some(business_evidence::Sample {
                        scope: sample_scope,
                        grant: sample_grant,
                        epoch: sample_epoch,
                        connection: self.connection.stable_id(),
                        generation: self.business_generation,
                        operation,
                        started,
                        completed: Instant::now(),
                    })
                }
                _ => None,
            };
        }
        result
    }
    pub fn close(&self) {
        self.connection
            .close(0u32.into(), b"view disconnected; PTY retained");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    mod metadata_expiry {
        include!("terminal/metadata_expiry_tests.rs");
    }
    mod readonly_resume {
        include!("terminal/readonly_resume_tests.rs");
    }
    mod attached_read_regression {
        include!("terminal/attached_read_regression.rs");
    }
    mod read_lock_regression {
        include!("terminal/read_lock_regression.rs");
    }
    use tokio::sync::oneshot;

    #[cfg(feature = "peer-relay")]
    #[test]
    fn candidate_connection_cannot_convert_an_existing_writer_carrier() {
        assert!(!candidate_connection_allowed([7, 8].into_iter(), 7));
        assert!(candidate_connection_allowed([7, 8].into_iter(), 9));
    }
    #[test]
    fn read_candidate_attach_negotiation_decoder_accepts_explicit_lifetime() {
        let request = json!({"version":VERSION,"scope":{"session":"s","generation":"g","attachment":"v"},
            "grant":null,"op":"attach","action":{"op":"attach","write":false},"within_ms":500,
            "candidate_lease_ms":1000});
        let mut request = request;
        request.as_object_mut().unwrap().remove("op");
        assert!(serde_json::from_value::<Request>(request).is_ok());
    }
    #[test]
    fn ordinary_request_serialization_has_no_new_lease_field() {
        let original = json!({"version":VERSION,"scope":{"session":"s","generation":"g","attachment":"v"},
            "grant":null,"action":{"op":"attach","write":false},"within_ms":500});
        let request: Request = serde_json::from_value(original).unwrap();
        let encoded = serde_json::to_value(request).unwrap();
        assert!(encoded.get("candidate_lease_ms").is_none());
    }
    #[test]
    fn unchanged_reply_decoder_ignores_nested_candidate_capability() {
        // Reply and its Value payload decoder are unchanged from the old CLI.
        // Full old-binary Attach/Read/Input interop is a separate real fixture.
        let reply = json!({"version":VERSION,"node":"old-target","subject":"old-source","ok":true,
            "value":{"session":{"id":"s","generation":"g"},"grant":"t","writable":false,
                "recovery_version":1,"write_epoch":null,"read_candidate_lease_version":1}});
        let reply: Reply = serde_json::from_value(reply).unwrap();
        assert!(reply.ok);
        assert_eq!(reply.value["session"]["generation"], "g");
        assert_eq!(reply.value["read_candidate_lease_version"], 1);
    }
    #[test]
    fn final_terminal_gateway_owner_releases_an_inherited_description() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("remote-terminal.lock");
        let owner = Arc::new(Gateway {
            runtime: root.path().to_owned(),
            _owner: local::lock(&path).unwrap(),
            active: Mutex::new(Registry::default()),
        });
        let inherited = owner._owner.try_clone().unwrap();
        let retained = owner.clone();
        assert!(local::lock(&path).is_err());
        drop(owner);
        assert!(local::lock(&path).is_err());
        drop(retained);
        let successor = local::lock(&path).unwrap();
        drop(inherited);
        assert!(local::lock(&path).is_err());
        drop(successor);
        assert!(local::lock(&path).is_ok());
    }

    #[cfg(feature = "ssh-carrier")]
    mod ssh_carrier_tests {
        include!("ssh_carrier/terminal_tests.rs");
    }

    struct Lab {
        _directory: tempfile::TempDir,
        runtime: PathBuf,
        owner: PeerHost,
        caller: PeerHost,
        server: Arc<DirectEndpoint>,
        endpoint: DirectEndpoint,
        stop: oneshot::Sender<()>,
        task: tokio::task::JoinHandle<Result<()>>,
    }
    fn scope(id: &str) -> Scope {
        Scope {
            session: id.into(),
            generation: format!("generation-{id}"),
            attachment: format!("view-{id}"),
        }
    }
    impl Lab {
        async fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let runtime = directory.path().join("runtime");
            local::private_dir(&runtime).unwrap();
            local::private_dir(&runtime.join("sessions")).unwrap();
            let owner = PeerHost::initialize(&directory.path().join("owner")).unwrap();
            let caller = PeerHost::initialize(&directory.path().join("caller")).unwrap();
            owner.set_pair(caller.id, true).unwrap();
            caller.set_pair(owner.id, true).unwrap();
            for id in ["alpha", "beta", "gamma"] {
                let path = runtime.join("sessions").join(id);
                local::private_dir(&path).unwrap();
                local::save(
                    &path.join("session.json"),
                    &local::Session {
                        id: id.into(),
                        generation: scope(id).generation,
                        host_pid: 1,
                        shell_pid: 2,
                        endpoint: local::Endpoint {
                            version: 1,
                            port: 0,
                            cookie: "unused-fixture".into(),
                            generation: scope(id).generation,
                            pid: 1,
                        },
                    },
                )
                .unwrap();
                owner.grant_terminal(&runtime, caller.id, id, true).unwrap();
            }
            let owner = owner.with_terminal(&runtime).unwrap();
            let server = Arc::new(owner.bind("127.0.0.1:0".parse().unwrap()).await.unwrap());
            let serving = server.clone();
            let serving_host = owner.clone();
            let (stop, receive) = oneshot::channel();
            let task = tokio::spawn(async move {
                serving_host
                    .serve(&serving, async {
                        let _ = receive.await;
                    })
                    .await
            });
            let endpoint = caller.bind("127.0.0.1:0".parse().unwrap()).await.unwrap();
            Self {
                _directory: directory,
                runtime,
                owner,
                caller,
                server,
                endpoint,
                stop,
                task,
            }
        }
        async fn client(&self) -> TerminalClient {
            self.caller
                .terminal_connect(&self.endpoint, self.owner.id, self.server.addresses()[0])
                .await
                .unwrap()
        }
        fn writer(&self, id: &str) -> usize {
            self.owner
                .terminal
                .as_ref()
                .unwrap()
                .active
                .lock()
                .unwrap()
                .writers[id]
                .connection
        }
        async fn connections(&self, expected: usize) {
            tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    if self
                        .owner
                        .terminal
                        .as_ref()
                        .unwrap()
                        .active
                        .lock()
                        .unwrap()
                        .connections
                        .len()
                        == expected
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .expect("terminal tasks or connection slots were retained");
        }
        async fn finish(self) {
            self.endpoint.close().await;
            self.stop.send(()).unwrap();
            self.task.await.unwrap().unwrap();
        }
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn source_pair_revocation_denies_terminal_read_before_any_stream_send() {
        let lab = Lab::new().await;
        let mut client = lab.client().await;
        assert!(
            client
                .attach(scope("alpha"), false, false)
                .await
                .unwrap()
                .ok
        );
        let sent = || {
            client
                .connection
                .paths()
                .iter()
                .map(|path| path.stats().frame_tx.stream)
                .sum::<u64>()
        };
        let before = sent();
        let original = client.connection.stable_id();
        lab.caller.set_pair(lab.owner.id, false).unwrap();
        let denied = client.act(Action::Read { cursor: 0 }).await;
        assert!(denied.is_err(), "revoked source pairing admitted a Read");
        assert_eq!(client.connection.stable_id(), original);
        assert_eq!(
            client
                .connection
                .paths()
                .iter()
                .map(|path| path.stats().frame_tx.stream)
                .sum::<u64>(),
            before,
            "revoked source pairing sent a request STREAM"
        );
        assert!(client.diagnostics().business_reply.is_none());
        client.close();
        lab.finish().await;
    }

    async fn raw(client: &TerminalClient, scope: Scope, grant: String, action: Action) -> Reply {
        client
            .exchange(
                Request {
                    resume_epoch: None,
                    progress: false,

                    version: VERSION,
                    scope,
                    grant: Some(grant),
                    action,
                    within_ms: 5000,
                    renew: None,
                    candidate_lease_ms: None,
                },
                Instant::now() + REQUEST,
            )
            .await
            .unwrap()
    }
    async fn renew_as(client: &TerminalClient, target: Scope, grant: String, write: bool) -> Reply {
        client
            .exchange(
                Request {
                    resume_epoch: None,
                    progress: false,

                    version: VERSION,
                    scope: target,
                    grant: Some(grant),
                    action: Action::KeepAlive,
                    within_ms: 5000,
                    renew: Some(write),
                    candidate_lease_ms: None,
                },
                Instant::now() + REQUEST,
            )
            .await
            .unwrap()
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn business_reply_evidence_is_measured_scoped_and_never_an_ack_or_path_sample() {
        let lab = Lab::new().await;
        // Actual authenticated QUIC/Host/terminal authorization; only the final
        // private Node is a typed two-Read backend, using the existing lab seam.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let node = local::Endpoint {
            version: 1,
            port: listener.local_addr().unwrap().port(),
            cookie: local::token().unwrap(),
            generation: "business-node".into(),
            pid: 1,
        };
        local::save(&lab.runtime.join("node.json"), &node).unwrap();
        let backend = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().unwrap();
                let request: local::Request = local::receive(&mut socket).unwrap();
                local::authorize(&request, &node).unwrap();
                assert!(
                    matches!(request.op, local::Op::Read { session, .. } if session == "alpha")
                );
                std::thread::sleep(Duration::from_millis(120));
                local::send(
                    &mut socket,
                    &local::Reply::yes(local::Output {
                        start: 0,
                        next: 1,
                        bytes: vec![65],
                        gap: false,
                        exited: false,
                        input_ready: None,
                    }),
                )
                .unwrap();
            }
        });
        let mut client = lab.client().await;
        assert!(
            client
                .attach(scope("alpha"), false, false)
                .await
                .unwrap()
                .ok
        );
        assert!(client.diagnostics().business_reply.is_none());
        let mut previous_completion = None;
        for sequence in 1..=2 {
            assert!(client.act(Action::Read { cursor: 0 }).await.unwrap().ok);
            let first = client.diagnostics().business_reply.unwrap();
            assert_eq!(first.operation, "read");
            assert_eq!(first.completed_sample, sequence);
            assert!(first.completed_us.saturating_sub(first.request_started_us) >= 120_000);
            // A reply finishing after a marker is insufficient when its request
            // started earlier. The exported issue time preserves this negative.
            let marker_during_request = first.request_started_us + 1;
            assert!(first.completed_us > marker_during_request);
            assert!(first.request_started_us < marker_during_request);
            if let Some(observation) = previous_completion {
                assert!(first.request_started_us >= observation);
            }
            previous_completion = Some(first.observed_at_us);
            let repeated = client.diagnostics().business_reply.unwrap();
            assert_eq!(first.completed_sample, repeated.completed_sample);
            assert_eq!(first.completed_us, repeated.completed_us);
            let exported = serde_json::to_value(&repeated).unwrap();
            for forbidden in [
                "rtt", "ack", "path", "grant", "subject", "session", "cookie",
            ] {
                assert!(!exported.as_object().unwrap().contains_key(forbidden));
            }
        }
        backend.join().unwrap();
        let saved_scope = client.scope.clone();
        client.scope = Some(scope("beta"));
        assert!(client.diagnostics().business_reply.is_none());
        client.scope = saved_scope;
        lab.owner.set_pair(lab.caller.id, false).unwrap();
        let denied = client.act(Action::Read { cursor: 0 }).await;
        assert!(!matches!(denied, Ok(ref reply) if reply.ok));
        assert!(client.diagnostics().business_reply.is_none());
        client.close();
        assert!(client.diagnostics().business_reply.is_none());
        lab.finish().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn renewal_is_bound_to_an_existing_current_view_and_never_steals_a_writer() {
        let lab = Lab::new().await;
        let mut writer = lab.client().await;
        let attached = writer.attach(scope("alpha"), true, false).await.unwrap();
        assert!(attached.ok);
        let grant = attached.value["grant"].as_str().unwrap().to_string();
        let owner = lab.writer("alpha");
        let unopened = lab.client().await;
        assert!(
            !renew_as(&unopened, scope("alpha"), grant.clone(), true)
                .await
                .ok
        );
        let mut reader = lab.client().await;
        assert!(
            reader
                .attach(scope("alpha"), false, false)
                .await
                .unwrap()
                .ok
        );
        {
            let mut registry = lab.owner.terminal.as_ref().unwrap().active.lock().unwrap();
            let reader_connection = registry
                .connections
                .iter()
                .find(|(_, c)| {
                    c.views
                        .contains_key(&View::new(&scope("alpha"), &grant, lab.caller.id, false))
                })
                .map(|(id, _)| *id)
                .unwrap();
            registry
                .connections
                .get_mut(&reader_connection)
                .unwrap()
                .views
                .get_mut(&View::new(&scope("alpha"), &grant, lab.caller.id, false))
                .unwrap()
                .until = Instant::now() + Duration::from_secs(10);
        }
        let before_writer = lab
            .owner
            .terminal
            .as_ref()
            .unwrap()
            .active
            .lock()
            .unwrap()
            .connections[&owner]
            .views[&View::new(&scope("alpha"), &grant, lab.caller.id, true)];
        assert!(
            renew_as(&reader, scope("alpha"), grant.clone(), true)
                .await
                .ok
        );
        assert_eq!(
            lab.owner
                .terminal
                .as_ref()
                .unwrap()
                .active
                .lock()
                .unwrap()
                .connections[&owner]
                .views[&View::new(&scope("alpha"), &grant, lab.caller.id, true)],
            before_writer,
            "read renewal extended another connection's writer"
        );
        assert!(
            reader
                .act(Action::Input {
                    request: "1".into(),
                    bytes: vec![65]
                })
                .await
                .is_err(),
            "readonly ceiling was raised by renewal"
        );
        assert!(reader.keep_alive().await.unwrap());
        assert_eq!(lab.writer("alpha"), owner);
        let before = writer.lease.lock().unwrap().as_ref().unwrap().deadline;
        lab.owner.revoke_terminal(lab.caller.id, "alpha").unwrap();
        assert!(!writer.keep_alive().await.unwrap());
        assert_eq!(
            writer.lease.lock().unwrap().as_ref().unwrap().deadline,
            before
        );
        assert!(
            writer.keep_alive_at().is_none(),
            "denied background renewal kept running"
        );
        lab.owner
            .grant_terminal(&lab.runtime, lab.caller.id, "alpha", true)
            .unwrap();
        assert!(
            !writer.keep_alive().await.unwrap(),
            "old grant followed a new grant implicitly"
        );
        writer.close();
        reader.close();
        unopened.close();
        lab.connections(0).await;
        lab.finish().await;
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn one_view_renewal_does_not_keep_another_expired_writer_or_erase_its_replacement() {
        let lab = Lab::new().await;
        let mut connection = lab.client().await;
        let attached = connection
            .attach(scope("alpha"), true, false)
            .await
            .unwrap();
        assert!(attached.ok);
        let grant = attached.value["grant"].as_str().unwrap().to_string();
        let server_connection = lab.writer("alpha");
        assert!(
            connection
                .attach(scope("beta"), false, false)
                .await
                .unwrap()
                .ok
        );
        {
            let mut registry = lab.owner.terminal.as_ref().unwrap().active.lock().unwrap();
            let old = View::new(&scope("alpha"), &grant, lab.caller.id, true);
            registry
                .connections
                .get_mut(&server_connection)
                .unwrap()
                .views
                .get_mut(&old)
                .unwrap()
                .until = Instant::now() - Duration::from_secs(1);
        }
        assert!(connection.keep_alive().await.unwrap());
        assert!(
            !lab.owner
                .terminal
                .as_ref()
                .unwrap()
                .active
                .lock()
                .unwrap()
                .writers
                .contains_key("alpha")
        );
        assert!(
            !renew_as(&connection, scope("alpha"), grant, true).await.ok,
            "expired writer was resurrected"
        );
        let mut replacement = lab.client().await;
        assert!(
            replacement
                .attach(scope("alpha"), true, false)
                .await
                .unwrap()
                .ok
        );
        let current = lab.writer("alpha");
        assert!(connection.keep_alive().await.unwrap());
        assert_eq!(lab.writer("alpha"), current);
        assert!(replacement.keep_alive().await.unwrap());
        replacement.close();
        connection.close();
        lab.connections(0).await;
        lab.finish().await;
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn session_lock_contention_waits_only_for_the_lock_and_releases_io_capacity() {
        let lab = Lab::new().await;
        let held = lab.owner.store.session_lock("alpha").unwrap();
        let live = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let mut jobs = vec![];
        for _ in 0..4 {
            let owner = lab.owner.clone();
            let peer = lab.caller.id;
            let live = live.clone();
            jobs.push(tokio::spawn(async move {
                let file = owner
                    .terminal_lock(peer, &scope("alpha"), Instant::now() + REQUEST, &live)
                    .await?;
                drop(file);
                Result::Ok(())
            }));
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(
            jobs.iter().all(|j| !j.is_finished()),
            "lock contention was reported as business denial"
        );
        let all_io = tokio::time::timeout(
            Duration::from_millis(200),
            lab.owner.io.clone().acquire_many_owned(4),
        )
        .await
        .expect("lock wait occupied the IO pool")
        .unwrap();
        drop(all_io);
        drop(held);
        for job in jobs {
            job.await.unwrap().unwrap();
        }
        let held = lab.owner.store.session_lock("alpha").unwrap();
        let started = Instant::now();
        assert!(
            lab.owner
                .terminal_lock(
                    lab.caller.id,
                    &scope("alpha"),
                    started + Duration::from_millis(100),
                    &live
                )
                .await
                .is_err()
        );
        assert!(started.elapsed() < Duration::from_millis(500));
        let owner = lab.owner.clone();
        let peer = lab.caller.id;
        let waiting_live = live.clone();
        let cancelled = tokio::spawn(async move {
            owner
                .terminal_lock(
                    peer,
                    &scope("alpha"),
                    Instant::now() + REQUEST,
                    &waiting_live,
                )
                .await
        });
        tokio::time::sleep(Duration::from_millis(40)).await;
        live.store(false, std::sync::atomic::Ordering::Release);
        assert!(
            tokio::time::timeout(Duration::from_millis(500), cancelled)
                .await
                .unwrap()
                .unwrap()
                .is_err()
        );
        drop(held);
        lab.finish().await;
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn multiplexed_writer_detach_reply_arrives_before_reclamation_and_other_readers_survive()
    {
        let lab = Lab::new().await;
        let mut reader = lab.client().await;
        let mut read_scope = scope("alpha");
        read_scope.attachment = "independent-reader".into();
        assert!(
            reader
                .attach(read_scope.clone(), false, false)
                .await
                .unwrap()
                .ok
        );
        let mut gamma = lab.client().await;
        assert!(gamma.attach(scope("gamma"), true, false).await.unwrap().ok);
        let gamma_id = lab.writer("gamma");
        for _ in 0..8 {
            let mut old = lab.client().await;
            let attached = old.attach(scope("alpha"), true, true).await.unwrap();
            assert!(attached.ok);
            let old_grant = attached.value["grant"].as_str().unwrap().to_string();
            let old_id = lab.writer("alpha");
            assert!(old.attach(scope("beta"), true, false).await.unwrap().ok);
            let mut replacement = lab.client().await;
            assert!(
                replacement
                    .attach(scope("alpha"), true, true)
                    .await
                    .unwrap()
                    .ok
            );
            let current = lab.writer("alpha");
            assert_ne!(old_id, current);
            assert!(
                old.connection.close_reason().is_none(),
                "another writable session was closed"
            );
            assert!(
                !raw(&old, scope("alpha"), old_grant, Action::Detach)
                    .await
                    .ok,
                "late old detach took the new writer"
            );
            assert!(
                old.act(Action::Detach).await.unwrap().ok,
                "normal beta detach reply was lost"
            );
            tokio::time::timeout(Duration::from_secs(2), old.connection.closed())
                .await
                .expect("empty superseded connection stayed open");
            assert_eq!(
                lab.writer("alpha"),
                current,
                "old cleanup erased the replacement"
            );
            assert!(
                replacement
                    .attach(scope("alpha"), true, false)
                    .await
                    .unwrap()
                    .ok
            );
            assert!(
                reader
                    .attach(read_scope.clone(), false, false)
                    .await
                    .unwrap()
                    .ok
            );
            assert!(gamma.attach(scope("gamma"), true, false).await.unwrap().ok);
            assert_eq!(lab.writer("gamma"), gamma_id);
            replacement.close();
            lab.connections(2).await;
        }
        reader.close();
        gamma.close();
        lab.connections(0).await;
        lab.finish().await;
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_in_flight_other_session_read_survives_writer_resume_on_the_same_connection() {
        let lab = Lab::new().await;
        // This typed private Node fixture blocks a valid beta Read. The separate
        // process regression exercises real PTYs; here the barrier fixes the race.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let node = local::Endpoint {
            version: 1,
            port: listener.local_addr().unwrap().port(),
            cookie: local::token().unwrap(),
            generation: "fixture-node".into(),
            pid: 1,
        };
        local::save(&lab.runtime.join("node.json"), &node).unwrap();
        let (started, ready) = oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let node_thread = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let request: local::Request = local::receive(&mut socket).unwrap();
            local::authorize(&request, &node).unwrap();
            assert!(matches!(request.op,local::Op::Read{session,..} if session=="beta"));
            started.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(2)).unwrap();
            local::send(
                &mut socket,
                &local::Reply::yes(local::Output {
                    start: 0,
                    next: 5,
                    gap: false,
                    bytes: b"beta!".to_vec(),
                    exited: false,
                    input_ready: None,
                }),
            )
            .unwrap();
        });
        let mut old = lab.client().await;
        assert!(old.attach(scope("alpha"), true, false).await.unwrap().ok);
        let record: PairRecord = lab.owner.store.read_record().unwrap().unwrap();
        let grant = record
            .terminals
            .iter()
            .find(|g| g.session == "beta")
            .unwrap()
            .id
            .clone();
        let pending = tokio::spawn(async move {
            let reply = raw(&old, scope("beta"), grant, Action::Read { cursor: 0 }).await;
            (old, reply)
        });
        ready.await.unwrap();
        let mut replacement = lab.client().await;
        assert!(
            replacement
                .attach(scope("alpha"), true, true)
                .await
                .unwrap()
                .ok
        );
        release.send(()).unwrap();
        let (mut old, reply) = pending.await.unwrap();
        node_thread.join().unwrap();
        assert!(reply.ok);
        assert_eq!(reply.value["bytes"], json!(b"beta!"));
        assert!(old.connection.close_reason().is_none());
        assert!(
            old.attach(scope("beta"), false, false).await.unwrap().ok,
            "in-flight reader was not retained"
        );
        old.close();
        lab.connections(1).await;
        assert!(
            replacement
                .attach(scope("alpha"), true, false)
                .await
                .unwrap()
                .ok
        );
        replacement.close();
        lab.connections(0).await;
        lab.finish().await;
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_resume_and_failed_authorization_only_retire_exact_committed_writers() {
        let lab = Lab::new().await;
        let mut original = lab.client().await;
        assert!(
            original
                .attach(scope("alpha"), true, false)
                .await
                .unwrap()
                .ok
        );
        let before = lab.writer("alpha");
        assert!(
            original
                .attach(scope("alpha"), true, true)
                .await
                .unwrap()
                .ok,
            "same connection closed itself"
        );
        assert_eq!(before, lab.writer("alpha"));
        let mut denied = lab.client().await;
        let mut wrong = scope("alpha");
        wrong.attachment = "other-attachment".into();
        assert!(!denied.attach(wrong, true, true).await.unwrap().ok);
        let mut wrong = scope("alpha");
        wrong.generation = "wrong-generation".into();
        assert!(!denied.attach(wrong, true, true).await.unwrap().ok);
        assert_eq!(before, lab.writer("alpha"));
        assert!(original.connection.close_reason().is_none());
        denied.close();
        let other = PeerHost::initialize(&lab._directory.path().join("readonly-peer")).unwrap();
        other.set_pair(lab.owner.id, true).unwrap();
        lab.owner.set_pair(other.id, true).unwrap();
        lab.owner
            .grant_terminal(&lab.runtime, other.id, "alpha", false)
            .unwrap();
        let other_endpoint = other.bind("127.0.0.1:0".parse().unwrap()).await.unwrap();
        let mut unauthorized = other
            .terminal_connect(&other_endpoint, lab.owner.id, lab.server.addresses()[0])
            .await
            .unwrap();
        assert!(
            !unauthorized
                .attach(scope("alpha"), true, true)
                .await
                .unwrap()
                .ok
        );
        assert_eq!(before, lab.writer("alpha"));
        unauthorized.close();
        other_endpoint.close().await;
        original.close();
        lab.connections(0).await;
        for _ in 0..8 {
            let mut original = lab.client().await;
            assert!(
                original
                    .attach(scope("alpha"), true, false)
                    .await
                    .unwrap()
                    .ok
            );
            let mut jobs = vec![];
            for _ in 0..4 {
                let mut client = lab.client().await;
                jobs.push(tokio::spawn(async move {
                    let result = client.attach(scope("alpha"), true, true).await;
                    (client, result)
                }));
            }
            let mut candidates = vec![];
            for job in jobs {
                let (client, result) = job.await.unwrap();
                if result.is_ok_and(|reply| reply.ok) {
                    candidates.push(client);
                } else {
                    client.close();
                }
            }
            assert!(!candidates.is_empty(), "no resume committed");
            // Transport close notifications can lag the commits. Wait for real
            // server cleanup, then probe without resume instead of guessing a
            // winner from completion order or a momentary close_reason.
            lab.connections(1).await;
            // Numeric identities and error categories only: replies and close
            // reasons can contain peer-provided text and must not be logged.
            let state = || {
                let active = lab.owner.terminal.as_ref().unwrap().active.lock().unwrap();
                (
                    active.writers.get("alpha").map(|writer| writer.connection),
                    active.connections.keys().copied().collect::<Vec<_>>(),
                )
            };
            let settled = state();
            let mut diagnostics = Vec::new();
            let mut winner = None;
            for (candidate, mut client) in candidates.into_iter().enumerate() {
                let before = state();
                let closed_before = client
                    .connection
                    .close_reason()
                    .map(|e| std::mem::discriminant(&e));
                let result = client.attach(scope("alpha"), true, false).await;
                let accepted = result.as_ref().is_ok_and(|r| r.ok);
                let error_category = result.as_ref().err().map(|error| {
                    if let Some(io) = error.downcast_ref::<std::io::Error>() {
                        format!("io:{:?}", io.kind())
                    } else if let Some(lock) = error.downcast_ref::<std::fs::TryLockError>() {
                        format!("lock:{lock:?}")
                    } else {
                        "other".to_owned()
                    }
                });
                let closed_after = client
                    .connection
                    .close_reason()
                    .map(|e| std::mem::discriminant(&e));
                diagnostics.push((
                    candidate,
                    before,
                    state(),
                    accepted,
                    error_category,
                    closed_before,
                    closed_after,
                ));
                if accepted {
                    assert!(winner.is_none(), "two connections retained write ownership");
                    winner = Some(client);
                } else {
                    client.close();
                }
            }
            let winner = winner.unwrap_or_else(|| panic!(
                "final committed writer disappeared; settled={settled:?}; probes={diagnostics:?}; final={:?}", state()
            ));
            tokio::time::timeout(Duration::from_secs(2), original.connection.closed())
                .await
                .unwrap();
            winner.close();
            lab.connections(0).await;
        }
        let mut winner = lab.client().await;
        assert!(winner.attach(scope("alpha"), true, false).await.unwrap().ok);
        lab.owner.revoke_terminal(lab.caller.id, "alpha").unwrap();
        assert!(
            !winner.attach(scope("alpha"), true, true).await.unwrap().ok,
            "revocation was restored by resume"
        );
        winner.close();
        lab.connections(0).await;
        lab.finish().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bound_restore_keeps_scope_and_cannot_revive_a_superseded_writer() {
        let lab = Lab::new().await;
        let mut first = lab.client().await;
        assert!(
            first.recovery_binding().is_err(),
            "unattached view acquired recovery"
        );
        assert!(first.attach(scope("alpha"), true, false).await.unwrap().ok);
        let binding = first.recovery_binding().unwrap();
        use std::os::unix::fs::MetadataExt;
        let path = lab._directory.path().join("owner/peers.json");
        // Keep this inode alive through the handoff so a replacement cannot
        // accidentally reuse its number.
        let pinned = File::open(&path).unwrap();
        let before = pinned.metadata().unwrap();
        let mut candidate = lab.client().await;
        assert!(
            candidate
                .restore_bound_view(&binding, Instant::now() + REQUEST)
                .await
                .unwrap()
                .ok
        );
        let after = std::fs::metadata(&path).unwrap();
        assert_eq!(
            (after.dev(), after.ino()),
            (before.dev(), before.ino()),
            "same bound writer republished an unchanged pairing record"
        );
        drop(pinned);
        assert!(candidate.write_view && candidate.writable);
        assert_eq!(candidate.grant.as_ref(), Some(&binding.grant));
        assert_ne!(candidate.write_epoch, binding.write_epoch);
        let writer = lab.writer("alpha");
        let mut late = lab.client().await;
        assert!(
            !late
                .restore_bound_view(&binding, Instant::now() + REQUEST)
                .await
                .unwrap()
                .ok
        );
        assert_eq!(lab.writer("alpha"), writer);
        let next_binding = candidate.recovery_binding().unwrap();
        let mut explicit = lab.client().await;
        assert!(
            explicit
                .attach(scope("alpha"), true, true)
                .await
                .unwrap()
                .ok
        );
        let writer = lab.writer("alpha");
        assert!(
            !late
                .restore_bound_view(&next_binding, Instant::now() + REQUEST)
                .await
                .unwrap()
                .ok
        );
        assert_eq!(lab.writer("alpha"), writer);
        lab.owner.revoke_terminal(lab.caller.id, "alpha").unwrap();
        lab.owner
            .grant_terminal(&lab.runtime, lab.caller.id, "alpha", true)
            .unwrap();
        assert!(
            !late
                .restore_bound_view(&next_binding, Instant::now() + REQUEST)
                .await
                .unwrap()
                .ok
        );
        first.close();
        candidate.close();
        late.close();
        explicit.close();
        lab.connections(0).await;
        lab.finish().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bound_restore_does_not_republish_a_cleared_attachment() {
        let lab = Lab::new().await;
        let mut first = lab.client().await;
        assert!(first.attach(scope("alpha"), true, false).await.unwrap().ok);
        let binding = first.recovery_binding().unwrap();
        let writer = lab.writer("alpha");
        lab.owner
            .store
            .update_record::<PairRecord>(|record| {
                let grant = record
                    .terminals
                    .iter_mut()
                    .find(|g| g.id == binding.grant)
                    .unwrap();
                assert_eq!(
                    grant.attachment.take().as_ref(),
                    Some(&binding.scope.attachment)
                );
                Ok(())
            })
            .unwrap();
        let mut candidate = lab.client().await;
        let result = candidate
            .restore_bound_view(&binding, Instant::now() + REQUEST)
            .await
            .unwrap();
        assert!(!result.ok);
        assert_eq!(lab.writer("alpha"), writer);
        let record: PairRecord = lab.owner.store.read_record().unwrap().unwrap();
        assert!(
            record
                .terminals
                .iter()
                .any(|g| g.id == binding.grant && g.attachment.is_none())
        );
        candidate.close();
        first.close();
        lab.connections(0).await;
        lab.finish().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bound_restore_rejects_other_subject_target_generation_and_expired_budget() {
        let lab = Lab::new().await;
        let mut first = lab.client().await;
        assert!(first.attach(scope("alpha"), true, false).await.unwrap().ok);
        let binding = first.recovery_binding().unwrap();
        let writer = lab.writer("alpha");
        let mut candidate = lab.client().await;
        let mut wrong = binding.clone();
        wrong.subject = lab.owner.id;
        assert!(
            candidate
                .restore_bound_view(&wrong, Instant::now() + REQUEST)
                .await
                .is_err()
        );
        wrong = binding.clone();
        wrong.target = lab.caller.id;
        assert!(
            candidate
                .restore_bound_view(&wrong, Instant::now() + REQUEST)
                .await
                .is_err()
        );
        wrong = binding.clone();
        wrong.scope.generation = "another-generation".into();
        assert!(
            !candidate
                .restore_bound_view(&wrong, Instant::now() + REQUEST)
                .await
                .unwrap()
                .ok
        );
        wrong = binding.clone();
        wrong.scope.session = "beta".into();
        assert!(
            !candidate
                .restore_bound_view(&wrong, Instant::now() + REQUEST)
                .await
                .unwrap()
                .ok
        );
        assert!(
            candidate
                .restore_bound_view(&binding, Instant::now())
                .await
                .is_err()
        );
        assert_eq!(
            lab.writer("alpha"),
            writer,
            "denied preparation stole ownership"
        );
        assert!(first.connection.close_reason().is_none());
        first.close();
        candidate.close();
        lab.connections(0).await;
        lab.finish().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bound_restore_preserves_reader_ceiling_and_rejects_unnegotiated_recovery() {
        let lab = Lab::new().await;
        let mut original = lab.client().await;
        assert!(
            original
                .attach(scope("beta"), false, false)
                .await
                .unwrap()
                .ok
        );
        original.recovery_version = false;
        assert!(original.recovery_binding().is_err());
        original.recovery_version = true;
        let binding = original.recovery_binding().unwrap();
        let mut candidate = lab.client().await;
        let reply = candidate
            .restore_bound_view(&binding, Instant::now() + REQUEST)
            .await
            .unwrap();
        assert!(reply.ok);
        assert!(!candidate.write_view && !candidate.writable);
        assert!(
            candidate
                .act(Action::Input {
                    request: "1".into(),
                    bytes: b"no".to_vec()
                })
                .await
                .is_err()
        );
        assert!(
            candidate
                .act(Action::Receipt {
                    request: "1".into()
                })
                .await
                .is_err()
        );
        let mut escalation = Reply {
            value: reply.value.clone(),
            ..reply
        };
        escalation.value["writable"] = json!(true);
        assert!(binding.check_reply(&escalation).is_err());
        escalation.value["writable"] = json!(false);
        escalation.value["session"]["generation"] = json!("stale-generation");
        assert!(binding.check_reply(&escalation).is_err());
        original.close();
        candidate.close();
        lab.connections(0).await;
        lab.finish().await;
    }

    async fn restore(client: &TerminalClient, grant: &str, epoch: &str) -> Reply {
        client
            .exchange(
                Request {
                    renew: None,
                    candidate_lease_ms: None,

                    version: VERSION,
                    scope: scope("alpha"),
                    grant: Some(grant.into()),
                    action: Action::Attach {
                        write: true,
                        resume: true,
                    },
                    within_ms: 5000,
                    resume_epoch: Some(epoch.into()),
                    progress: false,
                },
                Instant::now() + REQUEST,
            )
            .await
            .unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn automatic_resume_requires_current_grant_epoch_and_cannot_take_a_new_writer() {
        let lab = Lab::new().await;
        let mut other = lab.client().await;
        assert!(other.attach(scope("beta"), true, false).await.unwrap().ok);
        let independent = lab.writer("beta");
        let mut first = lab.client().await;
        let reply = first.attach(scope("alpha"), true, false).await.unwrap();
        assert!(reply.ok);
        let grant = reply.value["grant"].as_str().unwrap();
        let epoch = reply.value["write_epoch"].as_str().unwrap();
        first.close();
        lab.connections(1).await;
        let recovered = lab.client().await;
        let reply = restore(&recovered, grant, epoch).await;
        assert!(reply.ok);
        let rotated = reply.value["write_epoch"].as_str().unwrap();
        assert_ne!(epoch, rotated);
        let mut explicit = lab.client().await;
        assert!(
            explicit
                .attach(scope("alpha"), true, true)
                .await
                .unwrap()
                .ok
        );
        let winner = lab.writer("alpha");
        let late = lab.client().await;
        assert!(
            !restore(&late, grant, rotated).await.ok,
            "late recovery replaced the explicit writer"
        );
        assert_eq!(lab.writer("alpha"), winner);
        assert_eq!(
            lab.writer("beta"),
            independent,
            "another session was disturbed"
        );
        assert!(explicit.act(Action::Detach).await.unwrap().ok);
        assert!(
            !restore(&late, grant, rotated).await.ok,
            "detach resurrected an old writer"
        );
        lab.owner.revoke_terminal(lab.caller.id, "alpha").unwrap();
        lab.owner
            .grant_terminal(&lab.runtime, lab.caller.id, "alpha", true)
            .unwrap();
        assert!(
            !restore(&late, grant, rotated).await.ok,
            "new grant inherited the old epoch"
        );
        other.close();
        late.close();
        explicit.close();
        recovered.close();
        lab.connections(0).await;
        lab.finish().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn recovery_keeps_original_lease_deadline_and_rejects_expired_epoch() {
        let lab = Lab::new().await;
        let mut first = lab.client().await;
        let attached = first.attach(scope("alpha"), true, false).await.unwrap();
        assert!(attached.ok);
        let grant = attached.value["grant"].as_str().unwrap().to_string();
        let epoch = attached.value["write_epoch"].as_str().unwrap().to_string();
        let original_until = Instant::now() + Duration::from_secs(30);
        {
            let mut registry = lab.owner.terminal.as_ref().unwrap().active.lock().unwrap();
            registry.write_epochs.get_mut(&grant).unwrap().until = original_until;
        }
        first.close();
        lab.connections(0).await;
        let recovered = lab.client().await;
        let reply = restore(&recovered, &grant, &epoch).await;
        assert!(reply.ok);
        let rotated = reply.value["write_epoch"].as_str().unwrap().to_string();
        {
            let mut registry = lab.owner.terminal.as_ref().unwrap().active.lock().unwrap();
            assert_eq!(
                registry.write_epochs[&grant].until, original_until,
                "automatic recovery extended the view lifetime"
            );
            let owner = registry.writers["alpha"].connection;
            let wanted = View::new(&scope("alpha"), &grant, lab.caller.id, true);
            assert_eq!(
                registry.connections[&owner].views[&wanted].until,
                original_until
            );
            registry.write_epochs.get_mut(&grant).unwrap().until =
                Instant::now() - Duration::from_secs(1);
            registry
                .connections
                .get_mut(&owner)
                .unwrap()
                .views
                .get_mut(&wanted)
                .unwrap()
                .until = Instant::now() - Duration::from_secs(1);
        }
        let late = lab.client().await;
        assert!(
            !restore(&late, &grant, &rotated).await.ok,
            "expired writer view was resurrected"
        );
        let record: PairRecord = lab.owner.store.read_record().unwrap().unwrap();
        assert!(
            record.terminals.iter().any(|g| g.id == grant),
            "test accidentally revoked the underlying grant"
        );
        recovered.close();
        late.close();
        lab.connections(0).await;
        lab.finish().await;
    }
    async fn cancelled_reply_preserves_connection(action: Action, renew: Option<bool>) -> bool {
        let lab = Lab::new().await;
        let mut client = lab.client().await;
        assert!(client.attach(scope("alpha"), true, false).await.unwrap().ok);
        let owner = lab.writer("alpha");
        let original = client.connection.stable_id();
        let server_connection = lab
            .owner
            .terminal
            .as_ref()
            .unwrap()
            .active
            .lock()
            .unwrap()
            .connections[&owner]
            .connection
            .clone();
        let permits = lab.owner.io.available_permits();
        assert!(permits > 0);
        let held = lab
            .owner
            .io
            .clone()
            .acquire_many_owned(permits as u32)
            .await
            .unwrap();
        let request = Request {
            version: VERSION,
            scope: scope("alpha"),
            grant: client.grant.clone(),
            action,
            within_ms: 5000,
            resume_epoch: None,
            progress: true,
            renew,
            candidate_lease_ms: None,
        };
        let (mut send, mut recv) = client.connection.open_bi().await.unwrap();
        send.write_all(&serde_json::to_vec(&request).unwrap())
            .await
            .unwrap();
        send.finish().unwrap();
        let mut progress = [0u8; 4];
        tokio::time::timeout(Duration::from_secs(2), recv.read_exact(&mut progress))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            progress, [0; 4],
            "synthetic renewal did not enter the controlled authorization wait"
        );
        let stops = server_connection.stats().frame_rx.stop_sending;
        let _ = send.reset(1u32.into());
        let _ = recv.stop(1u32.into());
        tokio::time::timeout(Duration::from_secs(2), async {
            while server_connection.stats().frame_rx.stop_sending == stops {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("owned cancellation did not reach the original server stream");
        drop(held);
        let remained_open =
            tokio::time::timeout(Duration::from_millis(500), client.connection.closed())
                .await
                .is_err();
        let same = client.connection.stable_id() == original;
        let view_retained = lab
            .owner
            .terminal
            .as_ref()
            .unwrap()
            .active
            .lock()
            .unwrap()
            .connections
            .contains_key(&owner);
        client.close();
        lab.finish().await;
        remained_open && same && view_retained
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelled_keep_alive_stream_must_preserve_original_connection_and_view() {
        assert!(
            cancelled_reply_preserves_connection(Action::KeepAlive, Some(true)).await,
            "cancelled safe KeepAlive tore down the original terminal view"
        );
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stopping_a_business_reply_keeps_its_original_failure_semantics() {
        assert!(
            !cancelled_reply_preserves_connection(Action::WriteReady, None).await,
            "business stream error was treated as safe idle renewal"
        );
    }
    async fn cancel_acknowledged_renewal(lab: &Lab, client: &mut TerminalClient, revoke: bool) {
        let owner = lab.writer("alpha");
        let server_connection = lab
            .owner
            .terminal
            .as_ref()
            .unwrap()
            .active
            .lock()
            .unwrap()
            .connections[&owner]
            .connection
            .clone();
        let resets = server_connection.stats().frame_rx.reset_stream;
        let stops = server_connection.stats().frame_rx.stop_sending;
        let permits = lab.owner.io.available_permits();
        assert!(permits > 0);
        let held = lab
            .owner
            .io
            .clone()
            .acquire_many_owned(permits as u32)
            .await
            .unwrap();
        let ack = super::super::RequestAck::default();
        {
            let renewal = client.keep_alive_with_ack(&ack);
            tokio::pin!(renewal);
            tokio::time::timeout(Duration::from_secs(2),async {
                tokio::select! {biased;
                    _=&mut renewal=>panic!("controlled renewal completed before server IO was released"),
                    _=ack.wait()=>{},
                }
            }).await.unwrap();
            assert!(ack.acknowledged());
            // Dropping the future now must not RESET the already-ACKed request.
        }
        tokio::time::timeout(Duration::from_secs(2), async {
            while server_connection.stats().frame_rx.stop_sending == stops {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        if revoke {
            lab.owner.revoke_terminal(lab.caller.id, "alpha").unwrap();
        }
        drop(held);
        assert_eq!(
            server_connection.stats().frame_rx.reset_stream,
            resets,
            "fully acknowledged request was reset"
        );
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn acknowledged_renewal_can_cancel_before_any_reply_without_replacing_nonautomatic_connection()
     {
        let lab = Lab::new().await;
        let mut client = lab.client().await;
        assert!(client.attach(scope("alpha"), true, false).await.unwrap().ok);
        assert!(!client.connection.automatic_recovery());
        let original = client.connection.stable_id();
        let owner = lab.writer("alpha");
        let before = client.lease.lock().unwrap().as_ref().unwrap().deadline;
        cancel_acknowledged_renewal(&lab, &mut client, false).await;
        assert_eq!(
            client.lease.lock().unwrap().as_ref().unwrap().deadline,
            before,
            "cancelled renewal invented a client lease"
        );
        let reply = client.keep_alive().await;
        let valid = matches!(reply, Ok(true))
            && client.connection.stable_id() == original
            && lab.writer("alpha") == owner;
        client.close();
        lab.connections(0).await;
        lab.finish().await;
        assert!(
            valid,
            "ACKed safe renewal cancellation lost original authority/view"
        );
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelled_renewal_cannot_hide_revocation_or_refresh_its_client_lease() {
        let lab = Lab::new().await;
        let mut client = lab.client().await;
        assert!(client.attach(scope("alpha"), true, false).await.unwrap().ok);
        let before = client.lease.lock().unwrap().as_ref().unwrap().deadline;
        cancel_acknowledged_renewal(&lab, &mut client, true).await;
        assert_eq!(
            client.lease.lock().unwrap().as_ref().unwrap().deadline,
            before
        );
        let ready = client.act(Action::WriteReady).await;
        let denied = ready.as_ref().is_ok_and(|reply| !reply.ok);
        let renewal = client.keep_alive().await;
        let stopped = matches!(renewal, Ok(false)) && client.keep_alive_at().is_none();
        client.close();
        lab.connections(0).await;
        lab.finish().await;
        assert!(
            denied && stopped,
            "cancelled renewal hid a current authority refusal"
        );
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn acknowledged_renewal_waiting_behind_another_stream_keeps_its_complete_request() {
        let lab = Lab::new().await;
        let mut client = lab.client().await;
        assert!(client.attach(scope("alpha"), true, false).await.unwrap().ok);
        let original = client.connection.stable_id();
        let owner = lab.writer("alpha");
        let server_connection = lab
            .owner
            .terminal
            .as_ref()
            .unwrap()
            .active
            .lock()
            .unwrap()
            .connections[&owner]
            .connection
            .clone();
        let permits = lab.owner.io.available_permits();
        let held = lab
            .owner
            .io
            .clone()
            .acquire_many_owned(permits as u32)
            .await
            .unwrap();
        // The first owned safe request occupies the serial Host dispatch. The
        // second request can be transport-ACKed but has not been read by Host.
        let first = Request {
            version: VERSION,
            scope: scope("alpha"),
            grant: client.grant.clone(),
            action: Action::KeepAlive,
            within_ms: 5000,
            resume_epoch: None,
            progress: false,
            renew: Some(true),
            candidate_lease_ms: None,
        };
        let (mut first_send, mut first_recv) = client.connection.open_bi().await.unwrap();
        first_send
            .write_all(&serde_json::to_vec(&first).unwrap())
            .await
            .unwrap();
        first_send.finish().unwrap();
        assert!(
            tokio::time::timeout(Duration::from_secs(2), first_send.stopped())
                .await
                .unwrap()
                .unwrap()
                .is_none()
        );
        let ack = super::super::RequestAck::default();
        {
            let second = client.keep_alive_with_ack(&ack);
            tokio::pin!(second);
            tokio::time::timeout(Duration::from_secs(2), async {
                tokio::select! {biased;
                    _=&mut second=>panic!("queued renewal completed before Host IO release"),
                    _=ack.wait()=>{},
                }
            })
            .await
            .unwrap();
        }
        drop(held);
        let first_reply =
            tokio::time::timeout(Duration::from_secs(2), first_recv.read_to_end(REPLY))
                .await
                .unwrap()
                .unwrap();
        let first_reply: Reply = serde_json::from_slice(&first_reply).unwrap();
        assert!(first_reply.ok);
        let ready = client.keep_alive().await;
        let valid = matches!(ready, Ok(true))
            && client.connection.stable_id() == original
            && server_connection.stats().frame_rx.reset_stream == 0;
        client.close();
        lab.connections(0).await;
        lab.finish().await;
        assert!(
            valid,
            "cancelled unread but ACKed renewal poisoned the original connection"
        );
    }
}
