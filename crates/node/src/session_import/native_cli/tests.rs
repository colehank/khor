use super::*;
use std::fs;

fn fixture(path: &Path, data: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

const PI: &str = r#"{"type":"session","version":3,"id":"pi-id","cwd":"/project"}
{"type":"message","id":"a","message":{"role":"user","content":[{"type":"text","text":"question"}]}}
{"type":"message","id":"b","parentId":"a","message":{"role":"assistant","content":"old answer"}}
{"type":"message","id":"c","parentId":"a","timestamp":"2026-01-01T00:00:00Z","message":{"role":"assistant","content":[{"type":"thinking","text":"private"},{"type":"text","text":"answer"}]}}
{"type":"message","id":"d","parentId":"c","message":{"role":"toolResult","content":"hidden"}}"#;

#[tokio::test]
async fn preview_is_an_exact_read_only_selection() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let path = home.join(".pi/agent/sessions/--project--/now_pi-id.jsonl");
    fixture(&path, PI);
    let (src, t) = history::scan(home, Provider::Pi, Some("pi-id"))
        .pop()
        .unwrap();
    assert_eq!(src.count, 2);
    assert_eq!(t.messages[0].1, "question");
    assert_eq!(t.messages[1].1, "answer");
    assert!(t.messages[1].2.is_some());
    let node = Node::open(home.to_owned()).unwrap();
    let key = src.selector();
    let res = node.preview_cli(Provider::Pi, &key).await.unwrap();
    assert!(matches!(res, SessionImportReply::Previewed { .. }));
    assert!(!node.live.claims(&src.terminal()));
    assert_eq!(fs::read_to_string(&path).unwrap(), PI);
    assert!(
        resolve(home, Provider::Pi, "../../anything:key")
            .await
            .is_err()
    );
    let archived = PI.replacen(r#""version":3"#, r#""version":3,"archived":true"#, 1);
    fixture(&path, &archived);
    let (mut old, _) = history::scan(home, Provider::Pi, Some("pi-id"))
        .pop()
        .unwrap();
    assert_eq!(old.archived, Some(true));
    assert!(resolve(home, Provider::Pi, &key).await.is_err());
    assert!(
        node.preview_cli(Provider::Pi, &old.selector())
            .await
            .is_ok()
    );
    old.cwd = home.to_owned();
    assert!(old.argv("pi".into()).is_err());
    fixture(&path, &format!("{PI}\n{{}}"));
    assert!(resolve(home, Provider::Pi, &key).await.is_err());
    fixture(&path, &PI.replace("pi-id", "different"));
    assert!(history::scan(home, Provider::Pi, None).is_empty());
}

#[test]
fn gemini_filters_context_and_merges_stream_revisions() {
    let temp = tempfile::tempdir().unwrap();
    let workspace = temp.path().join(".gemini/tmp/work");
    fixture(&workspace.join(".project_root"), "/project");
    let path = workspace.join("chats/session-old-abcdefab.jsonl");
    let seed = r#"{"sessionId":"abcdefab-1234-4000-8000-000000000001","kind":"main"}
{"$set":{"messages":[{"type":"user","content":[{"text":"<session_context>environment only</session_context>"}]}]}}"#;
    fixture(&path, seed);
    assert!(history::scan(temp.path(), Provider::Gemini, None).is_empty());
    let extra = r#"{"id":"u","type":"user","content":"hello"}
{"id":"a","type":"gemini","content":"par"}
{"id":"a","type":"gemini","content":"partial"}"#;
    fixture(&path, &format!("{seed}\n{extra}"));
    let (s, t) = history::scan(
        temp.path(),
        Provider::Gemini,
        Some("abcdefab-1234-4000-8000-000000000001"),
    )
    .pop()
    .unwrap();
    assert_eq!(s.count, 2);
    assert_eq!(s.title, "hello");
    assert_eq!(t.messages[1].1, "partial");
    assert_eq!(s.archived, None);
    let patch = r#"{"$set":{"archived":true}}"#;
    fixture(&path, &format!("{seed}\n{extra}\n{patch}"));
    assert_eq!(
        history::scan(temp.path(), Provider::Gemini, None)[0]
            .0
            .archived,
        Some(true)
    );
    fixture(
        &path,
        &format!("{seed}\n{extra}").replace("main", "subagent"),
    );
    assert!(history::scan(temp.path(), Provider::Gemini, None).is_empty());
}

#[test]
fn kimi_reads_only_indexed_primary_agent_and_excludes_synthetic_input() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join(".kimi-code");
    fixture(
        &home.join("session_index.jsonl"),
        r#"{"sessionId":"session_ok","workDir":"/work"}"#,
    );
    let dir = home.join("sessions/key/session_ok");
    fixture(
        &dir.join("state.json"),
        r#"{"agents":{"agentChild":{"type":"main","parentAgentId":"root"},"root":{"type":"main"}}}"#,
    );
    let wire = r#"{"type":"context.append_message","message":{"role":"user","origin":{"kind":"system"},"content":"reminder"}}
{"type":"context.append_message","message":{"role":"user","origin":{"kind":"user"},"content":"hello"}}
{"type":"context.append_loop_event","event":{"type":"content.part","part":{"type":"text","text":"one "}}}
{"type":"context.append_loop_event","event":{"type":"content.part","part":{"type":"text","text":"answer"}}}
{"type":"context.append_loop_event","event":{"type":"step.end"}}"#;
    fixture(&dir.join("agents/agentChild/wire.jsonl"), wire);
    assert!(history::scan(tmp.path(), Provider::Kimi, None).is_empty());
    fixture(&dir.join("agents/root/wire.jsonl"), wire);
    let (s, t) = history::scan(tmp.path(), Provider::Kimi, Some("session_ok"))
        .pop()
        .unwrap();
    assert_eq!(s.count, 2);
    assert_eq!(s.title, "hello");
    assert_eq!(t.messages[1].1, "one answer");
    assert_eq!(s.archived, None);
    fixture(
        &dir.join("state.json"),
        r#"{"archived":true,"agents":{"root":{"type":"main"}}}"#,
    );
    let old = history::scan(tmp.path(), Provider::Kimi, None)
        .pop()
        .unwrap()
        .0;
    assert_eq!(old.archived, Some(true));
    assert_ne!(
        s.selector(),
        old.selector(),
        "state-only archive invalidates an active selector"
    );
    fixture(
        &dir.join("state.json"),
        r#"{"archived":true,"parentSessionId":"parent","agents":{"root":{"type":"main"}}}"#,
    );
    assert!(history::scan(tmp.path(), Provider::Kimi, None).is_empty());
}

