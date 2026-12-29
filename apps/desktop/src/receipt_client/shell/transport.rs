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
    async fn authorize(&self, settings: &Settings, c: &Channel) -> Result<PeerHost, Failure> {
        let task = &self.binding.task;
        if task.node != settings.target()
            || !c.client.task_channel_open(settings.target)
            || c.context.as_ref() != Some(&(task.store.clone(), true))
        {
            return Err(Failure::Changed);
        }
        settings.check()?;
        let reply = c.client.task(&context_action(task, true)).await;
        if !matches(&read_context(reply, task, true)?, &self.binding, self.write) {
            return Err(Failure::Changed);
        }
        settings.check()
    }
    async fn attach(
        &mut self,
        host: &PeerHost,
        settings: &Settings,
        c: &Channel,
    ) -> Result<(), Failure> {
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
        if deadline <= Instant::now() {
            return false;
        }
        let result = tokio::select! {
            biased;
            _=response.closed()=>return false,
            result=tokio::time::timeout_at(deadline.into(),self.perform(settings,route,action,deadline))=>result.unwrap_or(Err(Failure::Unavailable)),
        };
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
        let host = self.authorize(settings, c).await?;
        if self.live.is_none() {
            if !matches!(action, Action::Read(0)) {
                return Err(Failure::Invalid);
            }
            self.attach(&host, settings, c).await?;
        }
        let (terminal, grant) = self.live.as_mut().ok_or(Failure::Changed)?;
        if terminal
            .keep_alive_at()
            .is_some_and(|t| t <= tokio::time::Instant::now())
            && !terminal
                .keep_alive()
                .await
                .map_err(|_| Failure::Unavailable)?
        {
            return Err(Failure::Changed);
        }
        let key = &self.scope;
        let book = &self.receipts;
        let read = matches!(action, Action::Read(_));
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
                terminal
                    .input_next(bytes, |id, data| {
                        if Instant::now() >= deadline
                            || settings.check().is_err()
                            || self.requests.is_closed()
                        {
                            return Err("selection no longer current".into());
                        }
                        // Fence before handing any bytes to the remote host. Cancellation
                        // during dispatch leaves only this request eligible for Receipt.
                        book.lock()
                            .map_err(|_| "receipt state unavailable")?
                            .reserve(key, grant, id, data)
                            .map_err(|_| "input already pending".into())
                    })
                    .await
            }
            _ => return Err(Failure::Denied),
        };
        let reply = reply.map_err(|_| Failure::Unavailable)?;
        reply.check_authority().map_err(|_| Failure::Changed)?;
        if !reply.ok {
            return Err(Failure::Unavailable);
        }
        self.authorize(settings, c).await?;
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
