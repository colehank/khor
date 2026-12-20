//! An existing ACP incarnation, never a process launcher or shared PTY adapter.
pub mod state;
use super::*;
use khor_protocol::{
    NativeBinding, NativeOutput, NativeReceipt, NativeReceiptState, NativeStopReason,
};
#[derive(Clone)]
pub struct NativeHandle {
    session: SessionHandle,
    binding: NativeBinding,
}
#[derive(Clone)]
pub struct NativeReference {
    scope: SessionKey,
    attachment: Arc<AtomicBool>,
    request: String,
    intent: String,
    digest: String,
}
pub struct NativePending {
    reference: NativeReference,
    offer: String,
    text: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeOutcome {
    Reserved,
    Finished(NativeStopReason),
    NotSent,
    NotAccepted,
    Unknown,
    Revoked,
}
impl SessionHandle {
    pub fn native(&self) -> Option<NativeHandle> {
        self.native.clone().map(|binding| NativeHandle {
            session: self.clone(),
            binding,
        })
    }
}
impl NativePending {
    pub fn reference(&self) -> NativeReference {
        self.reference.clone()
    }
}
impl NativeReference {
    pub fn request(&self) -> &str {
        &self.request
    }
    pub fn same_request(&self, other: &Self) -> bool {
        self.scope == other.scope
            && self.request == other.request
            && self.intent == other.intent
            && Arc::ptr_eq(&self.attachment, &other.attachment)
    }
}
impl NativeHandle {
    pub fn binding(&self) -> &NativeBinding {
        &self.binding
    }
    pub fn key(&self) -> SessionKey {
        self.session.key()
    }
    pub fn validate(&self) -> Result<()> {
        self.session.validate()
    }
    fn scoped(&self, reference: &NativeReference) -> bool {
        reference.scope == self.key() && Arc::ptr_eq(&reference.attachment, &self.session.retired)
    }
    fn call(&self, op: Op) -> Result<Reply> {
        self.validate()?;
        let response = call(&self.session.authority.endpoint, op);
        self.validate()?;
        let response = response.map_err(|_| ReadFailure::Unconfirmed)?;
        if !response.ok {
            return Err(ReadFailure::Unconfirmed);
        }
        Ok(response)
    }
    pub fn read(&self, cursor: u64) -> Result<NativeOutput> {
        let op = Op::NativeRead {
            session: self.session.authority.id.clone(),
            generation: self.binding.generation.clone(),
            native_id: self.binding.native_id.clone(),
            cursor,
        };
        let response = self.call(op);
        if response
            .as_ref()
            .is_err_and(|value| *value == ReadFailure::Revoked)
        {
            return Err(ReadFailure::Revoked);
        }
        let output: NativeOutput = match response {
            Ok(reply) => {
                serde_json::from_value(reply.value).map_err(|_| ReadFailure::Unconfirmed)?
            }
            Err(_) => {
                self.validate()?;
                let path = self
                    .session
                    .source
                    .0
                    .root
                    .join("sessions")
                    .join(&self.session.authority.id)
                    .join("native-final.json");
                let mut output: NativeOutput = load(&path).map_err(|_| ReadFailure::Unconfirmed)?;
                if output.connected || output.input_ready {
                    return Err(ReadFailure::Unconfirmed);
                }
                if output.next.checked_sub(output.start) != Some(output.events.len() as u64) {
                    return Err(ReadFailure::Unconfirmed);
                }
                if output.next != output.end {
                    return Err(ReadFailure::Unconfirmed);
                }
                // Final is a complete retained window. Load it once; the view
                // deduplicates by cursor and keeps the real tail immediately.
                let start = cursor.max(output.start).min(output.next);
                output.events = output
                    .events
                    .into_iter()
                    .skip((start - output.start) as usize)
                    .collect();
                output.start = start;
                output
            }
        };
        self.validate()?;
        if output.generation != self.binding.generation
            || output.native_id != self.binding.native_id
            || output.next.checked_sub(output.start) != Some(output.events.len() as u64)
            || output.events.is_empty() && output.next < output.end
            || output.next > output.end
            || output.start < cursor
        {
            return Err(ReadFailure::Unconfirmed);
        }
        if output.revoked {
            self.session.retired.store(true, Ordering::Release);
            return Err(ReadFailure::Revoked);
        }
        Ok(output)
    }
    pub fn read_available(&self, mut cursor: u64) -> Result<Vec<NativeOutput>> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(40);
        let mut outputs = Vec::new();
        for _ in 0..4 {
            let output = match self.read(cursor) {
                Ok(output) => output,
                Err(ReadFailure::Unconfirmed) if !outputs.is_empty() => break,
                Err(error) => return Err(error),
            };
            let more = output.next < output.end && output.next > cursor;
            cursor = output.next;
            outputs.push(output);
            if !more || std::time::Instant::now() >= deadline {
                break;
            }
        }
        self.validate()?;
        Ok(outputs)
    }
    pub fn offer(&self) -> Result<WriteOffer> {
        let response = self.call(Op::NativeWriteOffer {
            session: self.session.authority.id.clone(),
            generation: self.binding.generation.clone(),
            native_id: self.binding.native_id.clone(),
        })?;
        let offer: WriteOffer =
            serde_json::from_value(response.value).map_err(|_| ReadFailure::Unconfirmed)?;
        if offer
            .offer
            .as_ref()
            .is_some_and(|offer| offer.sequence == 0 || !valid_id(&offer.nonce))
        {
            return Err(ReadFailure::Unconfirmed);
        }
        Ok(offer)
    }
    /// Prepare exactly one immutable intent; no request has been published yet.
    pub fn prepare(&self, offer: khor_protocol::InputOffer, text: String) -> Option<NativePending> {
        if text.trim().is_empty()
            || text.len() > 16 * 1024
            || offer.sequence == 0
            || !valid_id(&offer.nonce)
            || self.session.is_retired()
        {
            return None;
        }
        let reference = NativeReference {
            scope: self.key(),
            attachment: self.session.retired.clone(),
            request: offer.sequence.to_string(),
            intent: khor_protocol::token().ok()?,
            digest: khor_protocol::digest(text.as_bytes()),
        };
        Some(NativePending {
            reference,
            offer: offer.nonce,
            text,
        })
    }
    fn outcome(&self, reference: &NativeReference, response: Result<Reply>) -> NativeOutcome {
        let response = match response {
            Ok(value) => value,
            Err(ReadFailure::Revoked) => return NativeOutcome::Revoked,
            Err(_) => return NativeOutcome::Unknown,
        };
        let Ok(record) = serde_json::from_value::<NativeReceipt>(response.value) else {
            return NativeOutcome::Unknown;
        };
        if record.generation != self.binding.generation
            || record.native_id != self.binding.native_id
            || record.request != reference.request
            || record.intent != reference.intent
        {
            return NativeOutcome::Unknown;
        }
        // Like Runtime's offered-input refusal, this proves a live conflict
        // for the exact scoped intent; it does not acknowledge any payload.
        if record.state == NativeReceiptState::NotAccepted
            && record.stop_reason.is_none()
            && (record.digest.is_empty() || record.digest == reference.digest)
        {
            return NativeOutcome::NotAccepted;
        }
        if !record.valid() || record.digest != reference.digest {
            return NativeOutcome::Unknown;
        }
        if !response.ok && record.state != NativeReceiptState::NotAccepted {
            return NativeOutcome::Unknown;
        }
        match record.state {
            NativeReceiptState::Waiting => NativeOutcome::Reserved,
            NativeReceiptState::Completed | NativeReceiptState::Stopped => record
                .stop_reason
                .map_or(NativeOutcome::Unknown, NativeOutcome::Finished),
            NativeReceiptState::NotAccepted => NativeOutcome::NotAccepted,
            NativeReceiptState::Unknown => NativeOutcome::Unknown,
        }
    }
    /// Consume the payload once. Subsequent operations can only query its reference.
    pub fn publish(&self, pending: NativePending) -> NativeOutcome {
        if !self.scoped(&pending.reference) {
            return NativeOutcome::Revoked;
        }
        let op = Op::NativePrompt {
            session: self.session.authority.id.clone(),
            generation: self.binding.generation.clone(),
            native_id: self.binding.native_id.clone(),
            request: pending.reference.request.clone(),
            offer: pending.offer,
            intent: pending.reference.intent.clone(),
            text: pending.text,
        };
        match self.validate() {
            Ok(()) => {}
            Err(ReadFailure::Revoked) => return NativeOutcome::Revoked,
            Err(_) => return NativeOutcome::NotSent,
        }
        let response = call(&self.session.authority.endpoint, op);
        match self.validate() {
            Ok(()) => {}
            Err(ReadFailure::Revoked) => return NativeOutcome::Revoked,
            Err(_) => return NativeOutcome::Unknown,
        }
        if response.as_ref().is_err_and(|error| {
            error
                .downcast_ref::<khor_protocol::CallError>()
                .is_some_and(|error| error.delivery == khor_protocol::Delivery::NotSent)
        }) {
            return NativeOutcome::NotSent;
        }
        self.outcome(
            &pending.reference,
            response.map_err(|_| ReadFailure::Unconfirmed),
        )
    }
    pub fn receipt(&self, reference: &NativeReference) -> NativeOutcome {
        if !self.scoped(reference) {
            return NativeOutcome::Revoked;
        }
        let op = Op::NativeReceipt {
            session: self.session.authority.id.clone(),
            generation: self.binding.generation.clone(),
            native_id: self.binding.native_id.clone(),
            request: reference.request.clone(),
            intent: reference.intent.clone(),
        };
        let response = self.call(op);
        // A stopped Host is queried through the existing Node endpoint, which owns
        // durable receipt reconciliation. A transport failure never republishes.
        let response = if response
            .as_ref()
            .is_err_and(|value| *value != ReadFailure::Revoked)
        {
            self.validate().and_then(|_| {
                let endpoint: Endpoint = load(&self.session.source.0.root.join("node.json"))
                    .map_err(|_| ReadFailure::Unconfirmed)?;
                let reply = call(
                    &endpoint,
                    Op::NativeReceipt {
                        session: self.session.authority.id.clone(),
                        generation: self.binding.generation.clone(),
                        native_id: self.binding.native_id.clone(),
                        request: reference.request.clone(),
                        intent: reference.intent.clone(),
                    },
                )
                .map_err(|_| ReadFailure::Unconfirmed)?;
                self.validate()?;
                if !reply.ok {
                    return Err(ReadFailure::Unconfirmed);
                }
                Ok(reply)
            })
        } else {
            response
        };
        self.outcome(reference, response)
    }
    /// Only asks the original agent to cancel the same turn. Its final receipt
    /// determines whether cancellation actually completed.
    pub fn request_cancel(&self, reference: &NativeReference) -> Result<()> {
        if !self.scoped(reference) {
            return Err(ReadFailure::Revoked);
        }
        self.call(Op::NativeCancel {
            session: self.session.authority.id.clone(),
            generation: self.binding.generation.clone(),
            native_id: self.binding.native_id.clone(),
            request: reference.request.clone(),
            intent: reference.intent.clone(),
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn native_fixture() -> (tempfile::TempDir, LocalSessions, Session, NativeBinding) {
        let (directory, source, session) = super::super::tests::fixture();
        let binding = NativeBinding {
            version: 1,
            generation: session.generation.clone(),
            native_id: "native-conversation-one".into(),
            agent_name: Some("Interop fixture".into()),
            agent_version: Some("1".into()),
        };
        khor_protocol::save(
            &directory.path().join("sessions/session-one/native.json"),
            &binding,
        )
        .unwrap();
        (directory, source, session, binding)
    }
    #[test]
    fn native_profile_never_falls_back_to_a_shell() {
        let (directory, source, _) = super::super::tests::fixture();
        let shell = source.attach("session-one").unwrap();
        khor_protocol::save(
            &directory
                .path()
                .join("sessions/session-one/native-start.json"),
            &serde_json::json!({}),
        )
        .unwrap();
        assert!(matches!(
            source.attach("session-one"),
            Err(ReadFailure::Unconfirmed)
        ));
        assert_eq!(shell.validate(), Err(ReadFailure::Unconfirmed));
    }
    #[test]
    fn another_native_id_retires_the_attachment_and_old_metadata_cannot_revive_it() {
        let (directory, source, _, binding) = native_fixture();
        let native = source.attach("session-one").unwrap().native().unwrap();
        let original = native.key();
        assert_eq!(
            original.native_id.as_deref(),
            Some(binding.native_id.as_str())
        );
        let mut replacement = binding.clone();
        replacement.native_id = "native-conversation-two".into();
        let path = directory.path().join("sessions/session-one/native.json");
        khor_protocol::save(&path, &replacement).unwrap();
        assert_ne!(source.attach("session-one").unwrap().key(), original);
        assert_eq!(native.validate(), Err(ReadFailure::Revoked));
        khor_protocol::save(&path, &binding).unwrap();
        assert_eq!(native.validate(), Err(ReadFailure::Revoked));
    }
    #[test]
    fn temporary_native_metadata_read_failure_preserves_the_same_attachment() {
        let (directory, source, _, binding) = native_fixture();
        let native = source.attach("session-one").unwrap().native().unwrap();
        let path = directory.path().join("sessions/session-one/native.json");
        std::fs::write(&path, b"{").unwrap();
        assert_eq!(native.validate(), Err(ReadFailure::Unconfirmed));
        khor_protocol::save(&path, &binding).unwrap();
        assert_eq!(native.validate(), Ok(()));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(native.validate(), Err(ReadFailure::Revoked));
        khor_protocol::save(&path, &binding).unwrap();
        assert_eq!(native.validate(), Err(ReadFailure::Revoked));
    }
    #[test]
    fn native_payload_is_bound_to_the_exact_attachment() {
        let (_directory, source, _, _) = native_fixture();
        let native = source.attach("session-one").unwrap().native().unwrap();
        let separate = source.attach("session-one").unwrap().native().unwrap();
        let pending = native
            .prepare(
                khor_protocol::InputOffer {
                    sequence: 1,
                    nonce: "offer-one".into(),
                },
                "你好".into(),
            )
            .unwrap();
        assert_eq!(separate.publish(pending), NativeOutcome::Revoked);
    }
    #[test]
    fn late_native_output_cannot_restore_a_replaced_target() {
        let (directory, source, mut session, binding) = native_fixture();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        session.endpoint.port = listener.local_addr().unwrap().port();
        khor_protocol::save(
            &directory.path().join("sessions/session-one/session.json"),
            &session,
        )
        .unwrap();
        let native = source.attach("session-one").unwrap().native().unwrap();
        let path = directory.path().join("sessions/session-one/native.json");
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_nonblocking(false).unwrap();
            let _: khor_protocol::Request = khor_protocol::receive(&mut stream).unwrap();
            let mut replacement = binding.clone();
            replacement.native_id = "another-native-conversation".into();
            khor_protocol::save(&path, &replacement).unwrap();
            let output = NativeOutput {
                generation: binding.generation,
                native_id: binding.native_id,
                start: 0,
                next: 0,
                end: 0,
                events: vec![],
                exited: false,
                connected: true,
                revoked: false,
                working: false,
                input_ready: true,
            };
            khor_protocol::send(&mut stream, &Reply::yes(output)).unwrap();
        });
        assert!(matches!(native.read(0), Err(ReadFailure::Revoked)));
        worker.join().unwrap();
        assert_eq!(native.validate(), Err(ReadFailure::Revoked));
    }
}
