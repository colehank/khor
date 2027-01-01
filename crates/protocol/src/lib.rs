//! Versioned local transport. Credentials never appear in diagnostic formatting.
#![cfg(any(unix, windows))]
#[cfg(windows)]
mod windows;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
#[cfg(windows)]
pub use windows::*;
pub mod input_trace;
pub mod native;
pub use native::*;
pub mod observation;
pub use observation::*;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader, BufWriter, Read, Write},
    net::{SocketAddr, TcpStream},
    path::Path,
    time::Duration,
};

pub const VERSION: u32 = 1;
pub const WINDOW: usize = 1024 * 1024;
pub const CHUNK: usize = 16384;
pub const MAX_FRAME: usize = 256 * 1024;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub fn fail<T>(message: &str) -> Result<T> {
    Err(io::Error::other(message).into())
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Endpoint {
    pub version: u32,
    pub port: u16,
    pub cookie: String,
    pub generation: String,
    pub pid: u32,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Session {
    pub id: String,
    pub generation: String,
    pub host_pid: u32,
    pub shell_pid: u32,
    pub endpoint: Endpoint,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Start {
    /// Set only by local Ghostty shell creators. Omitted for existing records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghostty_terminfo: Option<String>,
    pub request: String,
    pub cwd: String,
    pub program: String,
    pub args: Vec<String>,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct ControllerProof {
    pub epoch: u64,
    pub token: String,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct TerminalGeometry {
    pub columns: u16,
    pub rows: u16,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct TerminalInfo {
    pub generation: String,
    pub geometry: TerminalGeometry,
    pub controller_epoch: u64,
    pub held: bool,
    pub can_claim: bool,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct ControllerLease {
    pub generation: String,
    pub epoch: u64,
    pub within_ms: u64,
    pub geometry: TerminalGeometry,
    pub next_sequence: Option<u64>,
    pub cursor: u64,
}
#[derive(Serialize, Deserialize, Clone)]
pub enum Op {
    Ping,
    Stop,
    Create(Start),
    /// Read-only lookup; never creates or starts a Host.
    CreateReceipt {
        request: String,
    },
    History {
        session: String,
    },
    NativeCreate(NativeStart),
    NativeCreateReceipt {
        request: String,
    },
    NativeWriteOffer {
        session: String,
        generation: String,
        native_id: String,
    },
    NativeRead {
        session: String,
        generation: String,
        native_id: String,
        cursor: u64,
    },
    NativePrompt {
        session: String,
        generation: String,
        native_id: String,
        request: String,
        offer: String,
        intent: String,
        text: String,
    },
    NativeReceipt {
        session: String,
        generation: String,
        native_id: String,
        request: String,
        intent: String,
    },
    NativeCancel {
        session: String,
        generation: String,
        native_id: String,
        request: String,
        intent: String,
    },
    CliObservationConfigure {
        session: String,
        generation: String,
        request: String,
        expected: Option<String>,
        spec: CliObservationSpec,
    },
    CliObservationReceipt {
        session: String,
        generation: String,
        request: String,
    },
    CliObservationInfo {
        session: String,
        generation: String,
    },
    CliObservationOpen {
        target: CliObservationTarget,
        reader: String,
    },
    CliObservationRead {
        target: CliObservationTarget,
        lease: CliReaderLease,
        revision: Option<u64>,
        cursor: Option<u64>,
    },
    CliObservationClose {
        target: CliObservationTarget,
        lease: CliReaderLease,
    },
    CliObservationWithdraw {
        target: CliObservationTarget,
    },
    Read {
        session: String,
        generation: String,
        cursor: u64,
    },
    Input {
        session: String,
        generation: String,
        request: String,
        bytes: Vec<u8>,
    },
    /// Explicitly negotiated local writer offer. Never increments the fence.
    WriteOffer {
        session: String,
        generation: String,
    },
    InputOffered {
        session: String,
        generation: String,
        request: String,
        offer: String,
        intent: String,
        bytes: Vec<u8>,
    },
    ReceiptOffered {
        session: String,
        generation: String,
        request: String,
        intent: String,
    },
    Receipt {
        session: String,
        generation: String,
        request: String,
    },
    End {
        session: String,
        generation: String,
    },
    TerminalInfo {
        session: String,
        generation: String,
    },
    AcquireController {
        session: String,
        generation: String,
        epoch: u64,
        controller: String,
    },
    ControllerStatus {
        session: String,
        generation: String,
        proof: ControllerProof,
    },
    RenewController {
        session: String,
        generation: String,
        proof: ControllerProof,
    },
    ReleaseController {
        session: String,
        generation: String,
        proof: ControllerProof,
    },
    ResizeTerminal {
        session: String,
        generation: String,
        proof: ControllerProof,
        columns: u16,
        rows: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cell_pixels: Option<[u16; 2]>,
    },
    InputControlled {
        session: String,
        generation: String,
        proof: ControllerProof,
        request: String,
        intent: String,
        bytes: Vec<u8>,
    },
}
impl Op {
    pub fn is_cli_observation(&self) -> bool {
        matches!(
            self,
            Self::CliObservationConfigure { .. }
                | Self::CliObservationReceipt { .. }
                | Self::CliObservationInfo { .. }
                | Self::CliObservationOpen { .. }
                | Self::CliObservationRead { .. }
                | Self::CliObservationClose { .. }
                | Self::CliObservationWithdraw { .. }
        )
    }
    pub fn target(&self) -> Option<(&str, Option<&str>)> {
        match self {
            Self::CliObservationConfigure {
                session,
                generation,
                ..
            }
            | Self::CliObservationReceipt {
                session,
                generation,
                ..
            }
            | Self::CliObservationInfo {
                session,
                generation,
            } => Some((session, Some(generation))),
            Self::CliObservationOpen { target, .. }
            | Self::CliObservationRead { target, .. }
            | Self::CliObservationClose { target, .. }
            | Self::CliObservationWithdraw { target } => {
                Some((&target.session, Some(&target.generation)))
            }
            Self::History { session } => Some((session, None)),
            Self::NativeWriteOffer {
                session,
                generation,
                ..
            }
            | Self::NativeRead {
                session,
                generation,
                ..
            }
            | Self::NativePrompt {
                session,
                generation,
                ..
            }
            | Self::NativeReceipt {
                session,
                generation,
                ..
            }
            | Self::NativeCancel {
                session,
                generation,
                ..
            } => Some((session, Some(generation))),
            Self::Read {
                session,
                generation,
                ..
            }
            | Self::Input {
                session,
                generation,
                ..
            }
            | Self::InputOffered {
                session,
                generation,
                ..
            }
            | Self::WriteOffer {
                session,
                generation,
            }
            | Self::ReceiptOffered {
                session,
                generation,
                ..
            }
            | Self::Receipt {
                session,
                generation,
                ..
            }
            | Self::TerminalInfo {
                session,
                generation,
            }
            | Self::AcquireController {
                session,
                generation,
                ..
            }
            | Self::ControllerStatus {
                session,
                generation,
                ..
            }
            | Self::RenewController {
                session,
                generation,
                ..
            }
            | Self::ReleaseController {
                session,
                generation,
                ..
            }
            | Self::ResizeTerminal {
                session,
                generation,
                ..
            }
            | Self::InputControlled {
                session,
                generation,
                ..
            }
            | Self::End {
                session,
                generation,
            } => Some((session, Some(generation))),
            _ => None,
        }
    }
}
#[derive(Serialize, Deserialize)]
pub struct Request {
    pub version: u32,
    pub cookie: String,
    pub op: Op,
}
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Reply {
    pub ok: bool,
    pub value: serde_json::Value,
}
impl Reply {
    pub fn yes(value: impl Serialize) -> Self {
        Self {
            ok: true,
            value: serde_json::to_value(value).expect("serializable reply"),
        }
    }
    pub fn no(message: impl ToString) -> Self {
        Self {
            ok: false,
            value: serde_json::Value::String(message.to_string()),
        }
    }
}
#[derive(Serialize, Deserialize, Clone)]
pub struct InputReceipt {
    pub generation: String,
    pub digest: String,
    pub state: String,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct InputOffer {
    pub sequence: u64,
    pub nonce: String,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct WriteOffer {
    pub input_ready: bool,
    pub offer: Option<InputOffer>,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct OfferedReceipt {
    pub request: String,
    pub intent: String,
    pub receipt: InputReceipt,
}
/// This is emitted only when the current offered intent was not admitted.
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct InputRefusal {
    pub generation: String,
    pub request: String,
    pub intent: String,
    pub state: String,
}
pub fn input_refused(generation: &str, request: &str, intent: &str) -> Reply {
    Reply {
        ok: false,
        value: serde_json::to_value(InputRefusal {
            generation: generation.into(),
            request: request.into(),
            intent: intent.into(),
            state: "not_accepted".into(),
        })
        .expect("serializable refusal"),
    }
}
/// Disk metadata for the existing bounded receipt, not a second transaction log.
/// Old readers see `intent_bound`, never a delivered receipt they can claim.
#[derive(Serialize, Deserialize, Clone)]
pub struct InputRecord {
    #[serde(flatten)]
    pub legacy: InputReceipt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offered: Option<IntentBinding>,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct IntentBinding {
    pub intent: String,
    pub state: String,
}
impl InputRecord {
    pub fn new(mut receipt: InputReceipt, intent: Option<String>) -> Self {
        let offered = intent.map(|intent| IntentBinding {
            intent,
            state: receipt.state.clone(),
        });
        if offered.is_some() {
            receipt.state = "intent_bound".into();
        }
        Self {
            legacy: receipt,
            offered,
        }
    }
    pub fn delivered(&mut self) {
        if let Some(binding) = self.offered.as_mut() {
            binding.state = "delivered".into();
        } else {
            self.legacy.state = "delivered".into();
        }
    }
    pub fn unknown(&mut self) {
        if let Some(binding) = self.offered.as_mut() {
            binding.state = "unknown".into();
        } else {
            self.legacy.state = "unknown".into();
        }
    }
    pub fn legacy_receipt(&self) -> Result<InputReceipt> {
        if self.offered.is_some() {
            return fail("intent-bound receipt requires the original intent");
        }
        Ok(self.legacy.clone())
    }
    pub fn offered_receipt(&self, request: &str, intent: &str) -> Result<OfferedReceipt> {
        let binding = self
            .offered
            .as_ref()
            .ok_or("not an offered input receipt")?;
        if self.legacy.state != "intent_bound"
            || binding.intent != intent
            || !matches!(binding.state.as_str(), "unknown" | "delivered")
        {
            return fail("input intent mismatch or unconfirmed record");
        }
        let mut receipt = self.legacy.clone();
        receipt.state = binding.state.clone();
        Ok(OfferedReceipt {
            request: request.into(),
            intent: intent.into(),
            receipt,
        })
    }
    pub fn reply(&self, request: &str) -> Result<Reply> {
        if let Some(binding) = &self.offered {
            Ok(Reply::yes(self.offered_receipt(request, &binding.intent)?))
        } else {
            Ok(Reply::yes(self.legacy_receipt()?))
        }
    }
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Output {
    pub start: u64,
    pub next: u64,
    pub gap: bool,
    pub bytes: Vec<u8>,
    pub exited: bool,
    /// Live Host capacity for a Read at u64::MAX. Missing on older Hosts or
    /// ordinary output; never a reservation or permission to replay Input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_ready: Option<bool>,
}

pub fn token() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
#[cfg(unix)]
pub fn private_dir(path: &Path) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    check_private_dir(path)
}
/// Validate a private directory without creating or changing it.
#[cfg(unix)]
pub fn check_private_dir(path: &Path) -> Result<()> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_dir() || m.uid() != rustix::process::geteuid().as_raw() || m.mode() & 0o077 != 0 {
        return fail("data directory must be owned by current user and mode 0700");
    }
    Ok(())
}
/// Probe an existing owner lock without creating it, following a symlink, or
/// truncating its contents. NFS exclusive flock requires a writable descriptor.
#[cfg(unix)]
pub fn private_lock_held(path: &Path) -> Result<bool> {
    Ok(matches!(
        probe_lock(path, ProbeKind::Exclusive)?,
        Probe::Contended
    ))
}

/// Observe a pre-existing exclusive publisher. A shared guard excludes the
/// publisher while reconciling disk state but cannot interfere with other readers.
/// None means a writer is present. Missing or unsafe locks are not evidence of exit.
#[cfg(unix)]
pub fn receipt_read_guard(path: &Path) -> Result<Option<File>> {
    match probe_lock(path, ProbeKind::Reader)? {
        Probe::Missing => fail("missing receipt owner lock"),
        Probe::Acquired(guard) => Ok(Some(guard)),
        Probe::Contended => Ok(None),
    }
}

#[cfg(unix)]
enum ProbeKind {
    Exclusive,
    Reader,
}
#[cfg(unix)]
enum Probe {
    Missing,
    Acquired(File),
    Contended,
}
#[cfg(unix)]
fn probe_lock(path: &Path, kind: ProbeKind) -> Result<Probe> {
    use rustix::fs::{Mode, OFlags, open};
    let reader = matches!(kind, ProbeKind::Reader);
    let access = if reader { OFlags::RDONLY } else { OFlags::RDWR };
    let safe = |m: &fs::Metadata| {
        m.is_file()
            && (!reader || m.nlink() == 1)
            && m.uid() == rustix::process::geteuid().as_raw()
            && m.mode() & 0o077 == 0
    };
    let before = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Probe::Missing),
        Err(e) => return Err(e.into()),
        Ok(m) if safe(&m) => m,
        Ok(_) => return fail("unsafe owner lock"),
    };
    let file = File::from(open(
        path,
        access | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )?);
    let same = |m: &fs::Metadata| safe(m) && m.dev() == before.dev() && m.ino() == before.ino();
    if !same(&file.metadata()?) {
        return fail("owner lock changed on open");
    }
    let attempt = if reader {
        file.try_lock_shared()
    } else {
        file.try_lock()
    };
    let result = match attempt {
        Ok(()) => Probe::Acquired(file),
        Err(fs::TryLockError::WouldBlock) => Probe::Contended,
        Err(error) => return Err(error.into()),
    };
    if !same(&fs::symlink_metadata(path)?) {
        return fail("owner lock changed during probe");
    }
    Ok(result)
}
#[cfg(unix)]
pub fn lock(path: &Path) -> Result<File> {
    if path
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return fail("symlink lock rejected");
    }
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    let m = f.metadata()?;
    if m.uid() != rustix::process::geteuid().as_raw() || m.mode() & 0o077 != 0 {
        return fail("unsafe lock ownership or permissions");
    }
    f.try_lock()?;
    Ok(f)
}
#[cfg(unix)]
pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let tmp = path.with_extension(format!("{}.new", token()?));
    let result = (|| -> Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        {
            let mut writer = BufWriter::new(&mut f);
            serde_json::to_writer(&mut writer, value)?;
            writer.flush()?;
        }
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        File::open(
            path.parent()
                .ok_or_else(|| io::Error::other("missing parent"))?,
        )?
        .sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
#[cfg(unix)]
pub fn load<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file()
        || m.uid() != rustix::process::geteuid().as_raw()
        || m.mode() & 0o077 != 0
        || m.len() > MAX_FRAME as u64 * 32
    {
        return fail("unsafe or oversized record");
    }
    Ok(serde_json::from_reader(BufReader::new(File::open(path)?))?)
}
#[cfg(unix)]
pub fn sync_record(path: &Path) -> Result<()> {
    File::open(path)?.sync_all()?;
    File::open(path.parent().ok_or("missing parent")?)?.sync_all()?;
    Ok(())
}
pub fn send(stream: &mut TcpStream, value: &impl Serialize) -> Result<()> {
    stream.set_nodelay(true)?;
    let data = serde_json::to_vec(value)?;
    if data.len() > MAX_FRAME {
        return fail("frame too large");
    }
    stream.write_all(&(data.len() as u32).to_be_bytes())?;
    stream.write_all(&data)?;
    Ok(())
}
pub fn receive<T: DeserializeOwned>(stream: &mut TcpStream) -> Result<T> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut len = [0; 4];
    stream.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME {
        return fail("frame too large");
    }
    let mut data = vec![0; len];
    stream.read_exact(&mut data)?;
    Ok(serde_json::from_slice(&data)?)
}
/// Whether a transport failure happened before any request bytes could be sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    NotSent,
    Unknown,
}
#[derive(Debug)]
pub struct CallError {
    pub delivery: Delivery,
}
impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.delivery {
            Delivery::NotSent => "local Runtime request not sent",
            Delivery::Unknown => "local Runtime reply unavailable; outcome unknown",
        })
    }
}
impl std::error::Error for CallError {}
fn call_error(delivery: Delivery) -> Box<dyn std::error::Error + Send + Sync> {
    Box::new(CallError { delivery })
}

/// Preserve Result/Err semantics for existing callers. Never retries a frame or a write.
pub fn call(endpoint: &Endpoint, op: Op) -> Result<Reply> {
    if endpoint.version != VERSION {
        return Err(call_error(Delivery::NotSent));
    }
    let request = Request {
        version: VERSION,
        cookie: endpoint.cookie.clone(),
        op,
    };
    // Encode and bound the frame before connecting or sending its header.
    let data = serde_json::to_vec(&request).map_err(|_| call_error(Delivery::NotSent))?;
    if data.len() > MAX_FRAME {
        return Err(call_error(Delivery::NotSent));
    }
    let mut stream = TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], endpoint.port)),
        Duration::from_secs(2),
    )
    .map_err(|_| call_error(Delivery::NotSent))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|_| call_error(Delivery::NotSent))?;
    stream
        .set_nodelay(true)
        .map_err(|_| call_error(Delivery::NotSent))?;
    stream
        .write_all(&(data.len() as u32).to_be_bytes())
        .map_err(|_| call_error(Delivery::Unknown))?;
    stream
        .write_all(&data)
        .map_err(|_| call_error(Delivery::Unknown))?;
    receive(&mut stream).map_err(|_| call_error(Delivery::Unknown))
}

