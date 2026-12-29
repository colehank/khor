//! Routing policy and bounded outcome journal live only on their owning device.
use super::*;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExitInfo {
    pub node: String,
    pub resource: String,
    pub generation: String,
    pub target: SocketAddr,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteInfo {
    pub node: String,
    pub resource: String,
    pub generation: String,
    pub exit: ExitInfo,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Access {
    subject: String,
    admission: String,
    epoch: String,
    issued: u64,
    until: u64,
    id: String,
}
impl Access {
    pub(super) fn fingerprint(&self) -> Result<String> {
        Ok(khor_protocol::digest(&serde_json::to_vec(&(
            "routing-body-authority-v2",
            self,
        ))?))
    }
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Delegation {
    access: Access,
    actor: String,
    operation: String,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Exit {
    info: ExitInfo,
    grants: Vec<Delegation>,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Route {
    pub info: RouteInfo,
    pub address: String,
    grants: Vec<Access>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    #[serde(default = "legacy_version", skip_serializing_if = "is_legacy")]
    journal_version: u32,
    node: String,
    epoch: String,
    exits: Vec<Exit>,
    routes: Vec<Route>,
}
fn legacy_version() -> u32 {
    1
}
fn is_legacy(version: &u32) -> bool {
    *version == 1
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            journal_version: 1,
            node: String::new(),
            epoch: String::new(),
            exits: vec![],
            routes: vec![],
        }
    }
}

fn canonical_id(text: &str) -> bool {
    text.parse::<DeviceId>()
        .is_ok_and(|id| id.to_string() == text)
}
fn valid_access(access: &Access, epoch: &str) -> bool {
    canonical_id(&access.subject)
        && khor_protocol::valid_id(&access.admission)
        && khor_protocol::valid_id(&access.id)
        && access.epoch == epoch
        && access.issued < access.until
        && access.until - access.issued <= 86_400_000
}
fn valid_target(target: SocketAddr) -> bool {
    target.port() != 0 && !target.ip().is_unspecified() && !target.ip().is_multicast()
}
pub(super) fn valid_exit(info: &ExitInfo) -> bool {
    canonical_id(&info.node)
        && khor_protocol::valid_id(&info.resource)
        && khor_protocol::valid_id(&info.generation)
        && valid_target(info.target)
}
pub(super) fn valid_route(info: &RouteInfo) -> bool {
    canonical_id(&info.node)
        && khor_protocol::valid_id(&info.resource)
        && khor_protocol::valid_id(&info.generation)
        && valid_exit(&info.exit)
        && info.node != info.exit.node
}

impl PeerHost {
    pub(super) fn journal_version(&self) -> Result<u32> {
        Ok(self.routing_load()?.journal_version)
    }
    pub(super) fn mark_journal_v2(&self) -> Result<()> {
        if self.journal_version()? != 2 {
            self.routing_edit(|p| {
                p.journal_version = 2;
                Ok(())
            })?;
        }
        Ok(())
    }
    pub(super) fn attach_local_routing(&mut self, endpoint: Arc<DirectEndpoint>) -> Result<()> {
        if endpoint.id() != self.id || !endpoint.policy_matches(&self.network) {
            return error("local routing endpoint identity or policy mismatch");
        }
        let policy = self.routing_load()?;
        self.live_routing(&policy, false)?;
        self.routing_epoch = Arc::new(std::sync::Mutex::new(Some(policy.epoch)));
        self.routing_endpoint = Some(endpoint);
        Ok(())
    }
    fn routing_root(&self) -> Result<&Path> {
        self.catalog_root
            .as_deref()
            .ok_or_else(|| "routing private directory missing".into())
    }
    fn routing_load(&self) -> Result<Policy> {
        let root = self.routing_root()?;
        PrivateStore::open(root)?;
        let path = root.join("routing-policy.json");
        let policy: Policy = match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Policy {
                    node: self.id.to_string(),
                    ..Default::default()
                });
            }
            Err(e) => return Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > 256 * 1024 => {
                return error("invalid routing policy file");
            }
            Ok(_) => khor_protocol::load(&path)?,
        };
        if !matches!(policy.journal_version, 1 | 2)
            || policy.node != self.id.to_string()
            || (!policy.epoch.is_empty() && !khor_protocol::valid_id(&policy.epoch))
            || policy.exits.len() > 16
            || policy.routes.len() > 16
        {
            return error("invalid routing policy");
        }
        let mut exits = BTreeSet::new();
        for exit in &policy.exits {
            if !valid_exit(&exit.info)
                || exit.info.node != policy.node
                || !exits.insert(&exit.info.resource)
                || exit.grants.len() > 128
            {
                return error("invalid fixed exit");
            }
            let mut grants = BTreeSet::new();
            for grant in &exit.grants {
                if !valid_access(&grant.access, &policy.epoch)
                    || !canonical_id(&grant.actor)
                    || grant.operation != "connect"
                    || !grants.insert((&grant.access.subject, &grant.actor))
                {
                    return error("invalid delegated exit grant");
                }
            }
        }
        let mut routes = BTreeSet::new();
        for route in &policy.routes {
            if route.info.node != policy.node
                || !khor_protocol::valid_id(&route.info.resource)
                || !khor_protocol::valid_id(&route.info.generation)
                || !valid_exit(&route.info.exit)
                || !routes.insert(&route.info.resource)
                || route.address.parse::<Address>().is_err()
                || route.grants.len() > 128
            {
                return error("invalid execution route");
            }
            let mut subjects = BTreeSet::new();
            for grant in &route.grants {
                if !valid_access(grant, &policy.epoch) || !subjects.insert(&grant.subject) {
                    return error("invalid route grant");
                }
            }
        }
        Ok(policy)
    }

    fn routing_edit<T>(&self, change: impl FnOnce(&mut Policy) -> Result<T>) -> Result<T> {
        let root = self.routing_root()?;
        let _lock = routing_lock(root.join("routing-admin.lock"))?;
        let mut policy = self.routing_load()?;
        let result = change(&mut policy)?;
        if serde_json::to_vec(&policy)?.len() > 256 * 1024 {
            return error("routing policy budget exceeded");
        }
        khor_protocol::save(&root.join("routing-policy.json"), &policy)?;
        Ok(result)
    }

    pub(super) fn start_routing_service(&mut self) -> Result<()> {
        let owner = khor_protocol::lock(&self.routing_root()?.join("routing-gateway.lock"))?;
        let epoch = khor_protocol::token()?;
        self.routing_edit(|policy| {
            policy.epoch = epoch.clone();
            for exit in &mut policy.exits {
                exit.grants.clear();
            }
            for route in &mut policy.routes {
                route.grants.clear();
            }
            Ok(())
        })?;
        *self
            .routing_epoch
            .lock()
            .map_err(|_| "routing epoch poisoned")? = Some(epoch);
        self.routing_owner = Some(Arc::new(owner));
        Ok(())
    }

    fn live_routing(&self, policy: &Policy, service: bool) -> Result<()> {
        match khor_protocol::lock(&self.routing_root()?.join("routing-gateway.lock")) {
            Err(e) if terminal::contended(e.as_ref()) => {}
            _ => return error("routing service not running"),
        }
        if policy.epoch.is_empty()
            || (service
                && self
                    .routing_epoch
                    .lock()
                    .map_err(|_| "routing epoch poisoned")?
                    .as_deref()
                    != Some(policy.epoch.as_str()))
        {
            return error("routing service epoch changed");
        }
        Ok(())
    }

    pub(super) fn admission(&self, peer: DeviceId) -> Result<String> {
        self.paired_admission(peer)?
            .ok_or_else(|| "routing peer not paired".into())
    }

    /// Only a validated record can establish an explicit absence. A missing,
    /// unreadable or malformed store is not evidence of a revocation.
    pub(super) fn paired_admission(&self, peer: DeviceId) -> Result<Option<String>> {
        if peer == self.id {
            return Ok(Some("owner".into()));
        }
        let record: PairRecord = self.store.read_record()?.ok_or("not paired")?;
        record.validate(self.id)?;
        if !record.peers.contains(&peer.to_string()) {
            return Ok(None);
        }
        record
            .admissions
            .get(&peer.to_string())
            .cloned()
            .map(Some)
            .ok_or_else(|| "routing admission missing".into())
    }

    fn new_access(&self, subject: DeviceId, epoch: &str, ttl: u64) -> Result<Access> {
        if ttl == 0 || ttl > 86_400_000 {
            return error("routing grant lifetime limit");
        }
        if subject != self.id {
            self.store.update_record::<PairRecord>(|record| {
                record.validate(self.id)?;
                if !record.peers.contains(&subject.to_string()) {
                    return error("routing subject not paired");
                }
                record
                    .admissions
                    .entry(subject.to_string())
                    .or_insert(khor_protocol::token()?);
                record.version = 2;
                Ok(())
            })?;
        }
        let issued = self.catalog_minimum()?;
        Ok(Access {
            subject: subject.to_string(),
            admission: self.admission(subject)?,
            epoch: epoch.into(),
            issued,
            until: issued.checked_add(ttl).ok_or("time overflow")?,
            id: khor_protocol::token()?,
        })
    }

    fn access_allowed(&self, access: &Access, peer: DeviceId, epoch: &str) -> Result<bool> {
        let now = self.catalog_minimum()?;
        Ok(valid_access(access, epoch)
            && access.subject == peer.to_string()
            && access.admission == self.admission(peer)?
            && access.issued <= now
            && now < access.until)
    }

    pub fn publish_route_exit(&self, id: &str, target: SocketAddr) -> Result<ExitInfo> {
        if !khor_protocol::valid_id(id) || !valid_target(target) {
            return error("invalid fixed exit destination");
        }
        let info = ExitInfo {
            node: self.id.to_string(),
            resource: id.into(),
            generation: khor_protocol::token()?,
            target,
        };
        self.routing_edit(|policy| {
            policy.exits.retain(|exit| exit.info.resource != id);
            if policy.exits.len() == 16 {
                return error("exit publication capacity");
            }
            policy.exits.push(Exit {
                info: info.clone(),
                grants: vec![],
            });
            Ok(info)
        })
    }

    pub fn publish_execution_route(
        &self,
        id: &str,
        exit: ExitInfo,
        address: &str,
    ) -> Result<RouteInfo> {
        if !khor_protocol::valid_id(id) || !valid_exit(&exit) || exit.node == self.id.to_string() {
            return error("invalid independent exit selection");
        }
        address.parse::<Address>()?;
        let info = RouteInfo {
            node: self.id.to_string(),
            resource: id.into(),
            generation: khor_protocol::token()?,
            exit,
        };
        self.routing_edit(|policy| {
            policy.routes.retain(|route| route.info.resource != id);
            if policy.routes.len() == 16 {
                return error("route publication capacity");
            }
            policy.routes.push(Route {
                info: info.clone(),
                address: address.into(),
                grants: vec![],
            });
            Ok(info)
        })
    }

    /// C explicitly names both the authenticated executor B and original actor A.
    pub fn grant_route_exit(
        &self,
        id: &str,
        executor: DeviceId,
        actor: DeviceId,
        ttl: u64,
    ) -> Result<()> {
        let policy = self.routing_load()?;
        self.live_routing(&policy, false)?;
        let grant = if ttl == 0 {
            None
        } else {
            Some(Delegation {
                access: self.new_access(executor, &policy.epoch, ttl)?,
                actor: actor.to_string(),
                operation: "connect".into(),
            })
        };
        self.routing_edit(|current| {
            if current.epoch != policy.epoch {
                return error("routing epoch changed");
            }
            let exit = current
                .exits
                .iter_mut()
                .find(|e| e.info.resource == id)
                .ok_or("exit not published")?;
            if policy
                .exits
                .iter()
                .find(|e| e.info.resource == id)
                .map(|e| &e.info)
                != Some(&exit.info)
            {
                return error("exit generation changed");
            }
            exit.grants.retain(|g| {
                g.access.subject != executor.to_string() || g.actor != actor.to_string()
            });
            if let Some(grant) = grant {
                if exit.grants.len() == 128 {
                    return error("exit grant capacity");
                }
                exit.grants.push(grant);
            }
            Ok(())
        })
    }

    pub fn grant_execution_route(&self, id: &str, actor: DeviceId, ttl: u64) -> Result<()> {
        let policy = self.routing_load()?;
        self.live_routing(&policy, false)?;
        let grant = if ttl == 0 {
            None
        } else {
            Some(self.new_access(actor, &policy.epoch, ttl)?)
        };
        self.routing_edit(|current| {
            if current.epoch != policy.epoch {
                return error("routing epoch changed");
            }
            let route = current
                .routes
                .iter_mut()
                .find(|r| r.info.resource == id)
                .ok_or("route not published")?;
            if policy
                .routes
                .iter()
                .find(|r| r.info.resource == id)
                .map(|r| &r.info)
                != Some(&route.info)
            {
                return error("route generation changed");
            }
            route.grants.retain(|g| g.subject != actor.to_string());
            if let Some(grant) = grant {
                if route.grants.len() == 128 {
                    return error("route grant capacity");
                }
                route.grants.push(grant);
            }
            Ok(())
        })
    }

    pub(super) fn route_ticket(
        &self,
        actor: DeviceId,
        id: &str,
        generation: &str,
    ) -> Result<(Route, Access)> {
        let policy = self.routing_load()?;
        self.live_routing(&policy, true)?;
        let mut route = policy
            .routes
            .into_iter()
            .find(|r| r.info.resource == id && r.info.generation == generation)
            .ok_or("selected route unavailable")?;
        let access = route
            .grants
            .iter()
            .find(|g| {
                self.access_allowed(g, actor, &policy.epoch)
                    .unwrap_or(false)
            })
            .cloned()
            .ok_or("execution route denied")?;
        route
            .grants
            .retain(|grant| grant.subject == actor.to_string());
        Ok((route, access))
    }

    pub(super) fn exit_ticket(
        &self,
        executor: DeviceId,
        actor: DeviceId,
        selected: &ExitInfo,
    ) -> Result<String> {
        let policy = self.routing_load()?;
        self.live_routing(&policy, true)?;
        let exit = policy
            .exits
            .iter()
            .find(|e| e.info == *selected)
            .ok_or("selected exit unavailable")?;
        let grant = exit
            .grants
            .iter()
            .find(|g| {
                g.actor == actor.to_string()
                    && g.operation == "connect"
                    && self
                        .access_allowed(&g.access, executor, &policy.epoch)
                        .unwrap_or(false)
            })
            .ok_or("delegated exit denied")?;
        Ok(serde_json::to_string(grant)?)
    }

    pub fn execution_routes(&self, actor: DeviceId) -> Result<Vec<RouteInfo>> {
        let policy = self.routing_load()?;
        self.live_routing(&policy, true)?;
        let mut routes = Vec::new();
        for route in policy.routes {
            if route.grants.iter().any(|g| {
                self.access_allowed(g, actor, &policy.epoch)
                    .unwrap_or(false)
            }) {
                routes.push(route.info);
            }
        }
        Ok(routes)
    }
    // Same-user metadata only. A configured reference grants no browser access;
    // the existing endpoint must independently confirm C's A/A connect grant.
    #[cfg(unix)]
    pub(super) fn browser_references(&self) -> Result<Vec<(String, ExitInfo, String)>> {
        let policy = self.routing_load()?;
        self.live_routing(&policy, true)?;
        Ok(policy
            .routes
            .into_iter()
            .map(|route| (route.info.resource, route.info.exit, route.address))
            .collect())
    }
}

pub(super) fn routing_lock(path: PathBuf) -> Result<std::fs::File> {
    let deadline = std::time::Instant::now() + REQUEST;
    loop {
        match khor_protocol::lock(&path) {
            Ok(lock) => return Ok(lock),
            Err(e) if terminal::contended(e.as_ref()) && std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Err(e) => return Err(e),
        }
    }
}
