//! A local owner's existing Runtime sessions. Discovery never starts an execution Host.
pub mod cli;
pub mod control;
pub mod create;
#[cfg(feature = "markdown-export")]
pub mod markdown;
pub mod native;
use khor_protocol::{
    Endpoint, InputOffer, InputRefusal, OfferedReceipt, Op, Output, Reply, Session, WriteOffer,
    call, check_private_dir, load, valid_id,
};
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

// QA fault injection changes transport only; authority checks keep the recorded endpoint.
impl SessionHandle {
    fn session_call(&self, endpoint: &Endpoint, op: Op) -> khor_protocol::Result<Reply> {
        #[cfg(feature = "qa")]
        if let Ok(value) = std::env::var("KHOR_QA_SESSION_PROXY_PORT") {
            let transport = qa_proxy_endpoint(
                &self.source.0.root,
                endpoint,
                &std::env::var("KHOR_QA_SESSION_PROXY_RUNTIME")?,
                &std::env::var("KHOR_QA_SESSION_PROXY_GENERATION")?,
                &value,
            )?;
            return call(&transport, op);
        }
        call(endpoint, op)
    }
}

#[cfg(feature = "qa")]
fn qa_proxy_endpoint(
    root: &Path,
    endpoint: &Endpoint,
    scope: &str,
    generation: &str,
    port: &str,
) -> khor_protocol::Result<Endpoint> {
    if std::fs::canonicalize(scope)? != std::fs::canonicalize(root)? {
        return Err("QA proxy runtime mismatch".into());
    }
    check_private_dir(root)?;
    let binding: serde_json::Value = load(&root.join("qa-proxy-origin.json"))?;
    let authority: Endpoint = serde_json::from_value(binding["authority"].clone())?;
    if !same_endpoint(&authority, endpoint) || generation != endpoint.generation {
        return Err("QA proxy authority mismatch".into());
    }
    let port = port.parse::<u16>().map_err(|_| "invalid QA proxy port")?;
    if port == 0 || Some(u64::from(port)) != binding["port"].as_u64() {
        return Err("QA proxy destination mismatch".into());
    }
    let mut transport = endpoint.clone();
    transport.port = port;
    Ok(transport)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocalSourceKey {
    pub device: u64,
    pub inode: u64,
    pub owner: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SessionKey {
    pub source: LocalSourceKey,
    pub id: String,
    pub generation: String,
    pub native_id: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadFailure {
    /// No successful authority has been established yet.
    NotReady,
    /// A read or ordinary metadata update could not be confirmed.
    Unconfirmed,
    /// The bound directory, permissions or scoped session identity changed.
    Revoked,
}
type Result<T> = std::result::Result<T, ReadFailure>;

struct Source {
    root: PathBuf,
    device: u64,
    inode: u64,
    uid: u32,
    retired: AtomicBool,
}
#[derive(Clone)]
pub struct LocalSessions(Arc<Source>);
#[derive(Clone)]
pub struct SessionHandle {
    source: LocalSessions,
    authority: Session,
    retired: Arc<AtomicBool>,
    native: Option<khor_protocol::NativeBinding>,
}
pub struct PendingInput {
    receipt: PendingReceipt,
    offer: String,
    bytes: Vec<u8>,
}
#[derive(Clone)]
pub struct PendingReceipt {
    scope: SessionKey,
    attachment: Arc<AtomicBool>,
    request: String,
    intent: String,
    digest: String,
}
impl PendingInput {
    pub fn receipt_reference(&self) -> PendingReceipt {
        self.receipt.clone()
    }
}
impl PendingReceipt {
    pub fn request_id(&self) -> &str {
        &self.request
    }
    pub fn same_request(&self, other: &Self) -> bool {
        self.scope == other.scope
            && self.request == other.request
            && self.intent == other.intent
            && Arc::ptr_eq(&self.attachment, &other.attachment)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputOutcome {
    Delivered,
    Waiting,
    NotSent,
    NotAccepted,
    Unconfirmed,
    Revoked,
}
pub struct Discovery {
    pub sessions: Vec<SessionHandle>,
    /// Incomplete discovery never withdraws an independently verified open view.
    pub complete: bool,
    pub finished: bool,
}
pub struct DiscoveryCursor {
    source: LocalSessions,
    entries: std::fs::ReadDir,
    incomplete: bool,
    finished: bool,
}
impl LocalSessions {
    pub fn open(root: &Path) -> Result<Self> {
        check_private_dir(root).map_err(|_| ReadFailure::NotReady)?;
        let metadata = std::fs::symlink_metadata(root).map_err(|_| ReadFailure::NotReady)?;
        Ok(Self(Arc::new(Source {
            root: root.into(),
            device: metadata.dev(),
            inode: metadata.ino(),
            uid: metadata.uid(),
            retired: AtomicBool::new(false),
        })))
    }
    fn private(&self, path: &Path) -> Result<std::fs::Metadata> {
        let metadata = std::fs::symlink_metadata(path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ReadFailure::Revoked
            } else {
                ReadFailure::Unconfirmed
            }
        })?;
        if !metadata.is_dir() || metadata.uid() != self.0.uid || metadata.mode() & 0o077 != 0 {
            return Err(ReadFailure::Revoked);
        }
        Ok(metadata)
    }
    fn confirm_root(&self) -> Result<()> {
        if self.0.retired.load(Ordering::Acquire) {
            return Err(ReadFailure::Revoked);
        }
        let confirmed = self.private(&self.0.root).and_then(|metadata| {
            if metadata.dev() != self.0.device || metadata.ino() != self.0.inode {
                Err(ReadFailure::Revoked)
            } else {
                Ok(())
            }
        });
        if confirmed == Err(ReadFailure::Revoked) {
            self.0.retired.store(true, Ordering::Release);
        }
        confirmed
    }
    fn record(&self, id: &str) -> Result<Session> {
        self.confirm_root()?;
        if !valid_id(id) {
            return Err(ReadFailure::Revoked);
        }
        let parent = self.0.root.join("sessions");
        self.private(&parent)?;
        let directory = parent.join(id);
        self.private(&directory)?;
        let path = directory.join("session.json");
        let metadata = std::fs::symlink_metadata(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ReadFailure::Revoked
            } else {
                ReadFailure::Unconfirmed
            }
        })?;
        // Session metadata is small; a malformed row cannot force a large allocation.
        if !metadata.is_file() || metadata.uid() != self.0.uid || metadata.mode() & 0o077 != 0 {
            return Err(ReadFailure::Revoked);
        }
        if metadata.len() > 4096 {
            return Err(ReadFailure::Unconfirmed);
        }
        let session: Session = load(&path).map_err(|_| ReadFailure::Unconfirmed)?;
        if session.id != id
            || !valid_id(&session.generation)
            || session.host_pid == 0
            || session.endpoint.pid != session.host_pid
            || session.endpoint.version != khor_protocol::VERSION
        {
            return Err(ReadFailure::Revoked);
        }
        self.confirm_root()?;
        Ok(session)
    }
    pub fn is_retired(&self) -> bool {
        self.0.retired.load(Ordering::Acquire)
    }
    pub fn attach(&self, id: &str) -> Result<SessionHandle> {
        let authority = self.record(id)?;
        let native = self.profile(&authority, false)?;
        Ok(SessionHandle {
            source: self.clone(),
            authority,
            retired: Arc::new(AtomicBool::new(false)),
            native,
        })
    }
    fn profile(
        &self,
        session: &Session,
        expected_native: bool,
    ) -> Result<Option<khor_protocol::NativeBinding>> {
        let dir = self.0.root.join("sessions").join(&session.id);
        let path = dir.join("native.json");
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if expected_native {
                    return Err(ReadFailure::Revoked);
                }
                let result = match std::fs::symlink_metadata(dir.join("native-start.json")) {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    _ => Err(ReadFailure::Unconfirmed),
                };
                self.confirm_root()?;
                return result;
            }
            Err(_) => return Err(ReadFailure::Unconfirmed),
        };
        if !metadata.is_file() || metadata.uid() != self.0.uid || metadata.mode() & 0o077 != 0 {
            return Err(ReadFailure::Revoked);
        }
        if metadata.len() > 8192 {
            return Err(ReadFailure::Unconfirmed);
        }
        let binding: khor_protocol::NativeBinding =
            load(&path).map_err(|_| ReadFailure::Unconfirmed)?;
        if !binding.valid() {
            return Err(ReadFailure::Unconfirmed);
        }
        if binding.generation != session.generation {
            return Err(ReadFailure::Revoked);
        }
        self.confirm_root()?;
        Ok(Some(binding))
    }
    pub fn discovery(&self) -> Result<DiscoveryCursor> {
        self.confirm_root()?;
        let parent = self.0.root.join("sessions");
        check_private_dir(&parent).map_err(|_| ReadFailure::Unconfirmed)?;
        let entries = std::fs::read_dir(parent).map_err(|_| ReadFailure::Unconfirmed)?;
        Ok(DiscoveryCursor {
            source: self.clone(),
            entries,
            incomplete: false,
            finished: false,
        })
    }
}
impl DiscoveryCursor {
    /// Resume the same iterator; a large directory is never restarted at its first page.
    pub fn next_page(&mut self) -> Result<Option<Discovery>> {
        if self.finished {
            return Ok(None);
        }
        self.source.confirm_root()?;
        let mut sessions = Vec::new();
        let started = std::time::Instant::now();
        for _ in 0..512 {
            if started.elapsed() > std::time::Duration::from_millis(250) {
                break;
            }
            let Some(entry) = self.entries.next() else {
                self.finished = true;
                break;
            };
            let Ok(entry) = entry else {
                self.incomplete = true;
                continue;
            };
            let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !valid_id(&id) {
                continue;
            }
            match self.source.attach(&id) {
                Ok(session) => sessions.push(session),
                Err(_) => self.incomplete = true,
            }
        }
        sessions.sort_by_key(SessionHandle::key);
        self.source.confirm_root()?;
        Ok(Some(Discovery {
            sessions,
            complete: self.finished && !self.incomplete,
            finished: self.finished,
        }))
    }
}

