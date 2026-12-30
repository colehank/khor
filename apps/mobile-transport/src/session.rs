use super::tasks;
use khor_host::peer::{
    Address, DeviceId, DirectEndpoint, NetworkConfig, PeerHost, Result,
    catalog::sources::FileChunk,
    routing::{FileRead, RoutingClient, SelectedTerminal, SuspendedTerminal},
    terminal::Action,
};
use khor_protocol::{InputReceipt, Output, digest};
use khor_workbench::durable::SessionBinding;
use khor_workbench::routing::{Selection, Target};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn input_deadline(deadline: Instant) -> Result<()> {
    if tokio::time::Instant::now() >= deadline.into() {
        return Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into());
    }
    Ok(())
}

async fn original_input<T>(
    deadline: Instant,
    operation: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    input_deadline(deadline)?;
    let value = tokio::time::timeout_at(deadline.into(), operation).await??;
    input_deadline(deadline)?;
    Ok(value)
}

/// Device identities and resource generations are intent. Both endpoints
/// independently check pairing and the executor checks the live grant.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Open {
    pub actor: String,
    pub node: String,
    pub session: String,
    pub generation: String,
    pub attachment: String,
    pub write: bool,
    pub bind: String,
    pub hint: String,
    pub file: Option<FileSelection>,
    pub task: Option<SessionBinding>,
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileSelection {
    pub resource: String,
    pub generation: String,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Read {
        cursor: u64,
        #[serde(default)]
        within_ms: Option<u64>,
    },
    Input {
        bytes: Vec<u8>,
        #[serde(default)]
        within_ms: Option<u64>,
    },
    Receipt {
        request: u64,
        #[serde(default)]
        within_ms: Option<u64>,
    },
    File {
        offset: u64,
    },
    Suspend,
    Reconnect {
        bind: String,
        hint: String,
    },
    Detach,
}

impl Command {
    // A local caller may shorten its existing operation budget. This is not a
    // remote capability or a new timeout window after Task verification.
    // As with other optional local ABI fields, null means absent. Input still
    // has its original five-second cap; Swift omits nil fields entirely.
    fn budget(&self) -> Result<Option<Duration>> {
        let (supplied, fallback) = match self {
            Self::Input { within_ms, .. } => (*within_ms, Some(Duration::from_secs(5))),
            Self::Read { within_ms, .. } | Self::Receipt { within_ms, .. } => (*within_ms, None),
            _ => return Ok(None),
        };
        match supplied {
            Some(ms @ 1..=5000) => Ok(Some(Duration::from_millis(ms))),
            Some(_) => Err("invalid remaining operation budget".into()),
            None => Ok(fallback),
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Response {
    Attached { write: bool },
    Output { value: Output },
    Receipt { request: u64, delivered: bool },
    File { value: FileChunk },
    Suspended,
    Detached,
}

#[derive(Debug)]
pub(crate) struct Refused;
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("mobile operation refused")
    }
}
impl std::error::Error for Refused {}
fn refused<T>() -> Result<T> {
    Err(Refused.into())
}

#[derive(Default)]
struct InputFence {
    last: Option<(u64, String)>,
    pending: bool,
}

impl InputFence {
    fn checkpoint(&self) -> (Option<u64>, bool) {
        (
            self.last.as_ref().map(|(request, _)| *request),
            self.pending,
        )
    }

    fn restore_unconfirmed(&mut self, before: (Option<u64>, bool)) {
        // Input admission is irreversible. A new number begun while the
        // operation was running must remain unresolved even if its reply was
        // decoded just before the final deadline check rejected it.
        self.pending = before.1 || self.last.as_ref().map(|(request, _)| *request) != before.0;
    }

    fn begin(&mut self, request: u64, bytes: &[u8]) -> Result<()> {
        if self.pending
            || request == 0
            || self.last.as_ref().is_some_and(|(last, _)| request <= *last)
            || !(1..=1024).contains(&bytes.len())
        {
            return Err("input needs a new request with no unresolved predecessor".into());
        }
        // Fence before the first await. Even cancellation after dispatch must
        // allow only a receipt lookup for this request, never a replay.
        self.last = Some((request, digest(bytes)));
        self.pending = true;
        Ok(())
    }

    fn original(&self, request: u64) -> Result<&str> {
        self.last
            .as_ref()
            .filter(|(id, _)| *id == request)
            .map(|(_, digest)| digest.as_str())
            .ok_or_else(|| "unrelated input receipt".into())
    }

