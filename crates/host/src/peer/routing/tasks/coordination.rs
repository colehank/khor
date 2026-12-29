//! Authenticated intent/approval management. Observing metadata never dispatches work.
use super::*;
use durable::{ApprovalContext, ApprovalDecision, ApproveManifest, Manifest, PrepareManifest};

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum CoordinationAction {
    Initialize,
    Prepare {
        request: Box<PrepareManifest>,
    },
    ManifestLookup {
        request: String,
    },
    Manifest {
        manifest: String,
    },
    RevokeManifest {
        manifest: String,
    },
    GrantApprover {
        manifest: String,
        device: String,
        ttl_seconds: u64,
    },
    RequestApproval {
        manifest: String,
        device: String,
    },
    ApprovalInbox {
        after: Option<String>,
    },
    ReviewStatus {
        manifest: String,
        request: String,
        device: Option<String>,
    },
    ResolveReview {
        manifest: String,
        request: String,
        approve: bool,
    },
    Approve {
        request: ApproveManifest,
    },
    ApprovalLookup {
        request: String,
    },
    Approval {
        decision: String,
    },
    RevokeApproval {
        decision: String,
    },
}
impl CoordinationAction {
    pub(super) fn request(&self) -> Option<String> {
        let request = match self {
            Self::Prepare { request } => &request.request,
            Self::Approve { request } => &request.request,
            Self::ManifestLookup { request }
            | Self::ApprovalLookup { request }
            | Self::ResolveReview { request, .. }
            | Self::ReviewStatus { request, .. } => request,
            _ => return None,
        };
        durable::valid_id(request).then(|| request.clone())
    }
}
use durable::ApprovalBinding as Binding;
impl PeerHost {
    pub(super) fn current_task_subject(&self, device: &str) -> Result<Principal> {
        let device = device.parse()?;
        self.task_principal((device != self.id).then_some(device))
    }
    fn target_authority(&self, target: &durable::DelegatedTarget) -> Option<String> {
        let peer = target.node.parse().ok()?;
        let principal = self.task_principal(Some(peer)).ok()?;
        durable::fingerprint(&("delegation-target-authority-v1", principal)).ok()
    }
    pub(super) fn approval_binding(
        &self,
        store: &Store,
        manifest: &Manifest,
        approver: Option<&Principal>,
    ) -> Result<Binding> {
        // A stale admission can be observed under separate current view permission,
        // but can never be supplied as the authority for a new effect.
        let actor = self
            .current_task_subject(&manifest.binding.initiator.device)
            .unwrap_or_else(|_| self.task_owner());
        let approver = approver.and_then(|saved| {
            self.current_task_subject(&saved.device)
                .ok()
                .filter(|fresh| fresh == saved)
        });
        let proof = if actor == manifest.binding.initiator {
            self.task_body_authority(store, &actor, &manifest.binding.artifact)?
        } else {
            None
        };
        Ok(Binding {
            actor,
            approver,
            proof,
            target_proof: self.target_authority(&manifest.binding.target),
            now: self.task_now()?,
        })
    }
    fn current_approval(
        &self,
        store: &Store,
        principal: &Principal,
        decision: &ApprovalDecision,
    ) -> Result<ApprovalDecision> {
        let manifest = store.manifest_origin(&self.task_owner(), &decision.manifest)?;
        let binding = self.approval_binding(store, &manifest, Some(&decision.approver))?;
        Ok(store.approval_current(principal, &decision.id, &binding.context())?)
    }
    pub(super) fn coordination_action(
        &self,
        store: &Store,
        principal: &Principal,
        action: CoordinationAction,
    ) -> Result<Value> {
        let verify = |subject: &Principal, manifest: &Manifest| {
            self.approval_binding(store, manifest, Some(subject))
                .map_err(|error| {
                    error
                        .downcast_ref::<durable::Error>()
                        .copied()
                        .unwrap_or(durable::Error::Storage)
                })
        };
        let result = match action {
            CoordinationAction::Initialize => {
                json!({"initialized":store.initialize_coordination(principal)?})
            }
            CoordinationAction::Prepare { request } => {
                // Preparing an intent requires a real selected peer. It does not grant
                // that peer execution rights or open another endpoint under our identity.
                let target: DeviceId = request.target.node.parse()?;
                if target == self.id {
                    return Err(durable::Error::Invalid.into());
                }
                self.task_principal(Some(target))?;
                let proof = self.task_body_authority(store, principal, &request.artifact)?;
                let target_proof = self.target_authority(&request.target);
                let context = ApprovalContext {
                    actor: principal,
                    approver: None,
                    body_authority: proof.as_deref(),
                    target_authority: target_proof.as_deref(),
                    now: self.task_now()?,
                };
                let accepted = store.prepare_manifest(principal, &context, &request)?;
                let current = self.approval_binding(store, &accepted.manifest, None)?;
                if !store.manifest_current(principal, &accepted.manifest.id, &current.context())? {
                    return Err(durable::Error::NotVisible.into());
                }
                serde_json::to_value(accepted)?
            }
            CoordinationAction::ManifestLookup { request } => {
                let context = ApprovalContext {
                    actor: principal,
                    approver: None,
                    body_authority: None,
                    target_authority: None,
                    now: self.task_now()?,
                };
                if let Some(mut status) = store.lookup_manifest(principal, &request, &context)? {
                    let binding = self.approval_binding(store, &status.manifest, None)?;
                    status.applicable = store.manifest_current(
                        principal,
                        &status.manifest.id,
                        &binding.context(),
                    )?;
                    serde_json::to_value(Some(status))?
                } else {
                    json!(null)
                }
            }
            CoordinationAction::Manifest { manifest } => {
                let origin = store.manifest_origin(&self.task_owner(), &manifest)?;
                let binding = self.approval_binding(store, &origin, None)?;
                let applicable =
                    store.manifest_current(principal, &manifest, &binding.context())?;
                json!({"manifest":origin,"applicable":applicable})
            }
            CoordinationAction::RevokeManifest { manifest } => {
                store.revoke_manifest(principal, &manifest)?;
                json!({"updated":true})
            }
            CoordinationAction::GrantApprover {
                manifest,
                device,
                ttl_seconds,
            } => {
                let subject = self.current_task_subject(&device)?;
                let now = self.task_now()?;
                let until = if ttl_seconds == 0 {
                    None
                } else {
                    Some(
                        now.checked_add(ttl_seconds)
                            .ok_or(durable::Error::Invalid)?,
                    )
                };
                store.grant_approver(principal, &manifest, &subject, now, until)?;
                json!({"updated":true})
            }
            CoordinationAction::RequestApproval { manifest, device } => {
                if *principal != self.task_owner() {
                    return Err(durable::Error::NotVisible.into());
                }
                let subject = self.current_task_subject(&device)?;
                let request = store
                    .request_review(principal, &subject, &manifest, |m| verify(&subject, m))?;
                json!({"request":request})
            }
            CoordinationAction::ApprovalInbox { after } => {
                let entry = store
                    .next_review(principal, after.as_deref(), self.task_now()?)?
                    .map(|id| store.review(principal, &id, None, |m| verify(principal, m)))
                    .transpose()?;
                json!({"entry":entry})
            }
            CoordinationAction::ReviewStatus {
                manifest,
                request,
                device,
            } => {
                let subject = match device {
                    Some(device) if *principal == self.task_owner() => {
                        self.current_task_subject(&device)?
                    }
                    Some(_) => return Err(durable::Error::NotVisible.into()),
                    None => principal.clone(),
                };
                serde_json::to_value(
                    store.review(&subject, &manifest, Some(&request), |m| verify(&subject, m))?,
                )?
            }
            CoordinationAction::ResolveReview {
                manifest,
                request,
                approve,
            } => {
                store.resolve_review(principal, &manifest, &request, approve, |m| {
                    verify(principal, m)
                })?;
                serde_json::to_value(store.review(principal, &manifest, Some(&request), |m| {
                    verify(principal, m)
                })?)?
            }
            CoordinationAction::Approve { request } => {
                let manifest = store.manifest_origin(&self.task_owner(), &request.manifest)?;
                let binding = self.approval_binding(store, &manifest, Some(principal))?;
                let mut accepted =
                    store.approve_manifest(principal, &binding.context(), &request)?;
                accepted.decision = self.current_approval(store, principal, &accepted.decision)?;
                serde_json::to_value(accepted)?
            }
            CoordinationAction::ApprovalLookup { request } => {
                let context = ApprovalContext {
                    actor: principal,
                    approver: Some(principal),
                    body_authority: None,
                    target_authority: None,
                    now: self.task_now()?,
                };
                match store.lookup_approval(principal, &request, &context)? {
                    Some(decision) => serde_json::to_value(Some(
                        self.current_approval(store, principal, &decision)?,
                    ))?,
                    None => json!(null),
                }
            }
            CoordinationAction::Approval { decision } => {
                let origin = store.approval_origin(&self.task_owner(), &decision)?;
                serde_json::to_value(self.current_approval(store, principal, &origin)?)?
            }
            CoordinationAction::RevokeApproval { decision } => {
                store.revoke_approval(principal, &decision)?;
                json!({"updated":true})
            }
        };
        Ok(result)
    }
}
