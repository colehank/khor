//! Read only public messages. Tool payloads, reasoning, injected reminders and
//! subordinate sessions are never presented as user or assistant messages.
use super::{Provider, Source};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::{collections::HashMap, fs, io::Read};

mod sqlite;
mod stores;

const FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;
const MAX_MESSAGES: usize = 600;
const PREVIEW_BYTES: usize = 2 * 1024 * 1024;

fn regular(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.is_file())
}

fn children(path: &Path, directories: bool) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .take(MAX_ENTRIES)
        .filter(move |entry| {
            entry.file_type().is_ok_and(|ty| {
                if directories {
                    ty.is_dir()
                } else {
                    ty.is_file()
                }
            })
        })
        .map(|entry| entry.path())
}

// Check every component from the vendor root. Never follow a transcript or
// project link out of the account's history, even for a preview.
fn inside(home: &Path, path: &Path) -> bool {
    let Ok(parts) = path.strip_prefix(home) else {
        return false;
    };
    let mut at = home.to_owned();
    for part in parts.components() {
        let std::path::Component::Normal(name) = part else {
            return false;
        };
        at.push(name);
        if !at.symlink_metadata().is_ok_and(|m| !m.is_symlink()) {
            return false;
        }
    }
    true
}

fn read(path: &Path, limit: u64) -> Option<String> {
    if !regular(path) {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > limit {
        return None;
    }
    let mut data = String::new();
    file.take(limit + 1).read_to_string(&mut data).ok()?;
    (data.len() as u64 <= limit).then_some(data)
}

fn records(data: &str) -> impl Iterator<Item = Value> + '_ {
    data.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
}

