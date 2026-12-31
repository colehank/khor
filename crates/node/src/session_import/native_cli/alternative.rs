//! Terminal recovery for a verified history, independent of GUI support. The owner supplies
//! both the identity and the command. No command or cwd crosses the UI API.
use super::*;

fn selectable(row: &ImportRow) -> bool {
    let gui = row.takeover == Some(true) && row.intent == Some(ImportIntent::Import);
    let terminal_only = row.takeover == Some(false)
        && matches!(
            row.reason.as_deref(),
            Some("restore_unsupported" | "adapter_unavailable")
        );
    (gui || terminal_only)
        && row.existing_id.is_none()
        && row.archived != Some(true)
        && row.execution == Some(RecoveryExecution::Ended)
        && valid_id(&row.native_id)
}

fn mark_existing(row: &mut ImportRow, terminal: SessionId) {
    row.existing_id = Some(terminal.0);
    row.intent = None;
    row.takeover = Some(false);
    row.terminal_key = None;
    row.reason = Some("already_managed".into());
}

/// A verified source is necessary, but a terminal may have a distinct
/// executable. In particular, a stock DSH install need not have a TUI.
pub(in crate::session_import) struct Builtin {
    pub(in crate::session_import) name: &'static str,
    profile: String,
    bin: Option<String>,
}

