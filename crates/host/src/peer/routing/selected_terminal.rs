//! Selection survives transport replacement; only the original terminal can reattach.
use super::*;
use khor_workbench::routing::Selection;

pub struct SelectedTerminal {
    selection: Selection,
    scope: terminal::Scope,
    client: terminal::TerminalClient,
}
/// Local proof for automatic recovery. No serializable grant or writer epoch
/// is exposed to the application. Dropping it cannot end the remote Shell.
pub struct SuspendedTerminal {
    selection: Selection,
    scope: terminal::Scope,
    binding: terminal::RecoveryBinding,
}

impl SuspendedTerminal {
    /// A new transport may change the address, never the subject, grant,
    /// writer epoch, attachment, capability, session or execution device.
    pub async fn reconnect(
        &self,
        host: &PeerHost,
        endpoint: &DirectEndpoint,
        hint: Address,
    ) -> Result<SelectedTerminal> {
        let deadline = std::time::Instant::now() + REQUEST;
        let peer = self.selection.execution.scope.node.parse()?;
        let mut client = host.terminal_connect_address(endpoint, peer, hint).await?;
        match client.restore_bound_view(&self.binding, deadline).await {
            Ok(reply) if reply.ok => Ok(SelectedTerminal {
                selection: self.selection.clone(),
                scope: self.scope.clone(),
                client,
            }),
            other => {
                client.close();
                other?.check_authority()?;
                error("original terminal authority no longer recoverable")
            }
        }
    }
}

impl SelectedTerminal {
    /// Release this carrier and keep only the original authenticated proof.
    pub fn suspend(self) -> Result<SuspendedTerminal> {
        let binding = self.client.recovery_binding();
        self.client.close();
        Ok(SuspendedTerminal {
            selection: self.selection,
            scope: self.scope,
            binding: binding?,
        })
    }

    /// Identity-free selected-path snapshot; no additional network operation.
    pub fn route_evidence(&self) -> khor_network::p2p::RouteEvidence {
        self.client.route_evidence()
    }

    pub fn supports_renewal(&self) -> bool {
        self.client.supports_renewal()
    }
    pub fn keep_alive_at(&self) -> Option<tokio::time::Instant> {
        self.client.keep_alive_at()
    }
    pub async fn keep_alive(&mut self) -> Result<bool> {
        self.client.keep_alive().await
    }
    pub async fn keep_alive_with_ack(&mut self, ack: &super::super::RequestAck) -> Result<bool> {
        self.client.keep_alive_with_ack(ack).await
    }
    pub async fn act_before(
        &mut self,
        action: terminal::Action,
        foreground: bool,
        deadline: std::time::Instant,
    ) -> Result<terminal::Reply> {
        if matches!(action, terminal::Action::Attach { .. }) {
            return error("reattach must retain the original selection");
        }
        self.client.act_before(action, foreground, deadline).await
    }
    pub fn selection(&self) -> &Selection {
        &self.selection
    }
    pub async fn input_next(
        &mut self,
        bytes: Vec<u8>,
        fence: impl FnOnce(u64, &[u8]) -> Result<()>,
    ) -> Result<terminal::Reply> {
        self.client.input_next(bytes, fence).await
    }
    /// A bounded asynchronous observer before this original-number Input.
    /// The supplied deadline can shorten, never extend, the host-client budget.
    /// Existing synchronous observers retain input_next unchanged.
    pub async fn input_next_within(
        &mut self,
        bytes: Vec<u8>,
        deadline: std::time::Instant,
        fence: impl std::ops::AsyncFnOnce(u64, &[u8]) -> Result<()>,
    ) -> Result<terminal::Reply> {
        self.client.input_next_within(bytes, deadline, fence).await
    }
    pub async fn act(&mut self, action: terminal::Action) -> Result<terminal::Reply> {
        if matches!(action, terminal::Action::Attach { .. }) {
            return error("reattach must retain the original selection");
        }
        self.client.act(action).await
    }
    pub async fn act_foreground(&mut self, action: terminal::Action) -> Result<terminal::Reply> {
        if matches!(action, terminal::Action::Attach { .. }) {
            return error("reattach must retain the original selection");
        }
        self.client.act_foreground(action).await
    }
    pub async fn resume(&mut self, write: bool) -> Result<terminal::Reply> {
        if write && self.selection.execution.scope.capability != "input" {
            return error("selected terminal is read-only");
        }
        self.client.attach(self.scope.clone(), write, true).await
    }
    pub fn close(&self) {
        self.client.close();
    }
}

impl PeerHost {
    /// Reconnecting callers pass the saved Selection, never a replacement candidate.
    pub async fn connect_selected_terminal(
        &self,
        endpoint: &DirectEndpoint,
        selection: Selection,
        address: Address,
        attachment: String,
        resume: bool,
    ) -> Result<(SelectedTerminal, terminal::Reply)> {
        let target = &selection.execution;
        if selection.actor != self.id.to_string()
            || selection.exit.is_some()
            || !matches!(target.scope.capability.as_str(), "view" | "input")
        {
            return error("invalid terminal selection");
        }
        let peer: DeviceId = target.scope.node.parse()?;
        if peer.to_string() != target.scope.node {
            return error("noncanonical execution identity");
        }
        let scope = terminal::Scope {
            session: target.scope.resource.clone(),
            generation: target.generation.clone(),
            attachment,
        };
        let write = target.scope.capability == "input";
        let mut client = self
            .terminal_connect_address(endpoint, peer, address)
            .await?;
        let reply = client.attach(scope.clone(), write, resume).await?;
        Ok((
            SelectedTerminal {
                selection,
                scope,
                client,
            },
            reply,
        ))
    }
}
