use super::*;
use khor_host::peer::{routing::SelectedTerminal, terminal};
use khor_workbench::routing::{Selection, Target};

/// One selected endpoint and one grant per explicit UI attachment. A new
/// route requires a new click. No queued command survives replacing the port.
pub(in crate::receipt_client) struct Connection {
    binding: SessionBinding,
    scope: String,
    write: bool,
    requests: mpsc::Receiver<Command>,
    receipts: Arc<Mutex<Ledger>>,
    live: Option<(SelectedTerminal, String)>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some((terminal, _)) = &self.live {
            terminal.close();
        }
    }
}

impl Connection {
    pub(super) fn new(
        binding: SessionBinding,
        write: bool,
        scope: String,
        requests: mpsc::Receiver<Command>,
        receipts: Arc<Mutex<Ledger>>,
    ) -> Self {
        Self {
            binding,
            scope,
            write,
            requests,
            receipts,
            live: None,
        }
    }
    async fn authorize(
        &self,
        settings: &Settings,
        c: &Channel,
        stage: &'static str,
        deadline: Instant,
    ) -> Result<PeerHost, Failure> {
        let mut evidence = trace::Span::start(stage);
        let result = async {
            let task = &self.binding.task;
            if task.node != settings.target()
                || !c.client.task_channel_open(settings.target)
                || c.context.as_ref() != Some(&(task.store.clone(), true))
            {
                return Err(Failure::Changed);
            }
            settings.check_within(deadline).await?;
            let reply = c.client.read_task(&context_action(task, true)).await;
            trace::reply(stage, &reply);
            let context = read_context(reply, task, true)?;
            if !matches(&context, &self.binding, self.write) {
                let outcome = match context.context.current() {
                    None => "session-not-visible",
                    Some(row) if row.binding != self.binding => "binding-mismatch",
                    _ => "write-not-visible",
                };
                trace::event(stage, outcome, Duration::ZERO);
                return Err(Failure::Changed);
            }
            settings.check_within(deadline).await
        }
        .await;
        evidence.finish(&result);
        result
    }
    async fn attach(
        &mut self,
        host: &PeerHost,
        settings: &Settings,
        c: &Channel,
    ) -> Result<(), Failure> {
        let mut evidence = trace::Span::start("terminal-attach");
        let result = async {
            let b = &self.binding;
            let target = Target::new(
                b.node.clone(),
                b.session.clone(),
                if self.write { "input" } else { "view" }.to_owned(),
                b.generation.clone(),
            );
            let selection =
                Selection::new(host.id().to_string(), target, None).ok_or(Failure::Invalid)?;
            let (terminal, reply) = host
                .connect_selected_terminal(
                    &c.endpoint,
                    selection,
                    settings.hint,
                    self.scope.clone(),
                    self.write,
                )
                .await
                .map_err(|_| Failure::Unavailable)?;
            trace::event(
                "terminal-attach",
                if reply.ok {
                    "confirmed"
                } else {
                    "not-confirmed"
                },
                Duration::ZERO,
            );
            if !reply.ok
                || reply.value["session"]["id"] != b.session
                || reply.value["session"]["generation"] != b.generation
                || reply.value["writable"] != self.write
            {
                terminal.close();
                return Err(Failure::Denied);
            }
            let grant = reply.value["grant"]
                .as_str()
                .filter(|g| khor_protocol::valid_id(g))
                .ok_or(Failure::Invalid)?;
            self.live = Some((terminal, grant.to_owned()));
            Ok(())
        }
        .await;
        evidence.finish(&result);
        result
    }

    #[cfg(test)]
    pub(in crate::receipt_client) fn test_output(&mut self, output: Output) -> bool {
        let Ok(command) = self.requests.try_recv() else {
            return false;
        };
        if !matches!(command.action, Action::Read(_)) {
            return false;
        }
        command.response.send(Ok(Frame::Data(output))).is_ok()
    }

    pub(in crate::receipt_client) fn refresh_scope(&self) -> (&SessionBinding, bool) {
        (&self.binding, self.write)
    }

