//! Discovery is only a preflight. Check the provider lock or the guarded
//! Claude writer again before publishing a writable session.
use super::*;
use khor_sync::agents::Origin;

/// Optional diagnostic banner. Never used for admission.
pub(super) async fn cli_version(spec: &AgentSpec) -> Option<String> {
    let Some(Origin::Builtin { id }) = &spec.origin else {
        return None;
    };
    let provider = native_history_agent(spec)?;
    if crate::agent_registry::builtin(id)?.spec().as_ref() != Some(spec) {
        return None;
    }
    let program = program(provider)?;
    let mut command = tokio::process::Command::new(program);
    command
        .arg("--version")
        .env("PATH", Node::user_path())
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    // Even an accidental wrapper printing an unbounded banner cannot use
    // the import process as an unbounded output sink.
    use tokio::io::AsyncReadExt;
    let mut child = command.stdout(std::process::Stdio::piped()).spawn().ok()?;
    let mut stdout = child.stdout.take()?.take(129);
    let mut bytes = Vec::new();
    tokio::time::timeout(std::time::Duration::from_secs(4), async {
        stdout.read_to_end(&mut bytes).await.ok()?;
        if bytes.len() > 128 || !child.wait().await.ok()?.success() {
            return None;
        }
        Some(())
    })
    .await
    .ok()??;
    let version = std::str::from_utf8(&bytes).ok()?.trim();
    let version = version.strip_suffix(" (Claude Code)").unwrap_or(version);
    let numeric = version.strip_prefix("codex-cli ").unwrap_or(version);
    (!numeric.is_empty()
        && numeric.len() <= 64
        && numeric
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)))
    .then(|| version.to_owned())
}

pub(crate) fn program(provider: &str) -> Option<String> {
    let key = match provider {
        "codex" => "KHOR_CODEX",
        "claude" => "KHOR_CLAUDE",
        "dsh" => return crate::agent_fleet::program("dsh"),
        _ => return None,
    };
    match std::env::var(key) {
        // Match the shim's explicit override rule. A missing override does
        // not permit accidentally selecting a different local installation.
        Ok(named) => crate::vendor_bin(&named, &crate::spawn_path(&named), None),
        Err(_) => crate::agent_fleet::adapter_program(provider),
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Installation {
    #[serde(default)]
    pub verified_adapter: bool,
    pub cli: Option<bool>,
    pub desktop: Option<bool>,
    pub authenticated: Option<bool>,
}

pub(super) async fn installation(root: &Path, spec: &AgentSpec, verified: bool) -> Installation {
    let Some(provider) = native_history_agent(spec) else {
        return Installation::default();
    };
    let program = program(provider);
    let mut facts = Installation {
        verified_adapter: verified,
        cli: Some(program.is_some()),
        desktop: desktop(root, provider),
        authenticated: None,
    };
    if !verified || !matches!(spec.origin, Some(Origin::Builtin { .. })) {
        return facts;
    }
    if provider == "dsh" && dsh_auth::missing(root) {
        facts.authenticated = Some(false);
    }
    if provider == "claude"
        && let Some(bin) = program
    {
        // Status only. Never capture the account name, organisation, key,
        // stderr or other identity details printed by the vendor.
        let mut command = tokio::process::Command::new(bin);
        command
            .args(["auth", "status"])
            .env("CLAUDE_CONFIG_DIR", crate::adaptor::claude_home(root))
            .env("PATH", Node::user_path())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x08000000);
        if let Ok(Ok(status)) =
            tokio::time::timeout(std::time::Duration::from_secs(4), command.status()).await
        {
            facts.authenticated = match status.code() {
                Some(0) => Some(true),
                Some(1) => Some(false),
                _ => None,
            };
        }
    }
    facts
}

/// A CLI or project store does not imply that a desktop application exists.
/// Report only positive installation evidence from known bundle layouts.
fn desktop(root: &Path, provider: &str) -> Option<bool> {
    let name = match provider {
        #[cfg(any(windows, target_os = "macos"))]
        "dsh" => return super::dsh_desktop::installed(root),
        "codex" => "Codex",
        "claude" => "Claude",
        _ => return None,
    };
    let home = crate::adaptor::vendor_home(root);
    let bundle = format!("{name}.app/Contents/Info.plist");
    let found = (cfg!(target_os = "macos")
        && [home.join("Applications"), PathBuf::from("/Applications")]
            .iter()
            .any(|base| base.join(&bundle).is_file()))
        || cfg!(windows)
            && home
                .join("AppData/Local/Programs")
                .join(name)
                .join(format!("{name}.exe"))
                .is_file();
    found.then_some(true)
}

pub(super) fn profile(root: &Path, spec: &AgentSpec) -> Option<String> {
    let path = match native_history_agent(spec)? {
        "codex" => crate::adaptor::codex_home(root),
        "claude" => crate::adaptor::claude_home(root),
        "dsh" => crate::adaptor::dsh_home(root),
        _ => return None,
    };
    // An uninitialized CLI can create its store during first discovery.
    // A missing directory has no profile identity to transfer.
    binding::directory_key(&path)
}

/// A verified listing can establish a native writer check even when the
/// adapter has no GUI recovery method. Never use a store-only fallback.
pub(super) fn writer_provider(snapshot: &Snapshot) -> Option<&'static str> {
    snapshot.profile.as_ref()?;
    let Some(Origin::Builtin { id }) = &snapshot.spec.origin else {
        return None;
    };
    if !snapshot.installation.verified_adapter
        || snapshot.installation.cli != Some(true)
        || crate::agent_registry::builtin(id)?.spec().as_ref() != Some(&snapshot.spec)
    {
        return None;
    }
    let caps = &snapshot.catalog.capabilities;
    match native_history_agent(&snapshot.spec)? {
        "claude" if caps.writer_guard => Some("claude"),
        "codex" => Some("codex"),
        "dsh" => Some("dsh"),
        _ => None,
    }
}