#[test]
fn antigravity_rejects_child_tasks_and_does_not_leak_prompt_metadata() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join(".gemini/antigravity-cli");
    let body = r#"{"source":"USER_EXPLICIT","type":"USER_INPUT","content":"<USER_REQUEST>hi</USER_REQUEST>settings"}
{"source":"MODEL","type":"PLANNER_RESPONSE","content":"hello"}"#;
    for id in ["main", "child", "spawn"] {
        fixture(
            &root.join(format!(
                "brain/{id}/.system_generated/logs/transcript.jsonl"
            )),
            body,
        );
    }
    let db = rusqlite::Connection::open(root.join("conversation_summaries.db")).unwrap();
    db.execute_batch(r#"create table conversation_summaries(conversation_id,title,workspace_uris,status,not_fully_idle,non_top_level,nesting_depth,parent_conversation_id,spawner_conversation_id,step_count,last_modified_time);
        insert into conversation_summaries values('main','','["file:///my%20app"]','CASCADE_RUN_STATUS_IDLE',0,0,0,null,null,2,1),
        ('child','','["file:///project"]','',0,1,0,null,null,2,1),
        ('spawn','','["file:///project"]','',0,0,0,null,'main',2,1);"#).unwrap();
    drop(db);
    let list = history::scan(temp.path(), Provider::Antigravity, None);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].0.title, "hi");
    assert_eq!(list[0].0.archived, None);
    let db = rusqlite::Connection::open(root.join("conversation_summaries.db")).unwrap();
    db.execute_batch("ALTER TABLE conversation_summaries ADD COLUMN archived INTEGER DEFAULT 1")
        .unwrap();
    drop(db);
    assert_eq!(
        history::scan(temp.path(), Provider::Antigravity, None)[0]
            .0
            .archived,
        Some(true)
    );
    assert_eq!(list[0].0.cwd, Path::new("/my app"));
    assert!(
        !list[0].0.idle,
        "without the native database there is only a preview"
    );
}

#[cfg(unix)]
#[test]
fn cannot_select_a_symlinked_transcript() {
    let home = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let from = outside.path().join("now_pi-id.jsonl");
    fixture(&from, PI);
    let project = home.path().join(".pi/agent/sessions/--project--");
    fs::create_dir_all(&project).unwrap();
    std::os::unix::fs::symlink(from, project.join("now_pi-id.jsonl")).unwrap();
    assert!(history::scan(home.path(), Provider::Pi, None).is_empty());
}

