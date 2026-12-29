//! Audited boundary for a locally installed, declarative helper.
//!
//! Helpers are ordinary subprocesses selected by a package-local `helper.json`.
//! This module never loads a dynamic library and never resolves a package from
//! the network. A helper receives one JSON request on stdin and must return one
//! JSON response on stdout. The runner clears the environment, confines the
//! working directory to the package directory, checks the declared permission
//! set, and enforces bounded lifetime and output. Memory is sampled while the
//! process runs on platforms that expose process RSS through the standard OS
//! interfaces.

use crate::{
    PLUGIN_API_VERSION,
    catalog::{self, PackageManifest},
    sandbox::{self, SandboxAvailability, SandboxError, SandboxRequirement},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

/// Version of the line-delimited helper protocol.
pub const HELPER_PROTOCOL_VERSION: u16 = 1;
/// Manifest stored next to `manifest.json` inside an installed package.
pub(crate) const MANIFEST: &str = "helper.json";
/// Marker written by local administration to revoke a helper immediately.
pub(crate) const REVOKED: &str = "helper.revoked";
/// Per-install token persisted in the package directory. The catalog combines
/// it with the package id to create an external revocation marker, so an
/// uninstall can stop a running helper even after its package directory is
/// removed. A fresh install receives a new token and is not blocked by an old
/// marker.
pub(crate) const REVOCATION_TOKEN: &str = ".helper-revocation-token";
const MAX_REQUEST_BYTES: usize = 256 * 1024;
const MAX_ARGUMENTS: usize = 64;
const MAX_ARGUMENT_BYTES: usize = 16 * 1024;
const MAX_PERMISSION_BYTES: usize = 128;

/// Declarative permissions are an authorization input, never an OS sandbox.
/// A helper must request every permission it intends to use and the caller must
/// explicitly include each requested value in [`HelperPolicy::allowed_permissions`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelperManifest {
    pub package_id: String,
    pub package_version: String,
    pub api_version: u16,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub permissions: BTreeSet<String>,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
    pub max_memory_bytes: u64,
}

impl HelperManifest {
    /// Parse only helper metadata. Package identity is checked by
    /// [`Self::validate_for`] before a helper can run.
    pub fn from_json(bytes: &[u8]) -> Result<Self, HelperError> {
        let manifest: Self = serde_json::from_slice(bytes).map_err(|_| HelperError::Corrupt)?;
        manifest.validate_structure()?;
        Ok(manifest)
    }

    pub(crate) fn validate_structure(&self) -> Result<(), HelperError> {
        if self.api_version != PLUGIN_API_VERSION || self.api_version != HELPER_PROTOCOL_VERSION {
            return Err(HelperError::IncompatibleApi);
        }
        catalog::validate_id(&self.package_id).map_err(|_| HelperError::InvalidManifest)?;
        if parse_version(&self.package_version).is_none() {
            return Err(HelperError::InvalidManifest);
        }
        validate_program(&self.program)?;
        if self.args.len() > MAX_ARGUMENTS
            || self.args.iter().any(|arg| arg.len() > MAX_ARGUMENT_BYTES)
        {
            return Err(HelperError::InvalidManifest);
        }
        if self.permissions.iter().any(|permission| {
            permission.is_empty()
                || permission.len() > MAX_PERMISSION_BYTES
                || permission.chars().any(char::is_control)
        }) {
            return Err(HelperError::InvalidManifest);
        }
        if self.timeout_ms == 0 || self.max_output_bytes == 0 || self.max_memory_bytes == 0 {
            return Err(HelperError::InvalidManifest);
        }
        Ok(())
    }

    pub(crate) fn validate_for(&self, package: &PackageManifest) -> Result<(), HelperError> {
        self.validate_structure()?;
        if self.package_id != package.id
            || self.package_version != package.version
            || self.api_version != package.api_version
        {
            return Err(HelperError::IncompatiblePackage);
        }
        Ok(())
    }
}

/// Limits and grants imposed by the caller. Effective limits are the smaller
/// of the policy and helper declarations, so an installed package cannot widen
/// the host's budget.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HelperPolicy {
    pub allowed_permissions: BTreeSet<String>,
    pub timeout: Duration,
    pub max_output_bytes: usize,
    pub max_memory_bytes: u64,
    pub sandbox: SandboxRequirement,
}

impl Default for HelperPolicy {
    fn default() -> Self {
        Self {
            allowed_permissions: BTreeSet::new(),
            timeout: Duration::from_secs(30),
            max_output_bytes: 1024 * 1024,
            max_memory_bytes: 64 * 1024 * 1024,
            sandbox: SandboxRequirement::NotRequired,
        }
    }
}

impl HelperPolicy {
    pub fn with_permission(mut self, permission: impl Into<String>) -> Self {
        self.allowed_permissions.insert(permission.into());
        self
    }

    pub fn with_limits(
        mut self,
        timeout: Duration,
        max_output_bytes: usize,
        max_memory_bytes: u64,
    ) -> Self {
        self.timeout = timeout;
        self.max_output_bytes = max_output_bytes;
        self.max_memory_bytes = max_memory_bytes;
        self
    }

