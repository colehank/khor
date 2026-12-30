//! Atlas sources with a vendor terminal resume command. Read and preview never
//! launch a program. A terminal continuation has its own provider namespace,
//! and cannot load, fork, rebind or take control of an ACP session.
use super::*;
use crate::session_content::{Observation, journal};
use std::collections::{HashMap, HashSet};
pub(super) mod alternative;
mod history;

const MISSING: &str = "Session import is unavailable: identity_conflict";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Provider {
    Pi,
    Omp,
    Gemini,
    Kimi,
    Antigravity,
    Prime,
    Copilot,
    Droid,
    Qoder,
    Codebuddy,
    Cursor,
    Kiro,
    Jcode,
    Devin,
    Grok,
    Cline,
    Rovo,
    Muse,
    OpenClaw,
    OpenCode,
    OpenCode2,
    Zcode,
    Hermes,
}
const PROVIDERS: [Provider; 23] = [
    Provider::Pi,
    Provider::Omp,
    Provider::Gemini,
    Provider::Kimi,
    Provider::Antigravity,
    Provider::Prime,
    Provider::Copilot,
    Provider::Droid,
    Provider::Qoder,
    Provider::Codebuddy,
    Provider::Cursor,
    Provider::Kiro,
    Provider::Jcode,
    Provider::Devin,
    Provider::Grok,
    Provider::Cline,
    Provider::Rovo,
    Provider::Muse,
    Provider::OpenClaw,
    Provider::OpenCode,
    Provider::OpenCode2,
    Provider::Zcode,
    Provider::Hermes,
];

impl Provider {
    fn name(self) -> &'static str {
        match self {
            Self::Pi => "pi",
            Self::Omp => "omp",
            Self::Gemini => "gemini",
            Self::Kimi => "kimi",
            Self::Antigravity => "antigravity",
            Self::Prime => "prime-agent",
            Self::Copilot => "copilot",
            Self::Droid => "droid",
            Self::Qoder => "qoder",
            Self::Codebuddy => "codebuddy",
            Self::Cursor => "cursor",
            Self::Kiro => "kiro",
            Self::Jcode => "jcode",
            Self::Devin => "devin",
            Self::Grok => "grok",
            Self::Cline => "cline",
            Self::Rovo => "rovo",
            Self::Muse => "muse",
            Self::OpenClaw => "openclaw",
            Self::OpenCode => "opencode",
            Self::OpenCode2 => "opencode2",
            Self::Zcode => "zcode",
            Self::Hermes => "hermes",
        }
    }
    fn agent(self) -> String {
        format!("native-cli:{}", self.name())
    }
    fn command(self) -> &'static str {
        match self {
            Self::Antigravity => "agy",
            Self::Qoder => "qodercli",
            Self::Cursor => "cursor-agent",
            Self::Kiro => "kiro-cli",
            Self::Rovo => "acli",
            _ => self.name(),
        }
    }
    fn program(self, home: &Path) -> Option<String> {
        // Never read a private profile and launch the user's default profile.
        if std::env::home_dir()
            .as_deref()
            .is_none_or(|p| !same_directory(p, home))
        {
            return None;
        }
        let overrides: &[&str] = match self {
            Self::Pi => &["PI_CODING_AGENT_DIR", "PI_CODING_AGENT_SESSION_DIR"],
            Self::Omp => &["OMP_CODING_AGENT_DIR", "OMP_CODING_AGENT_SESSION_DIR"],
            Self::Gemini => &["GEMINI_CLI_HOME"],
            Self::Kimi => &["KIMI_CODE_HOME", "KIMI_CODE_SESSIONS_DIR"],
            Self::Antigravity => &["ANTIGRAVITY_HOME", "ANTIGRAVITY_CLI_HOME"],
            Self::Prime => &["PRIME_HOME", "PRIME_AGENT_DIR"],
            Self::Copilot => &["COPILOT_HOME"],
            Self::Droid => &["FACTORY_HOME", "FACTORY_DIR"],
            Self::Qoder => &["QODER_CONFIG_DIR", "QODER_HOME"],
            Self::Codebuddy => &["CODEBUDDY_HOME", "CODEBUDDY_CONFIG_DIR"],
            Self::Cursor => &["CURSOR_CONFIG_DIR", "CURSOR_AGENT_HOME"],
            Self::Kiro => &["KIRO_HOME"],
            Self::Jcode => &["JCODE_HOME"],
            Self::Devin => &["XDG_DATA_HOME", "DEVIN_HOME"],
            Self::Grok => &["GROK_HOME"],
            Self::Cline => &["CLINE_DIR", "CLINE_DATA_DIR"],
            Self::Rovo => &["ROVODEV_HOME"],
            Self::Muse => &["XDG_DATA_HOME", "MUSE_HOME"],
            Self::OpenClaw => &[
                "OPENCLAW_HOME",
                "OPENCLAW_STATE_DIR",
                "OPENCLAW_CONFIG_PATH",
                "OPENCLAW_GATEWAY_URL",
            ],
            Self::OpenCode => &["XDG_DATA_HOME", "OPENCODE_DB", "OPENCODE_DATA_DIR"],
            Self::OpenCode2 => &["XDG_DATA_HOME", "OPENCODE_DB", "OPENCODE_DATA_DIR"],
            Self::Zcode => &["ZCODE_HOME", "ZCODE_STORAGE_DIR"],
            Self::Hermes => &["HERMES_HOME"],
        };
        if overrides.iter().any(|k| std::env::var_os(k).is_some()) {
            return None;
        }
        crate::find_program(self.command(), Node::user_path())
            .filter(|path| Path::new(path).is_absolute())
    }
}

