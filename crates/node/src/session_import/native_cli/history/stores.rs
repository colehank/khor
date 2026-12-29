//! Known layouts only. Do not infer a workspace by decoding a lossy filename,
//! or assume a session can be resumed just because there is a transcript.
use super::*;
use Provider::*;

fn field<'a>(v: &'a Value, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|key| v[*key].as_str().filter(|s| !s.is_empty()))
}

fn subordinate(v: &Value) -> bool {
    v["isSidechain"] == true
        || v["hidden"] == true
        || field(
            v,
            &[
                "parentSessionId",
                "parent_session_id",
                "parentAgentId",
                "parent_agent_id",
                "spawnedBy",
            ],
        )
        .is_some()
        || matches!(v["kind"].as_str(), Some("subagent" | "task" | "sidechain"))
}

fn metadata(src: &mut Source, meta: &Value) -> Option<()> {
    if subordinate(meta) {
        return None;
    }
    if let Some(archived) = meta["archived"].as_bool() {
        src.archived = Some(archived);
    }
    if src.cwd.as_os_str().is_empty()
        && let Some(dir) = field(
            meta,
            &[
                "cwd",
                "working_dir",
                "working_directory",
                "workspace_root",
                "workspace_path",
                "workspacePath",
                "project_path",
                "workspace",
                "gitRoot",
            ],
        )
        .or_else(|| meta["workspacePaths"][0].as_str())
    {
        src.cwd = dir.into();
    }
    if src.title.is_empty()
        && let Some(title) = field(
            meta,
            &[
                "custom_title",
                "title",
                "generated_title",
                "aiTitle",
                "name",
            ],
        )
    {
        src.title = label(title);
    }
    Some(())
}

fn json(path: &Path) -> Option<Value> {
    serde_json::from_str(&read(path, 2 * 1024 * 1024)?).ok()
}

fn stem(path: &Path) -> Option<&str> {
    path.file_stem()?.to_str()
}

// Only an active main-session registry binding supplies a routable TUI key.
// Never send a transcript ID as a key: that would create an empty conversation.
fn claw(dir: &Path, visit: &mut impl FnMut(Source)) {
    let Some(agent) = dir
        .parent()
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
    else {
        return;
    };
    if !super::super::valid_id(agent) {
        return;
    }
    let Some(index) = json(&dir.join("sessions.json")) else {
        return;
    };
    let key = format!("agent:{agent}:main");
    let entry = &index[&key];
    if subordinate(entry) {
        return;
    }
    let Some(id) = entry["sessionId"]
        .as_str()
        .filter(|s| super::super::valid_id(s))
    else {
        return;
    };
    let path = dir.join(format!("{id}.jsonl"));
    if entry["sessionFile"]
        .as_str()
        .is_some_and(|f| Path::new(f) != path)
    {
        return;
    }
    let mut src = Source::new(
        OpenClaw,
        id.into(),
        PathBuf::new(),
        path,
        String::new(),
        true,
    );
    src.archived = entry["archived"].as_bool();
    src.session_key = Some(key);
    visit(src);
}