fn text(content: &Value) -> String {
    if let Some(s) = content.as_str() {
        return s.to_owned();
    }
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item.get("type").is_none() || item["type"] == "text")
        .filter_map(|item| item["text"].as_str().or_else(|| item.as_str()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn timestamp(v: &Value) -> Option<i64> {
    if let Some(ms) = v.as_i64() {
        return Some(ms);
    }
    v.as_str()?
        .parse::<jiff::Timestamp>()
        .ok()
        .map(|ts| ts.as_millisecond())
}

pub(super) struct Transcript {
    pub(super) messages: std::collections::VecDeque<(bool, String, Option<i64>)>,
    count: u64,
    bytes: usize,
    first: Option<String>,
    keep: bool,
}
impl Transcript {
    fn new(keep: bool) -> Self {
        Self {
            messages: Default::default(),
            count: 0,
            bytes: 0,
            first: None,
            keep,
        }
    }
    fn push(&mut self, user: bool, raw: &str, time: Option<i64>) {
        let raw = raw.trim();
        if raw.is_empty() {
            return;
        }
        if user && self.first.is_none() {
            self.first = Some(label(raw))
        }
        self.count += 1;
        if !self.keep {
            return;
        }
        let content = raw[..raw.floor_char_boundary(128 * 1024)].to_owned();
        self.bytes += content.len();
        self.messages.push_back((user, content, time));
        while self.bytes > PREVIEW_BYTES || self.messages.len() > MAX_MESSAGES {
            if let Some((_, old, _)) = self.messages.pop_front() {
                self.bytes -= old.len()
            }
        }
    }
}

fn label(value: &str) -> String {
    value
        .chars()
        .take(120)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn pi(data: &str, t: &mut Transcript) -> Option<(String, PathBuf, String, Option<bool>)> {
    let mut rows = records(data);
    let header = rows.next()?;
    if header["type"] != "session"
        || !header["parentSessionId"].is_null()
        || !header["agentId"].is_null()
    {
        return None;
    }
    let mut title = String::new();
    // Branch navigation appends events. Follow the current leaf's ancestry
    // rather than replaying messages from every abandoned branch.
    let mut chain = Vec::new();
    for row in rows {
        if row["type"] == "session_info"
            && let Some(name) = row["name"].as_str()
        {
            title = label(name)
        }
        let msg = &row["message"];
        let role = msg["role"].as_str();
        let content = if row["type"] == "message" && matches!(role, Some("user" | "assistant")) {
            Some((
                role == Some("user"),
                text(&msg["content"]),
                timestamp(&row["timestamp"]).or_else(|| timestamp(&msg["timestamp"])),
            ))
        } else {
            None
        };
        chain.push((
            row["id"].as_str().map(str::to_owned),
            row["parentId"].as_str().map(str::to_owned),
            content,
        ));
    }
    let mut current = chain.last()?.0.clone();
    let branch = current.is_some() && chain.iter().any(|e| e.1.is_some());
    let mut path = Vec::new();
    for (id, parent, content) in chain.into_iter().rev() {
        if branch && (current.is_none() || id != current) {
            continue;
        }
        current = parent;
        if let Some(msg) = content {
            path.push(msg)
        }
    }
    for (user, s, time) in path.into_iter().rev() {
        t.push(user, &s, time)
    }
    Some((
        header["id"].as_str()?.into(),
        header["cwd"].as_str()?.into(),
        title,
        header["archived"].as_bool(),
    ))
}

fn gemini(data: &str, json: bool, t: &mut Transcript) -> Option<(String, String, Option<bool>)> {
    let mut stream = records(data);
    let mut h = if json {
        serde_json::from_str(data).ok()?
    } else {
        stream.next()?
    };
    if h["kind"].as_str().is_some_and(|kind| kind != "main") || !h["parentSessionId"].is_null() {
        return None;
    }
    let mut items = Vec::<(bool, String, Option<i64>)>::new();
    let mut ids = HashMap::<String, usize>::new();
    let mut append = |v: &Value| {
        let Some(role @ ("user" | "gemini")) = v["type"].as_str() else {
            return;
        };
        let s = text(&v["content"]);
        if s.trim().is_empty()
            || (role == "user" && s.trim_start().starts_with("<session_context>"))
        {
            return;
        }
        let entry = (role == "user", s, timestamp(&v["timestamp"]));
        if let Some(id) = v["id"].as_str() {
            let at = *ids.entry(id.to_owned()).or_insert(items.len());
            if at < items.len() {
                items[at] = entry;
                return;
            }
        }
        items.push(entry);
    };
    for v in h["messages"].as_array().into_iter().flatten() {
        append(v)
    }
    if !json {
        for mut v in stream {
            if let Some(messages) = v["$set"]["messages"].as_array() {
                for msg in messages {
                    append(msg)
                }
            } else {
                append(&v)
            }
            if let Some(flag) = v.pointer_mut("/$set/archived") {
                h["archived"] = flag.take();
            }
            if let Some(summary) = v.pointer_mut("/$set/summary") {
                h["summary"] = summary.take()
            }
        }
    }
    for (user, s, time) in items {
        t.push(user, &s, time)
    }
    Some((
        h["sessionId"].as_str()?.into(),
        label(h["summary"].as_str().unwrap_or_default()),
        h["archived"].as_bool(),
    ))
}

fn kimi(data: &str, t: &mut Transcript) {
    let mut reply = String::new();
    for v in records(data) {
        let message = &v["message"];
        let event = &v["event"];
        match v["type"].as_str() {
            Some("context.append_message")
                if message["role"] == "user" && message["origin"]["kind"] == "user" =>
            {
                t.push(false, &reply, None);
                reply.clear();
                t.push(true, &text(&message["content"]), timestamp(&v["timestamp"]));
            }
            Some("context.append_loop_event")
                if event["type"] == "content.part" && event["part"]["type"] == "text" =>
            {
                reply.push_str(event["part"]["text"].as_str().unwrap_or_default())
            }
            Some("context.append_loop_event") if event["type"] == "step.end" => {
                t.push(false, &reply, None);
                reply.clear();
            }
            _ => {}
        }
    }
    t.push(false, &reply, None);
}

fn agy(data: &str, t: &mut Transcript) {
    for v in records(data) {
        let Some(s) = v["content"].as_str() else {
            continue;
        };
        match (v["source"].as_str(), v["type"].as_str()) {
            (Some("USER_EXPLICIT" | "USER"), Some("USER_INPUT" | "REQUEST")) => {
                let user = if let Some((_, body)) = s.split_once("<USER_REQUEST>") {
                    let Some((msg, _)) = body.split_once("</USER_REQUEST>") else {
                        continue;
                    };
                    msg
                } else {
                    s
                };
                t.push(true, user, timestamp(&v["created_at"]));
            }
            (Some("MODEL"), Some("PLANNER_RESPONSE")) => {
                t.push(false, s, timestamp(&v["created_at"]))
            }
            _ => {}
        }
    }
}

fn file_uri(uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    if !raw.starts_with('/') || raw.starts_with("//") {
        return None;
    }
    let mut bytes = raw.bytes();
    let mut out = Vec::new();
    while let Some(b) = bytes.next() {
        out.push(if b == b'%' {
            let digits = [bytes.next()?, bytes.next()?];
            u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?
        } else {
            b
        });
    }
    let path = String::from_utf8(out).ok()?;
    #[cfg(windows)]
    let path = path.strip_prefix('/')?;
    Some(PathBuf::from(path))
}

fn antigravity(home: &Path, mut visit: impl FnMut(Source)) {
    let root = home.join(".gemini/antigravity-cli");
    let db_path = root.join("conversation_summaries.db");
    let Some(db) = sqlite::snapshot(home, &db_path) else {
        return;
    };
    let archived = sqlite::archive_column(&db, "conversation_summaries");
    let Ok(mut stmt) = db.prepare(&format!(
        "SELECT conversation_id,title,workspace_uris,status,not_fully_idle,{archived}
        FROM conversation_summaries WHERE non_top_level=0 AND nesting_depth=0
        AND coalesce(parent_conversation_id,'')='' AND coalesce(spawner_conversation_id,'')=''
        AND step_count>0 ORDER BY last_modified_time DESC LIMIT 4096",
    )) else {
        return;
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, bool>(4)?,
            r.get::<_, Option<bool>>(5)?,
        ))
    }) else {
        return;
    };
    for (id, title, uris, status, busy, archived) in rows.flatten() {
        if !super::valid_id(&id) {
            continue;
        }
        let Some(cwd) = serde_json::from_str::<Vec<String>>(&uris)
            .ok()
            .and_then(|v| file_uri(v.first()?))
        else {
            continue;
        };
        let path = root
            .join("brain")
            .join(&id)
            .join(".system_generated/logs/transcript.jsonl");
        let original = root.join("conversations").join(format!("{id}.db"));
        let idle = !busy
            && status == "CASCADE_RUN_STATUS_IDLE"
            && inside(home, &original)
            && regular(&original);
        let mut src = Source::new(Provider::Antigravity, id, cwd, path, label(&title), idle);
        src.archived = archived;
        visit(src);
    }
}