pub(super) fn provider(agent: &str) -> Option<Provider> {
    let name = agent.strip_prefix("native-cli:")?;
    PROVIDERS.into_iter().find(|p| p.name() == name)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 180
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

struct Source {
    provider: Provider,
    id: String,
    cwd: PathBuf,
    path: PathBuf,
    title: String,
    idle: bool,
    archived: Option<bool>,
    size: u64,
    updated: Option<String>,
    // OpenClaw resumes a registry key, not a transcript UUID.
    session_key: Option<String>,
    count: u64,
}
impl Source {
    fn new(
        provider: Provider,
        id: String,
        cwd: PathBuf,
        path: PathBuf,
        title: String,
        idle: bool,
    ) -> Self {
        Self {
            provider,
            id,
            cwd,
            path,
            title,
            idle,
            archived: None,
            size: 0,
            updated: None,
            session_key: None,
            count: 0,
        }
    }
    fn terminal(&self) -> SessionId {
        let mut identity = blake3::Hasher::new();
        identity.update(self.provider.agent().as_bytes());
        identity.update(&[0]);
        identity.update(self.id.as_bytes());
        identity.update(&[0]);
        identity.update(self.path.as_os_str().as_encoded_bytes());
        identity.update(&[0]);
        identity.update(self.cwd.as_os_str().as_encoded_bytes());
        let key = identity.finalize();
        SessionId(format!("tui/{}", &key.to_hex()[..24]))
    }
    // A selector binds the particular store, workspace and file generation.
    // It is opaque to the client and is never interpolated into an argv.
    fn selector(&self) -> String {
        let mut h = blake3::Hasher::new();
        h.update(b"atlas-native-public-v2");
        for p in [&self.path, &self.cwd] {
            h.update(p.as_os_str().as_encoded_bytes());
            h.update(&[0]);
        }
        if let Some(key) = binding::directory_key(&self.cwd) {
            h.update(key.as_bytes());
        }
        if self.archived == Some(true) {
            h.update(b"archived");
        }
        h.update(&self.size.to_le_bytes());
        if let Some(key) = &self.session_key {
            h.update(key.as_bytes());
        }
        if let Some(mtime) = crate::adaptor::modified_at(&self.path) {
            h.update(mtime.as_bytes());
        }
        format!("{}:{}", self.id, h.finalize().to_hex())
    }
    fn argv(&self, bin: String) -> Result<Vec<String>, String> {
        if self.archived == Some(true) || !self.idle || !self.cwd.is_dir() || !valid_id(&self.id) {
            return Err(MISSING.into());
        }
        use Provider::*;
        let id = self.id.as_str();
        let mut argv = vec![bin];
        let args: &[&str] = match self.provider {
            Pi | Omp | Prime => &[
                if self.provider == Pi {
                    "--session"
                } else {
                    "--resume"
                },
                self.path
                    .to_str()
                    .filter(|_| self.path.is_absolute())
                    .ok_or(MISSING)?,
            ],
            Kimi | OpenCode => &["--session", id],
            OpenCode2 => &["--standalone", "--session", id],
            Antigravity => &["--conversation", id],
            Copilot => &[&format!("--resume={id}")],
            Cline => &["--id", id],
            Rovo => &["rovodev", "run", "--restore", id],
            Muse => &["resume", id],
            Kiro => &["chat", "--tui", "--resume-id", id],
            OpenClaw => &[
                "tui",
                "--session",
                self.session_key.as_deref().ok_or(MISSING)?,
            ],
            Gemini | Droid | Qoder | Codebuddy | Cursor | Jcode | Devin | Grok | Zcode | Hermes => {
                &["--resume", id]
            }
        };
        argv.extend(args.iter().map(|s| s.to_string()));
        Ok(argv)
    }
}

async fn resolve(
    root: &Path,
    kind: Provider,
    selector: &str,
) -> Result<(Source, history::Transcript), String> {
    let home = crate::adaptor::vendor_home(root);
    let (id, _) = selector
        .split_once(':')
        .filter(|(id, _)| valid_id(id))
        .ok_or(MISSING)?;
    let id = id.to_owned();
    let mut matches = tokio::task::spawn_blocking(move || history::scan(&home, kind, Some(&id)))
        .await
        .map_err(|e| e.to_string())?;
    if matches.len() != 1 {
        return Err(MISSING.into());
    }
    let pair = matches.pop().ok_or(MISSING)?;
    if pair.0.selector() != selector {
        return Err(MISSING.into());
    }
    Ok(pair)
}

fn registry_row(catalog: &ImportCatalog, src: &Source) -> Option<usize> {
    let alias = format!("{}-acp", src.provider.name());
    if !catalog
        .agents
        .iter()
        .any(|a| a.agent == alias && a.source.as_deref() == Some("registry"))
    {
        return None;
    }
    catalog
        .rows
        .iter()
        .position(|r| r.agent == alias && r.native_id == src.id && Path::new(&r.cwd) == src.cwd)
}

fn protected(other: &ImportRow) -> bool {
    other.existing_id.is_some()
        || other.terminal_key.is_some()
        || matches!(
            other.reason.as_deref(),
            Some("identity_conflict" | "auth_required" | "running_elsewhere")
        )
        || other.archived == Some(true)
        || other.takeover == Some(true)
        || other.execution == Some(RecoveryExecution::Live)
}

impl Node {
    pub(super) async fn atlas_catalog(&self) -> Result<ImportCatalog, String> {
        let mut catalog = self.import_catalog_here()?;
        let home = crate::adaptor::vendor_home(self.root());
        let entries = tokio::task::spawn_blocking(move || {
            let mut entries = Vec::new();
            for provider in PROVIDERS {
                let sources = history::scan(&home, provider, None);
                if sources.is_empty() {
                    continue;
                }
                let program = provider.program(&home);
                for (src, _) in sources {
                    let key = src.selector();
                    entries.push((src, key, program.is_some()));
                }
            }
            entries
        })
        .await
        .map_err(|e| e.to_string())?;
        let mut seen = HashSet::new();
        let mut ids = HashMap::new();
        for (src, _, _) in &entries {
            *ids.entry((src.provider, src.id.as_str())).or_insert(0) += 1;
        }
        let mut native = Vec::new();
        let mut switch_snapshots = HashMap::new();
        for (src, key, installed) in &entries {
            let p = src.provider;
            if ids[&(p, src.id.as_str())] != 1 {
                continue;
            }
            let agent = p.agent();
            // A functioning ACP path or existing admission wins. Leave any
            // unrelated custom registration intact, even with the same title.
            if let Some(i) = registry_row(&catalog, src) {
                alternative::merge_registry(
                    self,
                    &mut catalog.rows[i],
                    src,
                    *installed,
                    key,
                    &mut switch_snapshots,
                );
                let row = &catalog.rows[i];
                // Prefer a previewable native archive over an ACP listing
                // with no reader, but never evict an already managed session.
                let native_archive = src.archived == Some(true)
                    && row.preview != Some(true)
                    && row.existing_id.is_none();
                if protected(row) && !native_archive {
                    continue;
                }
                catalog.rows.remove(i);
            }
            let terminal = src.terminal();
            let existing = self.live.claims(&terminal).then_some(terminal.0);
            let can_resume = *installed
                && src.archived != Some(true)
                && src.idle
                && src.cwd.is_dir()
                && existing.is_none();
            if seen.insert(p) {
                catalog.agents.push(ImportAgent {
                    agent: agent.clone(),
                    at_ms: Some(catalog.at_ms),
                    status: "sessions".into(),
                    reason: None,
                    load: false,
                    resume: *installed,
                    fork: false,
                    archive: false,
                    read: true,
                    source: Some("native-cli".into()),
                    version: None,
                    cli: Some(*installed),
                    cli_version: None,
                    desktop: None,
                    history: Some(true),
                    authenticated: None,
                    create: Some(false),
                    release: None,
                });
            }
            native.push(ImportRow {
                agent,
                native_id: key.clone(),
                title: src.title.clone(),
                cwd: src.cwd.display().to_string(),
                updated_at: src
                    .updated
                    .clone()
                    .or_else(|| crate::adaptor::modified_at(&src.path)),
                intent: can_resume.then_some(ImportIntent::Import),
                reason: if existing.is_some() {
                    Some("already_managed".into())
                } else if src.archived == Some(true) {
                    Some("archived".into())
                } else if !src.idle {
                    Some("running_elsewhere".into())
                } else if !src.cwd.is_dir() {
                    Some("directory_unavailable".into())
                } else if !*installed {
                    Some("runtime_missing".into())
                } else {
                    None
                },
                existing_id: existing,
                execution: None,
                preview: Some(true),
                takeover: Some(can_resume),
                preview_on_demand: Some(true),
                legacy_readonly: None,
                archived: src.archived,
                size_bytes: (src.size > 0).then_some(src.size),
                terminal_key: None,
                switch_key: None,
                message_count: Some(src.count),
            });
        }
        catalog.rows.extend(native);
        Ok(catalog)
    }

    pub(super) async fn preview_cli(
        &self,
        p: Provider,
        key: &str,
    ) -> Result<SessionImportReply, String> {
        self.refuse_unless_hosting()?;
        let (src, transcript) = resolve(self.root(), p, key).await?;
        let record = Observation::new(
            self.device(),
            self.device(),
            ObservationNamespace::Acp,
            p.agent(),
            key.to_owned(),
            src.title,
            Some(src.cwd.display().to_string()),
            None,
        );
        let identity = journal::Identity {
            home: self.device(),
            agent: p.agent(),
            native_id: key.to_owned(),
        };
        let root = crate::observation_read::cache_root(self.root());
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let _guard = crate::observation_read::admission_lock(
                &root,
                &identity.agent,
                &identity.native_id,
            )?;
            if journal::Source::find(&root, identity.clone())?.is_some() {
                return Ok(());
            }
            let mut writer = journal::Journal::observe(&root, identity.clone(), true)?;
            for (user, text, at_ms) in transcript.messages {
                let kind = if user {
                    "user_message_chunk"
                } else {
                    "agent_message_chunk"
                };
                let update = serde_json::json!({
                    "sessionId":identity.native_id,
                    "update":{"sessionUpdate":kind,"content":{"type":"text","text":text}}
                });
                writer.replay_message(&update, at_ms)?;
            }
            writer.commit_base()?;
            writer.sync_received_prefix()
        })
        .await
        .map_err(|e| e.to_string())??;
        self.observation_reply(record, false)
    }

    pub(super) async fn resume_cli(
        &self,
        p: Provider,
        key: &str,
        request: &Path,
        fingerprint: &[u8],
        previous: bool,
    ) -> Result<SessionImportReply, String> {
        let (id, _) = key
            .split_once(':')
            .filter(|(id, _)| valid_id(id))
            .ok_or(MISSING)?;
        let alias = format!("{}-acp", p.name());
        let _guard = crate::observation_read::admission_lock(self.root(), &alias, id)?;
        let (src, _) = resolve(self.root(), p, key).await?;
        let terminal = src.terminal();
        let reply = SessionImportReply::Imported {
            home: self.device_str().into(),
            id: terminal.0.clone(),
            intent: ImportIntent::Import,
        };
        if self.live.claims(&terminal) {
            return if self.live.hosted_ids().contains(&terminal) {
                Ok(reply)
            } else {
                Err("Session import is unavailable: already_managed".into())
            };
        }
        if previous {
            return Err("Previous terminal launch is uncertain. Refresh before retrying.".into());
        }
        let home = crate::adaptor::vendor_home(self.root());
        let bin = p
            .program(&home)
            .ok_or("Session import is unavailable: adapter_unavailable")?;
        // A registry adapter may have acquired this session since discovery.
        if self.agents()?.iter().any(|(agent, _)| agent == &alias) {
            let current = self.import_catalog_here()?;
            if registry_row(&current, &src).is_some_and(|i| protected(&current.rows[i])) {
                return Err("Session import is unavailable: already_managed".into());
            }
        }
        let argv = src.argv(bin)?;
        if occupied(&src) {
            return Err("Session import is unavailable: running_elsewhere".into());
        }
        if src.selector() != key {
            return Err(MISSING.into());
        }
        crate::live::write_whole(request, fingerprint)?;
        self.open_persistent_as(
            &terminal,
            &src.cwd,
            khor_core::kind::TUI,
            &src.title,
            &argv,
            (80, 24),
            Some(p.name()),
        )?;
        Ok(reply)
    }
}

