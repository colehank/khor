use super::super::execution::Worker;
use super::*;
impl Worker {
    pub(super) async fn effect_observation(
        &self,
        peer: Option<DeviceId>,
        manifest: Manifest,
        decision: String,
    ) -> Result<EffectObservation> {
        self.blocking(move |store, host| {
            let principal = host.task_principal(peer)?;
            let observed = store.delegated_effect_observation(
                &principal,
                &manifest,
                &decision,
                host.task_now()?,
            )?;
            if host.task_principal(peer)? != principal {
                return Err(durable::Error::NotVisible.into());
            }
            Ok(observed)
        })
        .await
    }
    pub(super) async fn remote_permit(
        &self,
        client: &RoutingClient,
        manifest: &Manifest,
        decision: &str,
        receipt: bool,
    ) -> Result<()> {
        let trace = Trace::new(
            manifest,
            if receipt {
                "source.receipt_permit.start"
            } else {
                "source.effect_permit.start"
            },
        );
        let reply = client
            .task(&action(DelegationAction::Permit {
                manifest: manifest.id.clone(),
                decision: decision.into(),
                receipt,
            }))
            .await;
        trace.at(match reply.state.as_str() {
            "confirmed" => "source.permit.confirmed",
            "denied" => "source.permit.denied",
            "rejected" => "source.permit.rejected",
            _ => "source.permit.unknown",
        });
        let value: Value = confirmed(reply)?;
        if value.get("allowed").and_then(Value::as_bool) != Some(true) {
            return Err(durable::Error::NotVisible.into());
        }
        Ok(())
    }
    async fn observed_status(
        &self,
        peer: Option<DeviceId>,
        manifest: Manifest,
        decision: String,
        authority_hint: String,
        receipts: Arc<Semaphore>,
    ) -> Result<DelegationStatus> {
        let first = self
            .effect_observation(peer, manifest.clone(), decision.clone())
            .await?;
        let mut client = None;
        let mut status = first.origin.status.clone();
        if status.phase == DelegationPhase::NeedsReconciliation {
            let principal = first.origin.principal.clone();
            let target = manifest.clone();
            let id = decision.clone();
            status = self
                .blocking(move |store, host| {
                    Ok(store.settle_delegated_effect(
                        &host.task_owner(),
                        &principal,
                        &target,
                        &id,
                    )?)
                })
                .await?;
        }
        if status.phase == DelegationPhase::NeedsReconciliation {
            #[cfg(feature = "task-fixture")]
            {
                let _slot = receipts
                    .try_acquire_owned()
                    .map_err(|_| durable::Error::Busy)?;
                if first.access == ReceiptAccess::Execution {
                    let source = self
                        .host
                        .delegation_client(manifest.binding.task.node.parse()?, &authority_hint)
                        .await?;
                    self.remote_permit(&source, &manifest, &decision, true)
                        .await?;
                    client = Some(source);
                }
                // Both permissions must be current before sending an external GET.
                if let Some(receipt) =
                    fixture::lookup(self, peer, &first, &manifest, &decision).await?
                {
                    let principal = first.origin.principal;
                    let target = manifest.clone();
                    let id = decision.clone();
                    status = self
                        .blocking(move |store, host| {
                            Ok(store.complete_delegated_effect(
                                &host.task_owner(),
                                &principal,
                                &target,
                                &id,
                                &receipt,
                            )?)
                        })
                        .await?;
                }
            }
            #[cfg(not(feature = "task-fixture"))]
            let _ = receipts;
        }
        if first.access == ReceiptAccess::Execution {
            if client.is_none() {
                client = Some(
                    self.host
                        .delegation_client(manifest.binding.task.node.parse()?, &authority_hint)
                        .await?,
                );
            }
            self.remote_permit(
                client.as_ref().ok_or(durable::Error::NotReady)?,
                &manifest,
                &decision,
                true,
            )
            .await?;
        }
        let last = self.effect_observation(peer, manifest, decision).await?;
        if first.access != last.access || first.authorization != last.authorization {
            return Err(durable::Error::NotVisible.into());
        }
        // Prefer the last snapshot if another original reader completed it meanwhile.
        if matches!(
            last.origin.status.phase,
            DelegationPhase::Complete | DelegationPhase::Denied
        ) {
            status = last.origin.status;
        }
        Ok(status)
    }
    #[cfg(feature = "task-fixture")]
    pub(super) async fn local_effect_permit(
        &self,
        peer: Option<DeviceId>,
        origin: &khor_task_store::EffectOrigin,
    ) -> Result<()> {
        let manifest = origin.manifest.clone();
        let decision = origin.decision.clone();
        let original = origin.principal.clone();
        self.blocking(move |store, host| {
            if host.task_principal(peer)? != original
                || !store.delegated_effect_permit(
                    &host.task_owner(),
                    &original,
                    &manifest,
                    &decision,
                    host.task_now()?,
                )?
            {
                return Err(durable::Error::NotVisible.into());
            }
            Ok(())
        })
        .await
    }
    #[cfg(feature = "task-fixture")]
    async fn run_effect(
        &self,
        peer: Option<DeviceId>,
        manifest: Manifest,
        decision: String,
        bytes: Vec<u8>,
        address: &str,
    ) -> Result<()> {
        let trace = Trace::new(&manifest, "executor.accepted");
        trace.at("executor.authority_connect.start");
        let client = self
            .host
            .delegation_client(manifest.binding.task.node.parse()?, address)
            .await?;
        trace.at("executor.authority_connect.complete");
        trace.at("executor.permit_before_claim.start");
        self.remote_permit(&client, &manifest, &decision, false)
            .await?;
        trace.at("executor.permit_before_claim.complete");
        let target = manifest.clone();
        let id = decision.clone();
        let origin = self
            .blocking(move |store, host| {
                let principal = host.task_principal(peer)?;
                Ok(store.claim_delegated_effect(
                    &host.task_owner(),
                    &principal,
                    &target,
                    &id,
                    host.task_now()?,
                )?)
            })
            .await?;
        trace.at("executor.claimed");
        // The adapter checks source authority after TCP readiness and durable claim.
        let receipt = fixture::publish(self, peer, &origin, &client, bytes).await?;
        trace.at("executor.receipt_observed");
        self.blocking(move |store, host| {
            store.complete_delegated_effect(
                &host.task_owner(),
                &origin.principal,
                &manifest,
                &decision,
                &receipt,
            )?;
            Ok(())
        })
        .await
    }
}
impl PeerHost {
    #[cfg(not(feature = "task-fixture"))]
    pub(super) async fn start_delegated_effect(
        &self,
        peer: Option<DeviceId>,
        offer: EffectOffer,
    ) -> Result<Value> {
        let _ = (peer, offer);
        Err(durable::Error::Unsupported.into())
    }
    #[cfg(feature = "task-fixture")]
    pub(super) async fn start_delegated_effect(
        &self,
        peer: Option<DeviceId>,
        offer: EffectOffer,
    ) -> Result<Value> {
        self.start_effect_admitted(peer, offer, None).await
    }
    #[cfg(feature = "task-fixture")]
    pub(super) async fn start_effect_admitted(
        &self,
        peer: Option<DeviceId>,
        offer: EffectOffer,
        admission: Option<upload::Admission>,
    ) -> Result<Value> {
        use base64::Engine;
        let Some(peer) = peer else {
            return Err(durable::Error::NotVisible.into());
        };
        offer.manifest.validate()?;
        hint(&offer.authority_hint)?;
        if offer.manifest.binding.task.node != peer.to_string()
            || !durable::valid_digest(&offer.decision)
            || offer.bytes_base64.len() > 4 * durable::MAX_BODY.div_ceil(3)
        {
            return Err(durable::Error::Invalid.into());
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&offer.bytes_base64)
            .map_err(|_| durable::Error::Invalid)?;
        if bytes.len() > durable::MAX_BODY
            || bytes.len() as u64 != offer.manifest.binding.byte_len
            || durable::digest(&bytes) != offer.manifest.binding.content_digest
        {
            return Err(durable::Error::Invalid.into());
        }
        let (service, worker) = self.delegation_worker()?;
        let receipts = service.receipts.clone();
        let (permit, witness) = match admission {
            Some(value) => (value.permit, Some(value.witness)),
            None => (
                service
                    .execution
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| durable::Error::Busy)?,
                None,
            ),
        };
        let (sender, receiver) = tokio::sync::oneshot::channel();
        {
            let mut jobs = service.jobs.lock().map_err(|_| "task jobs poisoned")?;
            while jobs.try_join_next().is_some() {}
            jobs.spawn(async move {
                let _permit = permit;
                let manifest = offer.manifest;
                let decision = offer.decision;
                let address = offer.authority_hint;
                // The owner job exists before callback, durable acceptance, or any claim.
                let principal = match worker.host.task_principal(Some(peer)) {
                    Ok(value) => value,
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        return;
                    }
                };
                let acceptance_trace = Trace::new(&manifest, "executor.body_received");
                let target = manifest.clone();
                let id = decision.clone();
                let original = principal.clone();
                let accepted = worker
                    .blocking(move |store, host| {
                        if host.task_principal(Some(peer))? != original {
                            return Err(durable::Error::NotVisible.into());
                        }
                        // Only an exact native executor grant may consume bounded space.
                        // Durable acceptance must precede any source network callback.
                        Ok(store.begin_delegated_effect_admitted(
                            &original,
                            &target,
                            &id,
                            host.task_now()?,
                            witness.as_deref(),
                        )?)
                    })
                    .await;
                let mut accepted = match accepted {
                    Ok(value) => value,
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        return;
                    }
                };
                acceptance_trace.at("executor.acceptance_durable");
                if !accepted.applied {
                    if accepted.status.receipt.is_some() {
                        match worker
                            .observed_status(
                                Some(peer),
                                manifest.clone(),
                                decision.clone(),
                                address,
                                receipts,
                            )
                            .await
                        {
                            Ok(status) => accepted.status = status,
                            Err(error) => {
                                let _ = sender.send(Err(error));
                                return;
                            }
                        }
                    }
                    let _ = sender.send(Ok(accepted));
                    return;
                }
                let _ = sender.send(Ok(accepted));
                let deadline = tokio::time::Instant::now() + JOB;
                let finished = tokio::time::timeout_at(
                    deadline,
                    worker.run_effect(
                        Some(peer),
                        manifest.clone(),
                        decision.clone(),
                        bytes,
                        &address,
                    ),
                )
                .await;
                if !matches!(finished, Ok(Ok(()))) {
                    acceptance_trace.at("executor.execution_failed");
                    let target = manifest.clone();
                    let id = decision.clone();
                    let _ = worker
                        .blocking(move |store, host| {
                            let original =
                                store.delegated_effect_owner_origin(&host.task_owner(), &target)?;
                            store.settle_delegated_effect(
                                &host.task_owner(),
                                &original.principal,
                                &target,
                                &id,
                            )?;
                            Ok(())
                        })
                        .await;
                    acceptance_trace.at("executor.failure_settled");
                    // Only a same-number, permission-checked read may recover a lost reply.
                    if tokio::time::Instant::now() < deadline {
                        let _ = tokio::time::timeout_at(
                            deadline,
                            worker.observed_status(
                                Some(peer),
                                manifest,
                                decision,
                                address,
                                receipts,
                            ),
                        )
                        .await;
                    }
                }
            });
        }
        Ok(serde_json::to_value(receiver.await??)?)
    }
    pub(super) async fn delegated_receipt(
        &self,
        peer: Option<DeviceId>,
        manifest: Manifest,
        decision: String,
        authority_hint: String,
    ) -> Result<Value> {
        hint(&authority_hint)?;
        let (service, worker) = self.delegation_worker()?;
        Ok(serde_json::to_value(
            worker
                .observed_status(
                    peer,
                    manifest,
                    decision,
                    authority_hint,
                    service.receipts.clone(),
                )
                .await?,
        )?)
    }
}