/// Safe recovery context only: never serialize a cookie, working directory or input bytes.
pub fn unresolved(op: &Op, delivery: Delivery) -> Reply {
    let valid = |id: &String| valid_id(id).then_some(id.clone());
    let (operation, request, reconcile, write) = match op {
        Op::Create(start) => (
            "create",
            valid(&start.request),
            valid(&start.request).map(|request| Op::CreateReceipt { request }),
            true,
        ),
        Op::InputOffered {
            session,
            generation,
            request,
            intent,
            ..
        }
        | Op::InputControlled {
            session,
            generation,
            request,
            intent,
            ..
        } => (
            "input_offered",
            valid(request),
            (valid_id(session) && valid_id(generation) && valid_id(request) && valid_id(intent))
                .then(|| Op::ReceiptOffered {
                    session: session.clone(),
                    generation: generation.clone(),
                    request: request.clone(),
                    intent: intent.clone(),
                }),
            true,
        ),
        Op::Input {
            session,
            generation,
            request,
            ..
        } => (
            "input",
            valid(request),
            (valid_id(session) && valid_id(generation) && valid_id(request)).then(|| Op::Receipt {
                session: session.clone(),
                generation: generation.clone(),
                request: request.clone(),
            }),
            true,
        ),
        Op::End {
            session,
            generation,
        } => (
            "end",
            None,
            (valid_id(session) && valid_id(generation)).then(|| Op::Read {
                session: session.clone(),
                generation: generation.clone(),
                cursor: u64::MAX,
            }),
            true,
        ),
        Op::Stop => ("stop", None, Some(Op::Ping), true),
        Op::NativeCreate(start) => (
            "native_create",
            valid(&start.start.request),
            valid(&start.start.request).map(|request| Op::NativeCreateReceipt { request }),
            true,
        ),
        Op::NativePrompt {
            session,
            generation,
            native_id,
            request,
            intent,
            ..
        }
        | Op::NativeCancel {
            session,
            generation,
            native_id,
            request,
            intent,
        } => (
            "native_input",
            valid(request),
            (valid_id(session)
                && valid_id(generation)
                && valid_id(request)
                && valid_id(intent)
                && valid_native_id(native_id))
            .then(|| Op::NativeReceipt {
                session: session.clone(),
                generation: generation.clone(),
                native_id: native_id.clone(),
                request: request.clone(),
                intent: intent.clone(),
            }),
            true,
        ),
        Op::NativeCreateReceipt { request } => {
            ("native_create_receipt", valid(request), None, false)
        }
        Op::NativeWriteOffer { .. } => ("native_write_offer", None, None, false),
        Op::NativeRead { .. } => ("native_read", None, None, false),
        Op::NativeReceipt { request, .. } => ("native_receipt", valid(request), None, false),
        Op::CliObservationConfigure {
            session,
            generation,
            request,
            ..
        } => (
            "cli_observation_configure",
            valid(request),
            valid(request).map(|request| Op::CliObservationReceipt {
                session: session.clone(),
                generation: generation.clone(),
                request,
            }),
            true,
        ),
        Op::CliObservationReceipt { request, .. } => {
            ("cli_observation_receipt", valid(request), None, false)
        }
        Op::CliObservationInfo { .. } => ("cli_observation_info", None, None, false),
        Op::CliObservationOpen { .. } => ("cli_observation_open", None, None, false),
        Op::CliObservationRead { .. } => ("cli_observation_read", None, None, false),
        Op::CliObservationClose { .. } => ("cli_observation_close", None, None, false),
        Op::CliObservationWithdraw { .. } => ("cli_observation_withdraw", None, None, true),
        Op::CreateReceipt { request } => (
            "create_receipt",
            valid(request),
            valid(request).map(|request| Op::CreateReceipt { request }),
            false,
        ),
        Op::Receipt { request, .. } => ("receipt", valid(request), None, false),
        Op::ReceiptOffered { request, .. } => ("receipt_offered", valid(request), None, false),
        Op::WriteOffer { .. } => ("write_offer", None, None, false),
        Op::Read { .. } => ("read", None, None, false),
        Op::History { .. } => ("history", None, None, false),
        Op::TerminalInfo { .. } => ("terminal_info", None, None, false),
        Op::ControllerStatus { .. } => ("controller_status", None, None, false),
        Op::AcquireController { .. } => ("acquire_controller", None, None, true),
        Op::RenewController { .. } => ("renew_controller", None, None, true),
        Op::ReleaseController { .. } => ("release_controller", None, None, true),
        Op::ResizeTerminal { .. } => ("resize_terminal", None, None, true),
        Op::Ping => ("ping", None, None, false),
    };
    let state = match (delivery, write) {
        (Delivery::NotSent, _) => "not_sent",
        (_, true) => "unknown",
        _ => "unavailable",
    };
    Reply {
        ok: false,
        value: serde_json::json!({"state":state,"operation":operation,"request":request,"reconcile":reconcile,
        "message":"No write is retried automatically. Preserve the original identity and query reconcile; unknown does not mean rejected."}),
    }
}
/// Convert a classified transport failure at an application boundary, not inside call().
pub fn transport_failure(
    op: &Op,
    error: &(dyn std::error::Error + Send + Sync + 'static),
) -> Reply {
    unresolved(
        op,
        error
            .downcast_ref::<CallError>()
            .map_or(Delivery::Unknown, |e| e.delivery),
    )
}
pub fn authorize(request: &Request, endpoint: &Endpoint) -> Result<()> {
    if request.cookie != endpoint.cookie {
        return fail("access denied");
    }
    if request.version != VERSION {
        return fail("incompatible protocol; original process retained");
    }
    Ok(())
}

pub fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

impl Session {
    pub fn public(&self) -> serde_json::Value {
        serde_json::json!({"id":self.id,"generation":self.generation,"host_pid":self.host_pid,"shell_pid":self.shell_pid,"protocol":self.endpoint.version})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_output_omits_optional_live_capacity() {
        let legacy = serde_json::json!({"start":0,"next":0,"gap":false,"bytes":[],"exited":false});
        let output: Output = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(output.input_ready, None);
        assert_eq!(serde_json::to_value(&output).unwrap(), legacy);
        let mut live = output;
        live.input_ready = Some(false);
        let encoded = serde_json::to_value(live).unwrap();
        assert_eq!(
            serde_json::from_value::<Output>(encoded)
                .unwrap()
                .input_ready,
            Some(false)
        );
    }
    fn test_endpoint(port: u16) -> Endpoint {
        Endpoint {
            version: VERSION,
            port,
            cookie: "private-cookie".into(),
            generation: "generation".into(),
            pid: 0,
        }
    }
    fn input() -> Op {
        Op::Input {
            session: "session".into(),
            generation: "generation".into(),
            request: "1".into(),
            bytes: b"private-input".to_vec(),
        }
    }
    #[test]
    fn preflight_failures_send_no_frame() {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = test_endpoint(listener.local_addr().unwrap().port());
        let large = Op::Input {
            session: "session".into(),
            generation: "generation".into(),
            request: "1".into(),
            bytes: vec![b'X'; MAX_FRAME],
        };
        let error = call(&endpoint, large).unwrap_err();
        assert_eq!(
            error.downcast_ref::<CallError>().unwrap().delivery,
            Delivery::NotSent
        );
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(
            transport_failure(&input(), error.as_ref()).value["state"],
            "not_sent"
        );
    }
    #[test]
    fn lost_reply_is_unknown_without_replaying_or_echoing_payload() {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let endpoint = test_endpoint(listener.local_addr().unwrap().port());
        let server = listener.try_clone().unwrap();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let _: Request = receive(&mut stream).unwrap();
        });
        let op = input();
        let error = call(&endpoint, op.clone()).unwrap_err();
        thread.join().unwrap();
        assert_eq!(
            error.downcast_ref::<CallError>().unwrap().delivery,
            Delivery::Unknown
        );
        let reply = transport_failure(&op, error.as_ref());
        assert_eq!(reply.value["state"], "unknown");
        assert_eq!(reply.value["request"], "1");
        assert_eq!(
            reply.value["reconcile"],
            serde_json::json!({"Receipt":{"session":"session","generation":"generation","request":"1"}})
        );
        let encoded = serde_json::to_string(&reply).unwrap();
        assert!(
            !encoded.contains("private-cookie")
                && !encoded.contains("private-input")
                && !encoded.contains("bytes")
        );
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }
    #[test]
    fn explicit_refusal_remains_an_authoritative_reply() {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let endpoint = test_endpoint(listener.local_addr().unwrap().port());
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _: Request = receive(&mut stream).unwrap();
            send(&mut stream, &Reply::no("access denied")).unwrap();
        });
        let reply = call(&endpoint, input()).unwrap();
        thread.join().unwrap();
        assert!(!reply.ok);
        assert_eq!(reply.value, "access denied");
        let op = Op::Create(Start {
            ghostty_terminfo: None,
            request: "create-id".into(),
            cwd: "private-directory".into(),
            program: "private-program".into(),
            args: vec!["private-argument".into()],
        });
        let reply = unresolved(&op, Delivery::Unknown);
        let encoded = serde_json::to_string(&reply).unwrap();
        assert!(!encoded.contains("private-"));
        assert_eq!(
            reply.value["reconcile"],
            serde_json::json!({"CreateReceipt":{"request":"create-id"}})
        );
    }
    #[test]
    fn controlled_unknown_recovers_only_original_receipt_without_secret_or_bytes() {
        let reply = unresolved(
            &Op::InputControlled {
                session: "session".into(),
                generation: "generation".into(),
                proof: ControllerProof {
                    epoch: 7,
                    token: "private-controller-proof".into(),
                },
                request: "12".into(),
                intent: "original-intent".into(),
                bytes: b"private-input".to_vec(),
            },
            Delivery::Unknown,
        );
        let encoded = serde_json::to_string(&reply).unwrap();
        assert!(!encoded.contains("private-"));
        assert_eq!(
            reply.value["reconcile"],
            serde_json::json!({"ReceiptOffered": {
                "session":"session", "generation":"generation", "request":"12", "intent":"original-intent"
            }})
        );
        assert!(
            serde_json::from_value::<ControllerProof>(serde_json::json!({
                "epoch": 7, "token": "proof", "unrecognized": true
            }))
            .is_err()
        );
    }
}
