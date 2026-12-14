//! A catalog describes a potential takeover. The original provider must
//! still acquire and retain its own lock when load/resume actually starts.
use super::*;
use khor_sync::agents::Origin;

/// Limit the first cold-admission paths to the implementations tested with
/// two real, independent processes. An ACP implementation name by itself
/// is not evidence of exclusivity.
pub(super) async fn verified_cli(spec: &AgentSpec) -> Option<String> {
    let Some(Origin::Builtin { id }) = &spec.origin else {
        return None;
    };
    let provider = native_history_agent(spec)?;
    if crate::agent_registry::builtin(id)?.spec().as_ref() != Some(spec) {
        return None;
    }
    let program = match provider {
        "codex" => std::env::var("KHOR_CODEX")
            .ok()
            .or_else(|| crate::agent_fleet::adapter_program("codex"))?,
        "dsh" => crate::agent_fleet::program("dsh")?,
        _ => return None,
    };
    let mut command = tokio::process::Command::new(program);
    command
        .arg("--version")
        .env("PATH", Node::user_path())
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let output = tokio::time::timeout(std::time::Duration::from_secs(4), command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let version = std::str::from_utf8(&output.stdout).ok()?.trim();
    match (provider, version) {
        ("codex", "codex-cli 0.177.4") | ("dsh", "0.2.1-rc.5") => Some(version.to_owned()),
        _ => None,
    }
}

pub(super) fn profile(root: &Path, spec: &AgentSpec) -> Option<String> {
    let path = match native_history_agent(spec)? {
        "codex" => crate::adaptor::codex_home(root),
        "claude" => crate::adaptor::claude_home(root),
        "dsh" => crate::adaptor::dsh_home(root),
        _ => return None,
    };
    let canonical = path.canonicalize().unwrap_or(path);
    Some(
        blake3::hash(canonical.as_os_str().as_encoded_bytes())
            .to_hex()
            .to_string(),
    )
}

pub(super) fn provider(snapshot: &Snapshot) -> Option<&'static str> {
    match (
        native_history_agent(&snapshot.spec)?,
        snapshot.exclusive_cli.as_deref()?,
    ) {
        ("codex", "codex-cli 0.177.4") if snapshot.catalog.capabilities.load => Some("codex"),
        ("dsh", "0.2.1-rc.5") if snapshot.catalog.capabilities.resume => Some("dsh"),
        _ => None,
    }
}

pub(super) fn execution(
    root: &Path,
    provider: &str,
    row: &khor_acp::CatalogSession,
) -> RecoveryExecution {
    let occupied = match provider {
        "codex" => crate::adaptor::codex::Codex::at(crate::adaptor::codex_home(root))
            .import_writer_owned(&row.id)
            .ok(),
        "dsh" => dsh_occupied(root, row),
        _ => None,
    };
    match occupied {
        Some(true) => RecoveryExecution::Live,
        Some(false) => RecoveryExecution::Ended,
        None => RecoveryExecution::Unknown,
    }
}

fn dsh_occupied(root: &Path, row: &khor_acp::CatalogSession) -> Option<bool> {
    let file =
        crate::dsh_sessions::verified_file(&crate::adaptor::dsh_home(root), &row.id, &row.cwd)?;
    #[cfg(unix)]
    {
        let path = file.parent()?.join("session.lock");
        if !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let lease = std::fs::File::open(path).ok()?;
        match lease.try_lock_shared() {
            Ok(()) => Some(false),
            Err(std::fs::TryLockError::WouldBlock) => Some(true),
            Err(_) => None,
        }
    }
    #[cfg(windows)]
    {
        use sha2::{Digest, Sha256};
        use windows_sys::Win32::{
            Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, GetLastError},
            System::Threading::OpenSemaphoreW,
        };
        // DSH 0.2.1-rc.5 names its semaphore after the absolute, case-folded
        // lock path. Only look for an existing handle. Waiting even for zero
        // milliseconds would acquire it and could disturb an actual writer.
        let path = std::path::absolute(file.parent()?.join("session.lock")).ok()?;
        let path = path.to_str()?.replace('/', "\\");
        let path = path.strip_prefix(r"\\?\").unwrap_or(&path).to_lowercase();
        let hash = Sha256::digest(path.as_bytes());
        let name = format!(r"Local\dsh-session-lock-{hash:x}");
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: the terminated buffer remains live through OpenSemaphoreW.
        // Every non-null handle is closed exactly once and never retained.
        unsafe {
            const SYNCHRONIZE: u32 = 0x0010_0000;
            let handle = OpenSemaphoreW(SYNCHRONIZE, 0, name.as_ptr());
            if handle.is_null() {
                return (GetLastError() == ERROR_FILE_NOT_FOUND).then_some(false);
            }
            CloseHandle(handle);
        }
        Some(true)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = file;
        None
    }
}

pub(crate) fn recovery_allowed(
    root: &Path,
    identity: &crate::session_content::journal::Identity,
    record: &crate::session_content::Observation,
    fresh: bool,
) -> Result<bool, String> {
    let Some(spec) = record.import_spec.as_ref() else {
        return Ok(false);
    };
    let Some(Origin::Builtin { id }) = &spec.origin else {
        return Ok(false);
    };
    let registry = khor_sync::store::read_snapshot::<khor_sync::agents::AgentDoc>(
        &khor_sync::agents::agents_dir(root),
        0,
    )?;
    let current = registry
        .get(id)
        .or_else(|| crate::agent_registry::builtin(id)?.spec());
    if current.as_ref() != Some(spec) || read_failure(root, id, spec).is_some() {
        return Ok(false);
    }
    let Some(snapshot) = read_snapshot(root, id, spec)? else {
        return Ok(false);
    };
    let Some(provider) = provider(&snapshot) else {
        return Ok(false);
    };
    let age = crate::live::now_ms().saturating_sub(snapshot.at_ms);
    if identity.agent != provider || age < 0 || (fresh && age > FRESH_MS) {
        return Ok(false);
    }
    let Some(cwd) = record.cwd.as_deref() else {
        return Ok(false);
    };
    Ok(snapshot.catalog.sessions.iter().any(|row| {
        row.id == identity.native_id
            && row.archived != Some(true)
            && stored::same_directory(Path::new(cwd), &row.cwd)
            && row.cwd.is_dir()
            && execution(root, provider, row) == RecoveryExecution::Ended
    }))
}