pub(super) fn provider(snapshot: &Snapshot) -> Option<&'static str> {
    // GUI admission still requires the provider-specific recovery method.
    match writer_provider(snapshot)? {
        name @ ("claude" | "codex") if snapshot.catalog.capabilities.load => Some(name),
        "dsh" if snapshot.catalog.capabilities.resume => Some("dsh"),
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
        "claude" => return claude_writer::Writers::scan(root).state(&row.id, None),
        "dsh" => dsh_occupied(root, row),
        _ => None,
    };
    match occupied {
        Some(true) => RecoveryExecution::Live,
        Some(false) => RecoveryExecution::Ended,
        None => RecoveryExecution::Unknown,
    }
}

/// A previously free lock is only a preflight observation. Verify that
/// the provider now holds it before the first writable history can publish.
pub(crate) fn verify_occupied(
    root: &Path,
    provider: &str,
    identity: &crate::session_content::journal::Identity,
    cwd: &Path,
) -> Result<(), String> {
    let row = khor_acp::CatalogSession {
        id: identity.native_id.clone(),
        cwd: cwd.to_path_buf(),
        title: None,
        updated_at: None,
        archived: None,
    };
    let occupied = match provider {
        "claude" => claude_writer::Writers::scan(root).sole_writer(&row.id),
        _ => execution(root, provider, &row) == RecoveryExecution::Live,
    };
    if provider != identity.agent || !occupied {
        return Err("The native provider did not acquire the original writer lease".into());
    }
    Ok(())
}

fn dsh_occupied(root: &Path, row: &khor_acp::CatalogSession) -> Option<bool> {
    let file =
        crate::dsh_sessions::verified_file(&crate::adaptor::dsh_home(root), &row.id, &row.cwd)?;
    dsh_lock(&file.parent()?.join("session.lock"))
}

