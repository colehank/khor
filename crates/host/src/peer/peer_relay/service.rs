use super::*;
use std::{
    fs::File,
    sync::atomic::{AtomicBool, Ordering},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

mod check_io;

pub(in crate::peer) struct Gateway {
    _owner: Arc<File>,
    pub(in crate::peer) checks: check_io::CheckIo,
    clock: Arc<std::sync::Mutex<Clock>>,
    pub(in crate::peer) dialer: std::sync::Mutex<Option<khor_network::p2p::PeerRelayDialer>>,
}
#[derive(Clone)]
struct Clock {
    epoch: String,
    wall: u64,
    started: Instant,
}
impl Gateway {
    fn clock(clock: &std::sync::Mutex<Clock>, record: &PairRecord, now: u64) -> Result<Clock> {
        let epoch = &record
            .forwarding
            .as_ref()
            .ok_or("forwarding disabled")?
            .epoch;
        let mut clock = clock.lock().map_err(|_| "forwarding clock poisoned")?;
        // Only local administration can replace an epoch. Its transaction clears
        // every old grant; existing proofs keep their original epoch.
        if clock.epoch != *epoch {
            *clock = Clock {
                epoch: epoch.clone(),
                wall: now,
                started: Instant::now(),
            };
        }
        let expected = clock
            .wall
            .saturating_add(clock.started.elapsed().as_millis().try_into()?);
        if now.abs_diff(expected) > 2000 {
            return error("forwarding clock changed; reset forwarding epoch locally");
        }
        Ok(clock.clone())
    }
}

pub(in crate::peer) struct ClientAdmission(BTreeMap<String, String>);
impl ClientAdmission {
    pub(in crate::peer) fn check(&self, record: &PairRecord) -> Result<()> {
        if self.0.iter().any(|(id, nonce)| {
            !record.peers.contains(id) || record.admissions.get(id) != Some(nonce)
        }) {
            return error("carrier admission changed");
        }
        Ok(())
    }
}

pub(in crate::peer) struct Proof {
    grant: String,
    scope: Scope,
    middle: DeviceId,
    epoch: String,
    terminal_grant: String,
    deadline: Instant,
    live: Arc<AtomicBool>,
}
#[derive(Clone)]
pub(in crate::peer) struct Enforcement {
    proof: Arc<Proof>,
    epoch: String,
    wall: u64,
    started: Instant,
}
impl Enforcement {
    pub(in crate::peer) fn check(
        &self,
        record: &PairRecord,
        peer: DeviceId,
        scope: &terminal::Scope,
    ) -> Result<()> {
        let now = millis()?;
        if now.abs_diff(
            self.wall
                .saturating_add(self.started.elapsed().as_millis().try_into()?),
        ) > 2000
            || self.epoch != self.proof.epoch
        {
            return error("forwarding clock or gateway changed");
        }
        self.proof.check(record, peer, scope, now)
    }
    pub(in crate::peer) fn check_terminal(&self, id: &str) -> Result<()> {
        self.proof.check_terminal(id)
    }
}
impl Proof {
    pub(super) fn check(
        &self,
        record: &PairRecord,
        peer: DeviceId,
        scope: &terminal::Scope,
        now: u64,
    ) -> Result<()> {
        if !self.live.load(Ordering::Acquire)
            || Instant::now() >= self.deadline
            || peer.to_string() != self.scope.source
            || scope.session != self.scope.session
            || scope.generation != self.scope.generation
        {
            return error("forwarding scope ended or changed");
        }
        let forwarding = record.forwarding.as_ref().ok_or("forwarding disabled")?;
        if forwarding.epoch != self.epoch || now < forwarding.clock
            || !forwarding.grants.iter().any(|g| g.id == self.grant
                && g.allows(record, self.middle, &self.scope, now)
                && matches!(&g.role, Role::Target { terminal_grant } if *terminal_grant==self.terminal_grant)) {
            return error("forwarding grant changed or expired");
        }
        Ok(())
    }
    pub(super) fn check_terminal(&self, grant: &str) -> Result<()> {
        if grant != self.terminal_grant {
            return error("carrier cannot change terminal authorization");
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct GrantInfo {
    pub grant: String,
    pub scope: Scope,
    pub until_ms: u64,
}

fn millis() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}

fn admissions(
    record: &PairRecord,
    node: DeviceId,
    scope: &Scope,
    middle: &str,
) -> Result<BTreeMap<String, String>> {
    let mut result = BTreeMap::new();
    let me = node.to_string();
    for id in [&scope.source, &scope.target, middle] {
        if id == me {
            continue;
        }
        if !record.peers.contains(id) {
            return error("forwarding requires explicit device pairing");
        }
        result.insert(
            id.to_string(),
            record
                .admissions
                .get(id)
                .ok_or("pair this device explicitly before forwarding")?
                .clone(),
        );
    }
    Ok(result)
}

impl PeerHost {
    /// Explicit local service ownership. Metadata alone allocates no endpoint.
    pub fn with_peer_relay(mut self) -> Result<Self> {
        if self.sharing.is_some() || self.routing_endpoint.is_some() {
            return error("use the explicit terminal or forwarding-only entry");
        }
        let owner = Arc::new(self.store.peer_relay_gateway_lock()?);
        // Starting the service after a process restart must not revoke every
        // still-valid forwarding grant. The explicit `forward-reset` command
        // remains the owner-controlled fencing operation for suspend, clock
        // correction, or an intentional trust reset.
        let (epoch, now) = match self.store.read_record::<PairRecord>()? {
            Some(record) => match record.forwarding {
                Some(ref forwarding) => {
                    record.validate(self.id)?;
                    let epoch = forwarding.epoch.clone();
                    let now = millis()?;
                    self.edit_forwarding(|record| {
                        record
                            .forwarding
                            .as_mut()
                            .ok_or("forwarding service missing")?
                            .clock = now;
                        Ok(())
                    })?;
                    (epoch, now)
                }
                None => {
                    let epoch = khor_protocol::token()?;
                    let now = millis()?;
                    self.edit_forwarding(|record| {
                        record.forwarding = Some(Record {
                            epoch: epoch.clone(),
                            clock: now,
                            grants: Vec::new(),
                        });
                        Ok(())
                    })?;
                    (epoch, now)
                }
            },
            None => {
                let epoch = khor_protocol::token()?;
                let now = millis()?;
                self.edit_forwarding(|record| {
                    record.forwarding = Some(Record {
                        epoch: epoch.clone(),
                        clock: now,
                        grants: Vec::new(),
                    });
                    Ok(())
                })?;
                (epoch, now)
            }
        };
        self.forwarding = Some(Arc::new(Gateway {
            checks: check_io::CheckIo::new(owner.clone())?,
            _owner: owner,
            dialer: std::sync::Mutex::new(None),
            clock: Arc::new(std::sync::Mutex::new(Clock {
                epoch,
                wall: now,
                started: Instant::now(),
            })),
        }));
        Ok(self)
    }

    fn edit_forwarding<T>(&self, edit: impl FnOnce(&mut PairRecord) -> Result<T>) -> Result<T> {
        if self.store.identity()?.id() != self.id {
            return error("identity changed");
        }
        let mut output = None;
        self.store.update_record::<PairRecord>(|record| {
            if record.node.is_empty() {
                record.node = self.id.to_string();
            }
            record.validate(self.id)?;
            record.version = 2;
            output = Some(edit(record)?);
            record.validate(self.id)
        })?;
        output.ok_or_else(|| "forwarding administration produced no result".into())
    }

    fn forwarding_service_active(&self) -> Result<()> {
        match self.store.peer_relay_gateway_lock() {
            Ok(_unused) => error("start the explicit forwarding service first"),
            Err(error) if terminal::contended(error.as_ref()) => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn grant_forward_target(&self, config: TargetConfig, ttl_ms: u64) -> Result<GrantInfo> {
        self.forwarding_service_active()?;
        let middle = canonical(&config.middle)?.to_string();
        let scope = Scope {
            source: canonical(&config.source)?.to_string(),
            target: self.id.to_string(),
            session: config.session,
            generation: config.generation,
        };
        scope.validate()?;
        let snapshot: PairRecord = self.store.read_record()?.ok_or("pairing record missing")?;
        snapshot.validate(self.id)?;
        if !snapshot.terminals.iter().any(|g| {
            g.subject == scope.source
                && g.session == scope.session
                && g.generation == scope.generation
        }) {
            return error("grant this exact terminal separately first");
        }
        let _session = terminal::admin_session_lock(&self.store, &scope.session)?;
        self.edit_forwarding(|record| {
            let terminal_grant = record
                .terminals
                .iter()
                .find(|g| {
                    g.subject == scope.source
                        && g.session == scope.session
                        && g.generation == scope.generation
                })
                .ok_or("grant this exact terminal separately first")?
                .id
                .clone();
            self.insert_forwarding(
                record,
                scope,
                middle,
                Role::Target { terminal_grant },
                ttl_ms,
            )
        })
    }

    pub fn grant_forward_middle(&self, config: MiddleConfig, ttl_ms: u64) -> Result<GrantInfo> {
        self.forwarding_service_active()?;
        validate_hint(&config.target_hint)?;
        let scope = Scope {
            source: canonical(&config.source)?.to_string(),
            target: canonical(&config.target)?.to_string(),
            session: config.session,
            generation: config.generation,
        };
        self.edit_forwarding(|record| {
            self.insert_forwarding(
                record,
                scope,
                self.id.to_string(),
                Role::Middle {
                    hint: config.target_hint,
                    target_grant: config.target_grant,
                },
                ttl_ms,
            )
        })
    }

    fn insert_forwarding(
        &self,
        record: &mut PairRecord,
        scope: Scope,
        middle: String,
        role: Role,
        ttl_ms: u64,
    ) -> Result<GrantInfo> {
        if ttl_ms == 0 || ttl_ms > MAX_TTL {
            return error("forwarding TTL must be 1..300000 ms");
        }
        let issued = millis()?;
        let grant = Grant {
            id: khor_protocol::token()?,
            admissions: admissions(record, self.id, &scope, &middle)?,
            scope,
            middle,
            issued,
            until: issued
                .checked_add(ttl_ms)
                .ok_or("forwarding expiry overflow")?,
            role,
        };
        grant.validate(self.id)?;
        let forwarding = record
            .forwarding
            .as_mut()
            .ok_or("forwarding service not initialized")?;
        if issued < forwarding.clock {
            return error("forwarding clock moved backwards");
        }
        forwarding.grants.retain(|g| g.until > issued);
        if forwarding.grants.len() >= MAX_GRANTS {
            return error("too many forwarding grants");
        }
        forwarding.clock = issued;
        let info = GrantInfo {
            grant: grant.id.clone(),
            scope: grant.scope.clone(),
            until_ms: grant.until,
        };
        forwarding.grants.push(grant);
        Ok(info)
    }

    pub fn revoke_forward(&self, id: &str) -> Result<()> {
        if !khor_protocol::valid_id(id) {
            return error("invalid forwarding grant ID");
        }
        let record: PairRecord = self.store.read_record()?.ok_or("pairing record missing")?;
        record.validate(self.id)?;
        let sessions: BTreeSet<_> = record
            .forwarding
            .iter()
            .flat_map(|r| &r.grants)
            .filter(|g| g.id == id && matches!(g.role, Role::Target { .. }))
            .map(|g| g.scope.session.clone())
            .collect();
        let _locks: Vec<_> = sessions
            .iter()
            .map(|s| terminal::admin_session_lock(&self.store, s))
            .collect::<Result<_>>()?;
        self.edit_forwarding(|record| {
            if let Some(forwarding) = &mut record.forwarding {
                forwarding.grants.retain(|g| g.id != id);
            }
            Ok(())
        })
    }

    /// Local owner recovery after suspend or a wall-clock correction. All old
    /// forwarding grants end, without changing pairing or terminal grants.
    pub fn reset_forward_epoch(&self) -> Result<()> {
        self.forwarding_service_active()?;
        let now = millis()?;
        let epoch = khor_protocol::token()?;
        self.edit_forwarding(|record| {
            record.forwarding = Some(Record {
                epoch,
                clock: now,
                grants: Vec::new(),
            });
            Ok(())
        })
    }
    pub(in crate::peer) fn forward_deadline(&self) -> Option<Instant> {
        self.forward_context.as_ref().map(|p| p.deadline)
    }
    pub(in crate::peer) fn forward_enforcement(&self) -> Result<Option<Enforcement>> {
        let Some(proof) = &self.forward_context else {
            return Ok(None);
        };
        let gateway = self
            .forwarding
            .as_ref()
            .ok_or("forwarding gateway missing")?;
        let clock = gateway
            .clock
            .lock()
            .map_err(|_| "forwarding clock poisoned")?
            .clone();
        Ok(Some(Enforcement {
            proof: proof.clone(),
            epoch: clock.epoch,
            wall: clock.wall,
            started: clock.started,
        }))
    }
    pub(in crate::peer) fn check_forward_scope(
        &self,
        peer: DeviceId,
        scope: &terminal::Scope,
    ) -> Result<()> {
        if let Some(proof) = &self.forward_context
            && (!proof.live.load(Ordering::Acquire)
                || Instant::now() >= proof.deadline
                || peer.to_string() != proof.scope.source
                || scope.session != proof.scope.session
                || scope.generation != proof.scope.generation)
        {
            return error("carrier scope changed or expired");
        }
        Ok(())
    }
    pub(in crate::peer) async fn forward_response_allowed(
        &self,
        peer: DeviceId,
        scope: terminal::Scope,
        deadline: Instant,
        live: Arc<AtomicBool>,
    ) -> Result<()> {
        let Some(enforcement) = self.forward_enforcement()? else {
            return Ok(());
        };
        let store = self.store.clone();
        let node = self.id;
        self.record_io(move || {
            if Instant::now() >= deadline
                || !live.load(Ordering::Acquire)
                || store.identity()?.id() != node
            {
                return error("carrier response expired or cancelled");
            }
            let record: PairRecord = store.read_record()?.ok_or("pairing record missing")?;
            record.validate(node)?;
            if Instant::now() >= deadline || !live.load(Ordering::Acquire) {
                return error("carrier response expired or cancelled");
            }
            enforcement.check(&record, peer, &scope)
        })
        .await
    }
}

mod wire;
pub use wire::RelayedTerminal;

// Unix gateway fixtures initialize their private directories from mode bits.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn wake_requires_new_epoch_without_restarting_gateway_or_pairing() {
        let directory = tempfile::tempdir().unwrap();
        let host = PeerHost::initialize(&directory.path().join("peer"))
            .unwrap()
            .with_peer_relay()
            .unwrap();
        let gateway = host.forwarding.as_ref().unwrap();
        let mut record: PairRecord = host.store.read_record().unwrap().unwrap();
        let old = record.forwarding.as_ref().unwrap().epoch.clone();
        assert!(Gateway::clock(&gateway.clock, &record, millis().unwrap()).is_ok());
        gateway.clock.lock().unwrap().wall -= 3001;
        assert!(Gateway::clock(&gateway.clock, &record, millis().unwrap()).is_err());
        host.reset_forward_epoch().unwrap();
        record = host.store.read_record().unwrap().unwrap();
        assert!(record.forwarding.as_ref().unwrap().grants.is_empty());
        assert_ne!(record.forwarding.as_ref().unwrap().epoch, old);
        assert!(Gateway::clock(&gateway.clock, &record, millis().unwrap()).is_ok());
        assert!(
            host.store.peer_relay_gateway_lock().is_err(),
            "reset released the unique service owner"
        );
    }
    #[test]
    fn restarting_forwarding_service_preserves_epoch() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("peer");
        let first = PeerHost::initialize(&path)
            .unwrap()
            .with_peer_relay()
            .unwrap();
        let record: PairRecord = first.store.read_record().unwrap().unwrap();
        let epoch = record.forwarding.as_ref().unwrap().epoch.clone();
        drop(first);

        let second = PeerHost::initialize(&path)
            .unwrap()
            .with_peer_relay()
            .unwrap();
        let record: PairRecord = second.store.read_record().unwrap().unwrap();
        assert_eq!(record.forwarding.as_ref().unwrap().epoch, epoch);
        assert!(second.store.peer_relay_gateway_lock().is_err());
    }
    #[test]
    fn all_sessions_and_handles_share_eight_slots_and_reclaim_closed_owners() {
        let directory = tempfile::tempdir().unwrap();
        let store = PrivateStore::initialize(&directory.path().join("peer")).unwrap();
        let mut slots = (0..8)
            .map(|_| store.peer_relay_slot().unwrap())
            .collect::<Vec<_>>();
        let other = PrivateStore::open(&directory.path().join("peer")).unwrap();
        assert!(other.peer_relay_slot().is_err());
        slots.pop();
        let replacement = other.peer_relay_slot().unwrap();
        assert!(store.peer_relay_slot().is_err());
        drop(slots);
        drop(replacement);
        let _all = (0..8)
            .map(|_| other.peer_relay_slot().unwrap())
            .collect::<Vec<_>>();
        assert!(other.peer_relay_slot().is_err());
    }
}
