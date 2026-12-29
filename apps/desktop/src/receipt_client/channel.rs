use super::*;

impl Settings {
    async fn read(&self, query: Query, channel: &mut Option<Channel>) -> Response {
        let host = self.check()?;
        if query.locator.task.node != self.target() {
            return Err(Failure::Invalid);
        }
        if let Some(old) = channel.take_if(|c| !c.client.task_channel_open(self.target)) {
            old.close().await;
        }
        if channel.is_none() {
            let endpoint = host
                .bind_address(self.bind)
                .await
                .map_err(|_| Failure::Unavailable)?;
            let client = host
                .routing_connect_address(&endpoint, self.target, self.hint)
                .await
                .map_err(|_| Failure::Unavailable)?;
            *channel = Some(Channel {
                endpoint,
                client,
                activity: None,
                context: None,
            });
        }
        let connection = channel.as_mut().ok_or(Failure::Unavailable)?;
        let client = &connection.client;
        self.check()?;
        let locator = &query.locator;
        if locator.run.is_none() {
            if query.body.is_some() || query.activity {
                return Err(Failure::Invalid);
            }
            let task = &locator.task;
            let supported = if let Some((generation, supported)) = &connection.context
                && generation == &task.store
            {
                *supported
            } else {
                let supported =
                    supports(client.task(&TaskAction::Info).await, task, "task_context")?;
                self.check()?;
                connection.context = Some((task.store.clone(), supported));
                supported
            };
            let action = context_action(task, supported);
            let sent = Instant::now();
            let reply = client.task(&action).await;
            self.check()?;
            return Ok(Readout {
                status: Status::Task(Box::new(read_context(reply, task, supported)?)),
                progress_until: sent + BUDGET,
                activity: None,
                display: None,
            });
        }
        let activity = if query.activity {
            if let Some((generation, enabled)) = &connection.activity
                && generation == &locator.task.store
            {
                *enabled
            } else {
                let enabled = supports(
                    client.task(&TaskAction::Info).await,
                    &locator.task,
                    "task_activity",
                )?;
                self.check()?;
                connection.activity = Some((locator.task.store.clone(), enabled));
                enabled
            }
        } else {
            false
        };
        if let Some(Body::Check(artifact)) = &query.body {
            return self
                .validate_visible(client, locator, activity, artifact, None)
                .await;
        }
        let mut status = self.progress(client, locator, activity).await?;
        if let Some(Body::Open(artifact)) = &query.body {
            if !status
                .status
                .run()
                .is_some_and(|r| r.artifacts.contains(artifact))
            {
                return Err(Failure::Invalid);
            }
            // Fetch at most once after explicit selection. Changing a grant,
            // target or locator while waiting cannot select a different body.
            let result = self.open(client, artifact).await;
            self.check()?;
            status.display = Some(match result {
                Ok((text, true)) => {
                    return self
                        .validate_visible(client, locator, activity, artifact, Some(text))
                        .await;
                }
                Ok((text, false)) => Ok(Display::Opened {
                    text,
                    visible_until: None,
                }),
                Err(error) => Err(error),
            });
        }
        Ok(status)
    }

    async fn progress(
        &self,
        client: &RoutingClient,
        locator: &Locator,
        activity: bool,
    ) -> Response {
        let task = locator.task.clone();
        let id = locator.run.as_deref().ok_or(Failure::Invalid)?;
        let run = id.to_owned();
        let action = if activity {
            TaskAction::Activity { task, run }
        } else {
            TaskAction::Run { task, run }
        };
        let sent = Instant::now();
        let reply = client.task(&action).await;
        self.check()?;
        confirmed(&reply)?;
        let value = reply.value.ok_or(Failure::Invalid)?;
        let (run, details) = if activity {
            let info: TaskActivity = serde_json::from_value(value).map_err(|_| Failure::Invalid)?;
            if !info.matches(&locator.task, id) {
                return Err(Failure::Invalid);
            }
            let deadline = sent + Duration::from_millis(info.display_ms);
            (info.run.clone(), Some((info, deadline)))
        } else {
            (
                serde_json::from_value(value).map_err(|_| Failure::Invalid)?,
                None,
            )
        };
        if !run.matches(&locator.task, id) {
            return Err(Failure::Invalid);
        }
        Ok(Readout {
            status: Status::Run(run),
            progress_until: sent + BUDGET,
            activity: details,
            display: None,
        })
    }

