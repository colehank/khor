//! One opt-in read over an existing Task, never an attachment or approval.
use super::*;
use durable::{ActivityPlan, Error, Handoff, MyReview, ReviewOutcome, TaskActivity};

impl PeerHost {
    pub(super) fn task_activity(
        &self,
        store: &Store,
        principal: &Principal,
        peer: Option<DeviceId>,
        task: &TaskRef,
        selected: &str,
    ) -> Result<Value> {
        let before = store.inspect(principal, task)?;
        let run = store.inspect_run(principal, task, selected)?;
        let creator = store.task_creator(task)?;
        let controller = *principal == creator || *principal == self.task_owner();
        let mut sessions = vec![];
        let plan = if controller {
            let definition = store.execution_definition(principal, task, run.task_revision)?;
            sessions = store.task_sessions(principal, task)?;
            // Only show the original exit identifier to a controller while the
            // selected route is still readable. Do not expose IPs or paths.
            let exit = if *principal == creator {
                let actor = principal.device.parse()?;
                execution::fetch(&definition, run.operation.parse()?, self.id)
                    .ok()
                    .and_then(|fetch| {
                        let route = fetch.route;
                        let ticket = self
                            .route_ticket(actor, &route.resource, &route.generation)
                            .ok()?;
                        (ticket.0.info == route).then_some(route.exit.node)
                    })
            } else {
                None
            };
            Some(ActivityPlan {
                goal: definition.goal,
                criteria: definition.criteria,
                exit,
            })
        } else {
            None
        };
        let mut handoffs = Vec::new();
        let mut expires = u64::MAX;
        if !run.artifacts.is_empty() {
            for manifest in store.task_manifests(principal, task, selected, self.task_now()?)? {
                let id = &manifest.id;
                let review = match store.review(principal, id, None, |m| {
                    self.approval_binding(store, m, Some(principal))
                        .map_err(|_| Error::Storage)
                }) {
                    Ok(review) => {
                        expires = expires.min(review.until.saturating_mul(1000));
                        Some(match review.outcome {
                            ReviewOutcome::Declined => MyReview::Declined,
                            _ if !review.applicable => MyReview::Inactive,
                            ReviewOutcome::Approved { .. } => MyReview::Approved,
                            ReviewOutcome::Pending => MyReview::Pending,
                        })
                    }
                    Err(Error::NotVisible) if controller => None,
                    Err(Error::NotVisible) => continue,
                    Err(error) => return Err(error.into()),
                };
                let binding = self.approval_binding(store, &manifest, None)?;
                let current = store.manifest_current(principal, id, &binding.context())?;
                let dispatch = match store.delegation_status(principal, id) {
                    Ok(status) => Some(status),
                    Err(Error::NotReady) => None,
                    Err(error) => return Err(error.into()),
                };
                let entry = manifest.binding;
                handoffs.push(Handoff {
                    target: entry.target,
                    artifact: entry.artifact,
                    operation: entry.operation,
                    current,
                    review,
                    phase: dispatch.as_ref().map(|d| d.phase),
                    publication: dispatch.and_then(|d| d.receipt).map(|r| r.publication),
                });
            }
        }
        // Filter independently. A revoked shell must not suppress the
        // progress or another authorized session, even for the creator.
        sessions.retain(|s| {
            self.check_task_terminal(peer, &s.node, &s.session, &s.generation, false)
                .is_ok()
        });
        if store.inspect(principal, task)? != before
            || store.inspect_run(principal, task, selected)? != run
        {
            return Err(Error::Busy.into());
        }
        if peer.is_some() && self.current_task_subject(&creator.device)? != creator {
            return Err(Error::NotVisible.into());
        }
        let display_ms = expires.saturating_sub(self.catalog_minimum()?).min(5000);
        if display_ms == 0 {
            return Err(Error::Busy.into());
        }
        let value = TaskActivity {
            task: task.clone(),
            revision: before.revision,
            phase: before.phase,
            latest: before.latest_run.ok_or(Error::Corrupt)?.id,
            run,
            plan,
            sessions,
            handoffs,
            display_ms,
        };
        if !value.matches(task, selected) {
            return Err(Error::Corrupt.into());
        }
        Ok(serde_json::to_value(value)?)
    }
}

impl PeerHost {
    /// Both the task and each exact session must remain accessible. The
    /// writable bit is a UI hint. Only a fresh terminal attach grants control.
    pub(super) fn visible_task(
        &self,
        store: &Store,
        principal: &Principal,
        peer: Option<DeviceId>,
        task: &TaskRef,
    ) -> Result<Value> {
        let access = |b: &SessionBinding| {
            let allowed = |write| {
                self.check_task_terminal(peer, &b.node, &b.session, &b.generation, write)
                    .is_ok()
            };
            if allowed(true) {
                Some(true)
            } else {
                allowed(false).then_some(false)
            }
        };
        let mut context = store.task_context(principal, task, access)?;
        if !context.matches(task) {
            return Err(Error::Corrupt.into());
        }
        let creator = store.task_creator(task)?;
        if peer.is_some() && self.current_task_subject(&creator.device)? != creator {
            return Err(Error::NotVisible.into());
        }
        context.sessions.retain_mut(|row| {
            if let Some(write) = access(&row.binding) {
                row.writable &= write;
                true
            } else {
                false
            }
        });
        if store.inspect(principal, task)? != context.progress {
            return Err(Error::Busy.into());
        }
        Ok(serde_json::to_value(context)?)
    }
}
