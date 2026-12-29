//! Explicit readonly-candidate lease. No persistent grant or ordinary relay change.
use super::*;
use std::sync::Mutex;
pub(in crate::peer) const MAX_MS: u64 = 6000;
#[derive(Clone, PartialEq, Eq)]
struct Binding {
    connection: usize,
    attachment: String,
    grant: String,
}
#[derive(Default)]
pub(super) struct CandidateLease {
    state: Mutex<Option<(Binding, Instant)>>,
    changed: tokio::sync::Notify,
}
#[derive(Debug, Serialize)]
pub(in crate::peer) struct Ack {
    version: u8,
    readonly: bool,
    within_ms: u64,
}
impl Ack {
    pub(in crate::peer) fn value(self) -> serde_json::Value {
        serde_json::json!({"version":self.version,"readonly":self.readonly,"within_ms":self.within_ms})
    }
}
impl CandidateLease {
    pub(super) fn until(&self) -> Option<Instant> {
        self.state
            .lock()
            .map(|v| v.as_ref().map(|v| v.1))
            .unwrap_or_else(|_| Some(Instant::now()))
    }
    pub(super) fn request(
        &self,
        connection: usize,
        scope: &terminal::Scope,
        grant: &str,
        action: &terminal::Action,
        requested: Option<u64>,
        authority: Instant,
    ) -> Result<Option<Ack>> {
        self.validate_at(
            Instant::now(),
            Binding {
                connection,
                attachment: scope.attachment.clone(),
                grant: grant.into(),
            },
            action,
            requested,
            authority,
        )
    }
    fn validate_at(
        &self,
        now: Instant,
        binding: Binding,
        action: &terminal::Action,
        requested: Option<u64>,
        authority: Instant,
    ) -> Result<Option<Ack>> {
        let state = self
            .state
            .lock()
            .map_err(|_| "candidate lease state poisoned")?;
        Ok(Self::plan(state.as_ref(), now, binding, action, requested, authority)?.map(|v| v.2))
    }
    #[cfg(test)]
    fn at(
        &self,
        now: Instant,
        binding: Binding,
        action: &terminal::Action,
        requested: Option<u64>,
        authority: Instant,
    ) -> Result<Option<Ack>> {
        self.commit_at(now, binding, action, requested, authority, || Ok(()))
    }
    pub(super) fn publish(
        &self,
        connection: usize,
        scope: &terminal::Scope,
        grant: &str,
        requested: Option<u64>,
        authority: Instant,
        publish_view: impl FnOnce() -> Result<()>,
    ) -> Result<Option<Ack>> {
        self.commit_at(
            Instant::now(),
            Binding {
                connection,
                attachment: scope.attachment.clone(),
                grant: grant.into(),
            },
            &terminal::Action::Attach {
                write: false,
                resume: false,
            },
            requested,
            authority,
            publish_view,
        )
    }
    fn commit_at(
        &self,
        now: Instant,
        binding: Binding,
        action: &terminal::Action,
        requested: Option<u64>,
        authority: Instant,
        publish_view: impl FnOnce() -> Result<()>,
    ) -> Result<Option<Ack>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "candidate lease state poisoned")?;
        let planned = Self::plan(state.as_ref(), now, binding, action, requested, authority)?;
        // The caller holds its registry guard. This callback is memory-only,
        // validates live/deadline/writer state and publishes the view or errors.
        // No lease state or timer notification is published on any error.
        publish_view()?;
        let Some((binding, until, ack)) = planned else {
            return Ok(None);
        };
        *state = Some((binding, until));
        drop(state);
        self.changed.notify_waiters();
        Ok(Some(ack))
    }
    fn plan(
        state: Option<&(Binding, Instant)>,
        now: Instant,
        binding: Binding,
        action: &terminal::Action,
        requested: Option<u64>,
        authority: Instant,
    ) -> Result<Option<(Binding, Instant, Ack)>> {
        if let Some((original, until)) = state {
            if original != &binding || now >= *until || now >= authority {
                return error("read candidate lease ended or changed");
            }
            if !matches!(
                action,
                terminal::Action::Read { .. }
                    | terminal::Action::KeepAlive
                    | terminal::Action::Attach {
                        write: false,
                        resume: false
                    }
            ) {
                return error("read candidate cannot become a writer or detach");
            }
        }
        let Some(requested) = requested else {
            return Ok(None);
        };
        if requested == 0
            || requested > MAX_MS
            || !matches!(
                action,
                terminal::Action::Attach {
                    write: false,
                    resume: false
                }
            )
            || now >= authority
        {
            return error("invalid readonly candidate lease");
        }
        let until = (now + Duration::from_millis(requested)).min(authority);
        let until = state.map_or(until, |(_, old)| until.min(*old));
        let within_ms = until
            .saturating_duration_since(now)
            .as_millis()
            .min(u128::from(MAX_MS)) as u64;
        if within_ms == 0 {
            return error("read candidate lease expired");
        }
        Ok(Some((
            binding,
            until,
            Ack {
                version: 1,
                readonly: true,
                within_ms,
            },
        )))
    }
    pub(super) async fn expired(&self) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            match self.until() {
                Some(until) => {
                    tokio::select! {_=tokio::time::sleep_until(until.into())=>return,_=&mut changed=>{}}
                }
                None => changed.await,
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn binding() -> Binding {
        Binding {
            connection: 1,
            attachment: "view".into(),
            grant: "grant".into(),
        }
    }
    fn attach() -> terminal::Action {
        terminal::Action::Attach {
            write: false,
            resume: false,
        }
    }
    #[test]
    fn candidate_validation_cannot_arm_before_attach_validation_succeeds() {
        let lease = CandidateLease::default();
        let now = Instant::now();
        lease
            .validate_at(
                now,
                binding(),
                &attach(),
                Some(1000),
                now + Duration::from_secs(20),
            )
            .unwrap();
        // A subsequent stale grant/epoch or view-capacity rejection must leave
        // the carrier exactly ordinary; pure validation has no commit rights.
        assert!(lease.until().is_none());
    }
    #[test]
    fn failed_view_publication_preserves_absent_or_existing_lease_and_error() {
        let lease = CandidateLease::default();
        let now = Instant::now();
        let authority = now + Duration::from_secs(20);
        let fail = || Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
        let error = lease
            .commit_at(now, binding(), &attach(), Some(1000), authority, fail)
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert!(lease.until().is_none());
        lease
            .at(now, binding(), &attach(), Some(6000), authority)
            .unwrap();
        let original = lease.until();
        assert!(
            lease
                .commit_at(now, binding(), &attach(), Some(1000), authority, || Err(
                    "view capacity or cancellation".into()
                ))
                .is_err()
        );
        assert_eq!(lease.until(), original);
        let called = std::cell::Cell::new(false);
        assert!(
            lease
                .commit_at(
                    now,
                    binding(),
                    &terminal::Action::Attach {
                        write: false,
                        resume: true
                    },
                    Some(1000),
                    authority,
                    || {
                        called.set(true);
                        Ok(())
                    }
                )
                .is_err()
        );
        assert!(!called.get());
        assert_eq!(lease.until(), original);
    }
    #[test]
    fn fixed_authority_bound_and_repeat_cannot_renew_or_change_owner() {
        let lease = CandidateLease::default();
        let now = Instant::now();
        let authority = now + Duration::from_secs(3);
        let ack = lease
            .at(now, binding(), &attach(), Some(6000), authority)
            .unwrap()
            .unwrap();
        assert_eq!(ack.within_ms, 3000);
        lease
            .at(
                now + Duration::from_secs(1),
                binding(),
                &attach(),
                Some(6000),
                authority,
            )
            .unwrap();
        assert_eq!(lease.until(), Some(authority));
        assert!(
            lease
                .at(
                    authority,
                    binding(),
                    &attach(),
                    Some(6000),
                    authority + Duration::from_secs(3)
                )
                .is_err()
        );
        let mut owners = [binding(), binding(), binding()];
        owners[0].connection += 1;
        owners[1].attachment = "other".into();
        owners[2].grant = "other".into();
        for other in owners {
            assert!(lease.at(now, other, &attach(), Some(1), authority).is_err());
        }
        for action in [
            terminal::Action::Attach {
                write: true,
                resume: false,
            },
            terminal::Action::Attach {
                write: false,
                resume: true,
            },
            terminal::Action::Detach,
            terminal::Action::WriteReady,
            terminal::Action::Input {
                request: "1".into(),
                bytes: vec![],
            },
        ] {
            assert!(lease.at(now, binding(), &action, None, authority).is_err());
        }
    }
    #[test]
    fn ordinary_view_is_unchanged_and_zero_oversize_or_nonattach_cannot_arm() {
        let lease = CandidateLease::default();
        let now = Instant::now();
        let authority = now + Duration::from_secs(20);
        lease
            .at(
                now,
                binding(),
                &terminal::Action::WriteReady,
                None,
                authority,
            )
            .unwrap();
        assert!(lease.until().is_none());
        for duration in [0, MAX_MS + 1] {
            assert!(
                lease
                    .at(now, binding(), &attach(), Some(duration), authority)
                    .is_err()
            );
        }
        assert!(
            lease
                .at(
                    now,
                    binding(),
                    &terminal::Action::Read { cursor: 0 },
                    Some(1),
                    authority
                )
                .is_err()
        );
        lease
            .at(now, binding(), &attach(), Some(MAX_MS), authority)
            .unwrap();
        assert_eq!(lease.until(), Some(now + Duration::from_millis(MAX_MS)));
    }
    #[tokio::test(start_paused = true)]
    async fn target_timer_self_expires_without_polling_or_more_frames() {
        let lease = CandidateLease::default();
        let now = tokio::time::Instant::now();
        lease
            .at(
                now.into_std(),
                binding(),
                &attach(),
                Some(10),
                (now + Duration::from_secs(1)).into_std(),
            )
            .unwrap();
        lease.expired().await;
        assert_eq!(tokio::time::Instant::now() - now, Duration::from_millis(10));
    }
    #[tokio::test(start_paused = true)]
    async fn shorter_repeated_request_wakes_timer_but_never_extends_it() {
        let lease = Arc::new(CandidateLease::default());
        let now = tokio::time::Instant::now();
        lease
            .at(
                now.into_std(),
                binding(),
                &attach(),
                Some(6000),
                (now + Duration::from_secs(20)).into_std(),
            )
            .unwrap();
        let timer = lease.clone();
        let waiter = tokio::spawn(async move { timer.expired().await });
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(1)).await;
        lease
            .at(
                (now + Duration::from_secs(1)).into_std(),
                binding(),
                &attach(),
                Some(1000),
                (now + Duration::from_secs(20)).into_std(),
            )
            .unwrap();
        waiter.await.unwrap();
        assert_eq!(tokio::time::Instant::now() - now, Duration::from_secs(2));
    }
    #[tokio::test(start_paused = true)]
    async fn ordinary_carrier_has_no_new_idle_timer() {
        assert!(
            tokio::time::timeout(Duration::from_secs(10), CandidateLease::default().expired())
                .await
                .is_err()
        );
    }
}
