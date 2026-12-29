//! Non-transferable guest grants. No personal RPC, shell input, or network discovery.
use super::*;
use khor_protocol as local;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const FRAME: usize = 8192;
const REPLY: usize = 128 * 1024;
const HOUR: u64 = 3_600_000;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    View,
    Input,
    Export,
    Egress,
}
impl Permission {
    fn name(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Input => "input",
            Self::Export => "export",
            Self::Egress => "egress",
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Kind {
    Session,
    Inbox,
    Exit { target: SocketAddr },
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Resource {
    id: String,
    generation: String,
    kind: Kind,
    start: u64,
}
impl Resource {
    fn supports(&self, right: Permission) -> bool {
        matches!(
            (&self.kind, right),
            (Kind::Session, Permission::View | Permission::Export)
                | (
                    Kind::Inbox,
                    Permission::View | Permission::Input | Permission::Export
                )
                | (Kind::Exit { .. }, Permission::Egress)
        )
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    epoch: String,
    id: String,
    subject: String,
    node: String,
    issued_ms: u64,
    until_ms: u64,
    rights: BTreeSet<Permission>,
    resources: Vec<Resource>,
    highwater: u64,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    sequence: u64,
    resource: String,
    request: u64,
    grant: String,
    text: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    grant: String,
    request: u64,
    resource: String,
    operation: Permission,
    digest: String,
    state: String,
}
impl Receipt {
    fn public(&self) -> Value {
        json!({"request":self.request,"operation":self.operation,"state":self.state})
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    epoch: String,
    version: u32,
    node: String,
    clock_ms: u64,
    resources: Vec<Resource>,
    grants: Vec<Grant>,
    messages: Vec<Message>,
    receipts: Vec<Receipt>,
}
impl Default for Record {
    fn default() -> Self {
        Self {
            epoch: String::new(),
            version: 1,
            node: String::new(),
            clock_ms: 0,
            resources: vec![],
            grants: vec![],
            messages: vec![],
            receipts: vec![],
        }
    }
}
impl Record {
    fn validate(&self, node: DeviceId) -> Result<()> {
        if self.version != 1
            || self.node != node.to_string()
            || self.resources.len() > 8
            || self.grants.len() > 8
            || self.messages.len() > 8
            || self.receipts.len() > 8
        {
            return error("invalid sharing record");
        }
        let mut ids = BTreeSet::new();
        for resource in self
            .resources
            .iter()
            .chain(self.grants.iter().flat_map(|g| &g.resources))
        {
            if !local::valid_id(&resource.id) || !local::valid_id(&resource.generation) {
                return error("invalid shared resource");
            }
            if let Kind::Exit { target } = resource.kind {
                validate_target(target)?;
            }
        }
        for resource in &self.resources {
            if !ids.insert(&resource.id) {
                return error("duplicate published resource");
            }
        }
        ids.clear();
        for g in &self.grants {
            let subject: DeviceId = g.subject.parse()?;
            if !ids.insert(&g.id)
                || !local::valid_id(&g.id)
                || g.epoch != self.epoch
                || g.node != self.node
                || subject.to_string() != g.subject
                || subject == node
                || g.until_ms <= g.issued_ms
                || g.until_ms - g.issued_ms > HOUR
                || g.rights.is_empty()
                || g.resources.is_empty()
                || g.resources.len() > 4
            {
                return error("invalid guest grant");
            }
            let mut resources = BTreeSet::new();
            for r in &g.resources {
                if !resources.insert(&r.id) || !g.rights.iter().any(|p| r.supports(*p)) {
                    return error("invalid grant resource");
                }
            }
            for right in &g.rights {
                if !g.resources.iter().any(|r| r.supports(*right)) {
                    return error("unsupported grant permission");
                }
            }
        }
        for m in &self.messages {
            if m.text.len() > 256 || !local::valid_id(&m.resource) {
                return error("invalid inbox record");
            }
        }
        for r in &self.receipts {
            if !local::valid_id(&r.grant)
                || r.digest.len() != 64
                || !matches!(
                    r.state.as_str(),
                    "accepted" | "started" | "finished" | "unknown"
                )
            {
                return error("invalid guest receipt");
            }
        }
        Ok(())
    }
    fn grant(&self, node: DeviceId, peer: DeviceId, id: &str, now: u64) -> Result<&Grant> {
        let grant = self
            .grants
            .iter()
            .find(|g| g.id == id)
            .ok_or("guest grant missing")?;
        if grant.node != node.to_string()
            || grant.subject != peer.to_string()
            || now < grant.issued_ms
            || now >= grant.until_ms
        {
            return error("guest grant expired or denied");
        }
        Ok(grant)
    }
    fn authorize(
        &self,
        node: DeviceId,
        peer: DeviceId,
        id: &str,
        target: &Target,
        permission: Permission,
        now: u64,
    ) -> Result<Resource> {
        let g = self.grant(node, peer, id, now)?;
        let r = g
            .resources
            .iter()
            .find(|r| r.id == target.resource && r.generation == target.generation)
            .ok_or("resource denied")?;
        let valid = khor_trust::TimedAccess {
            subject: &g.subject,
            node: &g.node,
            resource: &r.id,
            generation: &r.generation,
            operation: permission.name(),
            issued_ms: g.issued_ms,
            until_ms: g.until_ms,
        };
        if !g.rights.contains(&permission)
            || !r.supports(permission)
            || !valid.allows(
                &peer.to_string(),
                &node.to_string(),
                &target.resource,
                &target.generation,
                permission.name(),
                now,
            )
        {
            return error("operation denied");
        }
        if !matches!(r.kind, Kind::Session)
            && !self
                .resources
                .iter()
                .any(|p| p.id == r.id && p.generation == r.generation)
        {
            return error("service unpublished or replaced");
        }
        Ok(r.clone())
    }
}
fn current_session(runtime: &Path, resource: &Resource) -> bool {
    let path = runtime.join("sessions").join(&resource.id);
    PrivateStore::open(&path).is_ok()
        && local::load::<local::Session>(&path.join("session.json"))
            .is_ok_and(|s| s.id == resource.id && s.generation == resource.generation)
}
fn millis() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}
fn validate_target(target: SocketAddr) -> Result<()> {
    if target.port() == 0
        || target.ip().is_unspecified()
        || target.ip().is_multicast()
        || matches!(target.ip(),std::net::IpAddr::V4(ip) if ip.is_broadcast())
    {
        return error("exit needs an explicit unicast IP and port");
    }
    Ok(())
}
pub(super) struct Gateway {
    epoch: String,
    _owner: khor_network::p2p::RecordLock,
    runtime: PathBuf,
    wall: u64,
    started: Instant,
    io: Arc<Semaphore>,
}
impl Gateway {
    fn check_clock(&self, now: u64) -> Result<()> {
        let expected = self
            .wall
            .saturating_add(self.started.elapsed().as_millis().try_into()?);
        if now.abs_diff(expected) > 2000 {
            return error("execution clock changed; sharing paused");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub resource: String,
    pub generation: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Inspect,
    Check { operation: Permission },
    Read { cursor: u64 },
    Export { cursor: u64 },
    Input { request: u64, text: String },
    Receipt { request: u64, operation: Permission },
    Egress { request: u64 },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub target: Option<Target>,
    pub action: Action,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u32,
    grant: String,
    command: Command,
    within_ms: u64,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub version: u32,
    pub node: String,
    pub subject: String,
    pub grant: String,
    pub ok: bool,
    pub value: Value,
}
#[derive(Clone)]
struct Context {
    peer: DeviceId,
    grant: String,
    target: Option<Target>,
    permission: Option<Permission>,
    deadline: Instant,
    live: Arc<std::sync::atomic::AtomicBool>,
}
impl Context {
    fn of(
        peer: DeviceId,
        request: &Request,
        deadline: Instant,
        live: Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        let permission = match request.command.action {
            Action::Inspect => None,
            Action::Check { operation } | Action::Receipt { operation, .. } => Some(operation),
            Action::Read { .. } => Some(Permission::View),
            Action::Export { .. } => Some(Permission::Export),
            Action::Input { .. } => Some(Permission::Input),
            Action::Egress { .. } => Some(Permission::Egress),
        };
        Self {
            peer,
            grant: request.grant.clone(),
            target: request.command.target.clone(),
            permission,
            deadline,
            live,
        }
    }
    fn authorize(&self, record: &Record, node: DeviceId, now: u64) -> Result<Option<Resource>> {
        if Instant::now() >= self.deadline || !self.live.load(std::sync::atomic::Ordering::Acquire)
        {
            return error("guest request expired before authorization");
        }
        record.grant(node, self.peer, &self.grant, now)?;
        match self.permission {
            None => Ok(None),
            Some(right) => Ok(Some(record.authorize(
                node,
                self.peer,
                &self.grant,
                self.target.as_ref().ok_or("target missing")?,
                right,
                now,
            )?)),
        }
    }
}
struct Live(Arc<std::sync::atomic::AtomicBool>);
impl Drop for Live {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

impl PeerHost {
    fn sharing_update<T>(
        &self,
        clock: Option<&Gateway>,
        edit: impl FnOnce(&mut Record, u64) -> Result<T>,
    ) -> Result<T> {
        if self.store.identity()?.id() != self.id {
            return error("identity changed");
        }
        let mut result = None;
        self.store.update_sharing::<Record>(|record| {
            if record.node.is_empty() {
                record.node = self.id.to_string();
            }
            record.validate(self.id)?;
            let now = millis()?;
            if now < record.clock_ms {
                return error("execution clock moved backwards; sharing paused");
            }
            if let Some(clock) = clock {
                clock.check_clock(now)?;
                if record.epoch != clock.epoch {
                    return error("sharing gateway replaced");
                }
            }
            record.clock_ms = now;
            result = Some(edit(record, now)?);
            record.validate(self.id)
        })?;
        result.ok_or_else(|| "sharing update missing result".into())
    }
    pub fn with_sharing(mut self, runtime: &Path) -> Result<Self> {
        self = self.with_terminal(runtime)?;
        // Fail closed across gateway restarts, including a wall-clock rollback.
        let owner = self.store.sharing_gateway_lock()?;
        let epoch = local::token()?;
        self.sharing_update(None, |r, _| {
            r.epoch = epoch.clone();
            r.grants.clear();
            r.receipts.clear();
            Ok(())
        })?;
        self.sharing = Some(Arc::new(Gateway {
            epoch,
            _owner: owner,
            runtime: runtime.canonicalize()?,
            wall: millis()?,
            started: Instant::now(),
            io: Arc::new(Semaphore::new(4)),
        }));
        Ok(self)
    }
    pub fn publish_inbox(&self, id: &str) -> Result<Value> {
        self.publish_service(id, Kind::Inbox)
    }
    pub fn publish_exit(&self, id: &str, target: SocketAddr) -> Result<Value> {
        validate_target(target)?;
        self.publish_service(id, Kind::Exit { target })
    }
    fn publish_service(&self, id: &str, kind: Kind) -> Result<Value> {
        if !local::valid_id(id) || id.len() > 32 {
            return error("service ID must be 1..32 ASCII letters, digits or hyphens");
        }
        self.sharing_update(None, |r, _| {
            if r.resources.iter().any(|p| p.id == id) {
                return error("service already published; unpublish it explicitly");
            }
            let resource = Resource {
                id: id.into(),
                generation: local::token()?,
                kind,
                start: 0,
            };
            let value = serde_json::to_value(&resource)?;
            r.resources.push(resource);
            Ok(value)
        })
    }
    pub fn unpublish(&self, id: &str) -> Result<()> {
        self.sharing_update(None, |r, _| {
            r.resources.retain(|p| p.id != id);
            r.messages.retain(|m| m.resource != id);
            Ok(())
        })
    }
    pub fn inbox(&self, id: &str) -> Result<Value> {
        self.sharing_update(None, |r, _| {
            if !r
                .resources
                .iter()
                .any(|p| p.id == id && matches!(p.kind, Kind::Inbox))
            {
                return error("inbox missing");
            }
            Ok(serde_json::to_value(
                r.messages
                    .iter()
                    .filter(|m| m.resource == id)
                    .collect::<Vec<_>>(),
            )?)
        })
    }
    fn mint(
        &self,
        subject: DeviceId,
        rights: BTreeSet<Permission>,
        seconds: u64,
        resources: impl FnOnce(&Record) -> Result<Vec<Resource>>,
    ) -> Result<Value> {
        if subject == self.id || seconds == 0 || seconds > 3600 {
            return error("share needs another device and TTL 1..3600 seconds");
        }
        self.sharing_update(None, |r, now| {
            r.grants.retain(|g| g.until_ms > now);
            if r.epoch.is_empty() {
                return error("start serve-sharing before issuing a grant");
            }
            let grant = Grant {
                epoch: r.epoch.clone(),
                id: local::token()?,
                subject: subject.to_string(),
                node: self.id.to_string(),
                issued_ms: now,
                until_ms: now.checked_add(seconds * 1000).ok_or("expiry overflow")?,
                rights,
                resources: resources(r)?,
                highwater: 0,
            };
            let value = serde_json::to_value(&grant)?;
            r.grants.push(grant);
            Ok(value)
        })
    }
    pub fn share_machine(
        &self,
        subject: DeviceId,
        ids: &[String],
        rights: BTreeSet<Permission>,
        seconds: u64,
    ) -> Result<Value> {
        self.mint(subject, rights, seconds, |r| {
            ids.iter()
                .map(|id| {
                    let p = r
                        .resources
                        .iter()
                        .find(|p| p.id == *id)
                        .ok_or("service not published")?
                        .clone();
                    Ok(p)
                })
                .collect()
        })
    }
    pub fn share_session(
        &self,
        runtime: &Path,
        subject: DeviceId,
        id: &str,
        rights: BTreeSet<Permission>,
        seconds: u64,
    ) -> Result<Value> {
        if rights
            .iter()
            .any(|p| !matches!(p, Permission::View | Permission::Export))
        {
            return error("guest shell input is forbidden; use a published inbox");
        }
        PrivateStore::open(runtime)?;
        let dir = runtime.join("sessions").join(id);
        if !local::valid_id(id) {
            return error("invalid session ID");
        }
        PrivateStore::open(&dir)?;
        let session: local::Session = local::load(&dir.join("session.json"))?;
        if session.id != id {
            return error("session mismatch");
        }
        let endpoint: local::Endpoint = local::load(&runtime.join("node.json"))?;
        let reply = local::call(
            &endpoint,
            local::Op::Read {
                session: id.into(),
                generation: session.generation.clone(),
                cursor: u64::MAX,
            },
        )?;
        if !reply.ok {
            return error("Runtime unavailable");
        }
        let output: local::Output = serde_json::from_value(reply.value)?;
        self.mint(subject, rights, seconds, |_| {
            Ok(vec![Resource {
                id: id.into(),
                generation: session.generation,
                kind: Kind::Session,
                start: output.next,
            }])
        })
    }
    pub fn revoke_share(&self, id: &str) -> Result<()> {
        self.sharing_update(None, |r, _| {
            r.grants.retain(|g| g.id != id);
            r.receipts.retain(|v| v.grant != id);
            Ok(())
        })
    }
    async fn sharing_job<T: Send + 'static>(
        &self,
        deadline: Instant,
        live: Arc<std::sync::atomic::AtomicBool>,
        f: impl FnOnce(&PeerHost, &Gateway) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let gateway = self.sharing.clone().ok_or("sharing service disabled")?;
        let permit = gateway.io.clone().acquire_owned().await?;
        let host = self.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if Instant::now() >= deadline || !live.load(std::sync::atomic::Ordering::Acquire) {
                return error("guest request cancelled before dispatch");
            }
            f(&host, &gateway)
        })
        .await?
    }
    fn sharing_read<T>(
        &self,
        clock: Option<&Gateway>,
        edit: impl FnOnce(&Record, u64) -> Result<T>,
    ) -> Result<T> {
        if self.store.identity()?.id() != self.id {
            return error("identity changed");
        }
        let record: Record = self.store.read_sharing()?.ok_or("no sharing policy")?;
        record.validate(self.id)?;
        let now = millis()?;
        if let Some(clock) = clock {
            clock.check_clock(now)?;
            if record.epoch != clock.epoch {
                return error("sharing gateway replaced");
            }
        }
        if now < record.clock_ms {
            return error("execution clock moved backwards");
        }
        edit(&record, now)
    }
    async fn guest_check(
        &self,
        context: Context,
        deadline: Instant,
        live: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Option<Resource>> {
        self.sharing_job(deadline, live, move |host, clock| {
            let resource =
                host.sharing_read(Some(clock), |r, now| context.authorize(r, host.id, now))?;
            if resource.as_ref().is_some_and(|r| {
                matches!(r.kind, Kind::Session) && !current_session(&clock.runtime, r)
            }) {
                return error("shared session replaced");
            }
            Ok(resource)
        })
        .await
    }
    pub(super) async fn serve_sharing_connection(
        &self,
        connection: &khor_network::p2p::Connection,
        peer: DeviceId,
    ) -> Result<()> {
        self.sharing.as_ref().ok_or("sharing service disabled")?;
        for sequence in 0..256 {
            self.network.check_connection(connection)?;
            let (mut send, mut recv) = tokio::time::timeout(IDLE, connection.accept_bi()).await??;
            let started = Instant::now();
            let live = Arc::new(std::sync::atomic::AtomicBool::new(true));
            let _live = Live(live.clone());
            tokio::time::timeout(REQUEST, async {
                let request: Request = serde_json::from_slice(&recv.read_to_end(FRAME).await?)?;
                if request.version != VERSION || !local::valid_id(&request.grant) {
                    return error("invalid guest request");
                }
                let deadline = started + Duration::from_millis(request.within_ms.min(5000));
                let context = Context::of(peer, &request, deadline, live.clone());
                let grant = request.grant.clone();
                let result = tokio::time::timeout_at(deadline.into(), async {
                    let value = self
                        .guest_dispatch(
                            context.clone(),
                            request.command.action,
                            deadline,
                            live.clone(),
                        )
                        .await?;
                    self.guest_check(context.clone(), deadline, live.clone())
                        .await?;
                    Result::Ok(value)
                })
                .await;
                let (ok, value) = match result {
                    Ok(Ok(value)) => (true, value),
                    _ => (
                        false,
                        json!(
                            "guest request denied, expired, busy, or outcome unknown; do not replay"
                        ),
                    ),
                };
                let reply = Reply {
                    version: VERSION,
                    node: self.id.to_string(),
                    subject: peer.to_string(),
                    grant,
                    ok,
                    value,
                };
                let bytes = serde_json::to_vec(&reply)?;
                if bytes.len() > REPLY {
                    return error("guest reply oversized");
                }
                send.write_all(&bytes).await?;
                send.finish()?;
                if sequence == 255 && send.stopped().await?.is_some() {
                    return error("guest reply stopped");
                }
                Result::Ok(())
            })
            .await??;
        }
        Ok(())
    }
    async fn guest_dispatch(
        &self,
        context: Context,
        action: Action,
        deadline: Instant,
        live: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Value> {
        let resource = self
            .guest_check(context.clone(), deadline, live.clone())
            .await?;
        if matches!(action, Action::Inspect) {
            return self.sharing_job(deadline,live,move|host,clock| host.sharing_read(Some(clock),|r,now| {
                context.authorize(r,host.id,now)?;
                let g=r.grant(host.id,context.peer,&context.grant,now)?;
                let resources:Vec<_>=g.resources.iter().filter(|v| (matches!(v.kind,Kind::Session) && current_session(&clock.runtime,v)) || r.resources.iter().any(|p| p.id==v.id && p.generation==v.generation)).collect();
                let permissions:Vec<_>=g.rights.iter().filter(|p| resources.iter().any(|r|r.supports(**p))).collect();
                Ok(json!({"grant":g.id,"node":g.node,"subject":g.subject,"until_ms":g.until_ms,"permissions":permissions,"resources":resources.iter().map(|v| json!({"id":v.id,"generation":v.generation,"start":v.start,"kind":match v.kind {Kind::Session=>"session",Kind::Inbox=>"inbox",Kind::Exit{..}=>"exit"}})).collect::<Vec<_>>()}))
            })).await;
        }
        let resource = resource.ok_or("resource required")?;
        match action {
            Action::Check { .. } => Ok(json!({"ready":true})),
            Action::Read { cursor } | Action::Export { cursor } => {
                if cursor < resource.start {
                    return error("cursor predates sharing start");
                }
                self.sharing_job(deadline,live,move|host,clock| {
                    host.sharing_read(Some(clock),|r,now| context.authorize(r,host.id,now))?;
                    match resource.kind {
                        Kind::Session=> {
                            let endpoint:local::Endpoint=local::load(&clock.runtime.join("node.json"))?;
                            let reply=local::call(&endpoint,local::Op::Read{session:resource.id,generation:resource.generation,cursor})?;
                            if !reply.ok { return error("Runtime read rejected"); }
                            let mut output:local::Output=serde_json::from_value(reply.value)?;
                            output.input_ready=None;
                            Ok(serde_json::to_value(output)?)
                        }
                        Kind::Inbox=>host.sharing_read(Some(clock),|r,now| {context.authorize(r,host.id,now)?;let messages:Vec<_>=r.messages.iter().filter(|m| m.resource==resource.id).collect();let next=r.resources.iter().find(|p|p.id==resource.id).ok_or("inbox missing")?.start;Ok(json!({"messages":messages.iter().filter(|m| m.sequence>=cursor).map(|m|json!({"sequence":m.sequence,"text":m.text})).collect::<Vec<_>>(),"next":next,"gap":cursor<messages.first().map_or(next,|m|m.sequence)}))}),
                        _=>error("resource does not provide output"),
                    }
                }).await
            }
            Action::Input { request, text } => {
                if text.len() > 256 {
                    return error("inbox text exceeds 256 UTF-8 bytes");
                }
                let digest = local::digest(text.as_bytes());
                self.sharing_job(deadline, live, move |host, clock| {
                    host.sharing_update(Some(clock), |r, now| {
                        context.authorize(r, host.id, now)?;
                        let (receipt, fresh) =
                            reserve(r, &context, &resource, Permission::Input, request, digest)?;
                        if fresh {
                            let inbox = r
                                .resources
                                .iter_mut()
                                .find(|p| p.id == resource.id)
                                .ok_or("inbox missing")?;
                            let sequence = inbox.start;
                            inbox.start = inbox
                                .start
                                .checked_add(1)
                                .ok_or("inbox sequence exhausted")?;
                            r.messages.push(Message {
                                sequence,
                                resource: resource.id,
                                request,
                                grant: context.grant,
                                text,
                            });
                            if r.messages.len() > 8 {
                                r.messages.remove(0);
                            }
                        }
                        Ok(receipt.public())
                    })
                })
                .await
            }
            Action::Receipt { request, operation } => {
                if !matches!(operation, Permission::Input | Permission::Egress) {
                    return error("invalid receipt operation");
                }
                self.sharing_job(deadline, live, move |host, clock| {
                    host.sharing_read(Some(clock), |r, now| {
                        context.authorize(r, host.id, now)?;
                        Ok(r.receipts
                            .iter()
                            .find(|v| {
                                v.grant == context.grant
                                    && v.request == request
                                    && v.resource == resource.id
                                    && v.operation == operation
                            })
                            .map_or(json!({"request":request,"state":"unknown"}), |v| v.public()))
                    })
                })
                .await
            }
            Action::Egress { request } => {
                let Kind::Exit { target } = resource.kind else {
                    return error("not a fixed exit");
                };
                let reservation = context.clone();
                let binding = resource.clone();
                let digest = local::digest(b"fixed-http-get-v1");
                let (receipt, fresh) = self
                    .sharing_job(deadline, live.clone(), move |host, clock| {
                        host.sharing_update(Some(clock), |r, now| {
                            reservation.authorize(r, host.id, now)?;
                            reserve(
                                r,
                                &reservation,
                                &binding,
                                Permission::Egress,
                                request,
                                digest,
                            )
                        })
                    })
                    .await?;
                if !fresh {
                    return Ok(json!({"receipt":receipt.public(),"bytes":[]}));
                }
                self.guest_check(context.clone(), deadline, live.clone())
                    .await?;
                let exchange_context = context.clone();
                let exchange_live = live.clone();
                let exchange = async move {
                    let mut socket = tokio::net::TcpStream::connect(target).await?;
                    self.guest_check(exchange_context, deadline, exchange_live)
                        .await?;
                    let query =
                        format!("GET / HTTP/1.0\r\nHost: {target}\r\nConnection: close\r\n\r\n");
                    socket.write_all(query.as_bytes()).await?;
                    socket.shutdown().await?;
                    let mut result = Vec::new();
                    socket.take(4097).read_to_end(&mut result).await?;
                    if result.len() > 4096 {
                        return error("fixed exit response oversized");
                    }
                    if !(result.starts_with(b"HTTP/1.0 200 ")
                        || result.starts_with(b"HTTP/1.1 200 "))
                    {
                        return error("fixed HTTP exit only accepts 200, never redirects");
                    }
                    Result::Ok(result)
                };
                tokio::pin!(exchange);
                let output = loop {
                    tokio::select! {
                        result=&mut exchange=>break result?,
                        _=tokio::time::sleep(Duration::from_millis(50))=>{self.guest_check(context.clone(),deadline,live.clone()).await?;}
                    }
                };
                let value = self
                    .sharing_job(deadline, live, move |host, clock| {
                        host.sharing_update(Some(clock), |r, now| {
                            context.authorize(r, host.id, now)?;
                            let receipt = r
                                .receipts
                                .iter_mut()
                                .find(|v| v.grant == context.grant && v.request == request)
                                .ok_or("receipt no longer retained")?;
                            receipt.state = "finished".into();
                            Ok(json!({"receipt":receipt.public(),"bytes":output}))
                        })
                    })
                    .await?;
                Ok(value)
            }
            Action::Inspect => error("unexpected inspect"),
        }
    }
    pub async fn guest_connect(
        &self,
        endpoint: &DirectEndpoint,
        peer: DeviceId,
        address: SocketAddr,
        grant: String,
    ) -> Result<GuestClient> {
        self.guest_connect_address(endpoint, peer, Address::Ip(address), grant)
            .await
    }
    pub async fn guest_connect_address(
        &self,
        endpoint: &DirectEndpoint,
        peer: DeviceId,
        address: Address,
        grant: String,
    ) -> Result<GuestClient> {
        if endpoint.id() != self.id
            || !endpoint.policy_matches(&self.network)
            || !local::valid_id(&grant)
        {
            return error("guest endpoint identity or grant invalid");
        }
        let connection = endpoint.connect_sharing_address(peer, address).await?;
        Ok(GuestClient {
            node: peer,
            subject: self.id,
            grant,
            connection,
        })
    }
}
fn reserve(
    record: &mut Record,
    context: &Context,
    resource: &Resource,
    operation: Permission,
    request: u64,
    digest: String,
) -> Result<(Receipt, bool)> {
    if request == 0 {
        return error("request sequence starts at one");
    }
    if let Some(previous) = record
        .receipts
        .iter()
        .find(|r| r.grant == context.grant && r.request == request)
    {
        if previous.resource != resource.id
            || previous.operation != operation
            || previous.digest != digest
        {
            return error("request ID reused with different operation or payload");
        }
        return Ok((previous.clone(), false));
    }
    let grant = record
        .grants
        .iter_mut()
        .find(|g| g.id == context.grant)
        .ok_or("grant missing")?;
    if request <= grant.highwater {
        return error("request is older than retained receipt; never replay");
    }
    grant.highwater = request;
    let receipt = Receipt {
        grant: context.grant.clone(),
        request,
        resource: resource.id.clone(),
        operation,
        digest,
        state: if operation == Permission::Input {
            "accepted"
        } else {
            "started"
        }
        .into(),
    };
    record.receipts.push(receipt.clone());
    if record.receipts.len() > 8 {
        record.receipts.remove(0);
    }
    Ok((receipt, true))
}

pub struct GuestClient {
    node: DeviceId,
    subject: DeviceId,
    grant: String,
    connection: khor_network::p2p::OpenedConnection,
}
impl GuestClient {
    pub async fn call(&self, command: Command) -> Result<Reply> {
        let deadline = Instant::now() + REQUEST;
        tokio::time::timeout(REQUEST, async {
            let permission = match command.action {
                Action::Input { .. } => Some(Permission::Input),
                Action::Egress { .. } => Some(Permission::Egress),
                _ => None,
            };
            if let Some(operation) = permission {
                let ready = self
                    .exchange(
                        Command {
                            target: command.target.clone(),
                            action: Action::Check { operation },
                        },
                        deadline,
                    )
                    .await?;
                if !ready.ok {
                    return Ok(ready);
                }
            }
            self.exchange(command, deadline).await
        })
        .await?
    }
    async fn exchange(&self, command: Command, deadline: Instant) -> Result<Reply> {
        self.connection.check_policy()?;
        let (mut send, mut recv) = self.connection.open_bi().await?;
        let within_ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(5000) as u64;
        if within_ms == 0 {
            return error("guest request expired");
        }
        let bytes = serde_json::to_vec(&Request {
            version: VERSION,
            grant: self.grant.clone(),
            command,
            within_ms,
        })?;
        if bytes.len() > FRAME {
            return error("guest frame oversized");
        }
        send.write_all(&bytes).await?;
        send.finish()?;
        let reply: Reply = serde_json::from_slice(&recv.read_to_end(REPLY).await?)?;
        if reply.version != VERSION
            || reply.node != self.node.to_string()
            || reply.subject != self.subject.to_string()
            || reply.grant != self.grant
        {
            return error("guest response binding mismatch");
        }
        Ok(reply)
    }
    pub fn close(&self) {
        self.connection
            .close(0u32.into(), b"guest view disconnected");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn hosts() -> (tempfile::TempDir, PeerHost, PeerHost) {
        let root = tempfile::tempdir().unwrap();
        let owner = PeerHost::initialize(&root.path().join("owner")).unwrap();
        let guest = PeerHost::initialize(&root.path().join("guest")).unwrap();
        (root, owner, guest)
    }
    #[test]
    fn each_grant_matches_subject_node_resource_generation_operation_and_deadline() {
        let (_root, owner, guest) = hosts();
        let resource = Resource {
            id: "inbox".into(),
            generation: "generation".into(),
            kind: Kind::Inbox,
            start: 0,
        };
        let mut record = Record {
            node: owner.id.to_string(),
            resources: vec![resource.clone()],
            ..Default::default()
        };
        record.grants.push(Grant {
            epoch: String::new(),
            id: "grant".into(),
            node: owner.id.to_string(),
            subject: guest.id.to_string(),
            issued_ms: 10,
            until_ms: 20,
            rights: BTreeSet::from([Permission::View]),
            resources: vec![resource],
            highwater: 0,
        });
        let target = Target {
            resource: "inbox".into(),
            generation: "generation".into(),
        };
        assert!(
            record
                .authorize(owner.id, guest.id, "grant", &target, Permission::View, 19)
                .is_ok()
        );
        for now in [9, 20, 21] {
            assert!(
                record
                    .authorize(owner.id, guest.id, "grant", &target, Permission::View, now)
                    .is_err()
            );
        }
        assert!(
            record
                .authorize(owner.id, owner.id, "grant", &target, Permission::View, 19)
                .is_err()
        );
        assert!(
            record
                .authorize(guest.id, guest.id, "grant", &target, Permission::View, 19)
                .is_err()
        );
        for permission in [Permission::Input, Permission::Export, Permission::Egress] {
            assert!(
                record
                    .authorize(owner.id, guest.id, "grant", &target, permission, 19)
                    .is_err()
            );
        }
        for target in [
            Target {
                resource: "sibling".into(),
                ..target.clone()
            },
            Target {
                generation: "old".into(),
                ..target.clone()
            },
        ] {
            assert!(
                record
                    .authorize(owner.id, guest.id, "grant", &target, Permission::View, 19)
                    .is_err()
            );
        }
        record.resources.clear();
        assert!(
            record
                .authorize(owner.id, guest.id, "grant", &target, Permission::View, 19)
                .is_err()
        );
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn expired_or_cancelled_queued_work_never_runs_an_inbox_mutation() {
        let (root, owner, guest) = hosts();
        let runtime = root.path().join("runtime");
        local::private_dir(&runtime).unwrap();
        let owner = owner.with_sharing(&runtime).unwrap();
        owner.publish_inbox("inbox").unwrap();
        let grant = owner
            .share_machine(
                guest.id,
                &["inbox".into()],
                BTreeSet::from([Permission::Input]),
                1,
            )
            .unwrap();
        let target: Target = serde_json::from_value(
            json!({"resource":"inbox","generation":grant["resources"][0]["generation"]}),
        )
        .unwrap();
        let live = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let deadline = Instant::now() + Duration::from_secs(4);
        let context = Context {
            peer: guest.id,
            grant: grant["id"].as_str().unwrap().into(),
            target: Some(target),
            permission: Some(Permission::Input),
            deadline,
            live: live.clone(),
        };
        let gate = owner.sharing.as_ref().unwrap();
        let all = gate.io.clone().acquire_many_owned(4).await.unwrap();
        let caller = owner.clone();
        let pending: tokio::task::JoinHandle<Result<()>> = tokio::spawn(async move {
            caller
                .sharing_job(deadline, live, move |host, clock| {
                    host.sharing_update(Some(clock), |record, now| {
                        context.authorize(record, host.id, now)?;
                        panic!("expired queued mutation reached execution")
                    })
                })
                .await
        });
        tokio::time::sleep(Duration::from_millis(1100)).await;
        drop(all);
        assert!(pending.await.unwrap().is_err());
        let live = Arc::new(std::sync::atomic::AtomicBool::new(false));
        assert!(
            owner
                .sharing_job(deadline, live, |_, _| -> Result<()> {
                    panic!("cancelled work ran")
                })
                .await
                .is_err()
        );
        assert_eq!(owner.inbox("inbox").unwrap(), json!([]));
    }
    #[test]
    fn sharing_records_do_not_allow_identity_rotation_after_marker_loss() {
        let (root, owner, _guest) = hosts();
        owner.publish_inbox("inbox").unwrap();
        let data = root.path().join("owner");
        std::fs::remove_file(data.join("identity.key")).unwrap();
        std::fs::remove_file(data.join("identity.id")).unwrap();
        assert!(PeerHost::initialize(&data).is_err());
    }
}
