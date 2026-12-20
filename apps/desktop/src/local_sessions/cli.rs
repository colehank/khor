//! A scoped read lease for an existing CLI. It never grants terminal input.
pub mod state;
use super::*;
use khor_protocol::{
    CliObservationBinding, CliObservationInfo, CliObservationOpenReply, CliObservationReadReply,
    CliObservationTarget, CliReadState, CliReaderLease, CliTranscriptWindow,
};

#[derive(Clone)]
pub struct CliReadHandle {
    session: SessionHandle,
    binding: CliObservationBinding,
    retired: Arc<AtomicBool>,
}
#[derive(Clone)]
pub struct CliSubscription(Arc<Lease>);
struct Lease {
    handle: CliReadHandle,
    lease: CliReaderLease,
    closed: AtomicBool,
}
impl SessionHandle {
    /// Probe only. No reader or helper process is created by discovery.
    pub fn cli_records(&self) -> Result<Option<CliReadHandle>> {
        if self.native.is_some() {
            return Err(ReadFailure::NotReady);
        }
        self.validate()?;
        let reply = call(
            &self.authority.endpoint,
            Op::CliObservationInfo {
                session: self.authority.id.clone(),
                generation: self.authority.generation.clone(),
            },
        );
        self.validate()?;
        let reply = reply.map_err(|_| ReadFailure::Unconfirmed)?;
        if !reply.ok {
            return Err(ReadFailure::Unconfirmed);
        }
        let info: CliObservationInfo =
            serde_json::from_value(reply.value).map_err(|_| ReadFailure::Unconfirmed)?;
        if info.generation != self.authority.generation {
            return Err(ReadFailure::Unconfirmed);
        }
        let Some(binding) = info.binding else {
            return Ok(None);
        };
        if !binding.valid() || binding.generation != info.generation {
            return Err(ReadFailure::Unconfirmed);
        }
        if info.state == CliReadState::Revoked {
            return Err(ReadFailure::Revoked);
        }
        Ok(Some(CliReadHandle {
            session: self.clone(),
            binding,
            retired: Arc::new(AtomicBool::new(false)),
        }))
    }
}
impl CliReadHandle {
    pub fn binding(&self) -> &CliObservationBinding {
        &self.binding
    }
    pub fn key(&self) -> SessionKey {
        self.session.key()
    }
    pub fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Acquire)
    }
    fn target(&self) -> CliObservationTarget {
        CliObservationTarget {
            session: self.session.authority.id.clone(),
            generation: self.binding.generation.clone(),
            observation: self.binding.id.clone(),
            native_id: self.binding.native_id.clone(),
        }
    }
    fn validate(&self) -> Result<()> {
        if self.is_retired() {
            return Err(ReadFailure::Revoked);
        }
        self.session.validate()
    }
    fn call(&self, op: Op) -> Result<Reply> {
        self.validate()?;
        let response = call(&self.session.authority.endpoint, op);
        self.validate()?;
        let reply = response.map_err(|_| ReadFailure::Unconfirmed)?;
        if !reply.ok {
            return Err(ReadFailure::Unconfirmed);
        }
        Ok(reply)
    }
    fn confirm_source(&self) -> Result<()> {
        let reply = self.call(Op::CliObservationInfo {
            session: self.session.authority.id.clone(),
            generation: self.binding.generation.clone(),
        })?;
        let info: CliObservationInfo =
            serde_json::from_value(reply.value).map_err(|_| ReadFailure::Unconfirmed)?;
        if info.generation != self.binding.generation {
            return Err(ReadFailure::Unconfirmed);
        }
        if info.state == CliReadState::Revoked
            || info
                .binding
                .as_ref()
                .is_some_and(|binding| binding.valid() && binding != &self.binding)
        {
            self.retired.store(true, Ordering::Release);
            return Err(ReadFailure::Revoked);
        }
        if info.binding.as_ref() != Some(&self.binding) || info.state != CliReadState::Ready {
            return Err(ReadFailure::Unconfirmed);
        }
        Ok(())
    }
    /// Repeat this same reader after a pending reply. The Host grants a lease
    /// only after a source check causally follows that attachment intent.
    pub fn open(&self, reader: &str) -> Result<Option<CliSubscription>> {
        if !valid_id(reader) {
            return Err(ReadFailure::Unconfirmed);
        }
        let reply = self.call(Op::CliObservationOpen {
            target: self.target(),
            reader: reader.into(),
        })?;
        let opened: CliObservationOpenReply =
            serde_json::from_value(reply.value).map_err(|_| ReadFailure::Unconfirmed)?;
        if opened.state == CliReadState::Revoked {
            self.retired.store(true, Ordering::Release);
            return Err(ReadFailure::Revoked);
        }
        let Some(lease) = opened.lease else {
            return Ok(None);
        };
        if !lease.valid() || lease.reader != reader {
            return Err(ReadFailure::Unconfirmed);
        }
        let subscription = CliSubscription(Arc::new(Lease {
            handle: self.clone(),
            lease,
            closed: AtomicBool::new(false),
        }));
        self.validate()?;
        Ok(Some(subscription))
    }
}
impl Lease {
    fn close(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let endpoint = self.handle.session.authority.endpoint.clone();
        let op = Op::CliObservationClose {
            target: self.handle.target(),
            lease: self.lease.clone(),
        };
        // Cleanup owns only the captured lease. It cannot authorize an operation
        // or close a later token, and must not block the UI on filesystem/IPC.
        let _ = std::thread::Builder::new()
            .name("cli-read-release".into())
            .spawn(move || {
                let _ = call(&endpoint, op);
            });
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.close();
    }
}
impl CliSubscription {
    pub fn close(&self) {
        self.0.close();
    }
    pub fn read(
        &self,
        revision: Option<u64>,
        cursor: Option<u64>,
    ) -> Result<CliObservationReadReply> {
        if self.0.closed.load(Ordering::Acquire) {
            return Ok(CliObservationReadReply::ReaderClosed);
        }
        let handle = &self.0.handle;
        let reply = handle.call(Op::CliObservationRead {
            target: handle.target(),
            lease: self.0.lease.clone(),
            revision,
            cursor,
        })?;
        if self.0.closed.load(Ordering::Acquire) {
            return Ok(CliObservationReadReply::ReaderClosed);
        }
        let output: CliObservationReadReply =
            serde_json::from_value(reply.value).map_err(|_| ReadFailure::Unconfirmed)?;
        match &output {
            CliObservationReadReply::Revoked => {
                // The observer's source may be withdrawn while the original PTY
                // remains valid. Never retire SessionHandle's input authority here.
                handle.retired.store(true, Ordering::Release);
                return Err(ReadFailure::Revoked);
            }
            CliObservationReadReply::Window { window } => {
                let validation = validate_window(&handle.binding, revision, cursor, window);
                if validation == Err(ReadFailure::Revoked) {
                    handle.retired.store(true, Ordering::Release);
                }
                validation?;
                // Recheck the authority after waiting for the body. A late
                // snapshot cannot refill a source already withdrawn elsewhere.
                handle.confirm_source()?;
            }
            _ => {}
        }
        handle.validate()?;
        Ok(output)
    }
}
fn validate_window(
    binding: &CliObservationBinding,
    revision: Option<u64>,
    cursor: Option<u64>,
    window: &CliTranscriptWindow,
) -> Result<()> {
    if !window.valid() {
        return Err(ReadFailure::Unconfirmed);
    }
    if &window.binding != binding {
        return Err(ReadFailure::Revoked);
    }
    if revision.is_some_and(|revision| window.revision < revision)
        || revision == Some(window.revision)
            && cursor.is_some_and(|cursor| window.start < cursor || window.next < cursor)
        || window.events.is_empty() && window.next < window.end
    {
        return Err(ReadFailure::Unconfirmed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn window() -> CliTranscriptWindow {
        CliTranscriptWindow {
            binding: CliObservationBinding {
                version: 1,
                id: "source-one".into(),
                generation: "host-one".into(),
                native_id: "native-one".into(),
            },
            revision: 2,
            start: 4,
            next: 4,
            end: 4,
            events: vec![],
            state: CliReadState::Ready,
            observed_at_millis: None,
        }
    }
    #[test]
    fn a_well_shaped_reply_cannot_change_the_selected_source() {
        let expected = window().binding;
        let mut output = window();
        assert_eq!(
            validate_window(&expected, Some(2), Some(4), &output),
            Ok(())
        );
        output.binding.id = "source-two".into();
        assert_eq!(
            validate_window(&expected, Some(2), Some(4), &output),
            Err(ReadFailure::Revoked)
        );
        output = window();
        output.binding.native_id = "same-name-other-record".into();
        assert_eq!(
            validate_window(&expected, Some(2), Some(4), &output),
            Err(ReadFailure::Revoked)
        );
        output = window();
        output.binding.generation = "another-host".into();
        assert_eq!(
            validate_window(&expected, Some(2), Some(4), &output),
            Err(ReadFailure::Revoked)
        );
    }
    #[test]
    fn delayed_or_malformed_windows_do_not_rewind_the_reader() {
        let output = window();
        let expected = output.binding.clone();
        assert_eq!(
            validate_window(&expected, Some(3), Some(4), &output),
            Err(ReadFailure::Unconfirmed)
        );
        assert_eq!(
            validate_window(&expected, Some(2), Some(5), &output),
            Err(ReadFailure::Unconfirmed)
        );
        let mut empty_gap = output;
        empty_gap.end = 9;
        assert_eq!(
            validate_window(&expected, Some(2), Some(4), &empty_gap),
            Err(ReadFailure::Unconfirmed)
        );
    }
}
