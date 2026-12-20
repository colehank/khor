//! One bounded owner job per accepted dispatch/effect; only original receipts recover.
use super::*;
#[cfg(feature = "task-fixture")]
use durable::PublicationReceipt;
use durable::{DelegationPhase, DelegationStatus, DelegationSubmission, Manifest};
use khor_task_store::{DispatchOrigin, EffectObservation, ReceiptAccess};
mod dispatch;
mod effect;
#[cfg(feature = "task-fixture")]
mod fixture;
mod upload;
const JOB: Duration = Duration::from_secs(30);
const CHECK: Duration = Duration::from_millis(250);
// Explicit fixture builds alone emit stage events, never body, hint or credential.
struct Trace {
    start: std::time::Instant,
    operation: String,
}
impl Trace {
    fn new(manifest: &Manifest, stage: &str) -> Self {
        let value = Self {
            start: std::time::Instant::now(),
            operation: manifest.binding.operation.clone(),
        };
        value.at(stage);
        value
    }
    fn at(&self, stage: &str) {
        #[cfg(feature = "task-fixture")]
        {
            use std::io::Write as _;
            let _ = writeln!(
                std::io::stderr().lock(),
                "{}",
                json!({"delegation_operation":self.operation,"stage":stage,"elapsed_ms":self.start.elapsed().as_millis()})
            );
        }
        #[cfg(not(feature = "task-fixture"))]
        let _ = (&self.start, &self.operation, stage);
    }
    fn bytes(&self, stage: &str, bytes: usize) {
        #[cfg(feature = "task-fixture")]
        {
            use std::io::Write as _;
            let _ = writeln!(
                std::io::stderr().lock(),
                "{}",
                json!({"delegation_operation":self.operation,"stage":stage,"elapsed_ms":self.start.elapsed().as_millis(),"bytes":bytes})
            );
        }
        #[cfg(not(feature = "task-fixture"))]
        let _ = (stage, bytes);
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectOffer {
    pub manifest: Manifest,
    pub decision: String,
    pub bytes_base64: String,
    pub authority_hint: String,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum DelegationAction {
    Configure {
        resource: String,
        address: SocketAddr,
        publisher: String,
    },
    Withdraw {
        resource: String,
    },
    GrantDispatch {
        manifest: String,
        ttl_seconds: u64,
    },
    GrantExecutor {
        manifest: Box<Manifest>,
        authority_device: String,
        ttl_seconds: u64,
    },
    GrantReceipt {
        manifest: Box<Manifest>,
        authority_device: String,
        ttl_seconds: u64,
    },
    RevokeExecutor {
        manifest: String,
    },
    Ready {
        manifest: Box<Manifest>,
    },
    Dispatch {
        manifest: String,
        decision: String,
        target_hint: String,
    },
    Status {
        manifest: String,
    },
    LocalStatus {
        manifest: Box<Manifest>,
    },
    Reconcile {
        manifest: String,
        target_hint: String,
    },
    Execute {
        offer: Box<EffectOffer>,
    },
    Receipt {
        manifest: Box<Manifest>,
        decision: String,
        authority_hint: String,
    },
    Permit {
        manifest: String,
        decision: String,
        receipt: bool,
    },
}
impl DelegationAction {
    pub(super) fn request(&self) -> Option<String> {
        let id = match self {
            Self::GrantDispatch { manifest, .. }
            | Self::RevokeExecutor { manifest }
            | Self::Dispatch { manifest, .. }
            | Self::Status { manifest }
            | Self::Reconcile { manifest, .. }
            | Self::Permit { manifest, .. } => manifest,
            Self::GrantExecutor { manifest, .. }
            | Self::GrantReceipt { manifest, .. }
            | Self::Ready { manifest }
            | Self::Receipt { manifest, .. }
            | Self::LocalStatus { manifest } => &manifest.id,
            Self::Execute { offer } => &offer.manifest.id,
            _ => return None,
        };
        durable::valid_digest(id).then(|| id.clone())
    }
}
fn until(now: u64, ttl: u64) -> Result<u64> {
    Ok(now.checked_add(ttl).ok_or(durable::Error::Invalid)?)
}
fn action(action: DelegationAction) -> TaskAction {
    TaskAction::Delegation { action }
}
fn confirmed<T: serde::de::DeserializeOwned>(reply: TaskReply) -> Result<T> {
    if reply.state != "confirmed" {
        return Err(durable::Error::NotReady.into());
    }
    Ok(serde_json::from_value(
        reply.value.ok_or(durable::Error::Corrupt)?,
    )?)
}
fn hint(address: &str) -> Result<Address> {
    if address.len() > 2048 {
        return Err(durable::Error::Invalid.into());
    }
    address.parse().map_err(|_| durable::Error::Invalid.into())
}
impl PeerHost {
    pub(super) async fn delegation_action(
        &self,
        peer: Option<DeviceId>,
        request: DelegationAction,
    ) -> Result<Value> {
        match request {
            DelegationAction::Dispatch {
                manifest,
                decision,
                target_hint,
            } => {
                self.start_dispatch(peer, manifest, decision, target_hint)
                    .await
            }
            DelegationAction::Reconcile {
                manifest,
                target_hint,
            } => self.reconcile_dispatch(peer, manifest, target_hint).await,
            DelegationAction::Execute { offer } => self.start_delegated_effect(peer, *offer).await,
            DelegationAction::Receipt {
                manifest,
                decision,
                authority_hint,
            } => {
                self.delegated_receipt(peer, *manifest, decision, authority_hint)
                    .await
            }
            request => {
                let (_, worker) = self.delegation_worker()?;
                worker
                    .blocking(move |store, host| {
                        let principal = host.task_principal(peer)?;
                        let result = host.delegation_control(&store, &principal, request)?;
                        if host.task_principal(peer)? != principal {
                            return Err(durable::Error::NotVisible.into());
                        }
                        Ok(result)
                    })
                    .await
            }
        }
    }
    pub(super) fn delegation_control(
        &self,
        store: &Store,
        principal: &Principal,
        request: DelegationAction,
    ) -> Result<Value> {
        match request {
            DelegationAction::Status { manifest } => {
                return Ok(serde_json::to_value(
                    store.delegation_status(principal, &manifest)?,
                )?);
            }
            DelegationAction::Ready { manifest } => {
                return Ok(
                    json!({"ready":cfg!(feature="task-fixture")&&store.delegated_executor_ready(principal,&manifest,self.task_now()?)?}),
                );
            }
            DelegationAction::Permit {
                manifest,
                decision,
                receipt,
            } => {
                let origin = store.dispatch_origin(&self.task_owner(), &manifest)?;
                if principal.device != origin.manifest.binding.target.node
                    || decision != origin.decision
                {
                    return Err(durable::Error::NotVisible.into());
                }
                let approval = store.approval_origin(&self.task_owner(), &decision)?;
                let binding =
                    self.approval_binding(store, &origin.manifest, Some(&approval.approver))?;
                let allowed = if receipt {
                    store.dispatch_receipt_permit(
                        &self.task_owner(),
                        &binding.context(),
                        &manifest,
                    )?
                } else {
                    store.dispatch_permit(&self.task_owner(), &binding.context(), &manifest)?
                };
                return Ok(json!({"allowed":allowed}));
            }
            _ => {}
        }
        if *principal != self.task_owner() {
            return Err(durable::Error::NotVisible.into());
        }
        match request {
            DelegationAction::LocalStatus { manifest } => Ok(serde_json::to_value(
                store
                    .delegated_effect_owner_origin(principal, &manifest)?
                    .status,
            )?),
            DelegationAction::Configure {
                resource,
                address,
                publisher,
            } => {
                if !cfg!(feature = "task-fixture") {
                    return Err(durable::Error::Unsupported.into());
                }
                Ok(serde_json::to_value(store.configure_fixture(
                    principal, &resource, address, &publisher,
                )?)?)
            }
            DelegationAction::Withdraw { resource } => {
                store.withdraw_fixture(principal, &resource)?;
                Ok(json!({"updated":true}))
            }
            DelegationAction::GrantDispatch {
                manifest,
                ttl_seconds,
            } => {
                if ttl_seconds == 0 {
                    store.revoke_manifest(principal, &manifest)?;
                    return Ok(json!({"updated":true}));
                }
                let origin = store.manifest_origin(principal, &manifest)?;
                let binding = self.approval_binding(store, &origin, None)?;
                Ok(
                    json!({"applied":store.grant_dispatch(principal,&binding.context(),&manifest,until(self.task_now()?,ttl_seconds)?)?}),
                )
            }
            DelegationAction::GrantExecutor {
                manifest,
                authority_device,
                ttl_seconds,
            } => {
                if !cfg!(feature = "task-fixture") {
                    return Err(durable::Error::Unsupported.into());
                }
                let subject = self.current_task_subject(&authority_device)?;
                let now = self.task_now()?;
                Ok(
                    json!({"applied":store.grant_executor(principal,&subject,&manifest,now,until(now,ttl_seconds)?)?}),
                )
            }
            DelegationAction::GrantReceipt {
                manifest,
                authority_device,
                ttl_seconds,
            } => {
                let subject = self.current_task_subject(&authority_device)?;
                let now = self.task_now()?;
                store.grant_original_receipt(
                    principal,
                    &subject,
                    &manifest,
                    now,
                    until(now, ttl_seconds)?,
                )?;
                Ok(json!({"updated":true}))
            }
            DelegationAction::RevokeExecutor { manifest } => {
                store.revoke_executor(principal, &manifest)?;
                Ok(json!({"updated":true}))
            }
            _ => Err(durable::Error::Invalid.into()),
        }
    }
}

impl PeerHost {
    fn delegation_worker(&self) -> Result<(Arc<Service>, super::execution::Worker)> {
        let service = self.tasks.as_ref().ok_or(durable::Error::NotReady)?.clone();
        let worker = super::execution::Worker::new(
            self.clone(),
            service.store.clone(),
            service.blocking.clone(),
        );
        Ok((service, worker))
    }
    fn delegation_hint(&self) -> Result<String> {
        let endpoint = self
            .routing_endpoint
            .as_ref()
            .ok_or(durable::Error::NotReady)?;
        if endpoint.mode() == "relay_only" {
            return Ok("relay".into());
        }
        endpoint
            .addresses()
            .first()
            .map(ToString::to_string)
            .ok_or_else(|| durable::Error::NotReady.into())
    }
    async fn delegation_client(&self, device: DeviceId, address: &str) -> Result<RoutingClient> {
        let endpoint = self
            .routing_endpoint
            .as_ref()
            .ok_or(durable::Error::NotReady)?;
        self.routing_connect_address(endpoint, device, hint(address)?)
            .await
    }
}