#[test]
fn vendor_layouts_bind_only_public_messages_and_exact_resume_targets() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let layouts: &[(&str, &str)] = &[
        (
            ".copilot/session-state/test-id/events.jsonl",
            r#"{"type":"session.start","data":{"sessionId":"test-id","context":{"cwd":"/work"}}}
{"type":"user.message","data":{"content":"hello"}}
{"type":"assistant.message","data":{"content":"answer"}}"#,
        ),
        (
            ".qoder/projects/work/test-id.jsonl",
            r#"{"type":"workspace-directories","directories":["/work"]}
{"type":"user","sessionId":"test-id","message":{"role":"user","content":"hello"}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"answer"}]}}"#,
        ),
        (
            ".factory/sessions/work/test-id.jsonl",
            r#"{"type":"session_start","id":"test-id","cwd":"/work"}
{"type":"message","message":{"role":"user","content":"hello"}}
{"type":"message","message":{"role":"assistant","content":"answer"}}"#,
        ),
        (
            ".codebuddy/projects/work/test-id.jsonl",
            r#"{"type":"message","sessionId":"test-id","cwd":"/work","role":"user","content":"hello"}
{"type":"message","role":"user","providerData":{"skipRun":true},"content":"internal"}
{"type":"message","role":"assistant","content":"answer"}"#,
        ),
        (
            ".cursor/chats/bucket/test-id/meta.json",
            r#"{"cwd":"/work"}"#,
        ),
        (
            ".cursor/projects/work/agent-transcripts/test-id/test-id.jsonl",
            r#"{"role":"user","message":{"content":"<user_query>hello</user_query>"}}
{"role":"assistant","message":{"content":"answer"}}"#,
        ),
        (
            ".kiro/sessions/ws/sess_test-id/session.json",
            r#"{"workspacePaths":["/work"]}"#,
        ),
        (
            ".kiro/sessions/ws/sess_test-id/messages.jsonl",
            r#"{"payload":{"type":"user","content":"hello"}}
{"payload":{"type":"assistant","operationType":"Say","content":"answer"}}"#,
        ),
        (
            ".jcode/sessions/session_test-id.json",
            r#"{"id":"test-id","working_dir":"/work","messages":[{"role":"user","content":"hello"},{"role":"assistant","content":"answer"}]}"#,
        ),
        (
            ".local/share/devin/cli/transcripts/test-id.json",
            r#"{"session_id":"test-id","working_directory":"/work","steps":[{"source":"user","text":"hello"},{"source":"agent","message":{"content":"answer"}}]}"#,
        ),
        (
            ".grok/sessions/ws/test-id/summary.json",
            r#"{"id":"test-id","cwd":"/work"}"#,
        ),
        (
            ".grok/sessions/ws/test-id/chat_history.jsonl",
            r#"{"type":"user","content":"hello"}
{"type":"assistant","content":"answer"}"#,
        ),
        (
            ".cline/data/sessions/test-id/test-id.json",
            r#"{"session_id":"test-id","workspace_root":"/work"}"#,
        ),
        (
            ".cline/data/sessions/test-id/test-id.messages.json",
            r#"{"messages":[{"role":"user","content":"hello"},{"role":"assistant","content":"answer"}]}"#,
        ),
        (
            ".rovodev/sessions/test-id/metadata.json",
            r#"{"workspace_path":"/work"}"#,
        ),
        (
            ".rovodev/sessions/test-id/session_context.json",
            r#"{"message_history":[{"kind":"request","parts":[{"part_kind":"user-prompt","content":"hello"}]},{"kind":"response","parts":[{"part_kind":"text","content":"answer"}]}]}"#,
        ),
        (
            ".local/share/muse/sessions/2026/01/01/test-id/session.jsonl",
            r#"{"payload_type":"runtime.session.metadata","payload":{"workspace_root":"/work"}}
{"payload_type":"runtime.session","payload":{"event":{"kind":"started","prompt":"hello"}}}
{"payload_type":"runtime.session","payload":{"event":{"kind":"assistant_message_committed","text":"answer"}}}"#,
        ),
        (
            ".openclaw/agents/main/sessions/sessions.json",
            r#"{"agent:main:main":{"sessionId":"test-id"},"agent:main:subagent:1":{"sessionId":"worker"}}"#,
        ),
        (
            ".openclaw/agents/main/sessions/test-id.jsonl",
            r#"{"type":"session","id":"test-id","cwd":"/work"}
{"type":"message","message":{"role":"user","content":"hello"}}
{"type":"message","message":{"role":"assistant","content":"answer"}}"#,
        ),
        (
            ".prime/agent/sessions/ws/now_test-id.jsonl",
            r#"{"type":"session","id":"test-id","cwd":"/work"}
{"type":"message","message":{"role":"user","content":"hello"}}
{"type":"message","message":{"role":"assistant","content":"answer"}}"#,
        ),
    ];
    for (path, data) in layouts {
        fixture(&root.join(path), data);
    }
    use Provider::*;
    for p in [
        Prime, Copilot, Qoder, Droid, Codebuddy, Cursor, Kiro, Jcode, Devin, Grok, Cline, Rovo,
        Muse, OpenClaw,
    ] {
        let rows = history::scan(root, p, None);
        assert_eq!(rows.len(), 1, "{p:?}");
        let id = if p == Kiro { "sess_test-id" } else { "test-id" };
        let (mut src, t) = history::scan(root, p, Some(id)).pop().expect(p.name());
        assert_eq!(src.selector(), rows[0].0.selector());
        assert_eq!(src.cwd, Path::new("/work"));
        assert_eq!(src.count, 2);
        assert_eq!(t.messages[0].1, "hello");
        assert_eq!(t.messages[1].1, "answer");
        src.cwd = root.into();
        let argv = src.argv(p.command().into()).unwrap();
        let target = argv.last().unwrap();
        match p {
            OpenClaw => assert_eq!(target, "agent:main:main"),
            Prime => assert_eq!(Path::new(target), src.path),
            Copilot => assert_eq!(target, "--resume=test-id"),
            _ => assert_eq!(target, id),
        }
    }
}