    pub(in crate::receipt_client) async fn recv(port: &mut Option<Self>) -> Option<Command> {
        match port {
            Some(link) => link.requests.recv().await,
            None => std::future::pending().await,
        }
    }
    pub(in crate::receipt_client) async fn next(
        &mut self,
        settings: &Settings,
        route: Option<&Channel>,
        cmd: Command,
    ) -> bool {
        let Command {
            action,
            deadline,
            mut response,
        } = cmd;
        let Some(route) = route else {
            return false;
        };
        trace::queued(deadline);
        if deadline <= Instant::now() {
            trace::event("terminal-operation", "expired", Duration::ZERO);
            return false;
        }
        let mut evidence = trace::Span::start("terminal-operation");
        let result = tokio::select! {
            biased;
            _=response.closed()=>return false,
            result=tokio::time::timeout_at(deadline.into(),self.perform(settings,route,action,deadline))=>result.unwrap_or(Err(Failure::Unavailable)),
        };
        let result = if result.is_ok() && Instant::now() >= deadline {
            Err(Failure::Unavailable)
        } else {
            result
        };
        evidence.finish(&result);
        let valid = result.is_ok();
        response.send(result).is_ok() && valid
    }

    async fn perform(
        &mut self,
        settings: &Settings,
        c: &Channel,
        action: Action,
        deadline: Instant,
    ) -> Result<Frame, Failure> {
        let host = self
            .authorize(settings, c, "authorize-before", deadline)
            .await?;
        if self.live.is_none() {
            if !matches!(action, Action::Read(0)) {
                return Err(Failure::Invalid);
            }
            self.attach(&host, settings, c).await?;
        }
        #[cfg(test)]
        if matches!(action, Action::Read(_))
            && let Some(gate) = &settings.test_read_gate
        {
            gate.before_read(settings, c, &self.binding, deadline)
                .await?;
        }
        let (terminal, grant) = self.live.as_mut().ok_or(Failure::Changed)?;
        if terminal
            .keep_alive_at()
            .is_some_and(|t| t <= tokio::time::Instant::now())
        {
            let mut renewal = trace::Span::start("terminal-renew");
            let reply = terminal
                .keep_alive()
                .await
                .map_err(|_| Failure::Unavailable);
            renewal.end(match &reply {
                Ok(true) => "confirmed",
                Ok(false) => "not-confirmed",
                Err(_) => "unavailable",
            });
            if !reply? {
                return Err(Failure::Changed);
            }
        }
        let key = &self.scope;
        let book = &self.receipts;
        let read = matches!(action, Action::Read(_));
        let mut action_evidence = trace::Span::start(match &action {
            Action::Read(_) => "terminal-read",
            Action::Input(_) => "terminal-input",
            Action::Check => "terminal-receipt",
        });
        let reply = match action {
            Action::Read(cursor) => terminal.act(terminal::Action::Read { cursor }).await,
            Action::Check if self.write => {
                let request = book
                    .lock()
                    .map_err(|_| Failure::Invalid)?
                    .verify(key, grant)?;
                terminal
                    .act(terminal::Action::Receipt {
                        request: request.to_string(),
                    })
                    .await
            }
            Action::Input(bytes) if self.write => {
                let fence = super::fence::InputFence {
                    settings,
                    deadline,
                    requests: &self.requests,
                    book,
                    scope: key,
                    grant,
                };
                terminal
                    .input_next_within(bytes, deadline, async |id, data| {
                        fence.reserve(id, data).await
                    })
                    .await
            }
            _ => return Err(Failure::Denied),
        };
        let reply = reply.map_err(|_| Failure::Unavailable);
        action_evidence.finish(&reply);
        let reply = reply?;
        let authority = reply.check_authority().map_err(|_| Failure::Changed);
        trace::event(
            "terminal-authority",
            if authority.is_ok() {
                "ok"
            } else {
                "authority-lost"
            },
            Duration::ZERO,
        );
        authority?;
        if !reply.ok {
            trace::event("terminal-authority", "not-confirmed", Duration::ZERO);
            return Err(Failure::Unavailable);
        }
        self.authorize(settings, c, "authorize-after", deadline)
            .await?;
        if read {
            return serde_json::from_value(reply.value)
                .map(Frame::Data)
                .map_err(|_| Failure::Invalid);
        }
        let receipt = serde_json::from_value(reply.value).map_err(|_| Failure::Invalid)?;
        let (_, grant) = self.live.as_ref().ok_or(Failure::Changed)?;
        book.lock().map_err(|_| Failure::Invalid)?.record(
            key,
            grant,
            &self.binding.generation,
            receipt,
        )
    }
}