pub(super) fn enumerate(home: &Path, p: Provider, mut visit: impl FnMut(Source)) {
    // Each star consumes exactly one directory. No recursive walk of project
    // trees, attachments, plugins, nested agent logs, or workspace content.
    let layouts: &[(&str, &str)] = match p {
        Copilot => &[(".copilot/session-state/*", "events.jsonl")],
        Qoder => &[(".qoder/projects/*", "*.jsonl")],
        Codebuddy => &[(".codebuddy/projects/*", "*.jsonl")],
        Droid => &[
            (".factory/sessions/*", "*.jsonl"),
            (".factory/projects/*", "*.jsonl"),
        ],
        Cursor => &[
            (".cursor/projects/*/agent-transcripts", "*.jsonl"),
            (".cursor/projects/*/agent-transcripts/*", "*.jsonl"),
        ],
        Jcode => &[(".jcode/sessions", "session_*.json")],
        Devin => &[
            (".local/share/devin/cli/transcripts", "*.json"),
            (".local/share/devin/cli/agent_logs", "*.json"),
        ],
        Grok => &[(".grok/sessions/*/*", "chat_history.jsonl")],
        Cline => &[(".cline/data/sessions/*", ".messages.json")],
        Rovo => &[(".rovodev/sessions/*", "session_context.json")],
        Muse => &[
            (".local/share/muse/sessions/*/*/*/*", "session.jsonl"),
            (".local/share/muse/sessions/*", "session.jsonl"),
        ],
        Kiro => &[
            (".kiro/sessions/*/*", "messages.jsonl"),
            (".kiro/sessions/cli", "*.jsonl"),
        ],
        OpenClaw => &[(".openclaw/agents/*/sessions", "sessions.json")],
        _ => return,
    };
    // Cursor stores cwd in a separate hashed workspace bucket. A repeated
    // chat ID is ambiguous even if only one transcript survived.
    let mut cursor_meta = HashMap::new();
    let chats = home.join(".cursor/chats");
    if p == Cursor && inside(home, &chats) {
        for dir in children(&chats, true)
            .flat_map(|b| children(&b, true))
            .take(MAX_ENTRIES)
        {
            if let Some(id) = dir.file_name().and_then(|s| s.to_str()) {
                cursor_meta
                    .entry(id.to_string())
                    .and_modify(|v| *v = None)
                    .or_insert_with(|| Some(dir.join("meta.json")));
            }
        }
    }
    let mut remaining = MAX_ENTRIES;
    for &(template, pattern) in layouts {
        let mut dirs = vec![home.to_owned()];
        for part in template.split('/') {
            if part == "*" {
                dirs = dirs
                    .iter()
                    .flat_map(|dir| children(dir, true))
                    .take(MAX_ENTRIES)
                    .collect();
            } else {
                dirs = dirs
                    .into_iter()
                    .map(|d| d.join(part))
                    .filter(|d| inside(home, d))
                    .collect();
            }
        }
        for dir in dirs {
            if p == OpenClaw {
                claw(&dir, &mut visit);
                continue;
            }
            let Some(id) = dir.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let mut accept = |path: PathBuf, id: &str, sidecar: Option<PathBuf>| {
                if remaining == 0
                    || !regular(&path)
                    || (!id.is_empty() && !super::super::valid_id(id))
                {
                    return;
                }
                remaining -= 1;
                let mut src = Source::new(p, id.into(), PathBuf::new(), path, String::new(), true);
                if let Some(file) = sidecar {
                    let Some(meta) = json(&file) else { return };
                    if field(&meta, &["session_id", "sessionId"]).is_some_and(|s| s != id)
                        || metadata(&mut src, &meta).is_none()
                    {
                        return;
                    }
                }
                visit(src);
            };
            match p {
                Cline => accept(
                    dir.join(format!("{id}.messages.json")),
                    id,
                    Some(dir.join(format!("{id}.json"))),
                ),
                Rovo => accept(dir.join(pattern), id, Some(dir.join("metadata.json"))),
                Grok => accept(dir.join(pattern), id, Some(dir.join("summary.json"))),
                Kiro if pattern == "messages.jsonl" => {
                    if id.starts_with("sess_") {
                        accept(dir.join(pattern), id, Some(dir.join("session.json")))
                    }
                }
                Muse | Copilot => accept(dir.join(pattern), id, None),
                _ => {
                    for path in children(&dir, false) {
                        let Some((prefix, suffix)) = pattern.split_once('*') else {
                            continue;
                        };
                        let Some(file) = path.file_name().and_then(|s| s.to_str()) else {
                            continue;
                        };
                        if !file.starts_with(prefix)
                            || !file.ends_with(suffix)
                            || file.starts_with("agent-")
                        {
                            continue;
                        }
                        let Some(key) = stem(&path) else { continue };
                        if p == Cursor && id != "agent-transcripts" && id != key {
                            continue;
                        }
                        let sidecar = match p {
                            Cursor => match cursor_meta.get(key) {
                                Some(None) => continue,
                                Some(file) => file.clone(),
                                None => None,
                            },
                            Kiro => Some(path.with_extension("json")),
                            _ => None,
                        };
                        accept(
                            path.clone(),
                            if matches!(p, Jcode | Devin | Droid | Qoder | Codebuddy) {
                                ""
                            } else {
                                key
                            },
                            sidecar,
                        );
                    }
                }
            }
            if remaining == 0 {
                return;
            }
        }
    }
}

fn pair(t: &mut Transcript, role: &str, content: &Value, time: Option<i64>) {
    if !matches!(role, "user" | "assistant") {
        return;
    }
    let raw = text(content);
    let body = raw.trim();
    let body = body
        .strip_prefix("<user_query>")
        .and_then(|s| s.strip_suffix("</user_query>"))
        .unwrap_or(body);
    if role == "user"
        && (body.starts_with("<system-reminder>") || body.starts_with("<environment_details>"))
    {
        return;
    }
    t.push(role == "user", body, time);
}

