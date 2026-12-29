use super::*;

/// Permission evidence, not capability negotiation. Only an acknowledged,
/// still-current Context for this exact binding can admit the inert side read.
pub(super) struct ContextLease {
    binding: durable::SessionBinding,
    writable: bool,
    until: Instant,
}
impl ContextLease {
    fn from_response(result: &Response) -> Option<Self> {
        let readout = result.as_ref().ok()?;
        let Status::Task(task) = &readout.status else {
            return None;
        };
        if !task.supported {
            return None;
        }
        let row = task.context.current()?;
        Some(Self {
            binding: row.binding.clone(),
            writable: row.writable,
            until: readout.progress_until,
        })
    }
    fn current(&self, binding: &durable::SessionBinding, write: bool, now: Instant) -> bool {
        now < self.until && self.binding == *binding && (!write || self.writable)
    }
    fn permits(
        &self,
        query: &Query,
        binding: &durable::SessionBinding,
        write: bool,
        now: Instant,
    ) -> bool {
        self.current(binding, write, now)
            && query.locator.task == binding.task
            && query.locator.run.is_none()
            && query.body.is_none()
            && !query.activity
    }
}

pub(super) enum Turn {
    Finished(bool),
    Deferred(Box<Request>, bool),
    Retire,
    Closed,
}

impl Settings {
    /// One existing UI request budget, including queue time. Dropping the
    /// receiver cancels only this read; it never starts another request.
    pub(super) async fn respond(
        &self,
        mut response: oneshot::Sender<Response>,
        deadline: Instant,
        operation: impl std::future::Future<Output = Response>,
        lease: &mut Option<ContextLease>,
    ) -> bool {
        let mut evidence = trace::Span::start("progress-worker");
        let operation = if Instant::now() >= deadline {
            Some(Err(Failure::Unavailable))
        } else {
            tokio::select! {
                biased;
                _ = response.closed() => None,
                result = tokio::time::timeout_at(deadline.into(), operation) => {
                    let result = result.unwrap_or(Err(Failure::Unavailable));
                    // A ready future and timer can coincide. Never publish a
                    // success which crossed the original absolute budget.
                    Some(if result.is_ok() && Instant::now() >= deadline {
                        Err(Failure::Unavailable)
                    } else { result })
                }
            }
        };
        if let Some(result) = &operation {
            evidence.finish(result);
        } else {
            evidence.end("cancelled");
        }
        let retire = !matches!(
            operation,
            Some(Ok(Readout {
                display: None | Some(Ok(_) | Err(Failure::Denied)),
                ..
            }))
        );
        *lease = None;
        if let Some(result) = operation {
            let next = ContextLease::from_response(&result);
            #[cfg(test)]
            let confirmed = matches!(
                &result,
                Ok(Readout {
                    status: Status::Task(_),
                    ..
                })
            );
            let delivered = response.send(result).is_ok();
            if delivered {
                *lease = next;
            }
            #[cfg(test)]
            if let Some(gate) = &self.test_read_gate {
                gate.context_completed(confirmed && delivered);
            }
        }
        retire
    }