fn dsh_lock(path: &Path) -> Option<bool> {
    #[cfg(unix)]
    {
        if !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let lease = std::fs::File::open(path).ok()?;
        match lease.khor_try_lock_shared() {
            Ok(()) => lease.khor_unlock().ok().map(|()| false),
            Err(khor_fslock::TryLockError::WouldBlock) => Some(true),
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
        let normalize = |path: &Path| {
            let path = path.to_str()?.replace('/', "\\");
            Some(path.strip_prefix(r"\\?\").unwrap_or(&path).to_lowercase())
        };
        let path = std::path::absolute(path).ok()?;
        let directory = path.parent()?;
        // Local named objects cannot certify access to shares or an
        // equivalent junction spelling used by another provider process.
        if normalize(directory)? != normalize(&directory.canonicalize().ok()?)? {
            return None;
        }
        let path = normalize(&path)?;
        if path
            .as_bytes()
            .get(1..3)
            .is_none_or(|prefix| prefix != b":\\")
        {
            return None;
        }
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
        let _ = path;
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
    let Some(Origin::Builtin { .. }) = &spec.origin else {
        return Ok(false);
    };
    let registration = binding::require_native(root, record)?;
    let id = registration.as_str();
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
    if provider == "dsh"
        && (dsh_auth::missing(root) || registry.get("dsh").is_some_and(|current| current != *spec))
    {
        return Ok(false);
    }
    let age = crate::live::now_ms().saturating_sub(snapshot.at_ms);
    if identity.agent != provider || age < 0 || (fresh && age > FRESH_MS) {
        return Ok(false);
    }
    let Some(cwd) = record.cwd.as_deref() else {
        return Ok(false);
    };
    let original = binding::original(root, &record.id)?;
    Ok(snapshot.catalog.sessions.iter().any(|row| {
        row.id == identity.native_id
            && row.archived != Some(true)
            && Path::new(cwd).is_dir()
            && (stored::same_directory(Path::new(cwd), &row.cwd)
                || (matches!(provider, "codex" | "claude")
                    && original.as_deref().map(Path::new) == Some(row.cwd.as_path())
                    && missing_directory(&row.cwd)))
            && execution(root, provider, row) == RecoveryExecution::Ended
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_import_capabilities_and_provenance_replace_version_lists() {
        for (agent, expected) in [
            ("claude-acp", "claude"),
            ("codex-acp", "codex"),
            ("dsh", "dsh"),
        ] {
            let mut snapshot = Snapshot {
                subagents_filtered: true,
                subagents_filter_version: super::SUBAGENT_FILTER_VERSION,
                workspaces: Default::default(),
                profile: Some("profile".into()),
                installation: Installation {
                    verified_adapter: true,
                    cli: Some(true),
                    ..Default::default()
                },
                cli_version: Some("99.125.999-preview".into()),
                spec: crate::agent_registry::builtin(agent)
                    .unwrap()
                    .spec()
                    .unwrap(),
                at_ms: 0,
                external_owners: Default::default(),
                catalog: khor_acp::SessionCatalog {
                    conflicts: Default::default(),
                    sessions: vec![],
                    capabilities: khor_acp::CatalogCapabilities {
                        load: true,
                        resume: true,
                        writer_guard: true,
                        ..Default::default()
                    },
                },
            };
            assert_eq!(provider(&snapshot), Some(expected));
            snapshot.cli_version = None;
            assert_eq!(provider(&snapshot), Some(expected));
            snapshot.installation.verified_adapter = false;
            assert_eq!(provider(&snapshot), None);
            snapshot.installation.verified_adapter = true;
            snapshot.spec.origin = None;
            assert_eq!(provider(&snapshot), None);
            snapshot.spec = crate::agent_registry::builtin(agent)
                .unwrap()
                .spec()
                .unwrap();
            match expected {
                "claude" => snapshot.catalog.capabilities.writer_guard = false,
                "codex" => snapshot.catalog.capabilities.load = false,
                _ => snapshot.catalog.capabilities.resume = false,
            }
            assert_eq!(provider(&snapshot), None);
            // Listing an original with a verified writer check qualifies
            // only the terminal if the adapter lacks both GUI methods.
            let caps = &mut snapshot.catalog.capabilities;
            caps.initialized = true;
            caps.list = true;
            caps.load = false;
            caps.resume = false;
            let terminal = |s: &Snapshot| {
                native_cli::alternative::Builtin::from_snapshot(Path::new("."), s).is_some()
            };
            if expected == "claude" {
                assert!(!terminal(&snapshot));
                snapshot.catalog.capabilities.writer_guard = true;
            }
            assert_eq!(provider(&snapshot), None);
            assert!(terminal(&snapshot), "{expected}: no GUI support");
            snapshot.catalog.capabilities.initialized = false;
            assert!(!terminal(&snapshot));
            snapshot.catalog.capabilities.initialized = true;
            snapshot.catalog.capabilities.list = false;
            assert!(!terminal(&snapshot));
            snapshot.catalog.capabilities.list = true;
            snapshot.installation.verified_adapter = false;
            assert!(!terminal(&snapshot));
            snapshot.installation.verified_adapter = true;
            snapshot.installation.cli = Some(false);
            assert!(!terminal(&snapshot));
        }
    }

    #[cfg(unix)]
    #[test]
    fn session_import_dsh_requires_a_real_lock_file_on_unix() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("session.lock");
        assert_eq!(dsh_lock(&path), None);
        let owner = std::fs::File::create(&path).unwrap();
        owner.khor_try_lock().unwrap();
        assert_eq!(dsh_lock(&path), Some(true));
        owner.khor_unlock().unwrap();
        drop(owner);
        assert_eq!(dsh_lock(&path), Some(false));
    }

    #[cfg(windows)]
    #[test]
    fn session_import_dsh_windows_detects_an_owner_without_a_lock_file() {
        use sha2::{Digest, Sha256};
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::CreateSemaphoreW};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap().join("session.lock");
        let spelling = path
            .to_str()
            .unwrap()
            .trim_start_matches(r"\\?\")
            .to_lowercase();
        let digest = Sha256::digest(spelling.as_bytes());
        let name: Vec<u16> = format!(r"Local\dsh-session-lock-{digest:x}")
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: the name is allocated and terminated. The test closes
        // its one handle before verifying provider release.
        let owner = unsafe { CreateSemaphoreW(std::ptr::null(), 0, 1, name.as_ptr()) };
        assert!(!owner.is_null());
        assert!(
            !path.exists(),
            "DSH on Windows names a semaphore, not a file"
        );
        let occupied = dsh_lock(&path);
        unsafe {
            CloseHandle(owner);
        }
        assert_eq!(occupied, Some(true));
        assert_eq!(dsh_lock(&path), Some(false));
        assert!(!path.exists());
    }

    #[test]
    fn session_import_codex_cold_owner_requires_provider_and_both_lock_observations() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let id = "12345678-1234-7234-8234-123456789abc";
        let base = root.join(".codex/thread-writer-locks");
        std::fs::create_dir_all(&base).unwrap();
        let row = khor_acp::CatalogSession {
            id: id.into(),
            cwd: root.to_owned(),
            title: None,
            updated_at: None,
            archived: None,
        };
        let key = crate::session_content::journal::Identity {
            home: khor_core::DeviceId([7; 32]),
            agent: "codex".into(),
            native_id: id.into(),
        };
        let check = || execution(root, "codex", &row);
        assert_eq!(check(), RecoveryExecution::Unknown);
        let coordinator = std::fs::File::create(base.join(".coordination.lock")).unwrap();
        coordinator.khor_try_lock().unwrap();
        assert_eq!(check(), RecoveryExecution::Unknown);
        coordinator.khor_unlock().unwrap();
        drop(coordinator);
        assert_eq!(check(), RecoveryExecution::Ended);
        assert!(verify_occupied(root, "codex", &key, root).is_err());
        let held = std::fs::File::create(base.join(format!("{id}.lock"))).unwrap();
        held.khor_try_lock().unwrap();
        assert_eq!(check(), RecoveryExecution::Live);
        verify_occupied(root, "codex", &key, root).unwrap();
        held.khor_unlock().unwrap();
        drop(held);
        assert_eq!(check(), RecoveryExecution::Ended);
        assert!(verify_occupied(root, "dsh", &key, root).is_err());
    }
}
