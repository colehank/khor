use super::*;
mod turn;
use turn::{ContextLease, Turn};

impl Settings {
    pub(super) async fn open_channel(
        &self,
        channel: &mut Option<Channel>,
        deadline: Instant,
    ) -> Result<(), Failure> {
        let host = self.check_within(deadline).await?;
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
        Ok(())
    }
    async fn read(
        &self,
        query: Query,
        channel: &mut Option<Channel>,
        deadline: Instant,
    ) -> Response {
        #[cfg(test)]
        if query.locator.run.is_none()
            && let Some(gate) = &self.test_read_gate
        {
            gate.context_started();
        }
        if query.locator.task.node != self.target() {
            return Err(Failure::Invalid);
        }
        self.open_channel(channel, deadline).await?;
        let connection = channel.as_mut().ok_or(Failure::Unavailable)?;
        let client = &connection.client;
        self.check_within(deadline).await?;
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
                let supported = supports(
                    client.read_task(&TaskAction::Info).await,
                    task,
                    "task_context",
                )?;
                self.check_within(deadline).await?;
                connection.context = Some((task.store.clone(), supported));
                supported
            };
            return self
                .current_context(task, connection, supported, deadline)
                .await;
        }
        let activity = if query.activity {
            if let Some((generation, enabled)) = &connection.activity
                && generation == &locator.task.store
            {
                *enabled
            } else {
                let enabled = supports(
                    client.read_task(&TaskAction::Info).await,
                    &locator.task,
                    "task_activity",
                )?;
                self.check_within(deadline).await?;
                connection.activity = Some((locator.task.store.clone(), enabled));
                enabled
            }
        } else {
            false
        };
        if let Some(Body::Check(artifact)) = &query.body {
            return self
                .validate_visible(client, locator, activity, artifact, None, deadline)
                .await;
        }
        let mut status = self.progress(client, locator, activity, deadline).await?;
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
            let result = self.open(client, artifact, deadline).await;
            self.check_within(deadline).await?;
            status.display = Some(match result {
                Ok((text, true)) => {
                    return self
                        .validate_visible(client, locator, activity, artifact, Some(text), deadline)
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

    async fn current_context(
        &self,
        task: &TaskRef,
        connection: &Channel,
        supported: bool,
        deadline: Instant,
    ) -> Response {
        let action = context_action(task, supported);
        let sent = Instant::now();
        let mut evidence = trace::Span::start("progress-context");
        let reply = connection.client.read_task(&action).await;
        let outcome = trace::reply("progress-context", &reply);
        evidence.end(outcome);
        let context = read_context(reply, task, supported)?;
        self.check_within(deadline).await?;
        Ok(Readout {
            status: Status::Task(Box::new(context)),
            progress_until: sent + BUDGET,
            activity: None,
            display: None,
        })
    }

    async fn progress(
        &self,
        client: &RoutingClient,
        locator: &Locator,
        activity: bool,
        deadline: Instant,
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
        let reply = client.read_task(&action).await;
        confirmed(&reply)?;
        self.check_within(deadline).await?;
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
        deadline: Instant,
    ) -> Response {
        let check = async {
            let sent = Instant::now();
            let reply = client
                .read_task(&TaskAction::BodyCheck {
                    reference: artifact.reference.clone(),
                })
                .await;
            Ok::<_, Failure>(duration(reply, artifact).map(|ttl| sent + ttl))
        };
        let (mut status, until) =
            tokio::try_join!(self.progress(client, locator, activity, deadline), check)?;
        self.check_within(deadline).await?;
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
        deadline: Instant,
    ) -> Result<(String, bool), Failure> {
        // Keep the existing Body wire shape intact. Never send a new
        // operation to an authority without explicit support in Info.
        let current = supports_checks(
            client.read_task(&TaskAction::Info).await,
            &artifact.reference.task,
        )?;
        self.check_within(deadline).await?;
        let response = client
            .read_task(&TaskAction::Body {
                reference: artifact.reference.clone(),
            })
            .await;
        confirmed(&response)?;
        self.check_within(deadline).await?;
        let bytes = response
            .verified_artifact(artifact)
            .ok_or(Failure::Invalid)?;
        Ok((preview_text(&bytes), current))
    }

    pub(super) async fn serve(
        self,
        mut queue: mpsc::Receiver<Request>,
        mut sessions: mpsc::Receiver<shell::Connection>,
        mut discoveries: mpsc::Receiver<discovery::Request>,
    ) {
        let mut channel = None;
        let mut session = None;
        let mut lease: Option<ContextLease> = None;
        loop {
            // Share the already selected endpoint. Only receive is cancelled by
            // select, never an Input in flight when progress becomes due.
            let request = tokio::select! {
                biased;
                Some(opened)=sessions.recv()=>{session=Some(opened);continue;}
                request=queue.recv()=>request,
                command=shell::Connection::recv(&mut session)=>{
                    let turn = if let (Some(link),Some(cmd))=(&mut session,command) {
                        self.terminal_turn(link,channel.as_ref(),cmd,&mut queue,&mut lease).await
                    } else { Turn::Finished(false) };
                    match turn {
                        Turn::Finished(live) => { if !live { session=None; } continue; }
                        Turn::Deferred(request,live) => { if !live { session=None; } Some(*request) }
                        Turn::Retire => {
                            session=None;
                            lease=None;
                            if let Some(route)=channel.take(){route.close().await;}
                            continue;
                        }
                        Turn::Closed => break,
                    }
                }
                Some(discovery)=discoveries.recv()=>{
                    if discovery.reply.is_closed() {continue;}
                    enum Next { Done, Open, Read, Terminal }
                    // A read-only metadata query can be cancelled before any
                    // queued user operation; no Input is ever cancelled here.
                    let mut opened=None;
                    let mut completed=None;
                    let mut ordinary=None;
                    let mut terminal_command=None;
                    let next=tokio::select! {
                        biased;
                        Some(command)=shell::Connection::recv(&mut session)=>{terminal_command=Some(command);Next::Terminal},
                        Some(connection)=sessions.recv()=>{opened=Some(connection);Next::Open},
                        request=queue.recv()=>{ordinary=request;Next::Read},
                        result=timeout(discovery.deadline.saturating_duration_since(Instant::now()),self.discover(discovery.after,&mut channel,discovery.deadline))=>{completed=Some(result.unwrap_or(Err(Failure::Unavailable)));Next::Done},
                    };
                    match next {
                        Next::Done=>{let _=discovery.reply.send(completed.unwrap());continue;}
                        Next::Open=>{session=opened;continue;}
                        Next::Read=>ordinary,
                        Next::Terminal=>{
                            let command=terminal_command.unwrap();
                            let turn=if let Some(link)=&mut session {
                                self.terminal_turn(link,channel.as_ref(),command,&mut queue,&mut lease).await
                            } else {Turn::Finished(false)};
                            match turn {
                                Turn::Finished(live)=>{if !live {session=None;} continue;}
                                Turn::Deferred(request,live)=>{if !live {session=None;} Some(*request)}
                                Turn::Retire=>{session=None;lease=None;if let Some(route)=channel.take(){route.close().await;}continue;}
                                Turn::Closed=>break,
                            }
                        }
                    }
                }
                _=tokio::time::sleep(Duration::from_secs(7)),if channel.is_some()=>{
                    session=None;
                    lease=None;
                    if let Some(route)=channel.take(){Channel::close(route).await;}
                    continue;
                }
            };
            let Some(Request {
                query,
                response,
                deadline,
            }) = request
            else {
                break;
            };
            let retire = self
                .respond(
                    response,
                    deadline,
                    self.read(query, &mut channel, deadline),
                    &mut lease,
                )
                .await;
            if retire && let Some(route) = channel.take() {
                session = None;
                lease = None;
                route.close().await;
            }
        }
        drop(session);
        if let Some(route) = channel {
            route.close().await;
        }
        #[cfg(test)]
        if let Some(gate) = &self.test_read_gate {
            gate.worker_closed();
        }
    }
}