    fn record(&mut self, request: u64, generation: &str, receipt: InputReceipt) -> Result<bool> {
        if receipt.generation != generation
            || self.original(request)? != receipt.digest
            || !matches!(receipt.state.as_str(), "unknown" | "delivered")
        {
            return Err("receipt does not match the original input".into());
        }
        let delivered = receipt.state == "delivered";
        self.pending = !delivered;
        Ok(delivered)
    }
}

fn finish_bounded<T>(
    fence: &mut InputFence,
    before: (Option<u64>, bool),
    deadline: Instant,
    result: Result<T>,
) -> Result<T> {
    if let Err(error) = input_deadline(deadline) {
        fence.restore_unconfirmed(before);
        // An already observed authority refusal remains authoritative even
        // when scheduling delivered it after the local acceptance boundary.
        return match result {
            Ok(_) => Err(error),
            Err(error) => Err(error),
        };
    }
    result
}

struct Live {
    endpoint: DirectEndpoint,
    terminal: SelectedTerminal,
    task_guard: Option<RoutingClient>,
    hint: Address,
}

enum Link {
    Ready(Box<Live>),
    Suspended(Box<SuspendedTerminal>),
    Detached,
}

pub struct MobilePeer {
    host: PeerHost,
    target: DeviceId,
    generation: String,
    write: bool,
    file: Option<FileSelection>,
    task: Option<SessionBinding>,
    revision: Option<String>,
    fence: InputFence,
    route: u64,
    link: Link,
}

impl MobilePeer {
    /// Open only an existing private device store. Initialization, pairing,
    /// selecting another resource and granting access are separate user actions.
    pub async fn open(store: &Path, network: NetworkConfig, open: Open) -> Result<Self> {
        Self::open_on(store, network, open, None).await
    }

    pub(crate) async fn open_on(
        store: &Path,
        network: NetworkConfig,
        open: Open,
        reuse: Option<tasks::Route>,
    ) -> Result<Self> {
        let (host, reuse) = match reuse {
            Some(route) => {
                route.check()?;
                let tasks::Route {
                    host,
                    endpoint,
                    client,
                    admission,
                    ..
                } = route;
                (host, Some((endpoint, client, admission)))
            }
            None => (PeerHost::open(store)?.with_network(network), None),
        };
        if open.actor != host.id().to_string() {
            return refused();
        }
        tasks::validate_selection(&open)?;
        let target = open.node.parse::<DeviceId>()?;
        let selection = Selection::new(
            open.actor,
            Target::new(
                open.node,
                open.session,
                if open.write { "input" } else { "view" }.into(),
                open.generation.clone(),
            ),
            None,
        )
        .ok_or("invalid terminal selection")?;
        let hint = open.hint.parse()?;
        let (endpoint, warm, admission) = match reuse {
            Some((endpoint, client, fence)) => (endpoint, Some(client), Some(fence)),
            None => (host.bind_address(open.bind.parse()?).await?, None, None),
        };
        // Transferring a live channel does not transfer the previous decision.
        // Always ask for the selected revision and terminal rights immediately
        // before a fresh terminal attachment.
        let checked = if let (Some(client), Some(binding)) = (warm, open.task.as_ref()) {
            tasks::verify(&client, binding, open.write, false)
                .await
                .map(|()| Some(client))
        } else {
            tasks::guard(
                &host,
                &endpoint,
                target,
                hint,
                open.task.as_ref(),
                open.write,
                false,
            )
            .await
        };
        let task_guard = match checked {
            Ok(guard) => guard,
            Err(error) => {
                endpoint.close().await;
                return Err(error);
            }
        };
        let attached = host
            .connect_selected_terminal(&endpoint, selection, hint, open.attachment, false)
            .await;
        let terminal = match attached {
            Ok((terminal, reply))
                if reply.ok && reply.value["writable"].as_bool() == Some(open.write) =>
            {
                terminal
            }
            Ok((terminal, _)) => {
                terminal.close();
                endpoint.close().await;
                return refused();
            }
            Err(error) => {
                endpoint.close().await;
                return Err(error);
            }
        };
        // A new pairing of the same public keys is a different authority.
        // Do not expose an attachment that straddled such a change.
        if let Some(expected) = admission
            && !host.task_admission(target).is_ok_and(|now| now == expected)
        {
            terminal.close();
            endpoint.close().await;
            return refused();
        }
        Ok(Self {
            host,
            target,
            generation: open.generation,
            write: open.write,
            file: open.file,
            task: open.task,
            revision: None,
            fence: InputFence::default(),
            route: 1,
            link: Link::Ready(Box::new(Live {
                endpoint,
                terminal,
                task_guard,
                hint,
            })),
        })
    }

