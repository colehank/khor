//! Existing-owner controller operations. Proofs stay private to the bound view.
use super::*;
use khor_protocol::{ControllerLease, ControllerProof, TerminalGeometry, TerminalInfo};
use std::time::{Duration, Instant};

/// Immutable acquire identity, retained for an unknown acquire response.
#[derive(Clone)]
pub struct ControllerIntent {
    scope: SessionKey,
    attachment: Arc<AtomicBool>,
    expected: u64,
    token: String,
}
impl ControllerIntent {
    /// Only a current Host observation may retire an unresolved acquisition.
    pub fn superseded_by(&self, info: &TerminalInfo) -> bool {
        info.generation == self.scope.generation
            && info.controller_epoch > self.expected.saturating_add(1)
    }
}
/// A conservative local deadline is an observation, never independent authority.
#[derive(Clone)]
pub struct ControllerHandle {
    intent: ControllerIntent,
    proof: ControllerProof,
    until: Instant,
    observed_at: Instant,
    pub geometry: TerminalGeometry,
    pub next_sequence: Option<u64>,
    pub cursor: u64,
}
pub struct ControlledInput {
    until: Instant,
    receipt: PendingReceipt,
    proof: ControllerProof,
    bytes: Vec<u8>,
}
impl ControlledInput {
    pub fn receipt_reference(&self) -> PendingReceipt {
        self.receipt.clone()
    }
}
impl ControllerHandle {
    pub fn epoch(&self) -> u64 {
        self.proof.epoch
    }
    pub fn observed_at(&self) -> Instant {
        self.observed_at
    }
    pub fn fresh(&self) -> bool {
        Instant::now() < self.until
    }
}
impl SessionHandle {
    fn controller_call(&self, op: Op) -> Result<serde_json::Value> {
        self.confirm()?;
        let reply = self.session_call(&self.authority.endpoint, op);
        self.confirm()?;
        let reply = reply.map_err(|_| ReadFailure::Unconfirmed)?;
        if !reply.ok {
            return Err(ReadFailure::Unconfirmed);
        }
        Ok(reply.value)
    }
    pub fn prepare_controller(&self, info: &TerminalInfo) -> Result<ControllerIntent> {
        if self.is_retired() {
            return Err(ReadFailure::Revoked);
        }
        if info.generation != self.authority.generation || !info.can_claim || info.held {
            return Err(ReadFailure::Unconfirmed);
        }
        Ok(ControllerIntent {
            scope: self.key(),
            attachment: self.retired.clone(),
            expected: info.controller_epoch,
            token: khor_protocol::token().map_err(|_| ReadFailure::Unconfirmed)?,
        })
    }
    fn same_controller(&self, intent: &ControllerIntent) -> bool {
        intent.scope == self.key() && Arc::ptr_eq(&self.retired, &intent.attachment)
    }
    fn controller_reply(
        &self,
        intent: &ControllerIntent,
        proof_epoch: Option<u64>,
        op: Op,
    ) -> Result<ControllerHandle> {
        if !self.same_controller(intent) {
            return Err(ReadFailure::Revoked);
        }
        let started = Instant::now();
        let lease: ControllerLease = serde_json::from_value(self.controller_call(op)?)
            .map_err(|_| ReadFailure::Unconfirmed)?;
        let expected = proof_epoch.or_else(|| intent.expected.checked_add(1));
        if lease.generation != self.authority.generation
            || Some(lease.epoch) != expected
            || lease.within_ms == 0
            || lease.within_ms > 30_000
            || !valid_geometry(&lease.geometry)
            || lease.next_sequence == Some(0)
        {
            return Err(ReadFailure::Unconfirmed);
        }
        let until = started + Duration::from_millis(lease.within_ms);
        if Instant::now() >= until {
            return Err(ReadFailure::Unconfirmed);
        }
        Ok(ControllerHandle {
            intent: intent.clone(),
            proof: ControllerProof {
                epoch: lease.epoch,
                token: intent.token.clone(),
            },
            until,
            observed_at: started,
            geometry: lease.geometry,
            next_sequence: lease.next_sequence,
            cursor: lease.cursor,
        })
    }
    /// Retrying this exact intent recovers acquisition; it never silently renews.
    pub fn acquire_controller(&self, intent: &ControllerIntent) -> Result<ControllerHandle> {
        self.controller_reply(
            intent,
            None,
            Op::AcquireController {
                session: self.authority.id.clone(),
                generation: self.authority.generation.clone(),
                epoch: intent.expected,
                controller: intent.token.clone(),
            },
        )
    }
    pub fn controller_status(&self, controller: &ControllerHandle) -> Result<ControllerHandle> {
        self.controller_reply(
            &controller.intent,
            Some(controller.epoch()),
            Op::ControllerStatus {
                session: self.authority.id.clone(),
                generation: self.authority.generation.clone(),
                proof: controller.proof.clone(),
            },
        )
    }
    pub fn renew_controller(&self, controller: &ControllerHandle) -> Result<ControllerHandle> {
        self.controller_reply(
            &controller.intent,
            Some(controller.epoch()),
            Op::RenewController {
                session: self.authority.id.clone(),
                generation: self.authority.generation.clone(),
                proof: controller.proof.clone(),
            },
        )
    }
    pub fn release_controller(&self, controller: &ControllerHandle) -> Result<()> {
        if !self.same_controller(&controller.intent) {
            return Err(ReadFailure::Revoked);
        }
        let _: serde_json::Value = self.controller_call(Op::ReleaseController {
            session: self.authority.id.clone(),
            generation: self.authority.generation.clone(),
            proof: controller.proof.clone(),
        })?;
        Ok(())
    }
    pub fn resize_terminal(
        &self,
        controller: &ControllerHandle,
        columns: u16,
        rows: u16,
    ) -> Result<TerminalGeometry> {
        self.resize_with_cell(controller, columns, rows, None)
    }
    pub fn resize_with_cell(
        &self,
        controller: &ControllerHandle,
        columns: u16,
        rows: u16,
        cell_pixels: Option<[u16; 2]>,
    ) -> Result<TerminalGeometry> {
        if !self.same_controller(&controller.intent) {
            return Err(ReadFailure::Revoked);
        }
        if !controller.fresh() || !valid_geometry(&TerminalGeometry { columns, rows }) {
            return Err(ReadFailure::Unconfirmed);
        }
        let actual: TerminalGeometry =
            serde_json::from_value(self.controller_call(Op::ResizeTerminal {
                session: self.authority.id.clone(),
                generation: self.authority.generation.clone(),
                proof: controller.proof.clone(),
                columns,
                rows,
                cell_pixels,
            })?)
            .map_err(|_| ReadFailure::Unconfirmed)?;
        if actual.columns != columns || actual.rows != rows {
            return Err(ReadFailure::Unconfirmed);
        }
        Ok(actual)
    }
    /// Freeze a single raw-input intent. This never performs I/O or allocates a server sequence.
    pub fn prepare_controlled(
        &self,
        controller: &ControllerHandle,
        sequence: u64,
        bytes: Vec<u8>,
    ) -> Result<ControlledInput> {
        if !self.same_controller(&controller.intent) || self.is_retired() {
            return Err(ReadFailure::Revoked);
        }
        if !controller.fresh()
            || sequence == 0
            || bytes.is_empty()
            || bytes.len() > khor_protocol::CHUNK
        {
            return Err(ReadFailure::Unconfirmed);
        }
        Ok(ControlledInput {
            until: controller.until,
            receipt: PendingReceipt {
                scope: self.key(),
                attachment: self.retired.clone(),
                request: sequence.to_string(),
                intent: khor_protocol::token().map_err(|_| ReadFailure::Unconfirmed)?,
                digest: khor_protocol::digest(&bytes),
            },
            proof: controller.proof.clone(),
            bytes,
        })
    }
    pub fn submit_controlled(&self, input: &ControlledInput) -> InputOutcome {
        if !self.same_input_scope(&input.receipt) {
            return InputOutcome::Revoked;
        }
        match self.confirm() {
            Err(ReadFailure::Revoked) => return InputOutcome::Revoked,
            Err(_) => return InputOutcome::NotSent,
            Ok(()) => {}
        }
        if Instant::now() >= input.until {
            return InputOutcome::NotSent;
        }
        let reply = self.session_call(
            &self.authority.endpoint,
            Op::InputControlled {
                session: self.authority.id.clone(),
                generation: self.authority.generation.clone(),
                proof: input.proof.clone(),
                request: input.receipt.request.clone(),
                intent: input.receipt.intent.clone(),
                bytes: input.bytes.clone(),
            },
        );
        match self.confirm() {
            Err(ReadFailure::Revoked) => return InputOutcome::Revoked,
            Err(_) => return InputOutcome::Unconfirmed,
            Ok(()) => {}
        }
        if let Err(error) = &reply
            && error
                .downcast_ref::<khor_protocol::CallError>()
                .is_some_and(|error| error.delivery == khor_protocol::Delivery::NotSent)
        {
            return InputOutcome::NotSent;
        }
        self.outcome(&input.receipt, reply)
    }
}
fn valid_geometry(value: &TerminalGeometry) -> bool {
    value.columns > 0 && value.columns <= 512 && value.rows > 0 && value.rows <= 256
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_sessions::tests::fixture;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn late_acquire_response_cannot_restore_withdrawn_or_other_source_authority() {
        let (directory, source, mut session) = fixture();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        session.endpoint.port = listener.local_addr().unwrap().port();
        khor_protocol::save(
            &directory.path().join("sessions/session-one/session.json"),
            &session,
        )
        .unwrap();
        let handle = source.attach(&session.id).unwrap();
        let info = TerminalInfo {
            generation: session.generation.clone(),
            geometry: TerminalGeometry {
                columns: 80,
                rows: 24,
            },
            controller_epoch: 0,
            held: false,
            can_claim: true,
        };
        let intent = handle.prepare_controller(&info).unwrap();
        let (_other_directory, other, _) = fixture();
        assert!(matches!(
            other
                .attach(&session.id)
                .unwrap()
                .acquire_controller(&intent),
            Err(ReadFailure::Revoked)
        ));
        listener.set_nonblocking(true).unwrap();
        let worker_listener = listener.try_clone().unwrap();
        let root = directory.path().to_owned();
        let worker = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut stream = loop {
                match worker_listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(1))
                    }
                    Err(error) => panic!("bounded controller test accept: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let request: khor_protocol::Request = khor_protocol::receive(&mut stream).unwrap();
            assert!(matches!(request.op, Op::AcquireController { epoch: 0, .. }));
            std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o755)).unwrap();
            khor_protocol::send(
                &mut stream,
                &Reply::yes(ControllerLease {
                    generation: session.generation,
                    epoch: 1,
                    within_ms: 30_000,
                    geometry: TerminalGeometry {
                        columns: 80,
                        rows: 24,
                    },
                    next_sequence: Some(1),
                    cursor: 0,
                }),
            )
            .unwrap();
        });
        assert!(matches!(
            handle.acquire_controller(&intent),
            Err(ReadFailure::Revoked)
        ));
        worker.join().unwrap();
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(handle.terminal_info(), Err(ReadFailure::Revoked)));
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
