//! Read-only discovery over the existing authenticated peer connection.
use super::*;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub node: String,
    pub resource: String,
    pub generation: String,
    pub kind: String,
    pub capability: String,
    pub availability: String,
    pub updated_ms: u64,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogReply {
    pub version: u32,
    pub node: String,
    pub subject: String,
    pub entries: Vec<Entry>,
}
impl PeerHost {
    pub(super) async fn catalog_for(&self, peer: DeviceId) -> Result<CatalogReply> {
        self.authorize(peer).await?;
        let store = self.store.clone();
        let node = self.id;
        let gateway = self.terminal.clone();
        let permit = self.catalog_io.clone().acquire_owned().await?;
        let entries = tokio::task::spawn_blocking(move || -> Result<Vec<Entry>> {
            let _permit = permit;
            let record: PairRecord = store.read_record()?.ok_or("not paired")?;
            record.validate(node)?;
            use khor_resource_graph::{Availability, Resource, ResourceKind, Scope};
            let now = std::time::SystemTime::now();
            let mut resources = Vec::new();
            let selected: Vec<_> = record
                .terminals
                .iter()
                .filter(|g| g.subject == peer.to_string())
                .collect();
            let queue = std::sync::Mutex::new(selected.iter().enumerate());
            let states = std::sync::Mutex::new(vec![Availability::Unknown; selected.len()]);
            let deadline = std::time::Instant::now() + Duration::from_millis(500);
            std::thread::scope(|workers| {
                for _ in 0..2 {
                    workers.spawn(|| {
                        loop {
                            if std::time::Instant::now() >= deadline {
                                break;
                            }
                            let next = queue.lock().unwrap().next();
                            let Some((index, g)) = next else {
                                break;
                            };
                            let state = (|| -> Result<Availability> {
                                let Some(gateway) = gateway.as_ref() else {
                                    return Ok(Availability::Unknown);
                                };
                                let session = terminal::session(&gateway.runtime, &g.session)?;
                                if session.generation != g.generation {
                                    return Ok(Availability::Unavailable);
                                }
                                let endpoint =
                                    khor_protocol::load(&gateway.runtime.join("node.json"))?;
                                let reply = khor_protocol::call(
                                    &endpoint,
                                    khor_protocol::Op::Read {
                                        session: g.session.clone(),
                                        generation: g.generation.clone(),
                                        cursor: u64::MAX,
                                    },
                                )?;
                                if !reply.ok {
                                    return Ok(Availability::Unknown);
                                }
                                let output: khor_protocol::Output =
                                    serde_json::from_value(reply.value)?;
                                Ok(if output.exited {
                                    Availability::Unavailable
                                } else {
                                    Availability::Available
                                })
                            })()
                            .unwrap_or(Availability::Unknown);
                            states.lock().unwrap()[index] = state;
                        }
                    });
                }
            });
            let states = states.into_inner().map_err(|_| "catalog status poisoned")?;
            for (g, availability) in selected.into_iter().zip(states) {
                for capability in if g.writable {
                    vec!["view", "input"]
                } else {
                    vec!["view"]
                } {
                    let resource = Resource {
                        scope: Scope {
                            node: node.to_string(),
                            resource: g.session.clone(),
                            capability: capability.into(),
                        },
                        kind: ResourceKind::Session,
                        availability,
                        updated_at: now,
                    };
                    resources.push(resource);
                }
            }
            let entries = khor_resource_graph::catalog_by(&resources, |resource| {
                record.terminals.iter().any(|g| {
                    g.subject == peer.to_string()
                        && g.session == resource.scope.resource
                        && (resource.scope.capability == "view"
                            || (resource.scope.capability == "input" && g.writable))
                })
            })
            .into_iter()
            .map(|resource| Entry {
                generation: record
                    .terminals
                    .iter()
                    .find(|g| g.subject == peer.to_string() && g.session == resource.scope.resource)
                    .unwrap()
                    .generation
                    .clone(),
                node: resource.scope.node,
                resource: resource.scope.resource,
                kind: "session".into(),
                capability: resource.scope.capability,
                availability: match resource.availability {
                    Availability::Available => "available",
                    Availability::Unavailable => "unavailable",
                    Availability::Unknown => "unknown",
                }
                .into(),
                updated_ms: now
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
            })
            .collect();
            let current: PairRecord = store.read_record()?.ok_or("not paired")?;
            current.validate(node)?;
            let own_policy = |record: &PairRecord| -> Result<Vec<u8>> {
                Ok(serde_json::to_vec(
                    &record
                        .terminals
                        .iter()
                        .filter(|g| g.subject == peer.to_string())
                        .collect::<Vec<_>>(),
                )?)
            };
            if !current.peers.contains(&peer.to_string())
                || own_policy(&record)? != own_policy(&current)?
            {
                return error("catalog policy changed; retry discovery");
            }
            Ok(entries)
        })
        .await??;
        self.authorize(peer).await?;
        Ok(CatalogReply {
            version: VERSION,
            node: self.id.to_string(),
            subject: peer.to_string(),
            entries,
        })
    }
}
impl PeerClient {
    pub async fn catalog(&self) -> Result<CatalogReply> {
        tokio::time::timeout(REQUEST, async {
            self.connection.check_policy()?;
            let peer = VerifiedPeer::of(&self.connection).id();
            self.host.authorize(peer).await?;
            let (mut send, mut recv) = self.connection.open_bi().await?;
            send.write_all(&serde_json::to_vec(&StatusRequest {
                version: VERSION,
                operation: "catalog".into(),
            })?)
            .await?;
            send.finish()?;
            let reply: CatalogReply = serde_json::from_slice(&recv.read_to_end(32 * 1024).await?)?;
            if reply.version != VERSION
                || reply.node != peer.to_string()
                || reply.subject != self.host.id.to_string()
            {
                return error("catalog identity or version mismatch");
            }
            if reply.entries.len() > 48 {
                return error("oversized catalog");
            }
            let mut seen = std::collections::BTreeSet::new();
            for entry in &reply.entries {
                if !seen.insert((&entry.resource, &entry.capability))
                    || entry.node != peer.to_string()
                    || entry.kind != "session"
                    || !khor_protocol::valid_id(&entry.resource)
                    || !khor_protocol::valid_id(&entry.generation)
                    || !matches!(entry.capability.as_str(), "view" | "input")
                    || !matches!(
                        entry.availability.as_str(),
                        "available" | "unavailable" | "unknown"
                    )
                {
                    return error("invalid catalog entry");
                }
            }
            self.host.authorize(peer).await?;
            Ok(reply)
        })
        .await?
    }
}