    pub(super) async fn terminal_turn(
        &self,
        link: &mut shell::Connection,
        channel: Option<&Channel>,
        command: shell::Command,
        queue: &mut mpsc::Receiver<Request>,
        lease: &mut Option<ContextLease>,
    ) -> Turn {
        let (binding, write) = link.refresh_scope();
        let binding = binding.clone();
        let operation = link.next(self, channel, command);
        tokio::pin!(operation);
        let request = tokio::select! {
            biased;
            result = &mut operation => return Turn::Finished(result),
            request = queue.recv() => request,
        };
        let Some(request) = request else {
            return Turn::Closed;
        };
        let Some(channel) = channel else {
            return Turn::Deferred(Box::new(request), operation.await);
        };
        let now = Instant::now();
        if request.deadline <= now
            || !lease
                .as_ref()
                .is_some_and(|proof| proof.permits(&request.query, &binding, write, now))
            || channel.context.as_ref() != Some(&(binding.task.store.clone(), true))
            || !channel.client.task_channel_open(self.target)
        {
            // Keep non-Context, changed binding/authority, legacy and expired
            // requests in their original serial order. At most one is held.
            return Turn::Deferred(Box::new(request), operation.await);
        }
        let Request {
            query,
            response,
            deadline,
        } = request;
        let refresh = async {
            #[cfg(test)]
            if let Some(gate) = &self.test_read_gate {
                gate.context_started();
            }
            self.check_within(deadline).await?;
            self.current_context(&query.locator.task, channel, true, deadline)
                .await
        };
        let (live, retire) = {
            let refresh = self.respond(response, deadline, refresh, lease);
            tokio::pin!(refresh);
            // At most one independent Context per terminal turn. Poll both
            // futures; a due refresh never cancels/restarts a successful Input.
            tokio::select! {
                biased;
                live = &mut operation => (Some(live), refresh.await),
                retire = &mut refresh => (None, retire),
            }
        };
        if retire {
            return Turn::Retire;
        }
        if let Some(live) = live {
            return Turn::Finished(live);
        }
        // A new authoritative Context can withdraw a binding or write grant
        // without withdrawing access to Task progress. An already reserved
        // Input stays unknown in the ledger, eligible only for Receipt.
        if !lease
            .as_ref()
            .is_some_and(|proof| proof.current(&binding, write, Instant::now()))
        {
            return Turn::Finished(false);
        }
        Turn::Finished(operation.await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn binding() -> durable::SessionBinding {
        let task = TaskRef {
            node: "device".into(),
            store: "store".into(),
            task: "one".into(),
        };
        durable::SessionBinding {
            task,
            revision: 1,
            node: "device".into(),
            session: "tty".into(),
            generation: "epoch".into(),
        }
    }
    fn query(binding: &durable::SessionBinding) -> Query {
        Query {
            locator: Locator {
                task: binding.task.clone(),
                run: None,
            },
            body: None,
            activity: false,
        }
    }
    fn lease(binding: &durable::SessionBinding, now: Instant) -> ContextLease {
        ContextLease {
            binding: binding.clone(),
            writable: true,
            until: now + BUDGET,
        }
    }
    fn settings(root: &Path) -> Settings {
        let identity = root.join("reader");
        let host = PeerHost::initialize(&identity).unwrap();
        let target = PeerHost::initialize(&root.join("target")).unwrap().id();
        host.set_pair(target, true).unwrap();
        Settings {
            test_read_gate: None,
            test_local_gate: None,
            test_local_slots: Some(Arc::new(tokio::sync::Semaphore::new(1))),
            identity,
            policy: None,
            network: NetworkConfig::default(),
            actor: host.id(),
            target,
            bind: "127.0.0.1:0".parse().unwrap(),
            hint: "127.0.0.1:1".parse().unwrap(),
            admission: Arc::new(host.task_admission(target).unwrap()),
        }
    }

    #[test]
    fn only_a_current_exact_binding_and_inert_context_can_overlap() {
        let now = Instant::now();
        let binding = binding();
        let proof = lease(&binding, now);
        assert!(proof.permits(&query(&binding), &binding, true, now));
        assert!(!proof.permits(&query(&binding), &binding, true, now + BUDGET));
        for change in 0..8 {
            let mut query = query(&binding);
            let mut current = binding.clone();
            match change {
                0 => query.locator.run = Some("original-run".into()),
                1 => query.activity = true,
                2 => query.locator.task.task = "other-task".into(),
                3 => query.locator.task.store = "other-store".into(),
                4 => query.locator.task.node = "other-node".into(),
                5 => current.generation = "replacement".into(),
                6 => current.revision += 1,
                7 => {
                    query.body = Some(Body::Check(Artifact {
                        reference: durable::ArtifactRef {
                            task: binding.task.clone(),
                            artifact: "proof".into(),
                            version: durable::digest(b"proof"),
                        },
                        run: "run".into(),
                        task_revision: 1,
                        input_version: durable::digest(b"input"),
                        byte_len: 5,
                        kind: durable::ArtifactKind::TextReport,
                    }))
                }
                _ => unreachable!(),
            }
            assert!(!proof.permits(&query, &current, true, now));
        }
        let mut withdrawn = lease(&binding, now);
        withdrawn.writable = false;
        assert!(!withdrawn.permits(&query(&binding), &binding, true, now));
        assert!(withdrawn.permits(&query(&binding), &binding, false, now));
    }

    #[test]
    fn cancelled_or_already_expired_queries_do_not_poll_or_refresh_authority() {
        let root = tempfile::tempdir().unwrap();
        let settings = settings(root.path());
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                for expired in [false, true] {
                    let now = Instant::now();
                    let mut proof = Some(lease(&binding(), now));
                    let polls = Cell::new(0);
                    let operation = async {
                        polls.set(polls.get() + 1);
                        Err(Failure::Invalid)
                    };
                    let (response, mut reply) = oneshot::channel();
                    if !expired {
                        reply.close();
                    }
                    let deadline = if expired {
                        now - Duration::from_millis(1)
                    } else {
                        now + BUDGET
                    };
                    assert!(
                        settings
                            .respond(response, deadline, operation, &mut proof)
                            .await
                    );
                    assert_eq!(polls.get(), 0);
                    assert!(proof.is_none());
                    if expired {
                        assert!(matches!(reply.await, Ok(Err(Failure::Unavailable))));
                    }
                }
            });
    }

    #[test]
    fn an_authoritative_post_check_error_cannot_reuse_the_prior_context_lease() {
        let root = tempfile::tempdir().unwrap();
        let settings = settings(root.path());
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                for error in [
                    Failure::Changed,
                    Failure::Denied,
                    Failure::Unavailable,
                    Failure::Invalid,
                ] {
                    let now = Instant::now();
                    let mut proof = Some(lease(&binding(), now));
                    let (response, reply) = oneshot::channel();
                    assert!(
                        settings
                            .respond(response, now + BUDGET, async { Err(error) }, &mut proof)
                            .await
                    );
                    assert!(matches!(reply.await, Ok(Err(actual)) if actual == error));
                    assert!(proof.is_none());
                }
            });
    }
    #[test]
    fn local_pairing_changed_after_authorization_is_a_real_post_check_failure() {
        let root = tempfile::tempdir().unwrap();
        let settings = settings(root.path());
        let authorized = settings.check().unwrap();
        // A real on-disk pairing change after successful admission, not a
        // manufactured Failure value or elapsed display timer.
        authorized.set_pair(settings.target, false).unwrap();
        let now = Instant::now();
        let mut proof = Some(lease(&binding(), now));
        let (response, reply) = oneshot::channel();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let post_check = async {
                    settings.check()?;
                    Err(Failure::Invalid) // Must never reach the reply parser.
                };
                assert!(
                    settings
                        .respond(response, now + BUDGET, post_check, &mut proof)
                        .await
                );
                assert!(matches!(reply.await, Ok(Err(Failure::Changed))));
                assert!(proof.is_none());
            });
    }
}