fn same_endpoint(left: &Endpoint, right: &Endpoint) -> bool {
    left.version == right.version
        && left.pid == right.pid
        && left.port == right.port
        && left.cookie == right.cookie
        && left.generation == right.generation
}
impl SessionHandle {
    /// Re-read the current authority for the same session identity.
    ///
    /// A retired handle never becomes valid again. Read-only views may ask the
    /// owning source for a fresh handle when the session host is replaced or
    /// its observation binding rotates. Write paths keep their original handle
    /// and therefore continue to fail closed until explicitly reopened.
    pub fn reattach(&self) -> Result<SessionHandle> {
        self.source.attach(&self.authority.id)
    }
    pub fn key(&self) -> SessionKey {
        SessionKey {
            source: LocalSourceKey {
                device: self.source.0.device,
                inode: self.source.0.inode,
                owner: self.source.0.uid,
            },
            id: self.authority.id.clone(),
            generation: self.authority.generation.clone(),
            native_id: self.native.as_ref().map(|value| value.native_id.clone()),
        }
    }
    pub fn host_pid(&self) -> u32 {
        self.authority.host_pid
    }
    pub fn shell_pid(&self) -> u32 {
        self.authority.shell_pid
    }
    fn confirm(&self) -> Result<()> {
        if self.retired.load(Ordering::Acquire) {
            return Err(ReadFailure::Revoked);
        }
        let result = self.source.record(&self.authority.id).and_then(|current| {
            if current.generation != self.authority.generation
                || current.host_pid != self.authority.host_pid
                || current.shell_pid != self.authority.shell_pid
                || !same_endpoint(&current.endpoint, &self.authority.endpoint)
            {
                Err(ReadFailure::Revoked)
            } else {
                let profile = self.source.profile(&current, self.native.is_some())?;
                match (&profile, &self.native) {
                    (None, None) => Ok(()),
                    (Some(current), Some(bound)) if current.same_target(bound) => Ok(()),
                    _ => Err(ReadFailure::Revoked),
                }
            }
        });
        if result == Err(ReadFailure::Revoked) {
            self.retired.store(true, Ordering::Release);
        }
        result
    }
    pub fn validate(&self) -> Result<()> {
        self.confirm()
    }
    pub fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Acquire) || self.source.0.retired.load(Ordering::Acquire)
    }
    /// Observe geometry from the same authenticated Host without claiming control.
    pub fn terminal_info(&self) -> Result<khor_protocol::TerminalInfo> {
        self.confirm()?;
        let reply = self.session_call(
            &self.authority.endpoint,
            Op::TerminalInfo {
                session: self.authority.id.clone(),
                generation: self.authority.generation.clone(),
            },
        );
        self.confirm()?;
        let reply = reply.map_err(|_| ReadFailure::Unconfirmed)?;
        if !reply.ok {
            return Err(ReadFailure::Unconfirmed);
        }
        let info: khor_protocol::TerminalInfo =
            serde_json::from_value(reply.value).map_err(|_| ReadFailure::Unconfirmed)?;
        if info.generation != self.authority.generation {
            return Err(ReadFailure::Unconfirmed);
        }
        Ok(info)
    }
    pub fn write_offer(&self) -> Result<WriteOffer> {
        self.confirm()?;
        let reply = self.session_call(
            &self.authority.endpoint,
            Op::WriteOffer {
                session: self.authority.id.clone(),
                generation: self.authority.generation.clone(),
            },
        );
        self.confirm()?;
        let reply = reply.map_err(|_| ReadFailure::Unconfirmed)?;
        if !reply.ok {
            return Err(ReadFailure::Unconfirmed);
        }
        let offer: WriteOffer =
            serde_json::from_value(reply.value).map_err(|_| ReadFailure::Unconfirmed)?;
        if let Some(value) = &offer.offer
            && (value.sequence == 0 || !valid_id(&value.nonce))
        {
            return Err(ReadFailure::Unconfirmed);
        }
        Ok(offer)
    }
    /// Prepare one immutable intent. This performs no filesystem or network operation.
    pub fn prepare_input(&self, offer: InputOffer, bytes: Vec<u8>) -> Result<PendingInput> {
        if self.is_retired() {
            return Err(ReadFailure::Revoked);
        }
        if bytes.len() > khor_protocol::CHUNK || offer.sequence == 0 || !valid_id(&offer.nonce) {
            return Err(ReadFailure::Unconfirmed);
        }
        let digest = khor_protocol::digest(&bytes);
        Ok(PendingInput {
            receipt: PendingReceipt {
                scope: self.key(),
                attachment: self.retired.clone(),
                request: offer.sequence.to_string(),
                intent: khor_protocol::token().map_err(|_| ReadFailure::Unconfirmed)?,
                digest,
            },
            offer: offer.nonce,
            bytes,
        })
    }
    fn outcome(
        &self,
        pending: &PendingReceipt,
        reply: khor_protocol::Result<Reply>,
    ) -> InputOutcome {
        let Ok(reply) = reply else {
            return InputOutcome::Unconfirmed;
        };
        if !reply.ok {
            if let Ok(value) = serde_json::from_value::<InputRefusal>(reply.value)
                && value.state == "not_accepted"
                && value.generation == self.authority.generation
                && value.request == pending.request
                && value.intent == pending.intent
            {
                return InputOutcome::NotAccepted;
            }
            return InputOutcome::Unconfirmed;
        }
        let Ok(value) = serde_json::from_value::<OfferedReceipt>(reply.value) else {
            return InputOutcome::Unconfirmed;
        };
        if value.request != pending.request
            || value.intent != pending.intent
            || value.receipt.generation != self.authority.generation
            || value.receipt.digest != pending.digest
        {
            return InputOutcome::Unconfirmed;
        }
        match value.receipt.state.as_str() {
            "delivered" => InputOutcome::Delivered,
            "unknown" => InputOutcome::Waiting,
            _ => InputOutcome::Unconfirmed,
        }
    }
    fn same_input_scope(&self, pending: &PendingReceipt) -> bool {
        pending.scope == self.key() && Arc::ptr_eq(&self.retired, &pending.attachment)
    }
    pub fn submit(&self, pending: &PendingInput) -> InputOutcome {
        if !self.same_input_scope(&pending.receipt) {
            return InputOutcome::Revoked;
        }
        match self.confirm() {
            Err(ReadFailure::Revoked) => return InputOutcome::Revoked,
            Err(_) => return InputOutcome::NotSent,
            Ok(()) => {}
        }
        let reply = self.session_call(
            &self.authority.endpoint,
            Op::InputOffered {
                session: self.authority.id.clone(),
                generation: self.authority.generation.clone(),
                request: pending.receipt.request.clone(),
                offer: pending.offer.clone(),
                intent: pending.receipt.intent.clone(),
                bytes: pending.bytes.clone(),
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
        self.outcome(&pending.receipt, reply)
    }
    pub fn receipt(&self, pending: &PendingReceipt) -> InputOutcome {
        if !self.same_input_scope(pending) {
            return InputOutcome::Revoked;
        }
        match self.confirm() {
            Err(ReadFailure::Revoked) => return InputOutcome::Revoked,
            Err(_) => return InputOutcome::Unconfirmed,
            Ok(()) => {}
        }
        let op = Op::ReceiptOffered {
            session: self.authority.id.clone(),
            generation: self.authority.generation.clone(),
            request: pending.request.clone(),
            intent: pending.intent.clone(),
        };
        let mut reply = self.session_call(&self.authority.endpoint, op.clone());
        if reply.is_err()
            && let Ok(endpoint) = load::<Endpoint>(&self.source.0.root.join("node.json"))
        {
            // The same Node may reconcile a stopped Host; no Input is forwarded here.
            reply = call(&endpoint, op);
        }
        match self.confirm() {
            Err(ReadFailure::Revoked) => return InputOutcome::Revoked,
            Err(_) => return InputOutcome::Unconfirmed,
            Ok(()) => {}
        }
        self.outcome(pending, reply)
    }
    /// A full live block permits bounded catch-up, never a busy idle loop.
    pub fn read_available(&self, cursor: u64) -> Result<Vec<Output>> {
        let started = std::time::Instant::now();
        let mut cursor = cursor;
        let mut outputs = Vec::new();
        for index in 0..4 {
            if index > 0 && started.elapsed() >= std::time::Duration::from_millis(100) {
                break;
            }
            let output = self.read(cursor)?;
            cursor = output.next;
            let again = !output.exited && output.bytes.len() == khor_protocol::CHUNK;
            outputs.push(output);
            if !again {
                break;
            }
        }
        self.confirm()?;
        Ok(outputs)
    }
    pub fn read(&self, cursor: u64) -> Result<Output> {
        self.confirm()?;
        let reply = self.session_call(
            &self.authority.endpoint,
            Op::Read {
                session: self.authority.id.clone(),
                generation: self.authority.generation.clone(),
                cursor,
            },
        );
        // An old in-flight result cannot refill a withdrawn/replaced view.
        self.confirm()?;
        let output: Output = match reply {
            Ok(reply) if reply.ok => {
                serde_json::from_value(reply.value).map_err(|_| ReadFailure::Unconfirmed)?
            }
            _ => {
                let path = self
                    .source
                    .0
                    .root
                    .join("sessions")
                    .join(&self.authority.id)
                    .join("final.json");
                let mut final_output: Output = load(&path).map_err(|_| ReadFailure::Unconfirmed)?;
                if !final_output.exited {
                    return Err(ReadFailure::Unconfirmed);
                }
                // The published final window is complete. Parse it once and let
                // Transcript deduplicate by cursor, retaining its tail immediately.
                let end = final_output
                    .start
                    .checked_add(final_output.bytes.len() as u64)
                    .ok_or(ReadFailure::Unconfirmed)?;
                if final_output.next != end {
                    return Err(ReadFailure::Unconfirmed);
                }
                final_output.gap = cursor < final_output.start || cursor > end;
                final_output
            }
        };
        if output.next < output.start
            || output.next - output.start != output.bytes.len() as u64
            || output.bytes.len()
                > if output.exited {
                    khor_protocol::WINDOW
                } else {
                    khor_protocol::CHUNK
                }
        {
            return Err(ReadFailure::Unconfirmed);
        }
        self.confirm()?;
        Ok(output)
    }
}

/// A bounded retained text window; a failed refresh has no mutation to apply.
#[derive(Default)]
pub struct Transcript {
    bytes: Vec<u8>,
    pub cursor: u64,
    pub gap: bool,
    pub exited: bool,
}
impl Transcript {
    pub fn apply(&mut self, output: Output) {
        if output.next > self.cursor {
            let skipped = self
                .cursor
                .saturating_sub(output.start)
                .min(output.bytes.len() as u64) as usize;
            self.bytes.extend_from_slice(&output.bytes[skipped..]);
            self.cursor = output.next;
            self.gap |= output.gap;
            if self.bytes.len() > khor_protocol::WINDOW {
                self.bytes.drain(..self.bytes.len() - khor_protocol::WINDOW);
                self.gap = true;
            }
        }
        self.exited |= output.exited;
    }
    pub fn len(&self) -> usize {
        self.bytes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
    pub fn raw_bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn text(&self) -> String {
        match std::str::from_utf8(&self.bytes) {
            Ok(text) => text.to_owned(),
            Err(error) if error.error_len().is_none() => {
                String::from_utf8_lossy(&self.bytes[..error.valid_up_to()]).into_owned()
            }
            Err(_) => String::from_utf8_lossy(&self.bytes).into_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[cfg(feature = "qa")]
    #[test]
    fn qa_proxy_rejects_other_runs_and_changed_authority() {
        let (dir, _, session) = fixture();
        let (other, _, _) = fixture();
        khor_protocol::save(
            &dir.path().join("qa-proxy-origin.json"),
            &serde_json::json!({"authority": session.endpoint, "port": 12345}),
        )
        .unwrap();
        let scope = dir.path().to_str().unwrap();
        let endpoint = &session.endpoint;
        let generation = endpoint.generation.as_str();
        let proxy = qa_proxy_endpoint(dir.path(), endpoint, scope, generation, "12345").unwrap();
        assert_eq!(proxy.port, 12345);
        assert_eq!(proxy.cookie, endpoint.cookie);
        assert_eq!(proxy.generation, endpoint.generation);
        assert_eq!(proxy.pid, endpoint.pid);
        assert!(
            qa_proxy_endpoint(
                dir.path(),
                endpoint,
                other.path().to_str().unwrap(),
                generation,
                "12345"
            )
            .is_err()
        );
        assert!(
            qa_proxy_endpoint(dir.path(), endpoint, scope, "other-generation", "12345").is_err()
        );
        assert!(qa_proxy_endpoint(dir.path(), endpoint, scope, generation, "12346").is_err());
        assert!(qa_proxy_endpoint(dir.path(), endpoint, scope, generation, "0").is_err());
        let mut changed = endpoint.clone();
        changed.cookie = "other-run".into();
        assert!(qa_proxy_endpoint(dir.path(), &changed, scope, generation, "12345").is_err());
        std::fs::remove_file(dir.path().join("qa-proxy-origin.json")).unwrap();
        assert!(qa_proxy_endpoint(dir.path(), endpoint, scope, generation, "12345").is_err());
    }

    pub(super) fn fixture() -> (tempfile::TempDir, LocalSessions, Session) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        khor_protocol::private_dir(&directory.path().join("sessions")).unwrap();
        khor_protocol::private_dir(&directory.path().join("sessions/session-one")).unwrap();
        let session = Session {
            id: "session-one".into(),
            generation: "generation-one".into(),
            host_pid: 42,
            shell_pid: 43,
            endpoint: Endpoint {
                version: khor_protocol::VERSION,
                port: 0,
                cookie: "fixture-only".into(),
                generation: "generation-one".into(),
                pid: 42,
            },
        };
        khor_protocol::save(
            &directory.path().join("sessions/session-one/session.json"),
            &session,
        )
        .unwrap();
        let source = LocalSessions::open(directory.path()).unwrap();
        (directory, source, session)
    }
    #[test]
    fn late_geometry_reply_cannot_restore_withdrawn_authority() {
        let (directory, source, mut session) = fixture();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        session.endpoint.port = listener.local_addr().unwrap().port();
        khor_protocol::save(
            &directory.path().join("sessions/session-one/session.json"),
            &session,
        )
        .unwrap();
        let handle = source.attach(&session.id).unwrap();
        let worker_listener = listener.try_clone().unwrap();
        let root = directory.path().to_owned();
        let worker = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            let mut stream = loop {
                match worker_listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(1))
                    }
                    Err(error) => panic!("bounded geometry test accept: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_write_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let request: khor_protocol::Request = khor_protocol::receive(&mut stream).unwrap();
            assert!(matches!(request.op, Op::TerminalInfo { .. }));
            std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o755)).unwrap();
            khor_protocol::send(
                &mut stream,
                &Reply::yes(khor_protocol::TerminalInfo {
                    generation: session.generation,
                    geometry: khor_protocol::TerminalGeometry {
                        columns: 80,
                        rows: 24,
                    },
                    controller_epoch: 0,
                    held: false,
                    can_claim: true,
                }),
            )
            .unwrap();
        });
        let result = handle.terminal_info();
        worker.join().unwrap();
        assert!(matches!(result, Err(ReadFailure::Revoked)));
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(handle.terminal_info(), Err(ReadFailure::Revoked)));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
    #[test]
    fn final_window_retains_the_large_tail_in_one_read_and_still_rechecks_authority() {
        let (directory, source, session) = fixture();
        let handle = source.attach(&session.id).unwrap();
        let mut bytes = vec![b'x'; 90 * 1024];
        bytes.extend_from_slice(b"FINAL-TAIL");
        let output = Output {
            start: 0,
            next: bytes.len() as u64,
            gap: false,
            bytes,
            exited: true,
            input_ready: None,
        };
        khor_protocol::save(
            &directory.path().join("sessions/session-one/final.json"),
            &output,
        )
        .unwrap();
        let read = handle.read(10).unwrap();
        assert_eq!(read.next, output.next);
        assert!(read.bytes.ends_with(b"FINAL-TAIL"));
        assert!(read.bytes.len() > khor_protocol::CHUNK);
        let mut transcript = Transcript::default();
        transcript.apply(read);
        assert!(transcript.text().ends_with("FINAL-TAIL"));
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(
            handle.read(transcript.cursor),
            Err(ReadFailure::Revoked)
        ));
    }
    #[test]
    fn full_live_blocks_catch_up_in_one_bounded_batch() {
        let (directory, source, mut session) = fixture();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        session.endpoint.port = listener.local_addr().unwrap().port();
        khor_protocol::save(
            &directory.path().join("sessions/session-one/session.json"),
            &session,
        )
        .unwrap();
        listener.set_nonblocking(true).unwrap();
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = done.clone();
        let worker = std::thread::spawn(move || {
            let mut index = 0;
            while index < 4 && !stop.load(std::sync::atomic::Ordering::Acquire) {
                let (mut stream, _) = match listener.accept() {
                    Ok(value) => value,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                        continue;
                    }
                    Err(error) => panic!("{error}"),
                };
                // Darwin can inherit O_NONBLOCK from the listener; this peer
                // uses the blocking framed transport with bounded I/O timeouts.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                    .unwrap();
                let request: khor_protocol::Request = khor_protocol::receive(&mut stream).unwrap();
                assert!(
                    matches!(request.op,Op::Read{cursor,..} if cursor==index*khor_protocol::CHUNK as u64)
                );
                let output = Output {
                    start: index * khor_protocol::CHUNK as u64,
                    next: (index + 1) * khor_protocol::CHUNK as u64,
                    gap: false,
                    bytes: vec![b'x'; khor_protocol::CHUNK],
                    exited: false,
                    input_ready: None,
                };
                khor_protocol::send(&mut stream, &Reply::yes(output)).unwrap();
                index += 1;
            }
            index
        });
        let handle = source.attach(&session.id).unwrap();
        let result = handle.read_available(0);
        done.store(true, std::sync::atomic::Ordering::Release);
        let count = worker.join().unwrap();
        let batch = result.unwrap();
        assert!(!batch.is_empty() && batch.len() <= 4);
        assert_eq!(batch.len(), count as usize);
        let expected = batch.len() as u64 * khor_protocol::CHUNK as u64;
        let mut transcript = Transcript::default();
        for output in batch {
            transcript.apply(output);
        }
        assert_eq!(transcript.cursor, expected);
    }
    #[test]
    fn missing_runtime_discovery_does_not_initialize_it() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("not-started");
        assert!(matches!(
            LocalSessions::open(&missing),
            Err(ReadFailure::NotReady)
        ));
        assert!(!missing.exists());
    }
    #[test]
    fn unrelated_incomplete_metadata_and_scoped_rewrites_do_not_retire_a_reader() {
        let (directory, source, session) = fixture();
        let handle = source.attach(&session.id).unwrap();
        let path = directory.path().join("sessions/session-one/session.json");
        std::fs::write(&path, "incomplete metadata update").unwrap();
        assert_eq!(handle.confirm(), Err(ReadFailure::Unconfirmed));
        khor_protocol::save(&path, &session).unwrap();
        assert_eq!(handle.confirm(), Ok(()));
        khor_protocol::private_dir(&directory.path().join("sessions/other-session")).unwrap();
        let mut scan = source.discovery().unwrap();
        let mut complete = true;
        while let Some(page) = scan.next_page().unwrap() {
            complete = page.complete;
        }
        assert!(!complete);
        assert_eq!(handle.confirm(), Ok(()));
        assert!(!directory.path().join("node.json").exists());
    }
    #[test]
    fn a_replaced_session_cannot_revive_an_old_handle_after_restoration() {
        let (directory, source, session) = fixture();
        let handle = source.attach(&session.id).unwrap();
        let path = directory.path().join("sessions/session-one/session.json");
        let mut changed = session.clone();
        changed.endpoint.cookie = "replacement-source".into();
        khor_protocol::save(&path, &changed).unwrap();
        assert_eq!(handle.confirm(), Err(ReadFailure::Revoked));
        khor_protocol::save(&path, &session).unwrap();
        assert_eq!(handle.confirm(), Err(ReadFailure::Revoked));
    }
    #[test]
    fn a_read_view_can_reattach_to_a_replaced_session_without_reviving_old_handle() {
        let (directory, source, session) = fixture();
        let old = source.attach(&session.id).unwrap();
        let path = directory.path().join("sessions/session-one/session.json");
        let mut changed = session.clone();
        changed.generation = "generation-two".into();
        changed.endpoint.generation = changed.generation.clone();
        changed.endpoint.cookie = "replacement-source".into();
        khor_protocol::save(&path, &changed).unwrap();

        assert_eq!(old.confirm(), Err(ReadFailure::Revoked));
        let fresh = old.reattach().unwrap();
        assert_eq!(fresh.key().generation, "generation-two");
        assert_eq!(fresh.confirm(), Ok(()));
        assert_eq!(old.confirm(), Err(ReadFailure::Revoked));
        drop(directory);
    }
    #[test]
    fn confirmed_permission_withdrawal_retires_the_bound_root() {
        use std::os::unix::fs::PermissionsExt;
        let (directory, source, _) = fixture();
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(source.confirm_root(), Err(ReadFailure::Revoked));
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(source.confirm_root(), Err(ReadFailure::Revoked));
        assert!(LocalSessions::open(directory.path()).is_ok());
    }
    #[test]
    fn retained_output_deduplicates_overlap_and_bounds_memory() {
        let mut transcript = Transcript::default();
        for output in [
            Output {
                start: 0,
                next: 3,
                bytes: b"one".to_vec(),
                gap: false,
                exited: false,
                input_ready: None,
            },
            Output {
                start: 0,
                next: 4,
                bytes: b"onet".to_vec(),
                gap: false,
                exited: false,
                input_ready: None,
            },
        ] {
            transcript.apply(output);
        }
        assert_eq!(transcript.text(), "onet");
        transcript.apply(Output {
            start: 4,
            next: 4 + (khor_protocol::WINDOW * 2) as u64,
            bytes: vec![b'x'; khor_protocol::WINDOW * 2],
            gap: false,
            exited: true,
            input_ready: None,
        });
        assert_eq!(transcript.text().len(), khor_protocol::WINDOW);
        assert!(transcript.gap && transcript.exited);
    }
    #[test]
    fn discovery_advances_beyond_the_first_page_and_direct_lookup_is_independent() {
        let (directory, source, session) = fixture();
        for index in 0..1025 {
            let mut history = session.clone();
            history.id = format!("history-{index}");
            let path = directory.path().join("sessions").join(&history.id);
            khor_protocol::private_dir(&path).unwrap();
            khor_protocol::save(&path.join("session.json"), &history).unwrap();
        }
        let target = source.attach("history-1024").unwrap();
        assert_eq!(target.confirm(), Ok(()));
        let mut scan = source.discovery().unwrap();
        let mut keys = std::collections::BTreeSet::new();
        let mut pages = 0;
        let mut finished = false;
        while let Some(page) = scan.next_page().unwrap() {
            pages += 1;
            for handle in page.sessions {
                keys.insert(handle.key().id);
            }
            finished |= page.finished;
        }
        assert!(finished && pages >= 3);
        assert_eq!(keys.len(), 1026);
        assert!(keys.contains("history-1024"));
        assert_eq!(target.confirm(), Ok(()));
        assert!(!directory.path().join("node.json").exists());
    }

    #[test]
    fn identical_session_names_and_generations_on_other_sources_have_different_keys() {
        let (_first_directory, first, _) = fixture();
        let (_second_directory, second, _) = fixture();
        assert_ne!(
            first.attach("session-one").unwrap().key(),
            second.attach("session-one").unwrap().key()
        );
    }
    #[test]
    fn utf8_bytes_split_across_reads_do_not_show_an_incomplete_character() {
        let mut transcript = Transcript::default();
        transcript.apply(Output {
            start: 0,
            next: 1,
            bytes: vec![0xe4],
            gap: false,
            exited: false,
            input_ready: None,
        });
        assert_eq!(transcript.text(), "");
        transcript.apply(Output {
            start: 1,
            next: 3,
            bytes: vec![0xb8, 0xad],
            gap: false,
            exited: false,
            input_ready: None,
        });
        assert_eq!(transcript.text(), "中");
    }
}