fn kimi_sessions(home: &Path, mut visit: impl FnMut(Source)) {
    let root = home.join(".kimi-code");
    let index = root.join("session_index.jsonl");
    if !inside(home, &index) {
        return;
    }
    let Some(lines) = read(&index, FILE_BYTES) else {
        return;
    };
    let mut entries = HashMap::new();
    for v in records(&lines) {
        let (Some(id), Some(cwd)) = (v["sessionId"].as_str(), v["workDir"].as_str()) else {
            continue;
        };
        if super::valid_id(id) {
            entries.insert(
                id.to_owned(),
                (
                    PathBuf::from(cwd),
                    v["sessionDir"].as_str().map(PathBuf::from),
                ),
            );
        }
    }
    let sessions = root.join("sessions");
    if !inside(home, &sessions) {
        return;
    }
    for project in children(&sessions, true) {
        for dir in children(&project, true) {
            let Some(id) = dir.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some((cwd, expected)) = entries.get(id) else {
                continue;
            };
            if expected.as_ref().is_some_and(|d| d != &dir) {
                continue;
            }
            let Some(state) = read(&dir.join("state.json"), 1024 * 1024)
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            else {
                continue;
            };
            if state["hidden"] == true || !state["parentSessionId"].is_null() {
                continue;
            }
            let primary = state["agents"]
                .as_object()
                .and_then(|agents| {
                    agents
                        .iter()
                        .find(|(_, v)| v["type"] == "main" && v["parentAgentId"].is_null())
                })
                .map_or("main", |(id, _)| id.as_str());
            if !super::valid_id(primary) {
                continue;
            }
            let path = dir.join("agents").join(primary).join("wire.jsonl");
            let mut src = Source::new(
                Provider::Kimi,
                id.to_owned(),
                cwd.clone(),
                path,
                label(state["title"].as_str().unwrap_or_default()),
                true,
            );
            src.archived = state["archived"].as_bool();
            visit(src);
        }
    }
}

