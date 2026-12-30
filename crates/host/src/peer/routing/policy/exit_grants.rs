//! Local owner mutation and narrowly confirmed cross-process exit administration.
use super::*;

impl PeerHost {
    /// Reports only this local owner's management capability. A remote caller
    /// still needs the explicit ready/retired exchange before reporting completion.
    pub fn exit_administration_status(&self) -> ExitAdministrationStatus {
        if self.routing_owner.is_none() {
            return ExitAdministrationStatus::NotOwner;
        }
        #[cfg(unix)]
        {
            self.routing_exit_admin
                .as_ref()
                .map_or(ExitAdministrationStatus::Unavailable, |admin| {
                    admin.status()
                })
        }
        #[cfg(not(unix))]
        {
            ExitAdministrationStatus::Unavailable
        }
    }

    /// C explicitly names both the authenticated executor B and original actor A.
    pub fn grant_route_exit(
        &self,
        id: &str,
        executor: DeviceId,
        actor: DeviceId,
        ttl: u64,
    ) -> Result<()> {
        if self.routing_owner.is_none() {
            return error("exit grant needs confirmed live owner administration");
        }
        if ttl != 0
            && matches!(
                self.exit_administration_status(),
                ExitAdministrationStatus::Unavailable | ExitAdministrationStatus::Stopped
            )
        {
            return error("borrowed exit administration unavailable");
        }
        self.grant_route_exit_at(id, executor, actor, ttl, None)
    }

    /// Reports completion only after the live owner has fenced obsolete original flows.
    /// Failure after a durable mutation is unconfirmed; callers must not assume rollback.
    pub async fn grant_route_exit_confirmed(
        &self,
        id: &str,
        executor: DeviceId,
        actor: DeviceId,
        ttl: u64,
    ) -> Result<()> {
        let deadline = tokio::time::Instant::now() + REQUEST;
        tokio::time::timeout_at(deadline, async {
            if self.routing_owner.is_some() {
                let host = self.clone();
                let resource = id.to_owned();
                #[cfg(unix)]
                {
                    return self
                        .routing_exit_admin
                        .as_ref()
                        .ok_or("exit administration unavailable")?
                        .blocking(move || host.grant_route_exit(&resource, executor, actor, ttl))
                        .await;
                }
                #[cfg(not(unix))]
                {
                    return self
                        .routing_blocking(move || {
                            host.grant_route_exit(&resource, executor, actor, ttl)
                        })
                        .await;
                }
            }
            #[cfg(unix)]
            {
                self.grant_exit_remote(id, executor, actor, ttl, deadline)
                    .await
            }
            #[cfg(not(unix))]
            {
                error("exit owner administration is unavailable on this platform")
            }
        })
        .await?
    }

    pub(in crate::peer::routing) fn grant_route_exit_at(
        &self,
        id: &str,
        executor: DeviceId,
        actor: DeviceId,
        ttl: u64,
        expected: Option<(&str, &str)>,
    ) -> Result<()> {
        let policy = self.routing_load()?;
        self.live_routing(&policy, false)?;
        if expected.is_some_and(|(epoch, generation)| {
            epoch != policy.epoch
                || !policy
                    .exits
                    .iter()
                    .any(|exit| exit.info.resource == id && exit.info.generation == generation)
        }) {
            return error("exit grant owner epoch or publication changed");
        }
        let grant = if ttl == 0 {
            None
        } else {
            Some(Delegation {
                access: self.new_access(executor, &policy.epoch, ttl)?,
                actor: actor.to_string(),
                operation: "connect".into(),
            })
        };
        let mut wakes = exit_fence::Wakes::default();
        self.routing_edit(|current| {
            if current.epoch != policy.epoch {
                return error("routing epoch changed");
            }
            let exit = current
                .exits
                .iter_mut()
                .find(|e| e.info.resource == id)
                .ok_or("exit not published")?;
            if policy
                .exits
                .iter()
                .find(|e| e.info.resource == id)
                .map(|e| &e.info)
                != Some(&exit.info)
            {
                return error("exit generation changed");
            }
            // Retire the original scope before a replacement grant can become visible.
            // Registration uses this same routing-admin.lock ordering.
            let kept_ticket = grant.as_ref().map(serde_json::to_string).transpose()?;
            self.routing_exits.reconcile(
                id,
                executor,
                actor,
                kept_ticket.as_deref().map(|ticket| (&exit.info, ticket)),
                &mut wakes,
            )?;
            exit.grants.retain(|g| {
                g.access.subject != executor.to_string() || g.actor != actor.to_string()
            });
            if let Some(grant) = grant {
                if exit.grants.len() == 128 {
                    return error("exit grant capacity");
                }
                exit.grants.push(grant);
            }
            Ok(())
        })
    }

    #[cfg(unix)]
    pub(in crate::peer::routing) fn exit_admin_epoch(&self, service: bool) -> Result<String> {
        let policy = self.routing_load()?;
        self.live_routing(&policy, service)?;
        Ok(policy.epoch)
    }

    #[cfg(unix)]
    pub(in crate::peer::routing) fn reconcile_exit(
        &self,
        request: &exit_admin::Selection,
    ) -> Result<()> {
        let mut wakes = exit_fence::Wakes::default();
        let _lock = routing_lock(self.routing_root()?.join("routing-admin.lock"))?;
        let policy = self.routing_load()?;
        self.live_routing(&policy, true)?;
        if policy.epoch != request.epoch {
            return error("exit owner epoch changed");
        }
        let exit = policy
            .exits
            .iter()
            .find(|exit| exit.info.resource == request.resource)
            .ok_or("selected exit unavailable")?;
        if exit.info.generation != request.generation {
            return error("exit generation changed");
        }
        let current = match exit.grants.iter().find(|grant| {
            grant.actor == request.actor.to_string()
                && grant.access.subject == request.executor.to_string()
                && grant.operation == "connect"
        }) {
            Some(grant) => self
                .access_allowed(&grant.access, request.executor, &policy.epoch)
                .and_then(|allowed| {
                    if allowed {
                        Ok(Some(serde_json::to_string(grant)?))
                    } else {
                        Ok(None)
                    }
                }),
            None => Ok(None),
        };
        self.routing_exits.reconcile(
            &request.resource,
            request.executor,
            request.actor,
            current
                .as_ref()
                .ok()
                .and_then(|ticket| ticket.as_deref())
                .map(|ticket| (&exit.info, ticket)),
            &mut wakes,
        )?;
        // Unknown authority still retires IO, but cannot produce a positive reply.
        current.map(|_| ())
    }

    #[cfg(unix)]
    pub(in crate::peer::routing) fn exit_admin_selection(
        &self,
        id: &str,
        executor: DeviceId,
        actor: DeviceId,
    ) -> Result<exit_admin::Selection> {
        let policy = self.routing_load()?;
        self.live_routing(&policy, false)?;
        let exit = policy
            .exits
            .iter()
            .find(|exit| exit.info.resource == id)
            .ok_or("exit not published")?;
        Ok(exit_admin::Selection {
            epoch: policy.epoch,
            resource: id.into(),
            generation: exit.info.generation.clone(),
            executor,
            actor,
        })
    }
}