    #[cfg(feature = "device-qa")]
    pub(crate) fn device_qa_path(&self, terminal_operation: bool) -> &'static str {
        if !terminal_operation {
            return "unknown";
        }
        match &self.link {
            Link::Ready(link) => match link.terminal.route_evidence().selected_egress {
                "direct" => "ip",
                "configured_relay" | "relay" => "relay",
                "peer_relay" => "peer",
                _ => "unknown",
            },
            _ => "unknown",
        }
    }

    pub fn route(&self) -> u64 {
        self.route
    }

    pub fn pending(&self) -> Option<u64> {
        self.fence
            .last
            .as_ref()
            .filter(|_| self.fence.pending)
            .map(|(request, _)| *request)
    }

    pub async fn act(&mut self, route: u64, command: Command) -> Result<Response> {
        if route != self.route {
            return refused();
        }
        match command {
            Command::Suspend => self.suspend().await,
            Command::Reconnect { bind, hint } => self.reconnect(bind.parse()?, hint.parse()?).await,
            Command::Detach => {
                let released = match &mut self.link {
                    Link::Ready(link) if self.write => link
                        .terminal
                        .act(Action::Detach)
                        .await
                        .is_ok_and(|reply| reply.ok),
                    Link::Ready(_) => true,
                    _ => false,
                };
                self.close().await;
                if !released {
                    return Err("remote detach could not be confirmed".into());
                }
                Ok(Response::Detached)
            }
            action => self.perform(action).await,
        }
    }

    async fn perform(&mut self, command: Command) -> Result<Response> {
        if let Some(budget) = command.budget()? {
            let deadline = Instant::now() + budget;
            let before = self.fence.checkpoint();
            let result =
                original_input(deadline, self.perform_within(command, Some(deadline))).await;
            finish_bounded(&mut self.fence, before, deadline, result)
        } else {
            self.perform_within(command, None).await
        }
    }

    async fn perform_within(
        &mut self,
        command: Command,
        deadline: Option<Instant>,
    ) -> Result<Response> {
        let Link::Ready(link) = &mut self.link else {
            return refused();
        };
        if let Some(binding) = &self.task {
            let client = link.task_guard.as_ref().ok_or("inactive task guard")?;
            tasks::verify(client, binding, self.write, true).await?;
        }
        if link
            .terminal
            .keep_alive_at()
            .is_some_and(|due| due <= tokio::time::Instant::now())
            && !link.terminal.keep_alive().await?
        {
            return Err("terminal renewal rejected".into());
        }
        match command {
            Command::Read { cursor, .. } => {
                let reply = link.terminal.act(Action::Read { cursor }).await?;
                reply.check_authority()?;
                if let Some(deadline) = deadline {
                    input_deadline(deadline)?;
                }
                if !reply.ok {
                    return Err("read temporarily unavailable".into());
                }
                let value: Output = serde_json::from_value(reply.value)?;
                if value.bytes.len() > khor_protocol::CHUNK || value.next < cursor {
                    return Err("invalid terminal output window".into());
                }
                Ok(Response::Output { value })
            }
            Command::Input { bytes, .. } => {
                if !self.write || self.fence.pending || !(1..=1024).contains(&bytes.len()) {
                    return refused();
                }
                let deadline = deadline.ok_or("missing original input deadline")?;
                input_deadline(deadline)?;
                let fence = &mut self.fence;
                let reply = link
                    .terminal
                    .input_next_within(bytes, deadline, async move |request, data| {
                        fence.begin(request, data)
                    })
                    .await?;
                reply.check_authority()?;
                // Never clear the original pending fence using a late reply.
                input_deadline(deadline)?;
                let request = self.pending().ok_or("missing input fence")?;
                self.record(request, reply)
            }
            Command::Receipt { request, .. } => {
                if self.fence.original(request).is_err() {
                    return refused();
                }
                let reply = link
                    .terminal
                    .act(Action::Receipt {
                        request: request.to_string(),
                    })
                    .await?;
                reply.check_authority()?;
                if let Some(deadline) = deadline {
                    input_deadline(deadline)?;
                }
                self.record(request, reply)
            }
            Command::File { offset } => {
                let file = self.file.as_ref().ok_or("file not selected")?;
                if offset != 0 && self.revision.is_none() {
                    return refused();
                }
                let request = FileRead {
                    resource: file.resource.clone(),
                    generation: file.generation.clone(),
                    offset,
                    revision: self.revision.clone(),
                };
                // The Task routing channel was just revalidated above. Open a
                // fresh stream on it. RoutingClient::file still pins this
                // selection and revision and the executor checks the grant.
                let value = if let Some(client) = &mut link.task_guard {
                    client.file(request).await?
                } else {
                    self.host
                        .routing_connect_address(&link.endpoint, self.target, link.hint)
                        .await?
                        .file(request)
                        .await?
                };
                self.revision = Some(value.revision.clone());
                Ok(Response::File { value })
            }
            _ => Err("invalid route operation".into()),
        }
    }