pub(super) fn scan(
    home: &Path,
    provider: Provider,
    requested: Option<&str>,
) -> Vec<(Source, Transcript)> {
    if let Some(db) = sqlite::store(provider) {
        return sqlite::scan(home, provider, db, requested).unwrap_or_default();
    }
    let mut found = Vec::new();
    let mut budget = 128 * 1024 * 1024;
    let mut visit = |mut src: Source| {
        if !inside(home, &src.path) || !regular(&src.path) {
            return;
        }
        if requested.is_some_and(|id| !src.id.is_empty() && src.id != id) {
            return;
        }
        let Some(size) = src.path.metadata().ok().map(|m| m.len()) else {
            return;
        };
        if size > budget || size > FILE_BYTES || found.len() >= MAX_ENTRIES {
            return;
        }
        let Some(data) = read(&src.path, FILE_BYTES) else {
            return;
        };
        budget -= size;
        let mut t = Transcript::new(requested.is_some());
        match provider {
            Provider::Pi | Provider::Omp | Provider::Prime => {
                let Some((id, cwd, title, archived)) = pi(&data, &mut t) else {
                    return;
                };
                if id != src.id {
                    return;
                }
                src.cwd = cwd;
                src.title = title;
                src.archived = archived;
            }
            Provider::Gemini => {
                let Some((id, title, archived)) = gemini(
                    &data,
                    src.path.extension().is_some_and(|s| s == "json"),
                    &mut t,
                ) else {
                    return;
                };
                // Gemini accepts numeric indices and "latest" as alternative targets.
                // Accept only the persisted UUID bound to this specific transcript.
                if id.len() != 36
                    || !id.bytes().enumerate().all(|(i, b)| {
                        if matches!(i, 8 | 13 | 18 | 23) {
                            b == b'-'
                        } else {
                            b.is_ascii_hexdigit()
                        }
                    })
                    || !src
                        .path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .is_some_and(|stem| stem.ends_with(&format!("-{}", &id[..8])))
                {
                    return;
                }
                src.id = id;
                src.title = title;
                src.archived = archived;
            }
            Provider::Kimi => kimi(&data, &mut t),
            Provider::Antigravity => agy(&data, &mut t),
            _ => {
                if stores::parse(&data, &mut src, &mut t).is_none() {
                    return;
                }
            }
        }
        let Some(first) = t.first.take() else { return };
        if !super::valid_id(&src.id)
            || !src.cwd.is_absolute()
            || requested.is_some_and(|id| id != src.id)
        {
            return;
        }
        if src.title.is_empty() {
            src.title = first
        }
        src.count = t.count;
        src.size = size;
        found.push((src, t));
    };
    match provider {
        Provider::Antigravity => antigravity(home, visit),
        Provider::Kimi => kimi_sessions(home, visit),
        Provider::Pi | Provider::Omp | Provider::Prime | Provider::Gemini => {
            let root = home.join(match provider {
                Provider::Pi => ".pi/agent/sessions",
                Provider::Omp => ".omp/agent/sessions",
                Provider::Prime => ".prime/agent/sessions",
                _ => ".gemini/tmp",
            });
            if !inside(home, &root) {
                return found;
            }
            for project in children(&root, true) {
                if provider == Provider::Gemini {
                    let chats = project.join("chats");
                    if !inside(home, &chats) {
                        continue;
                    }
                    let Some(cwd) = read(&project.join(".project_root"), 8192) else {
                        continue;
                    };
                    for path in children(&chats, false) {
                        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                            continue;
                        };
                        if !name.starts_with("session-")
                            || !(name.ends_with(".json") || name.ends_with(".jsonl"))
                        {
                            continue;
                        }
                        if requested.is_some_and(|id| !name.contains(&id[..id.len().min(8)])) {
                            continue;
                        }
                        visit(Source::new(
                            provider,
                            String::new(),
                            PathBuf::from(cwd.trim()),
                            path,
                            String::new(),
                            true,
                        ));
                    }
                } else {
                    for path in children(&project, false) {
                        let Some(id) = path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .and_then(|s| s.strip_suffix(".jsonl"))
                            .and_then(|s| s.rsplit_once('_'))
                            .map(|p| p.1)
                        else {
                            continue;
                        };
                        visit(Source::new(
                            provider,
                            id.into(),
                            PathBuf::new(),
                            path,
                            String::new(),
                            true,
                        ));
                    }
                }
            }
        }
        _ => stores::enumerate(home, provider, visit),
    }
    found
}
