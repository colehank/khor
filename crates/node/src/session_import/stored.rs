//! Qualified native history, shared by desktop and CLI installations. Metadata
//! only: no process, login, writer lock or execution claim is acquired here.
use khor_acp::{CatalogCapabilities, CatalogSession, SessionCatalog};
use std::collections::HashSet;
use std::path::Path;

/// A missing local record says nothing about an ACP-only session. Keep
/// explicit child identities so joining an ACP list cannot reintroduce them.
#[derive(Default)]
pub(crate) struct NativeSessions {
    pub roots: Vec<CatalogSession>,
    pub subagents: HashSet<String>,
}

impl NativeSessions {
    pub(super) fn into_catalog(self) -> SessionCatalog {
        readonly(self.roots)
    }
}

pub(super) fn exclude_subagents(catalog: &mut SessionCatalog, ids: &HashSet<String>) {
    catalog.sessions.retain(|row| !ids.contains(&row.id));
    catalog.conflicts.retain(|id| !ids.contains(id));
}

/// Compatibility reads predate role filtering. Consult only this launch's
/// own native history, preserving any unknown or ACP-only identity.
pub(crate) fn subagent_ids(root: &Path, spec: &crate::AgentSpec) -> HashSet<String> {
    match super::native_history_agent(spec) {
        Some("dsh") => crate::dsh_sessions::subagent_ids(&crate::adaptor::dsh_home(root)),
        Some(native) => catalog(root, native).unwrap_or_default().subagents,
        None => Default::default(),
    }
}

pub(super) fn catalog(root: &Path, native: &str) -> Result<NativeSessions, String> {
    let home = match native {
        "claude" => crate::adaptor::claude_home(root),
        "codex" => crate::adaptor::codex_home(root),
        "dsh" => crate::adaptor::dsh_home(root),
        _ => return Err("No qualified local history reader".into()),
    };
    let directory = home.join(if native == "claude" {
        "projects"
    } else {
        "sessions"
    });
    match std::fs::read_dir(&directory) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if native != "codex" || !home.join("archived_sessions").is_dir() {
                return Ok(NativeSessions::default());
            }
        }
        Err(error) => return Err(format!("Cannot read {}: {error}", directory.display())),
    }
    let mut sessions = NativeSessions::default();
    match native {
        "claude" => return Ok(crate::adaptor::claude::Claude::at(home).stored_sessions()),
        "codex" => return Ok(crate::adaptor::codex::Codex::at(home).stored_sessions()),
        "dsh" => {
            for row in crate::dsh_sessions::sessions_in(&home)? {
                if row.is_subagent {
                    sessions.subagents.insert(row.id);
                    continue;
                }
                sessions.roots.push(CatalogSession {
                    id: row.id,
                    cwd: row.cwd.into(),
                    title: row.title,
                    updated_at: crate::adaptor::modified_at(Path::new(&row.path)),
                    archived: row.archived,
                });
            }
            sessions
                .roots
                .retain(|row| !sessions.subagents.contains(&row.id));
        }
        _ => unreachable!(),
    }
    Ok(sessions)
}

/// Atlas visibility is a property of this read, never a permanent cache
/// exclusion. Once the first message is appended the row can reappear.
#[derive(Default)]
pub(super) struct TranscriptSummary {
    pub message_count: Option<u64>,
    pub size_bytes: Option<u64>,
    pub setup_only: bool,
    pub title: Option<String>,
}

/// Unknown or partial histories stay visible. Only exclude complete,
/// positively identified setup logs. A missing count is not proof of this.
fn setup_only(path: &Path, native: &str, id: &str, size: u64) -> bool {
    use std::io::{BufReader, Read};
    const LIMIT: u64 = 64 * 1024;
    if size == 0 || size > LIMIT {
        return false;
    }
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let input = BufReader::new(file.take(LIMIT + 1));
    let mut text = String::new();
    let read = if matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("zst" | "zstd")
    ) {
        let Ok(packed) = crate::adaptor::packed_reader(input) else {
            return false;
        };
        packed.take(LIMIT + 1).read_to_string(&mut text)
    } else {
        input.take(LIMIT + 1).read_to_string(&mut text)
    };
    if read.is_err() || text.len() as u64 > LIMIT || !text.ends_with('\n') {
        return false;
    }
    let mut records = 0;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else {
            return false;
        };
        let kind = event["type"].as_str().unwrap_or_default();
        let setup = match native {
            "codex" if records == 0 => kind == "session_meta" && event["payload"]["id"] == id,
            "codex" => kind == "event_msg" && event["payload"]["type"] == "thread_settings_applied",
            "dsh" if records == 0 => {
                kind == "session" && event["id"] == id && event["version"] == 4
            }
            "dsh" => matches!(
                kind,
                "permission/preset"
                    | "sandbox/mode"
                    | "approval/policy"
                    | "agent-preset/selected"
                    | "session/end-seed"
            ),
            "claude" if event["sessionId"] == id => match kind {
                "mode" | "permission-mode" | "cost-state" | "last-prompt" | "continued-in" => true,
                "system" => event["subtype"] == "local_command",
                "attachment" => matches!(
                    event["attachment"]["type"].as_str(),
                    Some("hook_success" | "session_cron_carry")
                ),
                _ => false,
            },
            _ => false,
        };
        if !setup {
            return false;
        }
        records += 1;
    }
    records > 0 && std::fs::metadata(path).is_ok_and(|after| after.len() == size)
}

