use super::super::execution::Worker;
use super::*;
enum ReceiptRead {
    Observed(Box<DelegationStatus>),
    AccessRefused,
}
fn receipt_reply(reply: TaskReply) -> Result<ReceiptRead> {
    // Only a canonical application response is an explicit refusal. A generic
    // HTTP error, malformed reply or lost answer remains an exchange failure.
    if reply.state == "denied"
        && reply.error == Some(durable::Error::NotVisible)
        && reply.value.is_none()
    {
        return Ok(ReceiptRead::AccessRefused);
    }
    confirmed(reply).map(|status| ReceiptRead::Observed(Box::new(status)))
}
fn matches(status: &DelegationStatus, origin: &DispatchOrigin) -> bool {
    status.manifest == origin.manifest.id
        && status.decision == origin.decision
        && status.operation == origin.manifest.binding.operation
}
impl Worker {
    async fn dispatch_origin(
        &self,
        peer: Option<DeviceId>,
        manifest: String,
    ) -> Result<DispatchOrigin> {
        self.blocking(move |store, host| {
            let principal = host.task_principal(peer)?;
            store.delegation_status(&principal, &manifest)?;
            Ok(store.dispatch_origin(&host.task_owner(), &manifest)?)
        })
        .await
    }
    async fn dispatch_allowed(&self, peer: Option<DeviceId>, manifest: String) -> Result<()> {
        self.blocking(move |store, host| {
            let principal = host.task_principal(peer)?;
            let origin = store.dispatch_origin(&host.task_owner(), &manifest)?;
            if principal != origin.principal {
                return Err(durable::Error::NotVisible.into());
            }
            let approval = store.approval_origin(&host.task_owner(), &origin.decision)?;
            let binding =
                host.approval_binding(&store, &origin.manifest, Some(&approval.approver))?;
            if !store.dispatch_permit(&host.task_owner(), &binding.context(), &manifest)?
                || host.task_principal(peer)? != principal
            {
                return Err(durable::Error::NotVisible.into());
            }
            Ok(())
        })
        .await
    }
    async fn record_dispatch(
        &self,
        peer: Option<DeviceId>,
        origin: &DispatchOrigin,
        status: DelegationStatus,
    ) -> Result<DelegationStatus> {
        if !matches(&status, origin) {
            return Err(durable::Error::Corrupt.into());
        }
        let manifest = origin.manifest.id.clone();
        self.blocking(move |store, host| {
            let result = match status.phase {
                DelegationPhase::Complete => store.complete_dispatch(
                    &host.task_owner(),
                    &manifest,
                    status.receipt.as_ref().ok_or(durable::Error::Corrupt)?,
                )?,
                DelegationPhase::Denied => {
                    store.record_executor_denial(&host.task_owner(), &manifest, &status)?
                }
                _ => return Err(durable::Error::NotReady.into()),
            };
            let principal = host.task_principal(peer)?;
            store.delegation_status(&principal, &manifest)?;
            Ok(result)
        })
        .await
    }
    async fn receipt_at(
        &self,
        client: &RoutingClient,
        origin: &DispatchOrigin,
    ) -> Result<ReceiptRead> {
        receipt_reply(
            client
                .task_reply(&action(DelegationAction::Receipt {
                    manifest: Box::new(origin.manifest.clone()),
                    decision: origin.decision.clone(),
                    authority_hint: self.host.delegation_hint()?,
                }))
                .await?,
        )
    }
    async fn run_dispatch(
        &self,
        peer: Option<DeviceId>,
        manifest: String,
        target_hint: String,
    ) -> Result<()> {
        let origin = self.dispatch_origin(peer, manifest.clone()).await?;
        let trace = Trace::new(&origin.manifest, "dispatch.accepted");
        trace.at("dispatch.executor_connect.start");
        let client = self
            .host
            .delegation_client(origin.manifest.binding.target.node.parse()?, &target_hint)
            .await?;
        trace.at("dispatch.executor_connect.complete");
        let info: Value = confirmed(client.task(&TaskAction::Info).await)?;
        if info.get("delegation").and_then(Value::as_u64) != Some(1)
            || info.get("fixture_publish").and_then(Value::as_bool) != Some(true)
        {
            return Err(durable::Error::Unsupported.into());
        }
        let ready: Value = confirmed(
            client
                .task(&action(DelegationAction::Ready {
                    manifest: Box::new(origin.manifest.clone()),
                }))
                .await,
        )?;
        if ready.get("ready").and_then(Value::as_bool) != Some(true) {
            return Err(durable::Error::NotVisible.into());
        }
        trace.at("dispatch.executor_ready");
        let payload = self
            .blocking(move |store, host| {
                let principal = host.task_principal(peer)?;
                let origin = store.dispatch_origin(&host.task_owner(), &manifest)?;
                if principal != origin.principal {
                    return Err(durable::Error::NotVisible.into());
                }
                let approval = store.approval_origin(&host.task_owner(), &origin.decision)?;
                let binding =
                    host.approval_binding(&store, &origin.manifest, Some(&approval.approver))?;
                Ok(store.claim_dispatch(&host.task_owner(), &binding.context(), &manifest)?)
            })
            .await?;
        use base64::Engine;
        let request = action(DelegationAction::Execute {
            offer: Box::new(EffectOffer {
                manifest: payload.manifest,
                decision: payload.decision,
                bytes_base64: base64::engine::general_purpose::STANDARD.encode(payload.bytes),
                authority_hint: self.host.delegation_hint()?,
            }),
        });
        self.dispatch_allowed(peer, origin.manifest.id.clone())
            .await?;
        // Exactly one business send. Every subsequent request is the original receipt.
        trace.at("dispatch.execute_send.start");
        // Select the advertised wire form before the single submission. Unknown
        // or denial never triggers a fallback write to the other endpoint.
        let exchange = async {
            if info.get("raw_effect").and_then(Value::as_u64) == Some(1)
                && let TaskAction::Delegation {
                    action: DelegationAction::Execute { offer },
                } = &request
            {
                client.effect_upload(offer).await
            } else {
                client.task(&request).await
            }
        };
        tokio::pin!(exchange);
        let reply = loop {
            tokio::select! {
                value=&mut exchange=>break value,
                _=tokio::time::sleep(CHECK)=>self.dispatch_allowed(peer,origin.manifest.id.clone()).await?,
            }
        };
        trace.at(match reply.state.as_str() {
            "confirmed" => "dispatch.execute_send.confirmed",
            "denied" => "dispatch.execute_send.denied",
            "rejected" => "dispatch.execute_send.rejected",
            _ => "dispatch.execute_send.unknown",
        });
        if let Ok(accepted) = confirmed::<DelegationSubmission>(reply) {
            if !matches(&accepted.status, &origin) {
                return Err(durable::Error::Corrupt.into());
            }
            if matches!(
                accepted.status.phase,
                DelegationPhase::Complete | DelegationPhase::Denied
            ) {
                self.record_dispatch(peer, &origin, accepted.status).await?;
                return Ok(());
            }
        }
        loop {
            tokio::time::sleep(CHECK).await;
            let status = self.receipt_at(&client, &origin).await;
            if matches!(status, Ok(ReceiptRead::AccessRefused)) {
                trace.at("dispatch.original_receipt_access_refused");
                // The send may already have happened. The existing owner job
                // settles this claimed operation as needs_reconciliation.
                return Err(durable::Error::NotVisible.into());
            }
            if let Ok(ReceiptRead::Observed(status)) = status {
                if !matches(&status, &origin) {
                    return Err(durable::Error::Corrupt.into());
                }
                if matches!(
                    status.phase,
                    DelegationPhase::Complete | DelegationPhase::Denied
                ) {
                    self.record_dispatch(peer, &origin, *status).await?;
                    trace.at("dispatch.original_terminal_receipt");
                    return Ok(());
                }
            }
        }
    }
}
impl PeerHost {
    pub(super) async fn start_dispatch(
        &self,
        peer: Option<DeviceId>,
        manifest: String,
        decision: String,
        target_hint: String,
    ) -> Result<Value> {
        hint(&target_hint)?;
        let (service, worker) = self.delegation_worker()?;
        let permit = service
            .execution
            .clone()
            .try_acquire_owned()
            .map_err(|_| durable::Error::Busy)?;
        let (sender, receiver) = tokio::sync::oneshot::channel();
        {
            let mut jobs = service.jobs.lock().map_err(|_| "task jobs poisoned")?;
            while jobs.try_join_next().is_some() {}
            jobs.spawn(async move {
                let _permit = permit;
                let id = manifest.clone();
                let accepted = worker
                    .blocking(move |store, host| {
                        let principal = host.task_principal(peer)?;
                        let origin = store.manifest_origin(&host.task_owner(), &id)?;
                        if origin.binding.initiator != principal {
                            return Err(durable::Error::NotVisible.into());
                        }
                        let approval = store.approval_origin(&host.task_owner(), &decision)?;
                        let binding =
                            host.approval_binding(&store, &origin, Some(&approval.approver))?;
                        let accepted =
                            store.begin_dispatch(&principal, &binding.context(), &id, &decision)?;
                        let checked = (|| {
                            if host.task_principal(peer)? != principal {
                                return Err(durable::Error::NotVisible.into());
                            }
                            store.delegation_status(&principal, &id)?;
                            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                        })();
                        if let Err(error) = checked {
                            // Even a post-commit view/admission failure must leave no
                            // accepted Pending record without an owner worker.
                            if accepted.applied {
                                store.settle_dispatch(&host.task_owner(), &id)?;
                            }
                            return Err(error);
                        }
                        Ok(accepted)
                    })
                    .await;
                let accepted = match accepted {
                    Ok(value) => value,
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        return;
                    }
                };
                let applied = accepted.applied;
                let _ = sender.send(Ok(accepted));
                if !applied {
                    return;
                }
                if !matches!(
                    tokio::time::timeout(
                        JOB,
                        worker.run_dispatch(peer, manifest.clone(), target_hint)
                    )
                    .await,
                    Ok(Ok(()))
                ) {
                    let _ = worker
                        .blocking(move |store, host| {
                            store.settle_dispatch(&host.task_owner(), &manifest)?;
                            Ok(())
                        })
                        .await;
                }
            });
        }
        Ok(serde_json::to_value(receiver.await??)?)
    }
    pub(super) async fn reconcile_dispatch(
        &self,
        peer: Option<DeviceId>,
        manifest: String,
        target_hint: String,
    ) -> Result<Value> {
        hint(&target_hint)?;
        let (_, worker) = self.delegation_worker()?;
        let mut origin = worker.dispatch_origin(peer, manifest.clone()).await?;
        if matches!(
            origin.status.phase,
            DelegationPhase::Complete | DelegationPhase::Denied | DelegationPhase::Pending
        ) {
            return Ok(serde_json::to_value(origin.status)?);
        }
        if origin.status.phase == DelegationPhase::NeedsReconciliation {
            let id = manifest.clone();
            let result = worker
                .blocking(move |store, host| Ok(store.settle_dispatch(&host.task_owner(), &id)?))
                .await?;
            if result.phase == DelegationPhase::Denied {
                return Ok(serde_json::to_value(result)?);
            }
            origin = worker.dispatch_origin(peer, manifest).await?;
        }
        let client = self
            .delegation_client(origin.manifest.binding.target.node.parse()?, &target_hint)
            .await?;
        let outcome = worker.receipt_at(&client, &origin).await;
        if let Ok(ReceiptRead::Observed(outcome)) = outcome
            && matches!(
                outcome.phase,
                DelegationPhase::Complete | DelegationPhase::Denied
            )
        {
            return Ok(serde_json::to_value(
                worker.record_dispatch(peer, &origin, *outcome).await?,
            )?);
        }
        let checked = worker.dispatch_origin(peer, origin.manifest.id).await?;
        Ok(serde_json::to_value(checked.status)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_an_explicit_application_access_refusal_ends_the_receipt_wait() {
        let denied = || TaskReply {
            state: "denied".into(),
            request: None,
            value: None,
            error: Some(durable::Error::NotVisible),
        };
        assert!(matches!(
            receipt_reply(denied()),
            Ok(ReceiptRead::AccessRefused)
        ));
        for (state, error) in [
            ("unknown", None),
            ("denied", None),
            ("denied", Some(durable::Error::Storage)),
            ("rejected", Some(durable::Error::Busy)),
            ("rejected", Some(durable::Error::NotReady)),
            ("rejected", Some(durable::Error::Unsupported)),
        ] {
            assert!(
                receipt_reply(TaskReply {
                    state: state.into(),
                    request: None,
                    value: None,
                    error
                })
                .is_err()
            );
        }
        let mut malformed = denied();
        malformed.value = Some(json!({"unexpected":true}));
        assert!(receipt_reply(malformed).is_err());
    }
}