impl Builtin {
    pub(in crate::session_import) fn from_snapshot(
        root: &Path,
        snapshot: &Snapshot,
    ) -> Option<Self> {
        let caps = &snapshot.catalog.capabilities;
        let name = if caps.initialized && caps.list && !caps.load && !caps.resume {
            exclusive::writer_provider(snapshot)?
        } else {
            exclusive::provider(snapshot)?
        };
        let profile = snapshot.profile.clone()?;
        let (home, variable, folder) = match name {
            "claude" => (
                crate::adaptor::claude_home(root),
                "CLAUDE_CONFIG_DIR",
                ".claude",
            ),
            "codex" => (crate::adaptor::codex_home(root), "CODEX_HOME", ".codex"),
            "dsh" => (crate::adaptor::dsh_home(root), "DSH_HOME", ".dsh"),
            _ => return None,
        };
        let effective = std::env::var_os(variable)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::home_dir().map(|h| h.join(folder)));
        let bin = effective
            .filter(|dir| same_directory(dir, &home))
            .and_then(|_| match name {
                "dsh" => crate::find_program("dsh-tui", Node::user_path()),
                _ => exclusive::program(name),
            })
            .filter(|p| Path::new(p).is_absolute());
        Some(Self { name, profile, bin })
    }

    fn identity(&self, id: &str) -> blake3::Hash {
        blake3::hash(format!("atlas-terminal-v1\0{}\0{}\0{id}", self.name, self.profile).as_bytes())
    }

    fn terminal(&self, id: &str) -> SessionId {
        SessionId(format!("tui/{}", &self.identity(id).to_hex()[..24]))
    }

    fn key(&self, row: &ImportRow) -> Option<String> {
        let bin = self.bin.as_ref()?;
        let workspace = binding::directory_key(Path::new(&row.cwd))?;
        Some(
            blake3::hash(
                format!("{}\0{bin}\0{workspace}", self.identity(&row.native_id)).as_bytes(),
            )
            .to_hex()
            .to_string(),
        )
    }

    pub(in crate::session_import) fn qualify(
        &self,
        node: &Node,
        row: &mut ImportRow,
        snapshot: &Snapshot,
    ) {
        let id = self.terminal(&row.native_id);
        if node.live.claims(&id) {
            mark_existing(row, id.clone());
        } else if selectable(row) {
            row.terminal_key = self.key(row);
        }
        if row.existing_id.is_some()
            && let Some(route) = self.key(row)
        {
            qualify_switch(node, row, &id, &route, snapshot);
        }
    }

    fn argv(&self, id: &str, root: &Path, cwd: &Path) -> Result<Vec<String>, String> {
        if !valid_id(id) {
            return Err(MISSING.into());
        }
        let bin = self.bin.clone().ok_or(MISSING)?;
        Ok(match self.name {
            "codex" => {
                let mut args = vec![bin, "resume".into(), id.into()];
                // The launch UUID becomes stale on /new or /resume. Ask this
                // built-in client to report its actual selection instead.
                if id.len() == 36
                    && crate::codex_terminal::metadata_title(id)
                    && crate::recognition::default_codex_title(root, cwd)
                {
                    args.extend(["-c".into(), r#"tui.terminal_title=["thread-id"]"#.into()]);
                }
                args
            }
            "claude" => vec![bin, "--resume".into(), id.into()],
            // Do not inherit a previously selected Claude or Codex kernel.
            "dsh" => vec![
                bin,
                "--backend".into(),
                "dsh".into(),
                "--resume".into(),
                id.into(),
            ],
            _ => return Err(MISSING.into()),
        })
    }
}

pub(super) fn merge_registry(
    node: &Node,
    row: &mut ImportRow,
    src: &Source,
    installed: bool,
    key: &str,
    snapshots: &mut HashMap<String, Option<Snapshot>>,
) {
    // The registry and native source share one session. A positive archive
    // signal on either route rules out both GUI and terminal continuation.
    if src.archived == Some(true) || row.archived == Some(true) {
        row.archived = Some(true);
        row.intent = None;
        row.terminal_key = None;
        row.switch_key = None;
        row.takeover = Some(false);
        row.reason = Some("archived".into());
    } else if row.archived.is_none() {
        row.archived = src.archived;
    }
    let id = src.terminal();
    if node.live.claims(&id) {
        mark_existing(row, id.clone());
    } else if installed && src.idle && src.cwd.is_dir() && selectable(row) {
        row.terminal_key = Some(key.to_owned());
    }
    if row.existing_id.is_some()
        && src.cwd.is_dir()
        && (installed || row.existing_id.as_deref() == Some(&id.0))
    {
        // At most one additional lookup per matched registry launch, even
        // when there are hundreds of managed sessions in its native store.
        let snapshot = snapshots.entry(row.agent.clone()).or_insert_with(|| {
            let spec = node.agent(&row.agent).ok().flatten()?;
            let mut snapshot = read_snapshot(node.root(), &row.agent, &spec)
                .ok()
                .flatten()?;
            snapshot.catalog.sessions = Vec::new();
            Some(snapshot)
        });
        if let Some(snapshot) = snapshot {
            qualify_switch(node, row, &id, &id.0, snapshot);
        }
    }
}

// Only a verified pair of routes can exchange a live host. An unrelated
// Khor session discovered in the same directory is never a switch target.
fn qualify_switch(
    node: &Node,
    row: &mut ImportRow,
    terminal: &SessionId,
    route: &str,
    snapshot: &Snapshot,
) {
    if row.archived == Some(true) || row.legacy_readonly == Some(true) || !valid_id(&row.native_id)
    {
        return;
    }
    let Some(existing) = row.existing_id.as_ref() else {
        return;
    };
    let spec = &snapshot.spec;
    if !(snapshot.catalog.capabilities.load || snapshot.catalog.capabilities.resume)
        || snapshot.installation.authenticated == Some(false)
        || row.reason.as_deref() == Some("identity_conflict")
    {
        return;
    }
    let native = native_history_agent(spec);
    let gui = Observation::id(
        node.device(),
        if native.is_some() {
            ObservationNamespace::Native
        } else {
            ObservationNamespace::Acp
        },
        native.unwrap_or(&row.agent),
        &row.native_id,
    );
    if existing == &gui.0 {
        if node
            .live
            .published_observation(&gui)
            .ok()
            .flatten()
            .is_none()
            || node.live.claims(terminal)
        {
            return;
        }
    } else if existing != &terminal.0 || node.live.claims(&gui) {
        return;
    }
    let Some(workspace) = binding::directory_key(Path::new(&row.cwd)) else {
        return;
    };
    if snapshot.workspaces.get(Path::new(&row.cwd)) != Some(&workspace) {
        return;
    }
    // Re-discovery can see a replacement at an identical path. A prior
    // association must still name this physical workspace and registration.
    match binding::registration(node.root(), &gui, spec) {
        Ok(None) if existing == &terminal.0 => (),
        Ok(Some(registration))
            if registration == row.agent
                && binding::check_workspace(node.root(), &gui, &workspace).is_ok()
                && matches!(binding::original(node.root(), &gui), Ok(None)) =>
        {
            ()
        }
        _ => return,
    }
    let Some(domain) = binding::fingerprint(node.root(), spec).ok() else {
        return;
    };
    let Some(stamp) = node.live.switch_stamp(&SessionId(existing.clone())) else {
        return;
    };
    let Ok(bytes) =
        serde_json::to_vec(&(stamp, route, workspace, domain, &row.agent, &row.native_id))
    else {
        return;
    };
    row.switch_key = Some(blake3::hash(&bytes).to_hex().to_string());
}

pub(in crate::session_import) fn registry_provider(
    agent: &str,
    spec: &AgentSpec,
) -> Option<Provider> {
    if !matches!(
        spec.origin,
        Some(khor_sync::agents::Origin::Registry { .. })
    ) {
        return None;
    }
    let name = agent.strip_suffix("-acp")?;
    PROVIDERS.into_iter().find(|p| p.name() == name)
}

impl Node {
    pub(in crate::session_import) async fn switch_terminal_id(
        &self,
        row: &ImportRow,
        spec: &AgentSpec,
    ) -> Result<SessionId, String> {
        if let Some(provider) = registry_provider(&row.agent, spec) {
            let home = crate::adaptor::vendor_home(self.root());
            let native = row.native_id.clone();
            let sources =
                tokio::task::spawn_blocking(move || history::scan(&home, provider, Some(&native)))
                    .await
                    .map_err(|e| e.to_string())?;
            if sources.len() != 1 || sources[0].0.cwd != Path::new(&row.cwd) {
                return Err(MISSING.into());
            }
            Ok(sources[0].0.terminal())
        } else {
            let snapshot = read_snapshot(self.root(), &row.agent, spec)?.ok_or(MISSING)?;
            Ok(Builtin::from_snapshot(self.root(), &snapshot)
                .ok_or(MISSING)?
                .terminal(&row.native_id))
        }
    }

    // Both GUI and TUI imports hold the existing canonical admission lock and
    // have already re-checked the adapter, lifecycle, and physical workspace.
    pub(in crate::session_import) async fn open_terminal_alternative(
        &self,
        row: &ImportRow,
        spec: &AgentSpec,
        key: &str,
        request: &Path,
        fingerprint: &[u8],
    ) -> Result<SessionId, String> {
        if !selectable(row) || row.terminal_key.as_deref() != Some(key) {
            return Err(MISSING.into());
        }
        let cwd = Path::new(&row.cwd);
        let (terminal, argv, name) = if let Some(p) = registry_provider(&row.agent, spec) {
            let (src, _) = resolve(self.root(), p, key).await?;
            if src.id != row.native_id || src.cwd != cwd {
                return Err(MISSING.into());
            }
            let bin = p
                .program(&crate::adaptor::vendor_home(self.root()))
                .ok_or(MISSING)?;
            if occupied(&src) || src.selector() != key {
                return Err(MISSING.into());
            }
            (src.terminal(), src.argv(bin)?, p.name())
        } else {
            let snapshot = read_snapshot(self.root(), &row.agent, spec)?.ok_or(MISSING)?;
            let vendor = Builtin::from_snapshot(self.root(), &snapshot).ok_or(MISSING)?;
            if vendor.key(row).as_deref() != Some(key) {
                return Err(MISSING.into());
            }
            let selected = snapshot
                .catalog
                .sessions
                .iter()
                .find(|s| s.id == row.native_id && s.cwd == cwd)
                .ok_or(MISSING)?;
            if exclusive::execution(self.root(), vendor.name, selected) != RecoveryExecution::Ended
            {
                return Err("Session import is unavailable: running_elsewhere".into());
            }
            (
                vendor.terminal(&row.native_id),
                vendor.argv(&row.native_id, self.root(), cwd)?,
                vendor.name,
            )
        };
        if self.live.claims(&terminal) {
            return Err("Session import is unavailable: already_managed".into());
        }
        crate::live::write_whole(request, fingerprint)?;
        self.open_persistent_as(
            &terminal,
            cwd,
            khor_core::kind::TUI,
            &row.title,
            &argv,
            (80, 24),
            Some(name),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn writable(cwd: &Path) -> ImportRow {
        serde_json::from_value(serde_json::json!({
            "agent":"codex-acp", "native_id":"id-1", "title":"Example", "cwd":cwd,
            "execution":"ended","intent":"import","takeover":true
        }))
        .unwrap()
    }

    #[test]
    fn matching_native_archive_revokes_all_control_routes() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path();
        let node = Node::open(cwd.to_owned()).unwrap();
        let mut row = writable(cwd);
        let mut src = Source::new(
            Provider::Pi,
            row.native_id.clone(),
            cwd.into(),
            cwd.join("test"),
            "example".into(),
            true,
        );
        let mut snapshots = HashMap::new();
        merge_registry(&node, &mut row, &src, true, "first", &mut snapshots);
        assert!(row.terminal_key.is_some());
        row.switch_key = Some("formerly-managed".into());
        src.archived = Some(true);
        merge_registry(&node, &mut row, &src, true, "new", &mut snapshots);
        assert_eq!(row.archived, Some(true));
        assert_eq!(row.intent, None);
        assert_eq!(row.terminal_key, None);
        assert_eq!(row.switch_key, None);
        assert!(!selectable(&row));
    }

    #[test]
    fn terminal_can_resume_when_only_gui_recovery_is_unsupported() {
        let tmp = tempfile::tempdir().unwrap();
        let row = ImportRow {
            intent: None,
            takeover: Some(false),
            reason: Some("restore_unsupported".into()),
            ..writable(tmp.path())
        };
        assert!(selectable(&row));
        for reason in [
            "auth_required",
            "stale",
            "owner_unknown",
            "identity_conflict",
            "directory_missing",
            "running_elsewhere",
        ] {
            assert!(!selectable(&ImportRow {
                reason: Some(reason.into()),
                ..row.clone()
            }));
        }
        for execution in [RecoveryExecution::Unknown, RecoveryExecution::Live] {
            assert!(!selectable(&ImportRow {
                execution: Some(execution),
                ..row.clone()
            }));
        }
        let mut candidate = row;
        let node = Node::open(tmp.path().to_owned()).unwrap();
        let src = Source::new(
            Provider::Pi,
            candidate.native_id.clone(),
            tmp.path().into(),
            tmp.path().join("test"),
            "example".into(),
            true,
        );
        merge_registry(
            &node,
            &mut candidate,
            &src,
            true,
            "verified",
            &mut HashMap::new(),
        );
        assert_eq!(candidate.terminal_key.as_deref(), Some("verified"));
        assert_ne!(candidate.intent, Some(ImportIntent::Import));
        assert_eq!(candidate.takeover, Some(false));
    }

    #[test]
    fn only_an_original_with_proven_writable_access_gets_a_choice() {
        let row = writable(Path::new("/project"));
        assert!(selectable(&row));
        for blocked in [
            ImportRow {
                archived: Some(true),
                ..row.clone()
            },
            ImportRow {
                existing_id: Some("observe/id-1".into()),
                ..row.clone()
            },
            ImportRow {
                intent: Some(ImportIntent::Fork),
                ..row.clone()
            },
            ImportRow {
                takeover: None,
                ..row.clone()
            },
            ImportRow {
                execution: Some(RecoveryExecution::Live),
                ..row.clone()
            },
            ImportRow {
                execution: Some(RecoveryExecution::Unknown),
                ..row.clone()
            },
            ImportRow {
                execution: None,
                ..row.clone()
            },
        ] {
            assert!(!selectable(&blocked));
        }
    }

    #[test]
    fn terminal_selector_binds_profile_executable_workspace_and_original() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("different");
        std::fs::create_dir(&dir).unwrap();
        let mut vendor = Builtin {
            name: "codex",
            profile: "profile-one".into(),
            bin: Some("bin".into()),
        };
        let row = writable(tmp.path());
        let key = vendor.key(&row).unwrap();
        assert_ne!(vendor.key(&writable(&dir)).unwrap(), key);
        let other = ImportRow {
            native_id: "id-2".into(),
            ..row.clone()
        };
        assert_ne!(vendor.key(&other).unwrap(), key);
        vendor.profile = "profile-two".into();
        assert_ne!(vendor.key(&row).unwrap(), key);
        vendor.profile = "profile-one".into();
        vendor.bin = Some("new-bin".into());
        assert_ne!(vendor.key(&row).unwrap(), key);
        vendor.bin = None;
        assert!(vendor.key(&row).is_none());
    }

    #[test]
    fn codex_import_tracks_selection_only_with_default_titles() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let cwd = root.join("project/src");
        let config = root.join(".codex/config.toml");
        let project = root.join("project/.codex/config.toml");
        for dir in [&cwd, config.parent().unwrap(), project.parent().unwrap()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let vendor = Builtin {
            name: "codex",
            profile: "profile".into(),
            bin: Some("codex".into()),
        };
        let id = "019fd755-e465-7aaa-8aaa-bbbbbbbbbbbb";
        let argv = || vendor.argv(id, root, &cwd).unwrap();
        let default = [
            "codex",
            "resume",
            id,
            "-c",
            r#"tui.terminal_title=["thread-id"]"#,
        ];
        assert_eq!(argv(), default);
        assert!(!config.exists());
        std::fs::write(&config, "[tui]\nstatus_line=['model']\n").unwrap();
        assert_eq!(argv(), default);
        for file in [&project, &config] {
            for text in [
                "[tui]\nterminal_title=[]\n",
                "[tui]\nterminal_title=['project']\n",
                "[tui]\nterminal_title=['thread-id']\n",
                "profile='work'\n",
                "invalid [",
            ] {
                std::fs::write(file, text).unwrap();
                assert_eq!(argv(), ["codex", "resume", id]);
                assert_eq!(std::fs::read_to_string(file).unwrap(), text);
            }
            std::fs::remove_file(file).unwrap();
        }
    }

    #[test]
    fn builtin_argv_preserves_original_id_and_never_accepts_an_option() {
        let tmp = tempfile::tempdir().unwrap();
        for (name, args) in [
            ("claude", vec!["--resume", "id-1"]),
            ("codex", vec!["resume", "id-1"]),
            ("dsh", vec!["--backend", "dsh", "--resume", "id-1"]),
        ] {
            let vendor = Builtin {
                name,
                profile: "profile".into(),
                bin: Some("vendor program".into()),
            };
            let argv = |id| vendor.argv(id, tmp.path(), tmp.path());
            assert_eq!(argv("id-1").unwrap()[1..], args);
            assert!(argv("--latest").is_err());
            assert!(argv("id 2").is_err());
        }
    }
}
