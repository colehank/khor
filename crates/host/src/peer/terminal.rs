//! Narrow authenticated gateway to an existing P1 PTY. No remote control-plane forwarding.
use super::*;
use khor_protocol as local;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs::File, path::PathBuf, sync::Mutex, time::Instant};

const FRAME: usize = 8192;
const REPLY: usize = 128 * 1024;
const INPUT: usize = 1024;

#[derive(Clone, Serialize, Deserialize)]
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
    runtime: PathBuf,
    _owner: File,
    active: Mutex<BTreeMap<String, Writer>>,
}
struct Writer {
    connection: usize,
    attachment: String,
    grant: String,
}
struct Cleanup {
    gateway: Arc<Gateway>,
    connection: usize,
    live: Arc<std::sync::atomic::AtomicBool>,
}
impl Drop for Cleanup {
    fn drop(&mut self) {
        self.live.store(false, std::sync::atomic::Ordering::Release);
        if let Ok(mut active) = self.gateway.active.lock() {
            active.retain(|_, writer| writer.connection != self.connection);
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
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u32,
    scope: Scope,
    grant: Option<String>,
    action: Action,
    within_ms: u64,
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

fn session(runtime: &Path, id: &str) -> Result<local::Session> {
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
impl PeerHost {
    /// Explicit local administration. This does not grant arbitrary Runtime access.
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
        let _lock = self.store.session_lock(id)?;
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
        let _lock = self.store.session_lock(id)?;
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
        if endpoint.id() != self.id {
            return error("endpoint identity mismatch");
        }
        tokio::time::timeout(REQUEST, async {
            self.authorize(peer).await?;
            Ok(TerminalClient {
                host: self.clone(),
                connection: endpoint.connect_terminal(peer, address).await?,
                scope: None,
                grant: None,
                writable: false,
                write_view: false,
            })
        })
        .await?
    }
    pub(super) async fn serve_terminal_connection(
        &self,
        connection: &khor_network::p2p::Connection,
        peer: DeviceId,
    ) -> Result<()> {
        let gateway = self.terminal.clone().ok_or("terminal service disabled")?;
        let live = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let _cleanup = Cleanup {
            gateway,
            connection: connection.stable_id(),
            live: live.clone(),
        };
        self.authorize(peer).await?;
        for sequence in 0..256 {
            let (mut send, mut recv) = tokio::time::timeout(IDLE, connection.accept_bi()).await??;
            let started = Instant::now();
            let live = Arc::new(std::sync::atomic::AtomicBool::new(true));
            let _cancel = Cancellation(live.clone());
            tokio::time::timeout(REQUEST, async {
                let bytes = recv.read_to_end(FRAME).await?;
                let request: Request = serde_json::from_slice(&bytes)?;
                if request.version != VERSION {
                    return error("unsupported terminal version");
                }
                request.scope.validate()?;
                let deadline = started + Duration::from_millis(request.within_ms.min(5000));
                let value = tokio::time::timeout_at(
                    deadline.into(),
                    self.terminal_dispatch(
                        peer,
                        connection.stable_id(),
                        request,
                        deadline,
                        live.clone(),
                    ),
                )
                .await?;
                let reply = match value {
                    Ok(value) => Reply {
                        version: VERSION,
                        node: self.id.to_string(),
                        subject: peer.to_string(),
                        ok: true,
                        value,
                    },
                    Err(_) => Reply {
                        version: VERSION,
                        node: self.id.to_string(),
                        subject: peer.to_string(),
                        ok: false,
                        value: json!(
                            "terminal denied, busy, or outcome unknown; do not replay input"
                        ),
                    },
                };
                let bytes = serde_json::to_vec(&reply)?;
                if bytes.len() > REPLY {
                    return error("terminal reply oversized");
                }
                send.write_all(&bytes).await?;
                send.finish()?;
                // Only the final response precedes connection close. Earlier
                // streams retain QUIC flow control without serializing the next
                // request behind the peer's delayed transport ACK.
                if sequence == 255 && send.stopped().await?.is_some() {
                    return error("reply stopped");
                }
                Result::Ok(())
            })
            .await??;
        }
        Ok(())
    }
    async fn terminal_dispatch(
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
        let permit = self.io.clone().acquire_owned().await?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire) {
                return error("request expired before execution");
            }
            let preliminary: PairRecord = store.read_record()?.ok_or("not paired")?;
            preliminary.validate(node)?;
            // Do not create lock files for arbitrary remote session names.
            if !preliminary
                .terminals
                .iter()
                .any(|g| g.allows(peer, &request.scope, false))
            {
                return error("terminal denied");
            }
            let _session = store.session_lock(&request.scope.session)?;
            if store.identity()?.id() != node {
                return error("identity changed");
            }
            let mut record: PairRecord = store.read_record()?.ok_or("not paired")?;
            record.validate(node)?;
            if !record.peers.contains(&peer.to_string()) {
                return error("not paired");
            }
            let index = record
                .terminals
                .iter()
                .position(|g| g.allows(peer, &request.scope, false))
                .ok_or("terminal denied")?;
            let grant = record.terminals[index].clone();
            let current = session(&gateway.runtime, &request.scope.session)?;
            if current.generation != request.scope.generation {
                return error("stale generation");
            }
            if let Action::Attach { write, resume } = request.action {
                if write && !grant.writable {
                    return error("read-only grant");
                }
                if write {
                    if grant
                        .attachment
                        .as_ref()
                        .is_some_and(|a| *a != request.scope.attachment)
                    {
                        return error("writer owned by another attachment");
                    }
                    {
                        let active = gateway
                            .active
                            .lock()
                            .map_err(|_| "writer registry poisoned")?;
                        if active
                            .get(&request.scope.session)
                            .is_some_and(|w| w.grant == grant.id && w.connection != connection)
                            && !resume
                        {
                            return error("writer connected; resume must be explicit");
                        }
                    }
                    if Instant::now() >= deadline
                        || !live.load(std::sync::atomic::Ordering::Acquire)
                    {
                        return error("attachment cancelled");
                    }
                    record.terminals[index].attachment = Some(request.scope.attachment.clone());
                    store.update_record::<PairRecord>(|latest| {
                        latest.validate(node)?;
                        let latest_grant = latest
                            .terminals
                            .iter_mut()
                            .find(|g| g.id == grant.id)
                            .ok_or("grant changed")?;
                        latest_grant.attachment = Some(request.scope.attachment.clone());
                        Ok(())
                    })?;
                    let mut active = gateway
                        .active
                        .lock()
                        .map_err(|_| "writer registry poisoned")?;
                    if !live.load(std::sync::atomic::Ordering::Acquire) {
                        return error("attachment cancelled");
                    }
                    active.insert(
                        request.scope.session.clone(),
                        Writer {
                            connection,
                            attachment: request.scope.attachment.clone(),
                            grant: grant.id.clone(),
                        },
                    );
                }
                return Ok(json!({"session":current.public(),"grant":grant.id,"writable":write}));
            }
            if request.grant.as_deref() != Some(&grant.id) {
                return error("stale grant");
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
                if !active.get(&request.scope.session).is_some_and(|w| {
                    w.connection == connection
                        && w.attachment == request.scope.attachment
                        && w.grant == grant.id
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
                gateway
                    .active
                    .lock()
                    .map_err(|_| "writer registry poisoned")?
                    .remove(&request.scope.session);
                return Ok(json!({"detached":true}));
            }
            let scope = &request.scope;
            let preflight = matches!(request.action, Action::WriteReady);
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
            let endpoint: local::Endpoint = local::load(&gateway.runtime.join("node.json"))?;
            if Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire) {
                return error("request expired before local dispatch");
            }
            let output = matches!(op, local::Op::Read { .. });
            let reply = local::call(&endpoint, op)?;
            if !reply.ok {
                return error("local Runtime rejected request");
            }
            // Re-encode only safe P1 DTOs; never forward a cookie or raw control reply.
            if output {
                let output: local::Output = serde_json::from_value(reply.value)?;
                if preflight {
                    if output.exited {
                        return error("host exited");
                    }
                    return Ok(json!({"writable":true}));
                }
                Ok(serde_json::to_value(output)?)
            } else {
                Ok(serde_json::to_value(serde_json::from_value::<
                    local::InputReceipt,
                >(reply.value)?)?)
            }
        })
        .await?
    }
}

pub struct TerminalClient {
    host: PeerHost,
    connection: khor_network::p2p::OpenedConnection,
    scope: Option<Scope>,
    grant: Option<String>,
    writable: bool,
    write_view: bool,
}
impl TerminalClient {
    pub async fn attach(&mut self, scope: Scope, write: bool, resume: bool) -> Result<Reply> {
        scope.validate()?;
        self.scope = None;
        self.grant = None;
        self.writable = false;
        self.write_view = false;
        let reply = self
            .exchange(
                Request {
                    version: VERSION,
                    scope: scope.clone(),
                    grant: None,
                    action: Action::Attach { write, resume },
                    within_ms: 5000,
                },
                Instant::now() + REQUEST,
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
        }
        Ok(reply)
    }
    pub async fn act(&mut self, action: Action) -> Result<Reply> {
        let deadline = Instant::now() + REQUEST;
        tokio::time::timeout(REQUEST, self.act_within(action, deadline)).await?
    }
    async fn act_within(&mut self, action: Action, deadline: Instant) -> Result<Reply> {
        if matches!(action, Action::Attach { .. }) {
            return error("use attach for a new view");
        }
        if matches!(action, Action::Input { .. }) && !self.writable {
            return error("view is not writable");
        }
        if matches!(action, Action::Receipt { .. }) && !self.write_view {
            return error("view is read-only");
        }
        let scope = self.scope.clone().ok_or("not attached")?;
        if matches!(action, Action::Input { .. }) {
            let ready = self
                .exchange(
                    Request {
                        version: VERSION,
                        scope: scope.clone(),
                        grant: self.grant.clone(),
                        action: Action::WriteReady,
                        within_ms: 5000,
                    },
                    deadline,
                )
                .await?;
            if !ready.ok {
                self.writable = false;
                return Ok(ready);
            }
        }
        let detach = matches!(action, Action::Detach);
        let reply = self
            .exchange(
                Request {
                    version: VERSION,
                    scope,
                    grant: self.grant.clone(),
                    action,
                    within_ms: 5000,
                },
                deadline,
            )
            .await?;
        if !reply.ok {
            self.writable = false;
        }
        if detach && reply.ok {
            self.scope = None;
            self.writable = false;
            self.write_view = false;
            self.grant = None;
        }
        Ok(reply)
    }
    async fn exchange(&self, mut request: Request, deadline: Instant) -> Result<Reply> {
        tokio::time::timeout(REQUEST, async {
            let peer = self.connection.remote_id();
            self.host.authorize(peer).await?;
            let (mut send, mut recv) = self.connection.open_bi().await?;
            request.within_ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(5000) as u64;
            if request.within_ms == 0 {
                return error("terminal request expired");
            }
            let bytes = serde_json::to_vec(&request)?;
            if bytes.len() > FRAME {
                return error("terminal request too large");
            }
            send.write_all(&bytes).await?;
            send.finish()?;
            let reply: Reply = serde_json::from_slice(&recv.read_to_end(REPLY).await?)?;
            if reply.version != VERSION
                || reply.node != peer.to_string()
                || reply.subject != self.host.id.to_string()
            {
                return error("terminal response identity mismatch");
            }
            Ok(reply)
        })
        .await?
    }
    pub fn close(&self) {
        self.connection
            .close(0u32.into(), b"view disconnected; PTY retained");
    }
}