fn document(data: &str, src: &mut Source, t: &mut Transcript) -> Option<()> {
    let v: Value = serde_json::from_str(data).ok()?;
    metadata(src, &v)?;
    if src.id.is_empty() {
        src.id = field(&v, &["session_id", "sessionId", "id"])?.into();
    }
    if field(&v, &["session_id", "sessionId"]).is_some_and(|s| s != src.id) {
        return None;
    }
    let list = v["messages"]
        .as_array()
        .or_else(|| v["steps"].as_array())
        .or_else(|| v["message_history"].as_array())
        .or_else(|| v.as_array())?;
    for row in list {
        if row["hidden"] == true
            || row["synthetic"] == true
            || matches!(
                row["display_role"].as_str(),
                Some("system" | "background_task")
            )
        {
            continue;
        }
        let time = timestamp(&row["timestamp"]).or_else(|| timestamp(&row["ts"]));
        if src.provider == Rovo
            && let Some(parts) = row["parts"].as_array()
        {
            for part in parts {
                let role = match part["part_kind"].as_str() {
                    Some("user-prompt") => "user",
                    Some("text") => "assistant",
                    _ => continue,
                };
                pair(t, role, &part["content"], time);
            }
            continue;
        }
        let role = match field(row, &["role", "source"]) {
            Some("agent") if src.provider == Devin => "assistant",
            Some(r) => r,
            None => continue,
        };
        let content = row
            .get("content")
            .or_else(|| row["message"].get("content"))
            .or_else(|| row.get("message").filter(|v| v.is_string()))
            .or_else(|| row.get("text"));
        if let Some(body) = content {
            pair(t, role, body, time);
        }
    }
    Some(())
}

pub(super) fn parse(data: &str, src: &mut Source, t: &mut Transcript) -> Option<()> {
    match src.provider {
        Cline | Rovo | Devin | Jcode => return document(data, src, t),
        OpenClaw => {
            let (id, cwd, title, archived) = pi(data, t)?;
            src.archived = src.archived.or(archived);
            if src.id != id {
                return None;
            }
            src.cwd = cwd;
            src.title = title;
            return Some(());
        }
        _ => {}
    }
    for row in records(data) {
        let kind = row["type"].as_str().unwrap_or_default();
        let time = timestamp(&row["timestamp"]).or_else(|| timestamp(&row["recorded_at_ms"]));
        if row["synthetic"] == true
            || row["isMeta"] == true
            || row["providerData"]["skipRun"] == true
        {
            continue;
        }
        match src.provider {
            Copilot => {
                let d = &row["data"];
                match kind {
                    "session.start" => {
                        if d["sessionId"].as_str()? != src.id || subordinate(d) {
                            return None;
                        }
                        src.archived = d["archived"].as_bool();
                        metadata(src, &d["context"])?;
                    }
                    "user.message" if d["source"].is_null() => pair(t, "user", &d["content"], time),
                    "assistant.message" => pair(t, "assistant", &d["content"], time),
                    _ => {}
                }
            }
            Muse => {
                let d = &row["payload"];
                match row["payload_type"].as_str() {
                    Some("runtime.session.metadata" | "runtime.session.route_facts") => {
                        metadata(src, d)?
                    }
                    Some("runtime.session") => {
                        let e = &d["event"];
                        match e["kind"].as_str() {
                            Some("started") => pair(t, "user", &e["prompt"], time),
                            Some("assistant_message_committed") => {
                                pair(t, "assistant", &e["text"], time)
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            Kiro => {
                let payload = &row["payload"];
                match payload["type"].as_str() {
                    Some("user") => pair(t, "user", &payload["content"], time),
                    Some("assistant") if payload["operationType"] == "Say" => {
                        pair(t, "assistant", &payload["content"], time)
                    }
                    _ => {
                        let role = match row["kind"].as_str() {
                            Some("Prompt") => "user",
                            Some("AssistantMessage") => "assistant",
                            _ => continue,
                        };
                        let content = &row["data"]["content"];
                        if let Some(items) = content.as_array() {
                            let s = items
                                .iter()
                                .filter(|i| i["kind"] == "text")
                                .filter_map(|i| i["data"].as_str())
                                .collect::<Vec<_>>()
                                .join("\n");
                            t.push(role == "user", &s, time);
                        } else {
                            pair(t, role, content, time);
                        }
                    }
                }
            }
            Cursor | Droid | Codebuddy | Qoder | Grok => {
                if subordinate(&row) || (src.provider == Qoder && !row["agentId"].is_null()) {
                    return None;
                }
                if kind == "session_start"
                    || kind == "workspace-directories"
                    || row.get("cwd").is_some()
                    || kind == "ai-title"
                {
                    metadata(src, &row)?;
                    if kind == "workspace-directories"
                        && let Some(cwd) = row["directories"][0].as_str()
                    {
                        src.cwd = cwd.into();
                    }
                }
                let id = if kind == "session_start" {
                    field(&row, &["id", "sessionId"])
                } else {
                    row["sessionId"].as_str()
                };
                if let Some(id) = id {
                    if !src.id.is_empty() && src.id != id {
                        return None;
                    }
                    src.id = id.to_owned();
                }
                let msg = row.get("message").filter(|v| v.is_object()).unwrap_or(&row);
                let role = msg["role"]
                    .as_str()
                    .or_else(|| row["role"].as_str())
                    .unwrap_or(kind);
                pair(t, role, &msg["content"], time);
            }
            _ => return None,
        }
    }
    Some(())
}