    /// Require an OS-enforced sandbox before spawning this helper.
    ///
    /// Without a usable backend, [`HelperError::SandboxUnavailable`] is
    /// returned before touching the executable.
    pub fn with_sandbox(mut self, requirement: SandboxRequirement) -> Self {
        self.sandbox = requirement;
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelperRequest {
    pub protocol_version: u16,
    pub package_id: String,
    pub request: serde_json::Value,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelperResponse {
    pub protocol_version: u16,
    pub ok: bool,
    #[serde(default)]
    pub output: Option<serde_json::Value>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HelperOutput {
    pub response: HelperResponse,
    pub stderr: Vec<u8>,
    pub exit_code: Option<i32>,
}

#[derive(Debug)]
pub enum HelperError {
    Io(io::Error),
    Corrupt,
    InvalidManifest,
    IncompatibleApi,
    IncompatiblePackage,
    PermissionDenied(String),
    SandboxUnavailable(SandboxAvailability),
    NotInstalled,
    NoHelper,
    Revoked,
    TimedOut,
    OutputLimit,
    MemoryLimit,
    NonZeroExit(Option<i32>),
    Protocol,
    RequestTooLarge,
}

impl From<io::Error> for HelperError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Runs one helper request. The runner owns no package registry state. The
/// catalog passes a per-package revocation marker, which also lets a running
/// helper be stopped without retaining a process handle in the UI layer.
pub struct HelperRunner {
    package_root: PathBuf,
    policy: HelperPolicy,
    external_marker: PathBuf,
    generation: String,
}

impl HelperRunner {
    pub(crate) fn new(
        package_root: PathBuf,
        policy: HelperPolicy,
        external_marker: PathBuf,
        generation: String,
    ) -> Self {
        Self {
            package_root,
            policy,
            external_marker,
            generation,
        }
    }

    pub(crate) fn check_generation(&self) -> Result<(), HelperError> {
        let absent = |path: &Path| {
            fs::symlink_metadata(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        };
        if !absent(&self.package_root.join(REVOKED))
            || !absent(&self.external_marker)
            || !catalog::generation(&self.package_root).is_ok_and(|token| token == self.generation)
        {
            return Err(HelperError::Revoked);
        }
        Ok(())
    }

    pub(crate) fn invoke(
        &self,
        package: &PackageManifest,
        manifest: &HelperManifest,
        request: serde_json::Value,
        admission: fs::File,
    ) -> Result<HelperOutput, HelperError> {
        manifest.validate_for(package)?;
        self.check_generation()?;
        for permission in &manifest.permissions {
            // The current sandbox profile has no optional host grants.
            if self.policy.sandbox == SandboxRequirement::Required
                || !self.policy.allowed_permissions.contains(permission)
            {
                return Err(HelperError::PermissionDenied(permission.clone()));
            }
        }
        if let Err(SandboxError::Unavailable(availability)) = sandbox::ensure(self.policy.sandbox) {
            return Err(HelperError::SandboxUnavailable(availability));
        }
        let request = HelperRequest {
            protocol_version: HELPER_PROTOCOL_VERSION,
            package_id: package.id.clone(),
            request,
        };
        let mut bytes = serde_json::to_vec(&request).map_err(|_| HelperError::Corrupt)?;
        bytes.push(b'\n');
        if bytes.len() > MAX_REQUEST_BYTES {
            return Err(HelperError::RequestTooLarge);
        }

        // Command resolves relative executables against its own working
        // directory on some targets. Resolve against the caller first.
        let program = std::env::current_dir()?
            .join(&self.package_root)
            .join(&manifest.program);
        let metadata = fs::symlink_metadata(&program).map_err(HelperError::Io)?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(HelperError::InvalidManifest);
        }
        let timeout = self
            .policy
            .timeout
            .min(Duration::from_millis(manifest.timeout_ms));
        let output_limit = self.policy.max_output_bytes.min(manifest.max_output_bytes);
        let memory_limit = self.policy.max_memory_bytes.min(manifest.max_memory_bytes);
        if timeout.is_zero() || output_limit == 0 || memory_limit == 0 {
            return Err(HelperError::InvalidManifest);
        }

        #[cfg(all(
            feature = "linux-sandbox",
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        ))]
        let (mut command, _pin) = if self.policy.sandbox == SandboxRequirement::Required {
            let pin = sandbox::linux::ProgramPin::new(&program)?;
            (pin.command(memory_limit), Some(pin))
        } else {
            (Command::new(&program), None)
        };
        #[cfg(not(all(
            feature = "linux-sandbox",
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        )))]
        let mut command = Command::new(&program);
        command
            .args(&manifest.args)
            .current_dir(&self.package_root)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(HelperError::Io)?;
        drop(admission);
        let stdout = child.stdout.take().ok_or(HelperError::Io(io::Error::other(
            "helper stdout was not piped",
        )))?;
        let stderr = child.stderr.take().ok_or(HelperError::Io(io::Error::other(
            "helper stderr was not piped",
        )))?;
        let stdout_reader = capped_reader(stdout, output_limit);
        let stderr_reader = capped_reader(stderr, output_limit);
        let stdin = child.stdin.take().ok_or(HelperError::Io(io::Error::other(
            "helper stdin was not piped",
        )))?;
        let writer = thread::spawn(move || -> io::Result<()> {
            let mut stdin = stdin;
            stdin.write_all(&bytes)?;
            stdin.flush()
        });

        let started = Instant::now();
        let status = loop {
            if self.check_generation().is_err() {
                stop_child(&mut child);
                let _ = writer.join();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(HelperError::Revoked);
            }
            if started.elapsed() >= timeout {
                stop_child(&mut child);
                let _ = writer.join();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(HelperError::TimedOut);
            }
            if let Some(memory) = process_memory_bytes(child.id())
                && memory > memory_limit
            {
                stop_child(&mut child);
                let _ = writer.join();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(HelperError::MemoryLimit);
            }
            if stdout_reader.exceeded() || stderr_reader.exceeded() {
                stop_child(&mut child);
                let _ = writer.join();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(HelperError::OutputLimit);
            }
            if let Some(status) = child.try_wait().map_err(HelperError::Io)? {
                break status;
            }
            thread::sleep(Duration::from_millis(5));
        };

        let write_result = writer
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("helper request writer panicked")));
        let stdout = stdout_reader
            .join()
            .map_err(|_| HelperError::Io(io::Error::other("helper stdout reader panicked")))?;
        let stderr = stderr_reader
            .join()
            .map_err(|_| HelperError::Io(io::Error::other("helper stderr reader panicked")))?;
        if let Err(error) = write_result
            && status.success()
        {
            return Err(HelperError::Io(error));
        }
        if stdout.exceeded
            || stderr.exceeded
            || stdout.bytes.len() + stderr.bytes.len() > output_limit
        {
            return Err(HelperError::OutputLimit);
        }
        if !status.success() {
            return Err(HelperError::NonZeroExit(status.code()));
        }
        let response: HelperResponse =
            serde_json::from_slice(stdout.bytes.as_slice()).map_err(|_| HelperError::Protocol)?;
        if response.protocol_version != HELPER_PROTOCOL_VERSION {
            return Err(HelperError::Protocol);
        }
        Ok(HelperOutput {
            response,
            stderr: stderr.bytes,
            exit_code: status.code(),
        })
    }
}