/// Cheap, local metadata for the Atlas directory. Bytes are exact from the
/// provider file. Compressed stores may omit the message count rather than
/// making discovery decompress every history eagerly.
pub(super) fn transcript_summary(
    root: &Path,
    native: &str,
    row: &CatalogSession,
    codex_path: Option<&Path>,
) -> Option<TranscriptSummary> {
    let id = row.id.as_str();
    let path = match native {
        "codex" => codex_path?.to_owned(),
        "claude" => {
            // Import catalog rows keep Claude's full UUID. The normal
            // transcript reader accepts Khor's 24-character cleaned leaf,
            // so using it here silently missed every full UUID and dropped
            // both size and message statistics. Stats are read-only and can
            // use the exact lookup to avoid prefix collisions.
            let (path, _) = crate::adaptor::claude::Claude::at(crate::adaptor::claude_home(root))
                .unique_transcript_path(&crate::live::clean_leaf(id), Some(id))
                .ok()??;
            path
        }
        "dsh" => crate::dsh_sessions::file_for_in(&crate::adaptor::dsh_home(root), id)?,
        _ => return None,
    };
    let (message_count, size_bytes) = crate::adaptor::transcript_stats(&path, native);
    let unnamed = row.title.as_deref().is_none_or(|s| s.trim().is_empty());
    let setup_only = unnamed
        && message_count.is_none()
        && size_bytes.is_some_and(|size| setup_only(&path, native, id, size));
    let title = if native == "claude" && unnamed && !setup_only {
        crate::adaptor::claude::read_transcript_title(&path, true)
    } else {
        None
    };
    Some(TranscriptSummary {
        message_count,
        size_bytes,
        setup_only,
        title,
    })
}

/// Compare the recorded directory independently of native identity. Equal
/// absolute spellings may still supply a title after the directory was removed.
pub(crate) fn same_directory(a: &Path, b: &Path) -> bool {
    a.is_absolute()
        && b.is_absolute()
        && (a == b
            || a.canonicalize()
                .is_ok_and(|a| b.canonicalize().as_ref().ok() == Some(&a)))
}

pub(super) fn fill_titles(catalog: &mut SessionCatalog, local: SessionCatalog) {
    let unique: std::collections::HashMap<_, _> = local
        .sessions
        .into_iter()
        .map(|row| (row.id.clone(), row))
        .collect();
    catalog.sessions.retain_mut(|row| {
        if local.conflicts.contains(&row.id) {
            catalog.conflicts.insert(row.id.clone());
            return false;
        }
        if let Some(original) = unique.get(&row.id) {
            if !same_directory(&original.cwd, &row.cwd) {
                catalog.conflicts.insert(row.id.clone());
                return false;
            }
            if original.archived == Some(true) || row.archived.is_none() {
                row.archived = original.archived;
            }
            if row
                .title
                .as_deref()
                .is_none_or(|title| title.trim().is_empty())
            {
                row.title.clone_from(&original.title);
            }
            if row.updated_at.is_none() {
                row.updated_at.clone_from(&original.updated_at);
            }
        }
        true
    });
}

/// Keep a provider's name unchanged. A fallback is display text only:
/// it must never participate in resolution, fuzzy matching or deduplication.
pub(super) fn display_title(title: Option<String>, updated_at: Option<&str>) -> String {
    if let Some(name) = title.filter(|t| !t.trim().is_empty()) {
        return name;
    }
    let untitled = khor_catalog::gui::import_untitled_session();
    match updated_at.and_then(|s| s.parse::<jiff::Timestamp>().ok()) {
        Some(at) => format!(
            "{untitled} · {}",
            at.to_zoned(jiff::tz::TimeZone::UTC)
                .strftime("%Y-%m-%d %H:%M UTC")
        ),
        None => untitled.to_owned(),
    }
}

