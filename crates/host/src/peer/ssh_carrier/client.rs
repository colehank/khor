//! One explicit authenticated inner connection; no carrier redial or replay.
use super::*;
impl PeerHost {
    #[cfg(test)]
    pub(in crate::peer) async fn connect_ssh_stream<R, W>(
        &self,
        target: Target,
        reader: R,
        writer: W,
        setup: Instant,
        until: Instant,
        child: Option<tokio::process::Child>,
    ) -> Result<SshTerminal>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        self.connect_ssh_owned(target, reader, writer, setup, until, Owned::starting(child))
            .await
    }
    pub(super) async fn connect_ssh_owned<R, W>(
        &self,
        target: Target,
        mut reader: R,
        mut writer: W,
        setup: Instant,
        until: Instant,
        mut owned: Owned,
    ) -> Result<SshTerminal>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let setup = setup.min(until);
        let result = tokio::time::timeout_at(setup.into(), async {
            let peer = target.validate()?;
            if peer == self.id {
                return error("SSH carrier cannot target itself");
            }
            self.authorize(peer).await?;
            if owned.slot.is_none() {
                let store = self.store.clone();
                owned.slot = Some(self.record_io(move || store.peer_relay_slot()).await?);
            }
            let identity = self.identity().await?;
            let endpoint = Arc::new(CarrierEndpoint::bind_ssh(&identity).await?);
            owned.endpoint = Some(endpoint.clone());
            if endpoint.id() != self.id {
                return error("SSH local identity changed during setup");
            }
            let within_ms = until
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(300_000) as u64;
            if within_ms == 0 {
                return error("SSH carrier lease expired before admission");
            }
            wire::write(
                &mut writer,
                &Hello {
                    version: 1,
                    source: self.id.to_string(),
                    target,
                    within_ms,
                },
            )
            .await?;
            let ready: Ready = wire::read(&mut reader).await?;
            if ready.version != 1 {
                return error("unsupported SSH carrier response");
            }
            owned.attachment = Some(endpoint.links().attach(
                peer,
                None,
                reader,
                writer,
                until.saturating_duration_since(Instant::now()),
            )?);
            self.terminal_connect_carrier(&endpoint, peer).await
        })
        .await?;
        match result {
            Ok(client) => {
                if Instant::now() >= setup {
                    return error("SSH setup deadline expired before acceptance");
                }
                owned.arm(until)?;
                Ok(SshTerminal {
                    client,
                    owned: Some(owned),
                })
            }
            Err(error) => Err(error), // Owned Drop starts exact asynchronous retirement.
        }
    }
}
pub struct SshTerminal {
    client: terminal::TerminalClient,
    owned: Option<Owned>,
}
impl SshTerminal {
    pub fn client(&mut self) -> &mut terminal::TerminalClient {
        &mut self.client
    }
    pub async fn read(&mut self, cursor: u64) -> Result<terminal::Reply> {
        self.read_before(cursor, Instant::now() + Duration::from_secs(5))
            .await
    }
    pub async fn read_before(&mut self, cursor: u64, deadline: Instant) -> Result<terminal::Reply> {
        let owner = self.owned.as_mut().ok_or("SSH carrier ended")?;
        tokio::select! {
            biased;
            result=self.client.act_before(terminal::Action::Read{cursor},false,deadline)=>result,
            _=owner.closed()=>error("SSH carrier IO ended during Read"),
        }
    }
    /// Only the original inner QUIC request's ACK can permit renewal cancellation.
    pub async fn keep_alive_with_ack(&mut self, ack: &super::super::RequestAck) -> Result<bool> {
        let owner = self.owned.as_mut().ok_or("SSH carrier ended")?;
        tokio::select! {biased;
            _=owner.closed()=>error("SSH carrier IO ended during renewal"),
            result=self.client.keep_alive_with_ack(ack)=>result,
        }
    }
    /// Failure/expiry notification only. Use close() for actual retirement acknowledgement.
    pub async fn closed(&mut self) -> Result<()> {
        self.owned
            .as_mut()
            .ok_or("SSH carrier ended")?
            .closed()
            .await?;
        Ok(())
    }
    pub async fn close(mut self) -> Result<()> {
        self.client.close();
        if let Some(owned) = self.owned.take() {
            owned.close().await?;
        }
        Ok(())
    }
}
impl Drop for SshTerminal {
    fn drop(&mut self) {
        self.client.close();
    }
}
