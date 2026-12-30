//! Observe executor output outside administration serialization; commit only
//! after rechecking the original request and in-memory owner under its lock.
use super::*;
use std::sync::{Arc, atomic::Ordering};

struct Owner {
    view: Option<(View, ViewLease)>,
    writer: Option<(usize, String)>,
}
impl Owner {
    fn writer(registry: &Registry, key: &View, now: Instant) -> Option<(usize, String)> {
        let writer = registry
            .writers
            .get(&key.session)
            .filter(|writer| writer.view.same_scope(key))?;
        registry
            .write_epochs
            .get(&key.grant)
            .filter(|epoch| epoch.view == writer.view && epoch.until > now)
            .map(|epoch| (writer.connection, epoch.value.clone()))
    }
    fn capture(registry: &Registry, connection: usize, key: &View, now: Instant) -> Result<Self> {
        let tracked = registry
            .connections
            .get(&connection)
            .ok_or("read connection ended")?;
        if !tracked.pending || tracked.connection.close_reason().is_some() {
            return error("read connection ended");
        }
        let view = tracked
            .views
            .iter()
            .filter(|(view, _)| view.same_scope(key))
            .max_by_key(|(view, _)| view.write)
            .map(|(view, lease)| (view.clone(), *lease));
        if view.as_ref().is_some_and(|(_, lease)| now >= lease.until) {
            return error("read view expired");
        }
        let writer = Self::writer(registry, key, now);
        if view.as_ref().is_some_and(|(view, _)| view.write)
            && writer
                .as_ref()
                .is_none_or(|(owner, _)| *owner != connection)
        {
            return error("read writer ownership ended");
        }
        if tracked.retiring
            && view.is_none()
            && writer
                .as_ref()
                .is_some_and(|(owner, _)| *owner != connection)
        {
            return error("read cannot restore a superseded view");
        }
        Ok(Self { view, writer })
    }
    fn validate(
        &self,
        registry: &Registry,
        connection: usize,
        key: &View,
        now: Instant,
    ) -> Result<()> {
        let current = Self::capture(registry, connection, key, now)?;
        if current.writer != self.writer {
            return error("read writer changed");
        }
        if let Some((view, lease)) = &self.view
            && (now >= lease.until
                || registry
                    .connections
                    .get(&connection)
                    .and_then(|tracked| tracked.views.get(view))
                    .is_none_or(|current| {
                        now >= current.until || current.instance != lease.instance
                    }))
        {
            return error("read view ended");
        }
        Ok(())
    }
}

pub(super) fn current_view(
    registry: &Registry,
    connection: usize,
    key: &View,
    now: Instant,
) -> Result<()> {
    if Owner::capture(registry, connection, key, now)?
        .view
        .is_none()
    {
        return error("read view no longer active");
    }
    Ok(())
}

pub(super) struct Completion {
    peer: DeviceId,
    connection: usize,
    scope: Scope,
    grant: String,
    deadline: Instant,
    live: Arc<std::sync::atomic::AtomicBool>,
    owner: Owner,
}
impl Completion {
    pub(super) fn capture(
        registry: &Registry,
        peer: DeviceId,
        connection: usize,
        scope: Scope,
        grant: String,
        deadline: Instant,
        live: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Self> {
        let owner = Owner::capture(
            registry,
            connection,
            &View::new(&scope, &grant, peer, false),
            Instant::now(),
        )?;
        Ok(Self {
            peer,
            connection,
            scope,
            grant,
            deadline,
            live,
            owner,
        })
    }
}
impl PeerHost {
    pub(super) async fn complete_observed_read(&self, proof: Completion) -> Result<()> {
        // Reacquire only authorization serialization. No Node operation repeats.
        let session_lock = self
            .terminal_lock(proof.peer, &proof.scope, proof.deadline, &proof.live)
            .await?;
        let permit =
            tokio::time::timeout_at(proof.deadline.into(), self.io.clone().acquire_owned())
                .await??;
        let store = self.store.clone();
        let node = self.id;
        let gateway = self.terminal.clone().ok_or("terminal disabled")?;
        #[cfg(feature = "peer-relay")]
        let forwarding = self.forward_enforcement()?;
        tokio::task::spawn_blocking(move || {
            let (_session, _permit) = (session_lock, permit);
            let record: PairRecord = store.read_record()?.ok_or("not paired")?;
            record.validate(node)?;
            #[cfg(feature = "peer-relay")]
            if let Some(check) = &forwarding {
                check.check(&record, proof.peer, &proof.scope)?;
                check.check_terminal(&proof.grant)?;
            }
            if Instant::now() >= proof.deadline
                || !proof.live.load(Ordering::Acquire)
                || store.identity()?.id() != node
                || !record.peers.contains(&proof.peer.to_string())
                || !record.terminals.iter().any(|grant| {
                    grant.id == proof.grant && grant.allows(proof.peer, &proof.scope, false)
                })
                || session(&gateway.runtime, &proof.scope.session)?.generation
                    != proof.scope.generation
            {
                return error("read authorization changed or expired");
            }
            let key = View::new(&proof.scope, &proof.grant, proof.peer, false);
            let mut registry = gateway
                .active
                .lock()
                .map_err(|_| "writer registry poisoned")?;
            let now = Instant::now();
            proof
                .owner
                .validate(&registry, proof.connection, &key, now)?;
            if Instant::now() >= proof.deadline || !proof.live.load(Ordering::Acquire) {
                return error("read cancelled before publication");
            }
            registry.add_view(proof.connection, key, true)
        })
        .await?
    }
}

#[cfg(all(test, unix))]
pub(super) fn check_original_owner_for_test(
    registry: &mut Registry,
    connection: usize,
    key: &View,
    captured: Instant,
    observed: Instant,
    change: impl FnOnce(&mut Registry),
) -> Result<()> {
    let owner = Owner::capture(registry, connection, key, captured)?;
    change(registry);
    owner.validate(registry, connection, key, observed)
}