fn readonly(mut sessions: Vec<CatalogSession>) -> SessionCatalog {
    // Each native row is a separate history file. Even identical directories
    // do not say which copy to read, so withhold both from resolution.
    let mut seen = std::collections::HashSet::new();
    let conflicts: std::collections::BTreeSet<_> = sessions
        .iter()
        .filter(|row| !seen.insert(row.id.clone()))
        .map(|row| row.id.clone())
        .collect();
    sessions.retain(|row| !conflicts.contains(&row.id));
    SessionCatalog {
        conflicts,
        capabilities: CatalogCapabilities {
            list: true,
            ..Default::default()
        },
        sessions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_import::{SessionImportAction, SessionImportReply};
    use crate::{Node, SessionId};
    use serde_json::json;

    #[test]
    fn atlas_setup_filter_protects_unknown_and_incomplete_histories() {
        use ruzstd::encoding::{CompressionLevel, compress_to_vec};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("test.jsonl.zst");
        let pack = |s: &str| compress_to_vec(s.as_bytes(), CompressionLevel::Fastest);
        let header = pack("{\"type\":\"session_meta\",\"payload\":{\"id\":\"t\"}}\n");
        let settings =
            pack("{\"type\":\"event_msg\",\"payload\":{\"type\":\"thread_settings_applied\"}}\n");
        let check = |bytes: &[u8], id: &str| {
            std::fs::write(&file, bytes).unwrap();
            setup_only(&file, "codex", id, bytes.len() as u64)
        };
        let setup = [header, settings].concat();
        assert!(check(&setup, "t"));
        assert!(!check(&setup, "different"));
        for tail in [
            pack("{\"type\":\"response_item\",\"payload\":{\"type\":\"function_call\"}}\n"),
            pack("{\"type\":\"future_message\"}\n"),
            pack("{\"type\":\"event_msg\""),
            pack("{\"invalid\"}\n"),
            pack(&"\n".repeat(70 * 1024)),
            vec![1, 2, 3, 4],
        ] {
            assert!(!check(&[setup.as_slice(), &tail].concat(), "t"));
        }
    }
    #[test]
    fn session_import_titles_use_the_source_timestamp_only_for_unnamed_rows() {
        let at = Some("2026-12-15T13:10:00+08:00");
        assert_eq!(display_title(Some("Project".into()), at), "Project");
        let empty = display_title(None, None);
        assert!(!empty.is_empty());
        assert_eq!(
            display_title(Some("  ".into()), at),
            format!("{empty} · 2026-12-15 05:10 UTC")
        );
        assert_eq!(display_title(None, Some("bad-time")), empty);
    }

    #[test]
    fn local_titles_do_not_change_membership_or_cross_identity_boundaries() {
        let root = tempfile::tempdir().unwrap();
        let make = |id: &str, title: Option<&str>| CatalogSession {
            id: id.to_owned(),
            cwd: root.path().to_owned(),
            title: title.map(str::to_owned),
            updated_at: None,
            archived: None,
        };
        let mut catalog = readonly(vec![
            make("same", None),
            make("conflict", None),
            make("moved", None),
            make("original", Some("Renamed")),
            make("empty", None),
        ]);
        let mut moved = make("moved", Some("Other project"));
        moved.cwd.push("other");
        let local = readonly(vec![
            make("same", Some("Local title")),
            make("conflict", Some("A")),
            make("conflict", Some("B")),
            moved,
            make("original", Some("Older")),
            make("unlisted", Some("Extra")),
        ]);
        fill_titles(&mut catalog, local);
        let titles: Vec<_> = catalog
            .sessions
            .iter()
            .map(|s| s.title.as_deref())
            .collect();
        assert_eq!(titles, [Some("Local title"), Some("Renamed"), None]);
        assert!(catalog.conflicts.contains("conflict"));
        assert!(catalog.conflicts.contains("moved"));
    }

    #[test]
    fn desktop_histories_without_cli_support_readonly_preview_and_import() {
        let root = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "session_import::stored::tests::isolated_desktop_worker",
                "--nocapture",
            ])
            .env("KHOR_DESKTOP_CATALOG_TEST", root.path())
            .env("KHOR_VENDOR_HOME", root.path())
            .env("KHOR_PATH", root.path().join("no-cli"))
            .env("HOME", root.path())
            .env("USERPROFILE", root.path())
            .env("DSH_HOME", root.path().join(".dsh"))
            .env_remove("CODEX_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("KHOR_CODEX")
            .env_remove("KHOR_CLAUDE")
            .env_remove("OPENAI_API_KEY")
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("GH_TOKEN")
            .env_remove("GITHUB_TOKEN")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout)
                .contains("desktop sources: 3 previewed and imported read-only")
        );
    }

    // A fresh process owns environment inspection/OnceLocks. Running the
    // ordinary suite never changes the parent test process's HOME or PATH.
    #[test]
    fn isolated_desktop_worker() {
        let Some(root) =
            std::env::var_os("KHOR_DESKTOP_CATALOG_TEST").map(std::path::PathBuf::from)
        else {
            return;
        };
        std::fs::create_dir_all(root.join("no-cli")).unwrap();
        let codex_id = "12345678-1234-7234-8234-123456789abc";
        let claude_id = "22345678-1234-4234-8234-123456789abc";
        let dsh_id = "session-desktop-12345678";
        let write = |relative: &str, data: Vec<u8>| {
            let path = root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &data).unwrap();
            (path, data)
        };
        let lines = |rows: &[serde_json::Value]| {
            rows.iter()
                .map(|row| row.to_string() + "\n")
                .collect::<String>()
        };
        let codex = write(&format!(".codex/sessions/2026/12/12/rollout-2026-12-12T10-00-00-{codex_id}.jsonl"), lines(&[
            json!({"type":"session_meta","payload":{"id":codex_id,"cwd":root}}),
            json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Codex desktop message"}]}}),
        ]).into_bytes());
        write(".codex/session_index.jsonl",lines(&[
            json!({"id":codex_id,"thread_name":"Old name","updated_at":"2026-12-11T00:00:00Z"}),
            json!({"id":codex_id,"thread_name":"Codex desktop title","updated_at":"2026-12-12T00:00:00Z"}),
        ]).into_bytes());
        let claude = write(&format!(".claude/projects/private/{claude_id}.jsonl"), lines(&[
            json!({"type":"user","sessionId":claude_id,"cwd":root,"message":{"role":"user","content":"Claude native message"}}),
            json!({"type":"ai-title","aiTitle":"Claude native title"}),
        ]).into_bytes());
        let text = lines(&[
            json!({"type":"session","version":4,"id":dsh_id,"createdAt":1797033600000i64,"cwd":root}),
            json!({"type":"session/title","data":{"title":"DSH desktop title","source":{"kind":"provider"}}}),
            json!({"type":"user/message","data":{"content":[{"type":"text","text":"DSH desktop message"}]}}),
        ]);
        // Valid raw zstd frames exercise the real streaming decoder.
        let pack = |text: &str| {
            let size = text.len() as u32;
            let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0xa0];
            frame.extend(size.to_le_bytes());
            frame.extend_from_slice(&((size << 3) | 1).to_le_bytes()[..3]);
            frame.extend(text.as_bytes());
            frame
        };
        let dsh = write(
            &format!(".dsh/sessions/private/{dsh_id}/session.v4.jsonl.zstd"),
            pack(&text),
        );
        let cold = "32345678-1234-7234-8234-123456789abc";
        // A user fork can also point at its origin. Only delegated threads
        // should disappear, including when the parent is no longer present.
        let header = lines(&[json!({"type":"session_meta","payload":{
            "id":cold,"cwd":root,"source":"vscode","forked_from_id":codex_id
        }})]);
        let message = lines(&[json!({
            "type":"event_msg","payload":{"type":"agent_message","message":"Cold history"}
        })]);
        let archived = write(
            &format!(".codex/sessions/2026/12/12/rollout-2026-12-12T09-00-00-{cold}.jsonl.zst"),
            [pack(&header), pack(&message)].concat(),
        );
        let codex_child = "42345678-1234-7234-8234-123456789abc";
        let codex_review = "52345678-1234-7234-8234-123456789abc";
        let delegated = "62345678-1234-7234-8234-123456789abc";
        let opening = lines(&[json!({"type":"session_meta","payload":{
            "id":delegated,"cwd":root,"source":"vscode","thread_source":"user","originator":"codex-tui"
        }})]);
        let creation = lines(&[
            json!({"type":"event_msg","payload":{"type":"item_completed","item":{
                "type":"FunctionCallOutput","namespace":"codex_tui","name":"create_thread",
                "output":format!("<codex_delegation><source_thread_id>{codex_id}</source_thread_id><input>Check</input></codex_delegation>")
            }}}),
        ]);
        write(
            &format!(
                ".codex/sessions/2026/12/12/rollout-2026-12-12T08-00-00-{delegated}.jsonl.zst"
            ),
            [pack(&opening), pack(&creation)].concat(),
        );
        for (id, role, packed) in [
            (
                codex_child,
                json!({"thread_spawn":{"parent_thread_id":codex_id}}),
                false,
            ),
            (codex_review, json!({"other":"review"}), true),
        ] {
            let meta = lines(&[json!({"type":"session_meta","payload":{
                "id":id,"cwd":root,"source":{"subagent":role}
            }})]);
            let ext = if packed { ".zst" } else { "" };
            write(
                &format!(".codex/sessions/2026/12/12/rollout-2026-12-12T08-00-00-{id}.jsonl{ext}"),
                if packed {
                    pack(&meta)
                } else {
                    meta.into_bytes()
                },
            );
        }
        let database = rusqlite::Connection::open(root.join(".codex/state_5.sqlite")).unwrap();
        database.execute_batch(
            "CREATE TABLE thread_spawn_edges(parent_thread_id TEXT, child_thread_id TEXT PRIMARY KEY, status TEXT)",
        ).unwrap();
        database
            .execute(
                "INSERT INTO thread_spawn_edges VALUES(?1, ?2, 'completed')",
                [codex_id, delegated],
            )
            .unwrap();
        let dsh_child = "session-child-12345678";
        let dsh_nested = "session-nested-12345678";
        let dsh_worker = "session-worker-12345678";
        write(
            &format!(".dsh/sessions/private/{dsh_child}/session.v4.jsonl.zstd"),
            pack(&lines(&[
                json!({"type":"session","version":4,"id":dsh_child,"cwd":root,
                "parentSession":dsh_id,"origin":"subagent"}),
            ])),
        );
        write(
            &format!(".claude/projects/private/{claude_id}/subagents/agent-worker.jsonl"),
            lines(&[json!({"type":"user","sessionId":claude_id,"agentId":"worker","isSidechain":true,"cwd":root})])
                .into_bytes(),
        );
        write(
            ".claude/projects/private/agent-legacy.jsonl",
            lines(&[json!({"type":"user","sessionId":claude_id,"agentId":"legacy","isSidechain":true,"cwd":root})]).into_bytes(),
        );
        write(
            &format!(".dsh/sessions/private/{dsh_nested}/session.v4.jsonl.zstd"),
            pack(&lines(&[
                json!({"type":"session","id":dsh_nested,"cwd":root,"delegationDepth":2}),
            ])),
        );
        write(
            &format!(".dsh/sessions/private/{dsh_worker}/session.v4.jsonl.zstd"),
            pack(&lines(&[
                json!({"type":"session","id":dsh_worker,"cwd":root}),
                json!({"type":"subagent/descriptor","seq":0,"data":{"label":"worker"}}),
            ])),
        );
        let node = Node::open_hosting(root.clone(), "desktop-readonly-test", true).unwrap();
        // A synced list written before the first local snapshot may contain
        // child IDs. The same ID on another machine belongs to that machine.
        for (home, expected) in [(node.device().0, 1), ([42; 32], 2)] {
            let mut loaded = node.agents_loaded().unwrap();
            let rows = [codex_id, codex_child].map(|id| crate::AgentSeen {
                id: id.to_owned(),
                cwd: root.display().to_string(),
                title: None,
                updated_at: None,
            });
            loaded
                .doc
                .set_seen(
                    "codex-acp",
                    &crate::AgentAnswer::Sessions {
                        home: Some(home),
                        rows: rows.into(),
                    },
                )
                .unwrap();
            loaded.store.flush(&loaded.doc).unwrap();
            drop(loaded);
            let Some(crate::AgentAnswer::Sessions { rows, .. }) =
                node.agent_seen("codex-acp").unwrap()
            else {
                panic!("missing compatibility list")
            };
            assert_eq!(rows.len(), expected);
            assert_eq!(rows[0].id, codex_id);
        }
        assert!(node.import_dsh_candidate(dsh_child).is_err());
        assert!(node.import_dsh_candidate(dsh_nested).is_err());
        assert!(node.import_dsh_candidate(dsh_worker).is_err());
        let dsh_candidates: Vec<_> = node
            .import_candidates()
            .unwrap()
            .into_iter()
            .filter_map(|candidate| {
                candidate
                    .id
                    .strip_prefix(crate::DSH_CANDIDATE)
                    .map(str::to_owned)
            })
            .collect();
        assert_eq!(dsh_candidates, [dsh_id]);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            // Exercise the same post-probe policy used by Discovery::list,
            // with the real DSH v4 reader and this worker's isolated home.
            // The actual stdio classifier's startup/auth/version boundary is
            // separately covered by acp/tests/session_catalog.rs.
            use super::super::discovery::Discovery;
            use khor_acp::session_catalog::CatalogProbe;
            let dsh_spec = crate::agent_registry::builtin("dsh")
                .unwrap()
                .spec()
                .unwrap();
            let codex_spec = crate::agent_registry::builtin("codex-acp").unwrap().spec().unwrap();
            let upstream = crate::AgentSpec::from_argv(&[
                "npx".into(), "-y".into(), "@agentclientprotocol/codex-acp@2.2.2".into(),
            ]).unwrap();
            let claude_upstream = crate::AgentSpec::from_argv(&[
                "npx".into(), "-y".into(), "@agentclientprotocol/claude-agent-acp@0.94.0".into(),
            ]).unwrap();
            for (spec, name, acp_ids, expected) in [
                (&codex_spec, "khor-codex", vec![], [codex_id, cold]),
                (&upstream, "codex-acp", vec![codex_id, codex_child, codex_review, "acp-only"], [codex_id, "acp-only"]),
                (&dsh_spec, "deepseek-harness-acp", vec![dsh_id, dsh_child, dsh_nested, dsh_worker, "session-acp-only"], [dsh_id, "session-acp-only"]),
                (&claude_upstream, "claude-agent-acp", vec![claude_id, "agent-worker", "agent-legacy", "acp-only"], [claude_id, "acp-only"]),
            ] {
                let sessions = acp_ids.into_iter().map(|id| CatalogSession {
                    id: id.into(), cwd: root.clone(), title: None, updated_at: None, archived: None,
                }).collect();
                let listed = Discovery::from_probe(&node, spec, Ok(CatalogProbe::Available {
                    catalog: readonly(sessions),
                    agent_name: Some(name.into()),
                    agent_version: Some("fixture".into()),
                })).await.unwrap();
                let ids: Vec<_> = listed.catalog.sessions.iter().map(|row| row.id.as_str()).collect();
                assert_eq!(ids, expected);
            }
            let fallback = Discovery::from_probe(
                &node,
                &dsh_spec,
                Ok(CatalogProbe::Unavailable(khor_acp::Refusal::Wont(
                    "native launcher failed before initialize".into(),
                ))),
            )
            .await
            .unwrap();
            assert!(!fallback.verified_adapter);
            assert_eq!(fallback.catalog.sessions.len(), 1);
            assert_eq!(fallback.catalog.sessions[0].id, dsh_id);
            assert_eq!(fallback.catalog.sessions[0].cwd, root);
            let capabilities = &fallback.catalog.capabilities;
            assert!(
                capabilities.list
                    && !capabilities.read
                    && !capabilities.load
                    && !capabilities.resume
                    && !capabilities.fork
                    && !capabilities.archive,
                "native fallback supplies a local catalog, never ACP execution/read capability"
            );
            for error in [
                khor_acp::Refusal::Login("explicit authentication refusal".into()),
                khor_acp::Refusal::Version("unsupported protocol version".into()),
                khor_acp::Refusal::Wont("session/list failed after initialize".into()),
                khor_acp::Refusal::Wont("transport disconnected after initialize".into()),
            ] {
                let said = match &error {
                    khor_acp::Refusal::Login(_) => "Sign in to the agent on the execution machine and refresh",
                    khor_acp::Refusal::Version(_) => "The agent requires a different ACP protocol version",
                    khor_acp::Refusal::Wont(_) => "The agent refused or disconnected during the history request",
                };
                let result = Discovery::from_probe(&node, &dsh_spec, Err(error)).await;
                assert!(
                    matches!(result,Err(message) if message==said),
                    "a protocol refusal cannot read through another source"
                );
            }
            for error in [khor_acp::Refusal::Login("authentication is not unavailable".into()),
                khor_acp::Refusal::Version("version is not unavailable".into())] {
                assert!(Discovery::from_probe(&node,&dsh_spec,Ok(CatalogProbe::Unavailable(error))).await.is_err(),
                    "even an incorrectly classified refusal must not bypass authentication/version boundaries");
            }
            let mut other_profile=dsh_spec.clone();other_profile.args.push("--different-account".into());
            assert!(Discovery::from_probe(&node,&other_profile,Ok(CatalogProbe::Unavailable(
                khor_acp::Refusal::Wont("other profile unavailable".into())
            ))).await.is_err(),"a different launch/account profile cannot use this native reader");
            let directory=root.join(".dsh/sessions");let hidden=root.join(".dsh/sessions-unavailable");
            std::fs::rename(&directory,&hidden).unwrap();
            let empty=Discovery::from_probe(&node,&dsh_spec,Ok(CatalogProbe::Unavailable(
                khor_acp::Refusal::Wont("original startup failure".into())
            ))).await;
            std::fs::rename(&hidden,&directory).unwrap();
            assert!(matches!(empty,Err(error) if error=="The agent refused or disconnected during the history request"),
                "an empty fallback cannot hide the original startup failure");
            let custom = crate::AgentSpec::from_argv(&[
                "unrelated-dsh".into(),
                "--profile".into(),
                "acp".into(),
            ])
            .unwrap();
            assert!(
                Discovery::from_probe(
                    &node,
                    &custom,
                    Ok(CatalogProbe::Unavailable(khor_acp::Refusal::Wont(
                        "custom launcher unavailable".into()
                    ),))
                )
                .await
                .is_err(),
                "a similar display/command name cannot select DSH history"
            );
            let available = Discovery::from_probe(
                &node,
                &dsh_spec,
                Ok(CatalogProbe::Available {
                    catalog: SessionCatalog {
                        conflicts: Default::default(),
                        capabilities: CatalogCapabilities {
                            list: true,
                            ..Default::default()
                        },
                        sessions: vec![],
                    },
                    agent_name: Some("DSH".into()),
                    agent_version: Some("fixture".into()),
                }),
            )
            .await
            .unwrap();
            assert!(
                available.catalog.sessions.is_empty(),
                "a successful empty ACP catalog stays authoritative"
            );


            // These files have a real identity and workspace, but no dialogue.
            let codex_stub = "72345678-1234-7234-8234-123456789abc";
            let claude_stub = "82345678-1234-4234-8234-123456789abc";
            let dsh_stub = "session-stub-12345678";
            let boot = lines(&[
                json!({"type":"session_meta","payload":{"id":codex_stub,"cwd":root}}),
                json!({"type":"event_msg","payload":{"type":"thread_settings_applied"}})
            ]);
            write(&format!(".codex/sessions/2026/12/12/rollout-2026-12-12T11-00-00-{codex_stub}.jsonl.zst"),pack(&boot));
            let (claude_stub_path, stub_bytes) = write(&format!(".claude/projects/private/{claude_stub}.jsonl"),lines(&[
                json!({"type":"mode","sessionId":claude_stub,"cwd":root}),
                json!({"type":"system","subtype":"local_command","sessionId":claude_stub,"cwd":root}),
                json!({"type":"last-prompt","sessionId":claude_stub,"lastPrompt":"not a message"})
            ]).into_bytes());
            write(&format!(".dsh/sessions/private/{dsh_stub}/session.v4.jsonl.zstd"),pack(&lines(&[
                json!({"type":"session","version":4,"id":dsh_stub,"cwd":root}),
                json!({"type":"permission/preset"}),
                json!({"type":"sandbox/mode"}),
                json!({"type":"approval/policy"})
            ])));
            for (agent, native, title, vendor, child) in [
                ("codex-acp", codex_id, "Codex desktop title", "codex", delegated),
                ("claude-acp", claude_id, "Claude native title", "claude", "agent-worker"),
                ("dsh", dsh_id, "DSH desktop title", "dsh", dsh_worker),
            ] {
                let SessionImportReply::Catalog { value } = node
                    .session_import_here(SessionImportAction::Refresh {
                        agent: agent.into(),
                    })
                    .await
                    .unwrap()
                else {
                    panic!("catalog")
                };
                assert!(value.rows.iter().all(|row| ![codex_stub, claude_stub, dsh_stub].contains(&row.native_id.as_str())), "Atlas must not offer setup-only records");
                if agent=="claude-acp" {
                    let mut with_turn=stub_bytes.clone();
                    with_turn.extend(lines(&[json!({"type":"user","sessionId":claude_stub,"message":{"content":"first real turn"}})]).as_bytes());
                    std::fs::write(&claude_stub_path,&with_turn).unwrap();
                    assert!(node.import_catalog_here().unwrap().rows.iter().any(|r| r.native_id==claude_stub), "first message must make the same cached session visible");
                    std::fs::write(&claude_stub_path,&stub_bytes).unwrap();
                }
                let source = value
                    .agents
                    .iter()
                    .find(|source| source.agent == agent)
                    .unwrap_or_else(|| panic!("missing source {agent}"));
                assert!(source.read && !source.load && !source.resume && !source.fork);
                assert!(value.rows.iter().all(|row| ![
                    codex_child, codex_review, delegated, dsh_child, dsh_nested, dsh_worker, "agent-worker", "agent-legacy"
                ].contains(&row.native_id.as_str())));
                {
                    // An old cached child must not flash back into the list
                    // before refresh or become addressable via preview.
                    let path = super::super::snapshot_path(&root, agent);
                    let mut old: serde_json::Value =
                        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                    old["catalog"]["sessions"].as_array_mut().unwrap().push(json!({
                        "sessionId":child,"cwd":root
                    }));
                    for (filtered, version) in [
                        (true, None),
                        (true, Some(1)),
                        (true, Some(3)),
                        (true, Some(4)),
                        (false, Some(super::super::SUBAGENT_FILTER_VERSION)),
                    ] {
                        old["subagents_filtered"] = json!(filtered);
                        old.as_object_mut().unwrap().remove("subagents_filter_version");
                        if let Some(version) = version {
                            old["subagents_filter_version"] = json!(version);
                        }
                        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
                        let cached = node.import_catalog_here().unwrap();
                        assert!(cached.rows.iter().any(|row| row.native_id == native));
                        assert!(cached.rows.iter().all(|row| row.native_id != child));
                        assert!(node.observation_candidate(agent, child).is_err());
                    }
                }
                let row = value
                    .rows
                    .iter()
                    .find(|row| row.agent == agent && row.native_id == native)
                    .unwrap_or_else(|| {
                        panic!("missing {agent}/{native} ({} rows)", value.rows.len())
                    });
                assert_eq!(row.title, title);
                assert_eq!(Path::new(&row.cwd), root);
                assert!(row.intent.is_none());
                let SessionImportReply::Previewed { id: preview, .. } = node
                    .session_import_here(SessionImportAction::Preview {
                        agent: agent.into(),
                        native_id: native.into(),
                    })
                    .await
                    .unwrap()
                else {
                    panic!("preview")
                };
                assert!(
                    crate::session_content::Observation::read(&root, &SessionId(preview.clone()))
                        .unwrap()
                        .is_none()
                );
                assert!(
                    node.session_import_here(SessionImportAction::Apply {
                        agent: agent.into(),
                        native_id: native.into(),
                        intent: khor_core::session_import::ImportIntent::Import,
                        token: format!("reject-control-{vendor}")
                    })
                    .await
                    .is_err()
                );
                assert!(node.session_import_here(SessionImportAction::Observe {
                    agent: agent.into(), native_id: native.into(),
                }).await.is_err(), "legacy clients cannot create a new read-only import");
                // Seed a pre-upgrade record directly to verify compatibility.
                let SessionImportReply::Observed { id, .. } = node.observe_acp_session(agent,native).await.unwrap()
                else { panic!("observe") };
                assert_eq!(preview, id);
                let observation = crate::session_content::Observation::read(&root, &SessionId(id))
                    .unwrap()
                    .unwrap();
                assert_eq!(observation.reference.agent, vendor);
                assert!(!observation.adopt_on_open);
                assert!(!observation.session().can_control);
            }

            // An archive can be discovered after an active-only snapshot.
            // It is visible to Atlas, never the compatibility picker or a
            // write route, and has its own exact read-only transcript.
            let archived_id="92345678-1234-7234-8234-123456789abc";
            let path=format!(".codex/archived_sessions/rollout-2026-12-12T09-00-00-{archived_id}.jsonl");
            let (file,bytes)=write(&path, lines(&[
                json!({"type":"session_meta","payload":{"id":archived_id,"cwd":root}}),
                json!({"type":"event_msg","payload":{"type":"user_message","message":"Archived message"}})
            ]).into_bytes());
            let SessionImportReply::Catalog { value } = node.session_import_here(SessionImportAction::Refresh {
                agent:"codex-acp".into(),
            }).await.unwrap() else {panic!("archive refresh")};
            let old=value.rows.iter().find(|r|r.native_id==archived_id).unwrap();
            assert_eq!(old.archived,Some(true));
            assert_eq!(old.size_bytes,Some(bytes.len() as u64));
            assert_eq!(old.intent,None);
            assert_eq!(old.terminal_key,None);
            assert_eq!(old.takeover,Some(false));
            assert_eq!(old.preview,Some(true));
            let SessionImportReply::Previewed{id,..}=node.preview_acp_session("codex-acp",archived_id).await.unwrap() else {panic!("archive preview")};
            assert!(crate::session_content::Observation::read(&root,&SessionId(id)).unwrap().is_none());
            assert!(node.observe_acp_session("codex-acp",archived_id).await.is_err());
            let Some(crate::AgentAnswer::Sessions{rows,..})=node.agent_seen("codex-acp").unwrap() else {panic!("seen")};
            assert!(!rows.iter().any(|r|r.id==archived_id));
            assert_eq!(std::fs::read(&file).unwrap(),bytes);

            // Reopen the same history with the old synced registration. The
            // existing observation still owns it and preview never forks it.
            node.register_agent(
                "codex-acp",
                &[
                    "npx".into(),
                    "-y".into(),
                    "@agentclientprotocol/codex-acp@2.2.2".into(),
                ],
            )
            .unwrap();
            let SessionImportReply::Catalog { value } = node
                .session_import_here(SessionImportAction::Refresh {
                    agent: "codex-acp".into(),
                })
                .await
                .unwrap()
            else {
                panic!("old Codex catalog")
            };
            let row = value
                .rows
                .iter()
                .find(|row| row.agent == "codex-acp" && row.native_id == codex_id)
                .unwrap();
            let SessionImportReply::Previewed { id, .. } = node
                .preview_acp_session("codex-acp", codex_id)
                .await
                .unwrap()
            else {
                panic!("old Codex preview")
            };
            assert_eq!(row.existing_id.as_deref(), Some(id.as_str()));
            assert!(row.intent.is_none());
            assert_eq!(row.preview_on_demand, None);

            let packed = value.rows.iter().find(|row| row.native_id == cold).unwrap();
            assert_eq!(packed.preview_on_demand, Some(true));
            assert_ne!(packed.archived,Some(true),"compressed active history stays active");
            assert!(packed.existing_id.is_none());
            let cache = root.join(".khor/cache/codex-history");
            assert!(!cache.exists(), "listing must not unpack a cold history");
            let SessionImportReply::Previewed { id, .. } =
                node.preview_acp_session("codex-acp", cold).await.unwrap()
            else {
                panic!("compressed Codex preview")
            };
            let cached = std::fs::read_dir(&cache)
                .unwrap()
                .flatten()
                .map(|entry| entry.path())
                .find(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
                .unwrap();
            assert_eq!(
                std::fs::read_to_string(cached).unwrap(),
                format!("{header}{message}")
            );
            let SessionImportReply::Observed { id: saved, .. } =
                node.observe_acp_session("codex-acp", cold).await.unwrap()
            else {
                panic!("compressed Codex observation")
            };
            assert_eq!(saved, id);
            assert_eq!(std::fs::read(&archived.0).unwrap(), archived.1);
            // A different source version must not reuse or publish a partial snapshot.
            let wrong = pack(&header.replace(cold, codex_id));
            let truncated = &archived.1[..archived.1.len() - 1];
            for broken in [wrong.as_slice(), truncated] {
                std::fs::write(&archived.0, broken).unwrap();
                assert!(node.preview_acp_session("codex-acp", cold).await.is_err());
            }
            std::fs::write(&archived.0, &archived.1).unwrap();
            assert_eq!(
                std::fs::read_dir(&cache)
                    .unwrap()
                    .flatten()
                    .filter(|e| e.path().extension().is_some_and(|ext| ext == "jsonl"))
                    .count(),
                1
            );
        });
        for (path, original) in [codex, archived, claude, dsh] {
            assert_eq!(
                std::fs::read(path).unwrap(),
                original,
                "source files stay unchanged"
            );
        }
        println!("desktop sources: 3 previewed and imported read-only");
    }
}
