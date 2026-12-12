//! Qualified native history, shared by desktop and CLI installations. Metadata
//! only: no process, login, writer lock or execution claim is acquired here.
use khor_acp::{CatalogCapabilities, CatalogSession, SessionCatalog};
use std::path::Path;

pub(super) fn catalog(root: &Path, native: &str) -> Result<SessionCatalog, String> {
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
            return Ok(readonly(Vec::new()));
        }
        Err(error) => return Err(format!("Cannot read {}: {error}", directory.display())),
    }
    let rows = match native {
        "claude" => crate::adaptor::claude::Claude::at(home).stored_sessions(),
        "codex" => crate::adaptor::codex::Codex::at(home).stored_sessions(),
        "dsh" => crate::dsh_sessions::sessions_in(&home)?
            .into_iter()
            .map(|row| CatalogSession {
                id: row.id,
                cwd: row.cwd.into(),
                title: row.title,
                updated_at: crate::adaptor::modified_at(Path::new(&row.path)),
                archived: None,
            })
            .collect(),
        _ => unreachable!(),
    };
    Ok(readonly(rows))
}
fn readonly(sessions: Vec<CatalogSession>) -> SessionCatalog {
    SessionCatalog {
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
        // A valid uncompressed zstd frame exercises the real ruzstd reader.
        let size = text.len() as u32;
        let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0xa0];
        frame.extend(size.to_le_bytes());
        frame.extend_from_slice(&((size << 3) | 1).to_le_bytes()[..3]);
        frame.extend(text.as_bytes());
        let dsh = write(
            &format!(".dsh/sessions/private/{dsh_id}/session.v4.jsonl.zstd"),
            frame,
        );
        let node = Node::open_hosting(root.clone(), "desktop-readonly-test", true).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            for (agent, native, title, vendor) in [
                ("codex-acp", codex_id, "Codex desktop title", "codex"),
                ("claude-acp", claude_id, "Claude native title", "claude"),
                ("dsh", dsh_id, "DSH desktop title", "dsh"),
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
                let source = value
                    .agents
                    .iter()
                    .find(|source| source.agent == agent)
                    .unwrap_or_else(|| panic!("missing source {agent}"));
                assert!(source.read && !source.load && !source.resume && !source.fork);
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
                let SessionImportReply::Observed { id, .. } = node
                    .session_import_here(SessionImportAction::Observe {
                        agent: agent.into(),
                        native_id: native.into(),
                    })
                    .await
                    .unwrap()
                else {
                    panic!("observe")
                };
                assert_eq!(preview, id);
                let observation = crate::session_content::Observation::read(&root, &SessionId(id))
                    .unwrap()
                    .unwrap();
                assert_eq!(observation.reference.agent, vendor);
                assert!(!observation.adopt_on_open);
                assert!(!observation.session().can_control);
            }
        });
        for (path, original) in [codex, claude, dsh] {
            assert_eq!(
                std::fs::read(path).unwrap(),
                original,
                "source files stay unchanged"
            );
        }
        println!("desktop sources: 3 previewed and imported read-only");
    }
}