    // The click has a five-second total budget, including connection setup.
    // These two inert reads share that budget, but each display deadline is
    // anchored just before *its own* request, never at reply arrival.
    async fn validate_visible(
        &self,
        client: &RoutingClient,
        locator: &Locator,
        activity: bool,
        artifact: &Artifact,
        text: Option<String>,
    ) -> Response {
        let check = async {
            let sent = Instant::now();
            let reply = client
                .task(&TaskAction::BodyCheck {
                    reference: artifact.reference.clone(),
                })
                .await;
            Ok::<_, Failure>(duration(reply, artifact).map(|ttl| sent + ttl))
        };
        let (mut status, until) =
            tokio::try_join!(self.progress(client, locator, activity), check)?;
        self.check()?;
        if !status
            .status
            .run()
            .is_some_and(|r| r.artifacts.contains(artifact))
        {
            return Err(Failure::Invalid);
        }
        status.display = Some(until.map(|deadline| match text {
            Some(text) => Display::Opened {
                text,
                visible_until: Some(deadline),
            },
            None => Display::Continued(deadline),
        }));
        Ok(status)
    }

    async fn open(
        &self,
        client: &RoutingClient,
        artifact: &Artifact,
    ) -> Result<(String, bool), Failure> {
        // Keep the existing Body wire shape intact. Never send a new
        // operation to an authority without explicit support in Info.
        let current = supports_checks(
            client.task(&TaskAction::Info).await,
            &artifact.reference.task,
        )?;
        self.check()?;
        let response = client
            .task(&TaskAction::Body {
                reference: artifact.reference.clone(),
            })
            .await;
        confirmed(&response)?;
        self.check()?;
        let bytes = response
            .verified_artifact(artifact)
            .ok_or(Failure::Invalid)?;
        Ok((preview_text(&bytes), current))
    }

    pub(super) async fn serve(
        self,
        mut queue: mpsc::Receiver<Request>,
        mut sessions: mpsc::Receiver<shell::Connection>,
    ) {
        let mut channel = None;
        let mut session = None;
        loop {
            // Share the already selected endpoint. Only receive is cancelled by
            // select, never an Input in flight when progress becomes due.
            let request = tokio::select! {
                biased;
                Some(opened)=sessions.recv()=>{session=Some(opened);continue;}
                request=queue.recv()=>request,
                command=shell::Connection::recv(&mut session)=>{
                    if let (Some(link),Some(cmd))=(&mut session,command)
                        && link.next(&self,channel.as_ref(),cmd).await {continue;}
                    session=None;
                    continue;
                }
                _=tokio::time::sleep(Duration::from_secs(7)),if channel.is_some()=>{
                    session=None;
                    if let Some(route)=channel.take(){Channel::close(route).await;}
                    continue;
                }
            };
            let Some(Request {
                query,
                mut response,
            }) = request
            else {
                break;
            };
            let operation = tokio::select! {
                biased;
                _ = response.closed() => None,
                result = timeout(BUDGET, self.read(query, &mut channel)) =>
                    Some(result.unwrap_or(Err(Failure::Unavailable))),
            };
            // Denying a body while confirming progress does not indicate a
            // broken transport. The next request still checks every grant.
            let retire = !matches!(
                operation,
                Some(Ok(Readout {
                    display: None | Some(Ok(_) | Err(Failure::Denied)),
                    ..
                }))
            );
            if let Some(result) = operation {
                let _ = response.send(result);
            }
            if retire && let Some(route) = channel.take() {
                session = None;
                route.close().await;
            }
        }
        drop(session);
        if let Some(route) = channel {
            route.close().await;
        }
    }
}
