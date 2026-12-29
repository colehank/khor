//! Mobile enrollment is an explicit local administrator action. A candidate
//! can prove mutual identity but never receives a PeerClient or any resources.
use super::session::Refused;
mod review;
use khor_host::peer::{DeviceId, NetworkConfig, PeerHost, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Action {
    Identity,
    Initialize,
    Peers {
        actor: String,
        offset: usize,
    },
    Preview {
        actor: String,
        node: String,
        bind: String,
        hint: String,
    },
    Confirm {
        actor: String,
        node: String,
        proposal: u64,
    },
    Cancel {
        actor: String,
        node: String,
        proposal: u64,
    },
    Remove {
        actor: String,
        node: String,
    },
    Review {
        actor: String,
        node: String,
        bind: String,
        hint: String,
        query: review::Query,
    },
    Catalog {
        actor: String,
        node: String,
        bind: String,
        hint: String,
        cursor: Option<Cursor>,
    },
}

impl Action {
    pub(super) fn route(&self) -> Option<(&str, &str)> {
        match self {
            Self::Preview { bind, hint, .. }
            | Self::Catalog { bind, hint, .. }
            | Self::Review { bind, hint, .. } => Some((bind, hint)),
            _ => None,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cursor {
    position: usize,
    snapshot: String,
}

const TTL: Duration = Duration::from_secs(60);
struct Pending {
    store: PathBuf,
    actor: DeviceId,
    node: DeviceId,
    proposal: u64,
    started: Instant,
    verified: bool,
}

impl Pending {
    fn valid(&self, proposal: u64, now: Instant) -> bool {
        self.verified
            && self.proposal == proposal
            && now
                .checked_duration_since(self.started)
                .is_some_and(|duration| duration < TTL)
    }
}

// One in-flight confirmation in the native host. Replacing a preview, revoking
// a peer or leaving the scene invalidates the previous proposal, never a grant.
static PROPOSAL: Mutex<Option<Pending>> = Mutex::new(None);
fn proposal() -> Result<MutexGuard<'static, Option<Pending>>> {
    PROPOSAL
        .lock()
        .map_err(|_| "proposal lock unavailable".into())
}

fn actor(store: &Path, actor: &str) -> Result<PeerHost> {
    let host = PeerHost::open(store)?;
    if actor != host.id().to_string() {
        return Err(Refused.into());
    }
    Ok(host)
}

fn target(host: &PeerHost, node: &str) -> Result<DeviceId> {
    let id: DeviceId = node.parse().map_err(|_| Refused)?;
    if id.to_string() != node || host.id() == id {
        return Err(Refused.into());
    }
    Ok(id)
}

fn matches(p: &Pending, store: &Path, host: &PeerHost, node: DeviceId) -> bool {
    p.store == store && p.actor == host.id() && p.node == node
}

async fn preview(
    store: &Path,
    host: PeerHost,
    node: DeviceId,
    bind: String,
    hint: String,
    id: u64,
) -> Result<Value> {
    if host.paired_ids()?.contains(&node.to_string()) {
        return Err(Refused.into());
    }
    let bind = bind.parse().map_err(|_| Refused)?;
    let hint = hint.parse().map_err(|_| Refused)?;
    *proposal()? = Some(Pending {
        store: store.to_owned(),
        actor: host.id(),
        node,
        proposal: id,
        started: Instant::now(),
        verified: false,
    });
    let result = host.verify_pair_candidate(node, bind, hint).await;
    let mut slot = proposal()?;
    let pending = slot.as_mut().filter(|p| p.proposal == id).ok_or(Refused)?;
    if let Err(error) = result {
        *slot = None;
        return Err(error);
    }
    pending.verified = true;
    pending.started = Instant::now();
    Ok(json!({"proposal":id,"seconds":TTL.as_secs()}))
}

async fn catalog(
    host: PeerHost,
    node: DeviceId,
    bind: String,
    hint: String,
    cursor: Option<Cursor>,
) -> Result<Value> {
    if !host.paired_ids()?.contains(&node.to_string()) {
        return Err(Refused.into());
    }
    let hint = hint.parse().map_err(|_| Refused)?;
    let endpoint = host
        .bind_address(bind.parse().map_err(|_| Refused)?)
        .await?;
    let result = async {
        let client = host.connect_address(&endpoint, node, hint).await?;
        let response = client.catalog().await;
        client.close();
        response
    }
    .await;
    endpoint.close().await;
    let reply = result?;
    // Avoid sending private resource paths, raw catalog clocks, quotas or
    // capabilities unrelated to this picker over the bridge.
    let entries = reply
        .entries
        .into_iter()
        .filter(|e| e.kind == "session" || (reply.sources_confirmed && e.kind == "file"))
        .map(|e| {
            json!({"resource":e.resource,"generation":e.generation,
            "kind":e.kind,"capability":e.capability,"availability":e.availability,
            "inputReady":e.input_ready,"writerAttached":e.writer_attached})
        })
        .collect::<Vec<_>>();
    let snapshot = khor_protocol::digest(&serde_json::to_vec(&entries)?);
    let start = match cursor {
        Some(c) if c.snapshot == snapshot && c.position < entries.len() => c.position,
        Some(_) => return Err("catalog changed during inspection".into()),
        None => 0,
    };
    let end = (start + 8).min(entries.len());
    let next = (end < entries.len()).then_some(Cursor {
        position: end,
        snapshot,
    });
    Ok(
        json!({"entries":&entries[start..end],"next":next,"sourcesConfirmed":reply.sources_confirmed}),
    )
}

pub(super) async fn run(
    store: &Path,
    network: NetworkConfig,
    action: Action,
    id: u64,
) -> Result<Value> {
    match action {
        Action::Identity if !store.try_exists()? => Ok(json!({"actor":null})),
        Action::Identity => Ok(json!({"actor":PeerHost::open(store)?.id().to_string()})),
        Action::Initialize => {
            if store.try_exists()? {
                return Err(Refused.into());
            }
            let host = PeerHost::initialize(store)?;
            Ok(json!({"actor":host.id().to_string()}))
        }
        Action::Peers {
            actor: local,
            offset,
        } => {
            let peers = actor(store, &local)?.paired_ids()?;
            let values = peers.get(offset..).ok_or(Refused)?;
            Ok(json!({"ids": &values[..values.len().min(32)],"more":values.len()>32}))
        }
        Action::Preview {
            actor: local,
            node,
            bind,
            hint,
        } => {
            let host = actor(store, &local)?.with_network(network);
            let peer = target(&host, &node)?;
            preview(store, host, peer, bind, hint, id).await
        }
        Action::Confirm {
            actor: local,
            node,
            proposal: number,
        } => {
            let host = actor(store, &local)?;
            let peer = target(&host, &node)?;
            let mut slot = proposal()?;
            if !slot
                .as_ref()
                .is_some_and(|p| matches(p, store, &host, peer) && p.valid(number, Instant::now()))
            {
                return Err(Refused.into());
            }
            *slot = None;
            host.set_pair(peer, true)?;
            Ok(json!({"paired":true}))
        }
        Action::Cancel {
            actor: local,
            node,
            proposal: number,
        } => {
            let host = actor(store, &local)?;
            let peer = target(&host, &node)?;
            let mut slot = proposal()?;
            if slot
                .as_ref()
                .is_some_and(|p| matches(p, store, &host, peer) && p.proposal == number)
            {
                *slot = None;
            }
            Ok(json!({}))
        }
        Action::Remove { actor: local, node } => {
            let host = actor(store, &local)?;
            let peer = target(&host, &node)?;
            let mut slot = proposal()?;
            if slot
                .as_ref()
                .is_some_and(|p| matches(p, store, &host, peer))
            {
                *slot = None;
            }
            host.set_pair(peer, false)?;
            Ok(json!({"paired":false}))
        }
        Action::Review {
            actor: local,
            node,
            bind,
            hint,
            query,
        } => {
            let host = actor(store, &local)?.with_network(network);
            let peer = target(&host, &node)?;
            review::inspect(host, peer, bind, hint, query).await
        }
        Action::Catalog {
            actor: local,
            node,
            bind,
            hint,
            cursor,
        } => {
            let host = actor(store, &local)?.with_network(network);
            let peer = target(&host, &node)?;
            catalog(host, peer, bind, hint, cursor).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_requires_a_live_proven_proposal() {
        let now = Instant::now();
        // Public test IDs only. No private identity or network is needed to
        // validate the monotonic expiry boundary.
        let mut pending = Pending {
            store: PathBuf::new(),
            actor: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
                .parse()
                .unwrap(),
            node: "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c"
                .parse()
                .unwrap(),
            proposal: 7,
            started: now,
            verified: false,
        };
        assert!(!pending.valid(7, now));
        pending.verified = true;
        assert!(!pending.valid(8, now));
        assert!(pending.valid(7, now + TTL - Duration::from_millis(1)));
        assert!(!pending.valid(7, now + TTL));
    }
}