// A vendor terminal is a new client of an existing session. Refuse an
// observed competing CLI, including a plain interactive process in this cwd.
fn occupied(src: &Source) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let command = src.provider.command();
    let candidates: Vec<_> = system
        .processes()
        .iter()
        .filter(|(_, p)| {
            let name = p.name().to_string_lossy();
            let name = name.trim_end_matches(".exe");
            name == command || matches!(name, "node" | "bun" | "deno" | "python" | "python3")
        })
        .map(|(pid, _)| *pid)
        .collect();
    if candidates.is_empty() {
        return false;
    }
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&candidates),
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_cwd(UpdateKind::Always),
    );
    candidates
        .iter()
        .filter_map(|pid| system.process(*pid))
        .any(|p| {
            let named = p.name().to_string_lossy().trim_end_matches(".exe") == command
                || p.cmd().iter().take(2).any(|arg| {
                    Path::new(arg)
                        .file_stem()
                        .is_some_and(|name| name == command)
                });
            named
                && (p.cmd().iter().any(|arg| {
                    arg == src.id.as_str()
                        || Path::new(arg) == src.path
                        || arg.to_str().is_some_and(|s| {
                            s.strip_prefix("--resume=") == Some(&src.id)
                                || Some(s) == src.session_key.as_deref()
                        })
                }) || p.cwd().is_none_or(|cwd| same_directory(cwd, &src.cwd)))
        })
}

#[cfg(all(test, unix))]
mod tests;