    fn record(
        &mut self,
        request: u64,
        reply: khor_host::peer::terminal::Reply,
    ) -> Result<Response> {
        reply.check_authority()?;
        if !reply.ok {
            return Err("input outcome not confirmed".into());
        }
        let receipt = serde_json::from_value(reply.value)?;
        let delivered = self.fence.record(request, &self.generation, receipt)?;
        Ok(Response::Receipt { request, delivered })
    }

    async fn suspend(&mut self) -> Result<Response> {
        if !matches!(self.link, Link::Ready(_)) {
            return Err("route is not active".into());
        }
        self.route = self
            .route
            .checked_add(1)
            .ok_or("route generation exhausted")?;
        let Link::Ready(link) = std::mem::replace(&mut self.link, Link::Detached) else {
            return refused();
        };
        let token = link.terminal.suspend();
        link.endpoint.close().await;
        self.link = Link::Suspended(Box::new(token?));
        Ok(Response::Suspended)
    }

    async fn reconnect(&mut self, bind: Address, hint: Address) -> Result<Response> {
        let Link::Suspended(proof) = &self.link else {
            return refused();
        };
        let next = self
            .route
            .checked_add(1)
            .ok_or("route generation exhausted")?;
        let endpoint = self.host.bind_address(bind).await?;
        let task_guard = match tasks::guard(
            &self.host,
            &endpoint,
            self.target,
            hint,
            self.task.as_ref(),
            self.write,
            true,
        )
        .await
        {
            Ok(guard) => guard,
            Err(error) => {
                endpoint.close().await;
                return Err(error);
            }
        };
        match proof.reconnect(&self.host, &endpoint, hint).await {
            Ok(terminal) => {
                self.link = Link::Ready(Box::new(Live {
                    endpoint,
                    terminal,
                    task_guard,
                    hint,
                }));
                self.route = next;
                Ok(Response::Attached { write: self.write })
            }
            Err(error) => {
                endpoint.close().await;
                Err(error)
            }
        }
    }

    /// Closing a view never creates, kills or restarts the remote PTY.
    pub async fn close(&mut self) {
        if let Link::Ready(link) = std::mem::replace(&mut self.link, Link::Detached) {
            link.terminal.close();
            link.endpoint.close().await;
        }
    }
}

