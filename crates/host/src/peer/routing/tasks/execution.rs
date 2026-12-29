use super::*;

pub(super) fn fetch(definition: &Definition, operation: u64, home: DeviceId) -> Result<Fetch> {
    if operation == 0
        || definition
            .execution
            .as_ref()
            .is_none_or(|e| e.node != home.to_string() || e.capability != "http-get")
    {
        return Err(durable::Error::NotReady.into());
    }
    let input = definition.input.as_ref().ok_or(durable::Error::NotReady)?;
    let input: HttpInput =
        serde_json::from_slice(&input.bytes).map_err(|_| durable::Error::Invalid)?;
    let request = Fetch {
        route: input.route,
        request: operation,
        path: input.path,
    };
    request.validate()?;
    if request.route.node != home.to_string() {
        return Err(durable::Error::WrongStore.into());
    }
    Ok(request)
}
fn outputs(response: HttpResult) -> Vec<Output> {
    vec![
        Output {
            kind: ArtifactKind::HttpResponse,
            bytes: response.bytes,
        },
        Output {
            kind: ArtifactKind::TextReport,
            bytes: format!("{{\"http_status\":{}}}", response.status).into_bytes(),
        },
    ]
}
pub(super) struct Worker {
    pub(super) host: PeerHost,
    store: Arc<Store>,
    blocking: Arc<Semaphore>,
}
impl Worker {
    pub(super) fn new(mut host: PeerHost, store: Arc<Store>, blocking: Arc<Semaphore>) -> Self {
        host.tasks = None;
        Self {
            host,
            store,
            blocking,
        }
    }
    pub(super) async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(Arc<Store>, PeerHost) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let permit = self.blocking.clone().acquire_owned().await?;
        let store = self.store.clone();
        let host = self.host.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work(store, host)
        })
        .await?
    }
    async fn execute(
        &self,
        principal: Principal,
        task: TaskRef,
        run: String,
        authority: String,
    ) -> Result<()> {
        let original = principal.clone();
        let target = task.clone();
        let id = run.clone();
        let proof = authority.clone();
        let (claim, ticket) = self
            .blocking(move |store, host| {
                let actor = original.device.parse()?;
                let subject = if original == host.task_owner() {
                    None
                } else {
                    Some(actor)
                };
                if host.task_principal(subject)? != original {
                    return Err(durable::Error::NotVisible.into());
                }
                let saved = store.inspect_run(&original, &target, &id)?;
                let definition =
                    store.execution_definition(&original, &target, saved.task_revision)?;
                let request = fetch(&definition, saved.operation.parse()?, host.id)?;
                let ticket =
                    host.route_ticket(actor, &request.route.resource, &request.route.generation)?;
                if ticket.0.info != request.route || ticket.1.fingerprint()? != proof {
                    return Err(durable::Error::NotVisible.into());
                }
                Ok((store.claim_run(&original, &target, &id, &proof)?, ticket))
            })
            .await?;
        let actor = claim.principal.device.parse()?;
        let request = fetch(
            &claim.definition,
            claim.run.operation.parse()?,
            self.host.id,
        )?;
        let outcome = self.host.execute_task_fetch(actor, request, ticket).await?;
        if outcome.state != "complete" {
            return Err(durable::Error::NotReady.into());
        }
        let response = outcome.response.ok_or(durable::Error::Corrupt)?;
        self.blocking(move |store, host| {
            store.complete_run(
                &host.task_owner(),
                &task,
                &run,
                &authority,
                &outputs(response),
            )?;
            Ok(())
        })
        .await
    }
}
impl PeerHost {
    pub(super) async fn start_task(
        &self,
        peer: Option<DeviceId>,
        task: TaskRef,
        revision: u64,
        request: String,
        operation: u64,
    ) -> Result<Value> {
        let actor = peer.unwrap_or(self.id);
        let service = self.tasks.as_ref().ok_or(durable::Error::NotReady)?;
        let permit = service
            .execution
            .clone()
            .try_acquire_owned()
            .map_err(|_| durable::Error::Busy)?;
        let mut host = self.clone();
        host.tasks = None;
        let worker = Worker {
            host,
            store: service.store.clone(),
            blocking: service.blocking.clone(),
        };
        let (sender, receiver) = tokio::sync::oneshot::channel();
        {
            let mut jobs = service.jobs.lock().map_err(|_| "task jobs poisoned")?;
            while jobs.try_join_next().is_some() {}
            // The bounded Host job owns acceptance before any durable write. Dropping the
            // request future drops only its answer receiver, never this acceptance/claim job.
            jobs.spawn(async move {
                let _permit = permit;
                let target = task.clone();
                let accepted = worker
                    .blocking(move |store, host| {
                        let principal = host.task_principal(peer)?;
                        let definition =
                            store.execution_definition(&principal, &target, revision)?;
                        let fetch = fetch(&definition, operation, host.id)?;
                        let ticket = host.route_ticket(
                            actor,
                            &fetch.route.resource,
                            &fetch.route.generation,
                        )?;
                        if ticket.0.info != fetch.route {
                            return Err(durable::Error::NotVisible.into());
                        }
                        let authority = ticket.1.fingerprint()?;
                        let submitted = store.begin_run(
                            &principal,
                            &target,
                            revision,
                            &request,
                            &operation.to_string(),
                            &authority,
                        )?;
                        if host.task_principal(peer).ok().as_ref() != Some(&principal) {
                            if submitted.applied {
                                let _ = store.abandon_pending(
                                    &host.task_owner(),
                                    &target,
                                    &submitted.run.id,
                                );
                            }
                            return Err(durable::Error::NotVisible.into());
                        }
                        Ok((principal, authority, submitted))
                    })
                    .await;
                let (principal, authority, submitted) = match accepted {
                    Ok(accepted) => accepted,
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        return;
                    }
                };
                let run = submitted.run.id.clone();
                let applied = submitted.applied;
                let _ = sender.send(Ok(submitted));
                if !applied {
                    return;
                }
                let original = task.clone();
                let id = run.clone();
                let finished = tokio::time::timeout(
                    Duration::from_secs(30),
                    worker.execute(principal, task, run, authority),
                )
                .await;
                if !matches!(finished, Ok(Ok(()))) {
                    let _ = worker
                        .blocking(move |store, host| {
                            if store
                                .abandon_pending(&host.task_owner(), &original, &id)
                                .is_err()
                            {
                                let _ = store.mark_unknown(&host.task_owner(), &original, &id);
                            }
                            Ok(())
                        })
                        .await;
                }
            });
        }
        Ok(serde_json::to_value(receiver.await??)?)
    }
    pub(super) async fn reconcile_task(
        &self,
        peer: Option<DeviceId>,
        task: TaskRef,
        run: String,
    ) -> Result<Value> {
        self.task_blocking(move |store, host| {
            let principal = host.task_principal(peer)?;
            let known = store.inspect_run(&principal, &task, &run)?;
            if known.phase == RunPhase::Completed {
                return Ok(serde_json::to_value(known)?);
            }
            let claim = store.reconciliation(&principal, &task, &run)?;
            let actor = claim.principal.device.parse()?;
            let request = fetch(&claim.definition, claim.run.operation.parse()?, host.id)?;
            let outcome = host.task_original_receipt(
                actor,
                &claim.principal.admission,
                &claim.authority,
                &request,
            )?;
            if let Some(response) = outcome.response.filter(|_| outcome.state == "complete") {
                store.complete_run(
                    &host.task_owner(),
                    &task,
                    &run,
                    &claim.authority,
                    &outputs(response),
                )?;
            } else {
                let _ = store.mark_unknown(&host.task_owner(), &task, &run);
            }
            if host.task_principal(peer)? != principal {
                return Err(durable::Error::NotVisible.into());
            }
            Ok(serde_json::to_value(
                store.inspect_run(&principal, &task, &run)?,
            )?)
        })
        .await
    }
    pub(super) fn task_body_authority(
        &self,
        store: &Store,
        principal: &Principal,
        reference: &ArtifactRef,
    ) -> Result<Option<String>> {
        let origin = store.artifact_origin(&self.task_owner(), reference)?;
        let proof = || -> Option<String> {
            if origin.principal != *principal {
                return None;
            }
            let actor = principal.device.parse().ok()?;
            let request = fetch(
                &origin.definition,
                origin.run.operation.parse().ok()?,
                self.id,
            )
            .ok()?;
            let ticket = self
                .route_ticket(actor, &request.route.resource, &request.route.generation)
                .ok()?;
            (ticket.0.info == request.route)
                .then(|| ticket.1.fingerprint().ok())
                .flatten()
        };
        Ok(proof())
    }
    /// A visibility check is inert. It neither fetches body bytes nor
    /// provides a token that another operation can use for authorization.
    pub(super) fn task_body_check(
        &self,
        store: &Store,
        principal: &Principal,
        reference: &ArtifactRef,
    ) -> Result<Value> {
        let before = self.task_body_authority(store, principal, reference)?;
        store.body_display_ms(
            principal,
            reference,
            before.as_deref(),
            self.catalog_minimum()?,
        )?;
        let after = self.task_body_authority(store, principal, reference)?;
        if before != after {
            return Err(durable::Error::NotVisible.into());
        }
        let remaining = store.body_display_ms(
            principal,
            reference,
            after.as_deref(),
            self.catalog_minimum()?,
        )?;
        Ok(json!({"reference":reference,"display_ms":remaining}))
    }

    pub(super) fn task_body(
        &self,
        store: &Store,
        principal: &Principal,
        reference: &ArtifactRef,
    ) -> Result<Value> {
        use base64::Engine;
        let before = self.task_body_authority(store, principal, reference)?;
        let bytes = store.body(principal, reference, before.as_deref(), self.task_now()?)?;
        let after = self.task_body_authority(store, principal, reference)?;
        if before != after {
            return Err(durable::Error::NotVisible.into());
        }
        // The second bounded check also covers grants that expired while reading.
        store.body(principal, reference, after.as_deref(), self.task_now()?)?;
        Ok(
            json!({"reference":reference,"bytes_base64":base64::engine::general_purpose::STANDARD.encode(bytes)}),
        )
    }
}