struct CappedOutput {
    bytes: Vec<u8>,
    exceeded: bool,
}

struct ReaderHandle {
    exceeded: Arc<Mutex<bool>>,
    handle: thread::JoinHandle<CappedOutput>,
}

impl ReaderHandle {
    fn exceeded(&self) -> bool {
        *self
            .exceeded
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn join(self) -> thread::Result<CappedOutput> {
        self.handle.join()
    }
}

fn capped_reader<R>(mut reader: R, limit: usize) -> ReaderHandle
where
    R: Read + Send + 'static,
{
    let exceeded = Arc::new(Mutex::new(false));
    let flag = Arc::clone(&exceeded);
    let handle = thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut buffer = [0_u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    let remaining = limit.saturating_sub(bytes.len());
                    bytes.extend_from_slice(&buffer[..read.min(remaining)]);
                    if read > remaining {
                        *flag.lock().unwrap_or_else(|poison| poison.into_inner()) = true;
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        CappedOutput {
            bytes,
            exceeded: *flag.lock().unwrap_or_else(|poison| poison.into_inner()),
        }
    });
    ReaderHandle { exceeded, handle }
}

fn stop_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn process_memory_bytes(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
        let kilobytes = line.split_whitespace().nth(1)?.parse::<u64>().ok()?;
        kilobytes.checked_mul(1024)
    }
    #[cfg(target_os = "macos")]
    {
        let output = Command::new("ps")
            .args(["-o", "rss=", "-p", &pid.to_string()])
            .output()
            .ok()?;
        let kilobytes = String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<u64>()
            .ok()?;
        kilobytes.checked_mul(1024)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

fn validate_program(program: &str) -> Result<(), HelperError> {
    // Only a package-local leaf can be checked without following intermediate
    // symlinks. Keep catalog control files and staging names out of the slot.
    if !matches!(Path::new(program).components().next(), Some(Component::Normal(name)) if name == program)
        || program.starts_with('.')
        || program.ends_with(['.', ' '])
        || program.contains([':', '\\'])
        || [
            "manifest.json",
            MANIFEST,
            REVOKED,
            "manifest.json.tmp",
            "helper.json.tmp",
        ]
        .iter()
        .any(|name| name.eq_ignore_ascii_case(program))
    {
        return Err(HelperError::InvalidManifest);
    }
    Ok(())
}

fn parse_version(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split('.').map(str::parse::<u64>);
    let result = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    if parts.next().is_some() {
        None
    } else {
        Some(result)
    }
}
