//! Explicit local creation. Selection/receipt reads never launch a program.
use super::*;
use khor_protocol::{CallError, Delivery, NativeStart, Start};
use std::fs::Metadata;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CreationKind {
    Shell,
    Native,
}
#[derive(Clone)]
struct Selection {
    path: PathBuf,
    metadata: Metadata,
    executable: bool,
}
#[derive(Clone)]
pub struct SelectedDirectory(Selection);
#[derive(Clone)]
pub struct SelectedProgram(Selection);
impl Selection {
    fn choose(path: &Path, executable: bool) -> Result<Self> {
        let path = path.canonicalize().map_err(|_| ReadFailure::NotReady)?;
        if path.to_str().is_none() {
            return Err(ReadFailure::NotReady);
        }
        let metadata = std::fs::symlink_metadata(&path).map_err(|_| ReadFailure::NotReady)?;
        if executable && (!metadata.is_file() || metadata.mode() & 0o111 == 0)
            || !executable && !metadata.is_dir()
        {
            return Err(ReadFailure::NotReady);
        }
        Ok(Self {
            path,
            metadata,
            executable,
        })
    }
    fn current(&self) -> Result<bool> {
        let now = match std::fs::symlink_metadata(&self.path) {
            Ok(now) => now,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(_) => return Err(ReadFailure::Unconfirmed),
        };
        let old = &self.metadata;
        Ok(now.dev() == old.dev()
            && now.ino() == old.ino()
            && now.uid() == old.uid()
            && now.mode() == old.mode()
            && if self.executable {
                now.is_file()
                    && now.len() == old.len()
                    && now.mtime() == old.mtime()
                    && now.mtime_nsec() == old.mtime_nsec()
                    && now.ctime() == old.ctime()
                    && now.ctime_nsec() == old.ctime_nsec()
            } else {
                now.is_dir()
            })
    }
    fn text(&self) -> String {
        self.path.to_str().expect("selected UTF-8 path").into()
    }
}
impl SelectedDirectory {
    pub fn choose(path: &Path) -> Result<Self> {
        Selection::choose(path, false).map(Self)
    }
    pub fn path(&self) -> &Path {
        &self.0.path
    }
}
impl SelectedProgram {
    pub fn choose(path: &Path) -> Result<Self> {
        Selection::choose(path, true).map(Self)
    }
    pub fn path(&self) -> &Path {
        &self.0.path
    }
}
enum Intent {
    Shell(Start),
    Native(NativeStart),
}
impl Intent {
    fn start(&self) -> &Start {
        match self {
            Self::Shell(start) => start,
            Self::Native(native) => &native.start,
        }
    }
    fn operation(&self) -> &'static str {
        match self {
            Self::Shell(_) => "create",
            Self::Native(_) => "native_create",
        }
    }
    fn kind(&self) -> CreationKind {
        match self {
            Self::Shell(_) => CreationKind::Shell,
            Self::Native(_) => CreationKind::Native,
        }
    }
    fn command(&self) -> Op {
        match self {
            Self::Shell(start) => Op::Create(start.clone()),
            Self::Native(start) => Op::NativeCreate(start.clone()),
        }
    }
    fn receipt(&self) -> Op {
        let request = self.start().request.clone();
        match self {
            Self::Shell(_) => Op::CreateReceipt { request },
            Self::Native(_) => Op::NativeCreateReceipt { request },
        }
    }
}
pub struct Creation {
    source: LocalSessions,
    intent: Intent,
    selections: Vec<Selection>,
    issued: AtomicBool,
    unsent: AtomicBool,
    retired: AtomicBool,
    target: Mutex<Option<SessionKey>>,
}
pub enum CreationOutcome {
    Ready(Box<SessionHandle>),
    NotSent,
    Unknown,
    Revoked,
}
impl LocalSessions {
    pub fn prepare_shell(&self, cwd: SelectedDirectory) -> Result<Creation> {
        let shell = SelectedProgram::choose(Path::new("/bin/sh"))?;
        self.creation(cwd, shell, None)
    }
    pub fn prepare_native(
        &self,
        cwd: SelectedDirectory,
        program: SelectedProgram,
        home: SelectedDirectory,
    ) -> Result<Creation> {
        self.creation(cwd, program, Some(home))
    }
    fn creation(
        &self,
        cwd: SelectedDirectory,
        program: SelectedProgram,
        home: Option<SelectedDirectory>,
    ) -> Result<Creation> {
        self.confirm_root()?;
        let start = Start {
            ghostty_terminfo: if home.is_none() {
                crate::terminal_grid::terminfo_dir()
            } else {
                None
            },
            request: khor_protocol::token().map_err(|_| ReadFailure::Unconfirmed)?,
            cwd: cwd.0.text(),
            program: program.0.text(),
            args: vec![],
        };
        let mut selections = vec![cwd.0, program.0];
        let intent = if let Some(home) = home {
            let text = home.0.text();
            selections.push(home.0);
            Intent::Native(NativeStart { start, home: text })
        } else {
            Intent::Shell(start)
        };
        Ok(Creation {
            source: self.clone(),
            intent,
            selections,
            issued: AtomicBool::new(false),
            unsent: AtomicBool::new(false),
            retired: AtomicBool::new(false),
            target: Mutex::new(None),
        })
    }
}
impl Creation {
    pub fn source(&self) -> LocalSessions {
        self.source.clone()
    }
    pub fn kind(&self) -> CreationKind {
        self.intent.kind()
    }
    pub fn request_id(&self) -> &str {
        &self.intent.start().request
    }
    fn not_sent(&self) -> CreationOutcome {
        self.unsent.store(true, Ordering::Release);
        CreationOutcome::NotSent
    }
    fn revoked(&self) -> CreationOutcome {
        self.retired.store(true, Ordering::Release);
        CreationOutcome::Revoked
    }
    fn endpoint(&self) -> Result<Endpoint> {
        self.source.confirm_root()?;
        let path = self.source.0.root.join("node.json");
        let metadata = std::fs::symlink_metadata(&path).map_err(|_| ReadFailure::Unconfirmed)?;
        if !metadata.is_file()
            || metadata.uid() != self.source.0.uid
            || metadata.mode() & 0o077 != 0
            || metadata.len() > 4096
        {
            return Err(ReadFailure::Unconfirmed);
        }
        let endpoint: Endpoint = load(&path).map_err(|_| ReadFailure::Unconfirmed)?;
        if endpoint.version != khor_protocol::VERSION
            || endpoint.pid == 0
            || endpoint.port == 0
            || !valid_id(&endpoint.generation)
            || !valid_id(&endpoint.cookie)
        {
            return Err(ReadFailure::Unconfirmed);
        }
        self.source.confirm_root()?;
        Ok(endpoint)
    }
    /// The write can be attempted only once, even when two callers race it.
    /// Uncertain results are reconciled only by `check`, never by resubmitting.
    pub fn launch_once(&self) -> CreationOutcome {
        if self.retired.load(Ordering::Acquire)
            || self.source.confirm_root() == Err(ReadFailure::Revoked)
        {
            return self.revoked();
        }
        if self
            .issued
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return if self.unsent.load(Ordering::Acquire) {
                self.not_sent()
            } else {
                CreationOutcome::Unknown
            };
        }
        if !self
            .selections
            .iter()
            .all(|selection| selection.current() == Ok(true))
        {
            return self.not_sent();
        }
        let endpoint = match self.endpoint() {
            Ok(endpoint) => endpoint,
            Err(_) => return self.not_sent(),
        };
        let ping = call(&endpoint, Op::Ping);
        if !ping.is_ok_and(|reply| {
            reply.ok
                && reply.value["pid"].as_u64() == Some(endpoint.pid.into())
                && reply.value["version"].as_u64() == Some(khor_protocol::VERSION.into())
        }) {
            return self.not_sent();
        }
        if !self
            .endpoint()
            .is_ok_and(|current| same_endpoint(&current, &endpoint))
            || !self
                .selections
                .iter()
                .all(|selection| selection.current() == Ok(true))
        {
            return self.not_sent();
        }
        let response = call(&endpoint, self.intent.command());
        self.finish(response, &endpoint, false)
    }
    /// Read-only lookup under the same private Runtime root. A restarted Node
    /// may answer this original receipt; it never receives another Create.
    pub fn check(&self) -> CreationOutcome {
        if self.retired.load(Ordering::Acquire) {
            return CreationOutcome::Revoked;
        }
        if !self.issued.load(Ordering::Acquire) || self.unsent.load(Ordering::Acquire) {
            return CreationOutcome::NotSent;
        }
        let endpoint = match self.endpoint() {
            Ok(endpoint) => endpoint,
            Err(ReadFailure::Revoked) => return self.revoked(),
            Err(_) => return CreationOutcome::Unknown,
        };
        self.finish(call(&endpoint, self.intent.receipt()), &endpoint, true)
    }
    fn finish(
        &self,
        response: khor_protocol::Result<Reply>,
        endpoint: &Endpoint,
        receipt: bool,
    ) -> CreationOutcome {
        if self.source.confirm_root() == Err(ReadFailure::Revoked) {
            return self.revoked();
        }
        if self.retired.load(Ordering::Acquire) {
            return CreationOutcome::Revoked;
        }
        if !self
            .endpoint()
            .is_ok_and(|current| same_endpoint(&current, endpoint))
        {
            return CreationOutcome::Unknown;
        }
        let reply = match response {
            Ok(reply) => reply,
            Err(error) => {
                return if !receipt
                    && error
                        .downcast_ref::<CallError>()
                        .is_some_and(|error| error.delivery == Delivery::NotSent)
                {
                    self.not_sent()
                } else {
                    CreationOutcome::Unknown
                };
            }
        };
        if !reply.ok {
            return if !receipt
                && reply.value["state"] == "not_sent"
                && reply.value["operation"] == self.intent.operation()
                && reply.value["request"] == self.request_id()
            {
                self.not_sent()
            } else {
                CreationOutcome::Unknown
            };
        }
        let value = if receipt {
            if reply.value["request"] != self.request_id() || reply.value["state"] != "confirmed" {
                return CreationOutcome::Unknown;
            }
            match &self.intent {
                Intent::Shell(_) => reply.value.get("session"),
                Intent::Native(_) => reply.value.get("resource"),
            }
        } else {
            Some(&reply.value)
        };
        let Some(value) = value else {
            return CreationOutcome::Unknown;
        };
        self.resolve(value)
    }
    fn resolve(&self, value: &serde_json::Value) -> CreationOutcome {
        let mut uncertain = false;
        for selection in &self.selections {
            match selection.current() {
                Ok(true) => {}
                Ok(false) => return self.revoked(),
                Err(_) => uncertain = true,
            }
        }
        if uncertain {
            return CreationOutcome::Unknown;
        }
        let published = if self.kind() == CreationKind::Native {
            &value["session"]
        } else {
            value
        };
        let (Some(id), Some(generation)) =
            (published["id"].as_str(), published["generation"].as_str())
        else {
            return CreationOutcome::Unknown;
        };
        if !valid_id(id) || !valid_id(generation) {
            return CreationOutcome::Unknown;
        }
        let handle = match self.source.attach(id) {
            Ok(handle) => handle,
            Err(ReadFailure::Revoked) => return self.revoked(),
            Err(_) => return CreationOutcome::Unknown,
        };
        if handle.key().generation != generation {
            return self.revoked();
        }
        let directory = self.source.0.root.join("sessions").join(id);
        let matches = match &self.intent {
            Intent::Shell(start) => load::<Start>(&directory.join("start.json"))
                .ok()
                .map(|saved| saved == *start && handle.native.is_none()),
            Intent::Native(start) => {
                let Ok(binding) =
                    serde_json::from_value::<khor_protocol::NativeBinding>(value["native"].clone())
                else {
                    return CreationOutcome::Unknown;
                };
                if !binding.valid() {
                    return CreationOutcome::Unknown;
                }
                load::<NativeStart>(&directory.join("native-start.json"))
                    .ok()
                    .map(|saved| {
                        saved == *start
                            && handle
                                .native
                                .as_ref()
                                .is_some_and(|actual| actual.same_target(&binding))
                    })
            }
        };
        match matches {
            None => return CreationOutcome::Unknown,
            Some(false) => return self.revoked(),
            Some(true) => {}
        }
        match handle.validate() {
            Ok(()) => {}
            Err(ReadFailure::Revoked) => return self.revoked(),
            Err(_) => return CreationOutcome::Unknown,
        }
        {
            let Ok(mut target) = self.target.lock() else {
                return CreationOutcome::Unknown;
            };
            if target.as_ref().is_some_and(|old| old != &handle.key()) {
                return self.revoked();
            }
            *target = Some(handle.key());
        }
        if self.retired.load(Ordering::Acquire) {
            return CreationOutcome::Revoked;
        }
        match handle.validate() {
            Ok(()) => CreationOutcome::Ready(Box::new(handle)),
            Err(ReadFailure::Revoked) => self.revoked(),
            Err(_) => CreationOutcome::Unknown,
        }
    }
}

#[cfg(test)]
mod tests;