impl Drop for MobilePeer {
    fn drop(&mut self) {
        if let Link::Ready(link) = &self.link {
            link.terminal.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_unknown_receipt_cannot_reuse_an_earlier_delivered_pending_bit() {
        let mut fence = InputFence::default();
        fence.begin(17, b"one").unwrap();
        let receipt = |state: &str| InputReceipt {
            generation: "generation".into(),
            digest: digest(b"one"),
            state: state.into(),
        };
        assert!(
            fence
                .record(17, "generation", receipt("delivered"))
                .unwrap()
        );
        assert!(!fence.pending);
        assert!(!fence.record(17, "generation", receipt("unknown")).unwrap());
        assert!(fence.pending);
        assert!(fence.original(17).is_ok());
        assert!(fence.begin(18, b"two").is_err());
        assert!(
            fence
                .record(17, "generation", receipt("delivered"))
                .unwrap()
        );
        assert!(fence.begin(18, b"two").is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn expired_acceptance_preserves_explicit_authority_errors() {
        for kind in 0..3 {
            let mut fence = InputFence::default();
            fence.begin(17, b"one").unwrap();
            let before = fence.checkpoint();
            let deadline = (tokio::time::Instant::now() + Duration::from_millis(37)).into_std();
            tokio::time::advance(Duration::from_millis(38)).await;
            let error: Box<dyn std::error::Error + Send + Sync> = match kind {
                0 => Box::new(tasks::StaleTask),
                1 => Box::new(khor_host::peer::terminal::AuthorityLost),
                _ => Box::new(Refused),
            };
            let error = finish_bounded::<()>(&mut fence, before, deadline, Err(error)).unwrap_err();
            assert!(match kind {
                0 => error.is::<tasks::StaleTask>(),
                1 => error.is::<khor_host::peer::terminal::AuthorityLost>(),
                _ => error.is::<Refused>(),
            });
            assert!(fence.pending);
            assert!(fence.original(17).is_ok());
            assert!(fence.begin(18, b"two").is_err());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn final_deadline_rejection_restores_original_pending_after_record() {
        for admitted_before in [false, true] {
            let mut fence = InputFence::default();
            if admitted_before {
                fence.begin(17, b"one").unwrap();
            }
            let before = fence.checkpoint();
            let deadline = (tokio::time::Instant::now() + Duration::from_millis(37)).into_std();
            let result = original_input(deadline, async {
                if !admitted_before {
                    fence.begin(17, b"one")?;
                }
                assert!(fence.record(
                    17,
                    "generation",
                    InputReceipt {
                        generation: "generation".into(),
                        digest: digest(b"one"),
                        state: "delivered".into(),
                    }
                )?);
                assert!(!fence.pending);
                // Deterministically suspend between record and the final
                // acceptance check, rather than relying on thread scheduling.
                tokio::time::advance(Duration::from_millis(38)).await;
                Result::<()>::Ok(())
            })
            .await;
            let result = finish_bounded(&mut fence, before, deadline, result);
            assert!(result.is_err());
            assert!(fence.pending);
            assert!(fence.original(17).is_ok());
            assert!(fence.begin(18, b"two").is_err());
            assert!(
                fence
                    .record(
                        17,
                        "generation",
                        InputReceipt {
                            generation: "generation".into(),
                            digest: digest(b"one"),
                            state: "delivered".into(),
                        }
                    )
                    .unwrap()
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn bounded_acceptance_keeps_timely_confirmation_and_does_not_invent_admission() {
        let deadline = (tokio::time::Instant::now() + Duration::from_millis(37)).into_std();
        let mut fence = InputFence::default();
        let before = fence.checkpoint();
        fence.begin(17, b"one").unwrap();
        fence
            .record(
                17,
                "generation",
                InputReceipt {
                    generation: "generation".into(),
                    digest: digest(b"one"),
                    state: "delivered".into(),
                },
            )
            .unwrap();
        assert!(finish_bounded(&mut fence, before, deadline, Ok(true)).unwrap());
        assert!(!fence.pending);

        let mut unsent = InputFence::default();
        let before = unsent.checkpoint();
        tokio::time::advance(Duration::from_millis(38)).await;
        assert!(finish_bounded(&mut unsent, before, deadline, Ok(())).is_err());
        assert!(!unsent.pending);
        assert!(unsent.last.is_none());
    }

    #[test]
    fn local_remaining_budget_is_optional_and_can_only_shorten() {
        for (json, expected) in [
            (r#"{"op":"input","bytes":[65]}"#, Some(5000)),
            (r#"{"op":"read","cursor":0}"#, None),
            (r#"{"op":"receipt","request":17}"#, None),
            (
                r#"{"op":"input","bytes":[65],"within_ms":null}"#,
                Some(5000),
            ),
            (r#"{"op":"receipt","request":17,"within_ms":null}"#, None),
            (r#"{"op":"input","bytes":[65],"within_ms":37}"#, Some(37)),
            (r#"{"op":"read","cursor":0,"within_ms":37}"#, Some(37)),
            (r#"{"op":"receipt","request":17,"within_ms":37}"#, Some(37)),
        ] {
            let command: Command = serde_json::from_str(json).unwrap();
            assert_eq!(
                command.budget().unwrap(),
                expected.map(Duration::from_millis)
            );
        }
        for op in ["input", "read", "receipt"] {
            for ms in [0, 5001, u64::MAX] {
                let fields = match op {
                    "input" => r#""bytes":[65]"#,
                    "read" => r#""cursor":0"#,
                    _ => r#""request":17"#,
                };
                let command: Command =
                    serde_json::from_str(&format!(r#"{{"op":"{op}",{fields},"within_ms":{ms}}}"#))
                        .unwrap();
                assert!(command.budget().is_err());
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn shortened_receipt_budget_includes_task_check_and_preserves_original_fence() {
        let mut fence = InputFence::default();
        fence.begin(17, b"one").unwrap();
        let began = tokio::time::Instant::now();
        let deadline = (began + Duration::from_millis(37)).into_std();
        let result = original_input(deadline, async {
            tokio::time::sleep(Duration::from_millis(30)).await; // Task verification.
            tokio::time::sleep(Duration::from_millis(8)).await; // Original receipt exchange.
            input_deadline(deadline)?;
            fence.record(
                17,
                "generation",
                InputReceipt {
                    generation: "generation".into(),
                    digest: digest(b"one"),
                    state: "delivered".into(),
                },
            )
        })
        .await;
        assert!(result.is_err());
        assert_eq!(began.elapsed(), Duration::from_millis(37));
        assert!(fence.pending);
        assert!(fence.original(17).is_ok());
        assert!(fence.begin(18, b"two").is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn task_validation_cannot_create_a_second_input_window() {
        let mut inputs = 0;
        let deadline = (tokio::time::Instant::now() + Duration::from_secs(5)).into_std();
        let result = original_input(deadline, async {
            tokio::time::sleep(Duration::from_millis(5100)).await; // Task verification.
            inputs += 1;
            Result::<()>::Ok(())
        })
        .await;
        assert!(result.is_err());
        assert_eq!(inputs, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn admitted_input_keeps_only_original_receipt_after_shared_budget_expires() {
        let mut fence = InputFence::default();
        let began = tokio::time::Instant::now();
        let deadline = (began + Duration::from_secs(5)).into_std();
        let result = original_input(deadline, async {
            tokio::time::sleep(Duration::from_millis(4800)).await; // Task verification.
            fence.begin(17, b"one")?;
            tokio::time::sleep(Duration::from_secs(5)).await; // Original Input remains unknown.
            Result::<()>::Ok(())
        })
        .await;
        assert!(result.is_err());
        assert_eq!(began.elapsed(), Duration::from_secs(5));
        assert!(fence.original(17).is_ok());
        assert!(fence.original(18).is_err());
        assert!(fence.begin(18, b"two").is_err());
        assert!(
            fence
                .record(
                    17,
                    "generation",
                    InputReceipt {
                        generation: "generation".into(),
                        digest: digest(b"one"),
                        state: "delivered".into(),
                    }
                )
                .unwrap()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn fast_original_reply_uses_only_remaining_budget_and_late_reply_is_not_recorded() {
        let began = tokio::time::Instant::now();
        let deadline = (began + Duration::from_secs(5)).into_std();
        let answer = original_input(deadline, async {
            tokio::time::sleep(Duration::from_millis(4800)).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
            Result::<u8>::Ok(7)
        })
        .await
        .unwrap();
        assert_eq!(answer, 7);
        assert_eq!(began.elapsed(), Duration::from_millis(4900));
        let mut fence = InputFence::default();
        fence.begin(17, b"one").unwrap();
        tokio::time::advance(Duration::from_millis(101)).await;
        assert!(input_deadline(deadline).is_err());
        assert!(fence.original(17).is_ok());
        assert!(fence.begin(18, b"two").is_err());
    }

    #[test]
    fn uncertain_input_only_allows_original_receipt_even_after_lost_callback() {
        let mut fence = InputFence::default();
        fence.begin(17, b"one").unwrap();
        assert!(fence.begin(17, b"one").is_err());
        assert!(fence.begin(18, b"two").is_err());
        assert!(fence.original(16).is_err());
        let receipt = |generation: &str, bytes: &[u8], state: &str| InputReceipt {
            generation: generation.to_owned(),
            digest: digest(bytes),
            state: state.to_owned(),
        };
        assert!(
            fence
                .record(17, "a", receipt("b", b"one", "delivered"))
                .is_err()
        );
        assert!(
            fence
                .record(17, "a", receipt("a", b"two", "delivered"))
                .is_err()
        );
        assert!(
            !fence
                .record(17, "a", receipt("a", b"one", "unknown"))
                .unwrap()
        );
        assert!(fence.begin(18, b"two").is_err());
        assert!(
            fence
                .record(17, "a", receipt("a", b"one", "delivered"))
                .unwrap()
        );
        assert!(fence.begin(17, b"one").is_err());
        assert!(fence.begin(18, &[0; 1025]).is_err());
        fence.begin(18, b"two").unwrap();
    }
}
