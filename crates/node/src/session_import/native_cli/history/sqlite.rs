//! Vendor databases stay immutable. Never report a shared database's size
//! or modification time as the size or timestamp of an individual session.
use super::*;
use Provider::*;
use rusqlite::{Connection, OpenFlags};

pub(super) fn store(p: Provider) -> Option<&'static str> {
    match p {
        OpenCode | OpenCode2 => Some(".local/share/opencode/opencode.db"),
        Zcode => Some(".zcode/cli/db/db.sqlite"),
        Hermes => Some(".hermes/state.db"),
        _ => None,
    }
}

pub(super) fn snapshot(home: &Path, path: &Path) -> Option<Connection> {
    if !inside(home, path) || !regular(path) {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    for ext in ["-wal", "-journal"] {
        let sidecar = path.with_file_name(format!("{name}{ext}"));
        if sidecar.try_exists().ok()? && (!regular(&sidecar) || sidecar.metadata().ok()?.len() > 0)
        {
            return None;
        }
    }
    let uri = format!(
        "file:{}?immutable=1",
        path.to_str()?
            .replace('%', "%25")
            .replace('?', "%3F")
            .replace('#', "%23")
    );
    let db = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .ok()?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;")
        .ok()?;
    Some(db)
}

fn column(db: &Connection, table: &str, name: &str) -> bool {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
        [table, name],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

// Select only known schema fields. Older stores with no archive state
// still supply histories, without manufacturing an active flag.
pub(super) fn archive_column(db: &Connection, table: &str) -> &'static str {
    if column(db, table, "time_archived") {
        "time_archived IS NOT NULL"
    } else if column(db, table, "archived") {
        "CASE WHEN archived IN (0,1) THEN archived END"
    } else if column(db, table, "is_archived") {
        "CASE WHEN is_archived IN (0,1) THEN is_archived END"
    } else {
        "NULL"
    }
}

fn queries(db: &Connection, p: Provider) -> Option<(String, String)> {
    if p == Hermes {
        let filter = if column(db, "sessions", "hidden") {
            " AND coalesce(hidden,0)=0"
        } else {
            ""
        };
        let archived = archive_column(db, "sessions");
        let mut visible = String::new();
        if column(db, "messages", "active") {
            visible.push_str(" AND coalesce(active,1)=1");
        }
        if column(db, "messages", "model_only") {
            visible.push_str(" AND coalesce(model_only,0)=0");
        }
        return Some((
            format!(
                "SELECT id,cwd,title,cast(1000*coalesce(ended_at,started_at) as integer),{archived} FROM sessions WHERE parent_session_id IS NULL AND source='cli'{filter}"
            ),
            format!(
                "SELECT role,content,cast(timestamp*1000 as integer) FROM messages WHERE session_id=?1 AND role IN ('user','assistant') AND length(cast(content AS blob))<=2097152{visible} ORDER BY timestamp,id"
            ),
        ));
    }
    let table = if p == OpenCode2 {
        "session_v2"
    } else {
        "session"
    };
    if !column(db, table, "parent_id") {
        return None;
    }
    let archived = archive_column(db, table);
    let mut list = format!(
        "SELECT id,directory,title,time_updated,{archived} FROM {table} WHERE parent_id IS NULL"
    );
    if p == OpenCode && column(db, "session_v2", "id") {
        list.push_str(" AND NOT EXISTS(SELECT 1 FROM session_v2 v WHERE v.id=session.id)");
    }
    let messages = if p == OpenCode2 {
        "SELECT type,data,time_created FROM session_message WHERE session_id=?1 AND type IN ('user','assistant') AND length(cast(data AS blob))<=2097152 ORDER BY time_created,seq"
    } else {
        "SELECT json_extract(m.data,'$.role'),group_concat(json_extract(p.data,'$.text'),char(10) ORDER BY p.time_created,p.id),m.time_created
        FROM message m JOIN part p ON p.message_id=m.id AND p.session_id=m.session_id
        WHERE m.session_id=?1 AND json_extract(m.data,'$.role') IN ('user','assistant')
        AND coalesce(json_extract(m.data,'$.semantics.transcriptVisibility'),'visible')!='hidden'
        AND json_extract(p.data,'$.type')='text' AND coalesce(json_extract(p.data,'$.synthetic'),0)=0
        AND coalesce(json_extract(p.data,'$.ignored'),0)=0 AND length(cast(p.data AS blob))<=2097152
        GROUP BY m.id ORDER BY m.time_created,m.id"
    };
    Some((list, messages.into()))
}

fn transcript(
    stmt: &mut rusqlite::Statement<'_>,
    id: &str,
    p: Provider,
    keep: bool,
    budget: &mut usize,
) -> Option<Transcript> {
    let mut rows = stmt.query([id]).ok()?;
    let mut t = Transcript::new(keep);
    while let Some(r) = rows.next().ok()? {
        let user = r.get::<_, String>(0).ok()? == "user";
        let Some(body) = r.get::<_, Option<String>>(1).ok()? else {
            continue;
        };
        *budget = budget.checked_sub(body.len())?;
        let time = r.get::<_, i64>(2).ok();
        if p == OpenCode2 {
            let v: Value = serde_json::from_str(&body).ok()?;
            let content = v
                .get("text")
                .or_else(|| v.get("content"))
                .unwrap_or(&v["parts"]);
            t.push(user, &text(content), time);
        } else if let Some(raw) = body.strip_prefix("\0json:") {
            let parts: Value = serde_json::from_str(raw).ok()?;
            t.push(user, &text(&parts), time);
        } else {
            t.push(user, &body, time);
        }
    }
    Some(t)
}

pub(super) fn scan(
    home: &Path,
    p: Provider,
    store: &str,
    requested: Option<&str>,
) -> Option<Vec<(Source, Transcript)>> {
    let path = home.join(store);
    let db = snapshot(home, &path)?;
    let (list, read) = queries(&db, p)?;
    let mut query = db
        .prepare(&format!(
            "{list} AND (?1 IS NULL OR id=?1) ORDER BY 4 DESC LIMIT 4096"
        ))
        .ok()?;
    let mut messages = db.prepare(&read).ok()?;
    let rows = query
        .query_map([requested], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<bool>>(4)?,
            ))
        })
        .ok()?;
    let mut found = Vec::new();
    let mut budget = 128 * 1024 * 1024;
    for (id, cwd, title, ms, archived) in rows.flatten() {
        if !super::super::valid_id(&id) || !Path::new(&cwd).is_absolute() {
            continue;
        }
        let Some(mut t) = transcript(&mut messages, &id, p, requested.is_some(), &mut budget)
        else {
            continue;
        };
        let Some(first) = t.first.take() else {
            continue;
        };
        let title = title
            .as_deref()
            .map(label)
            .filter(|s| !s.is_empty())
            .unwrap_or(first);
        let mut src = Source::new(p, id, cwd.into(), path.clone(), title, true);
        src.archived = archived;
        src.updated = Some(jiff::Timestamp::from_millisecond(ms).ok()?.to_string());
        src.count = t.count;
        found.push((src, t));
    }
    Some(found)
}