#[test]
fn shared_databases_keep_archives_read_only_and_exclude_child_duplicate_and_incomplete_rows() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let stores: &[(&str, &str)] = &[
        (
            ".local/share/opencode/opencode.db",
            r#"CREATE TABLE session(id,directory,title,time_updated,parent_id,time_archived);
CREATE TABLE message(id,session_id,time_created,data);
CREATE TABLE part(id,session_id,message_id,time_created,data);
INSERT INTO session VALUES ('test-id','/work','',100,null,null),('child','/work','',100,'test-id',null),('old','/work','',100,null,1),('moved','/work','',100,null,null);
INSERT INTO message SELECT id,id,1,'{"role":"user"}' FROM session;
INSERT INTO part SELECT id,id,id,1,'{"type":"text","text":"hello"}' FROM session;
INSERT INTO part VALUES('reasoning','test-id','test-id',2,'{"type":"reasoning","text":"private"}');
CREATE TABLE session_v2 AS SELECT * FROM session WHERE id='moved';
CREATE TABLE session_message(id,session_id,type,data,time_created,seq);
INSERT INTO session_message VALUES('a','moved','user','{"content":[{"type":"text","text":"hello"}]}',1,1);"#,
        ),
        (
            ".hermes/state.db",
            r#"CREATE TABLE sessions(id,cwd,title,source,parent_session_id,started_at,ended_at,hidden,archived);
INSERT INTO sessions VALUES ('test-id','/work','','cli',null,1,2,0,0),('other','/work','','tool',null,1,2,0,0),('old','/work','','cli',null,1,2,0,1),('hidden','/work','','cli',null,1,2,1,1);
CREATE TABLE messages(id,session_id,role,content,timestamp);
INSERT INTO messages SELECT 1,id,'user','hello',1 FROM sessions;"#,
        ),
    ];
    for (path, sql) in stores {
        let db = root.join(path);
        fs::create_dir_all(db.parent().unwrap()).unwrap();
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }
    let path = root.join(".zcode/cli/db/db.sqlite");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::copy(root.join(stores[0].0), &path).unwrap();
    let zdb = rusqlite::Connection::open(&path).unwrap();
    zdb.execute_batch("DELETE FROM session WHERE id='moved';")
        .unwrap();
    drop(zdb);
    for p in [
        Provider::OpenCode,
        Provider::OpenCode2,
        Provider::Hermes,
        Provider::Zcode,
    ] {
        let rows = history::scan(root, p, None);
        let v2 = p == Provider::OpenCode2;
        assert_eq!(rows.len(), if v2 { 1 } else { 2 }, "{p:?}");
        if !v2 {
            let old = &rows.iter().find(|(s, _)| s.id == "old").unwrap().0;
            assert_eq!(old.archived, Some(true));
            assert_eq!(
                history::scan(root, p, Some("old"))[0].1.messages[0].1,
                "hello"
            );
        }
        let src = &rows
            .iter()
            .find(|(s, _)| s.id == if v2 { "moved" } else { "test-id" })
            .unwrap()
            .0;
        assert_eq!(src.archived, Some(false));
        assert_eq!(src.count, 1);
        assert_eq!(src.title, "hello");
        assert_eq!(src.size, 0);
        assert!(src.updated.is_some());
        assert_eq!(
            history::scan(root, p, Some(&src.id))[0].1.messages[0].1,
            "hello"
        );
    }
    fixture(&path.with_file_name("db.sqlite-wal"), "busy");
    assert!(history::scan(root, Provider::Zcode, None).is_empty());
}
