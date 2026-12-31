//! Codex rollouts and live thread writers, on macOS, Linux and Windows.
//!
//! Current Codex holds an exclusive OS lock on
//! `thread-writer-locks/<thread-id>.lock` for each loaded writer. A
//! nonblocking shared-lock probe distinguishes an owned thread from a
//! stale file without creating, rewriting or deleting vendor files.
//! See upstream `codex-rs/rollout/src/writer_lock.rs`. This works for a
//! daemon hosting several threads and for resumed threads: neither the
//! process's start time nor its cwd identifies those conversations.
//!
//! A writer lock establishes a loaded thread, NOT an attached terminal.
//! Codex can retain idle threads after a frontend disconnects. The lock
//! contains no frontend PID. Birth time and cwd cannot prove selection.
//! Subagent sources inherit the TUI originator and cwd. Their writers
//! belong to the parent task and do not create independent session rows.
//! Native terminal thread-id metadata identifies the selected thread, including
//! resumes and switches. Without that signal ambiguous/resumed threads stay PID-less. Homes
//! without the lock directory retain the older process/start-time join, whose
//! limitations include daemon threads and resumes.
//!
//! The rollout's `session_meta.id` identifies the thread; `session_id`
//! may be shared by its descendants. Reverted threads can have a new
//! `_<rollout-id>` filename suffix while keeping that thread ID.
//!
//! Visible messages are legacy `user_message` / `agent_message` events
//! or paginated `item_completed` UserMessage / AgentMessage events.
//! Response-item messages can contain injected context and duplicates;
//! only their tool calls are replayed here. See upstream rollout policy.
//! Turn events give busy, done and interrupted states. Approval waits
//! are not persisted, so disk discovery cannot report 待批.

mod exec_children;

use std::path::{Path, PathBuf};

use khor_core::State;
use khor_fslock::{FileLease, FileLockExt, TryLockError as FileTryLockError};

use super::{Adaptor, Proc, Procs, Sighting, Sweep};

/// The executable base name used by the legacy process join.
pub(super) const PROCESS_NAME: &str = "codex";

/// How far from a process's start its rollout may be stamped. Generous
/// forward (the file is created after the process, and a slow start
/// stretches that), barely negative (only clock granularity should ever
/// put the file first).
const JOIN_EARLIEST_MS: i64 = -5_000;
const JOIN_LATEST_MS: i64 = 60_000;

/// How many rollouts back [`Codex::places`] reads. One head read each
/// (93 on the machine this was written on); the bound is what keeps
/// that a constant rather than a function of how long codex has been
/// installed.
const PLACES_SCAN: usize = 300;

/// Random history IDs cannot supply a process start time.
struct IndexedRollout {
    path: PathBuf,
    v7_start: Option<i64>,
}

/// A rollout, identified without opening it.
struct Rollout {
    path: PathBuf,
    /// Session start, from the uuid v7.
    started_ms: i64,
}

/// The turn events that carry a word. Everything else in the transcript
/// (messages, reasoning, token counts) describes content, not state.
fn word_of(event: &str) -> Option<State> {
    match event {
        "task_started" | "turn_started" => Some(State::Busy),
        // Codex says this outright, so the row can hold a badge that
        // clears by being looked at.
        "task_complete" | "turn_complete" => Some(State::Done),
        // The user interrupted the turn. Not 完成 (nothing finished) and
        // not 中断, which docs/SESSION.md reserves for an error the
        // process survived. The turn is simply over.
        "turn_aborted" => Some(State::Idle),
        // An error with the process still alive — the definition of 中断.
        "error" | "turn_failed" => Some(State::Errored),
        _ => None,
    }
}

/// The ms encoded in a uuid v7, or `None` for any other version.
fn uuid_v7_ms(uuid: &str) -> Option<i64> {
    let hex: String = uuid.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if hex.as_bytes()[12] != b'7' {
        return None;
    }
    i64::from_str_radix(&hex[..12], 16).ok()
}

/// `rollout-2026-08-06T21-49-18-019fd755-….jsonl` → its uuid.
fn uuid_in_name(name: &str) -> Option<&str> {
    let name = name.strip_suffix(".zst").unwrap_or(name);
    let stem = name.strip_prefix("rollout-")?.strip_suffix(".jsonl")?;
    let thread = stem.split_once('_').map_or(stem, |(thread, _)| thread);
    thread.get(thread.len().checked_sub(36)?..)
}

/// Canonical lower-case RFC UUIDv4. Never decode random bits as a time.
fn history_v4(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(at, b)| match at {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
        })
}

fn v4_history_name(name: &str, id: &str) -> bool {
    let Some(stamp) = name
        .strip_prefix("rollout-")
        .and_then(|name| name.strip_suffix(".jsonl"))
        .and_then(|stem| stem.strip_suffix(id))
        .and_then(|prefix| prefix.strip_suffix('-'))
    else {
        return false;
    };
    history_v4(id)
        && stamp.len() == 19
        && stamp.bytes().enumerate().all(|(at, b)| match at {
            4 | 7 | 13 | 16 => b == b'-',
            10 => b == b'T',
            _ => b.is_ascii_digit(),
        })
}

pub struct Codex {
    root: PathBuf,
}

/// One lookup table per directory read, shared by all Atlas rows and aliases.
/// It includes packed and archived records and cannot resolve a writer.
pub(crate) struct HistoryIndex {
    archive: PathBuf,
    rows: std::collections::BTreeMap<String, IndexedRollout>,
}
impl HistoryIndex {
    pub(crate) fn path(&self, id: &str) -> Option<&Path> {
        let record = self.rows.get(id)?;
        if (record.v7_start.is_none() || record.path.starts_with(&self.archive))
            && read_meta(&record.path)?.session_id != id
        {
            return None;
        }
        Some(&record.path)
    }
}

const EXTERNAL_SESSION_IMPORTED: &str = "<EXTERNAL SESSION IMPORTED>";

impl Codex {
    pub fn at(root: PathBuf) -> Codex {
        Codex { root }
    }

    /// Every rollout whose name gives a start instant. Names only — no
    /// file is opened here.
    fn rollouts(&self) -> Vec<Rollout> {
        self.rollout_index(false)
            .into_values()
            .filter_map(|entry| {
                Some(Rollout {
                    path: entry.path,
                    started_ms: entry.v7_start?,
                })
            })
            .collect()
    }

    /// Only read-only history accepts compressed files. Never feed them to
    /// writer discovery, process joins, tail reads or terminal recovery.
    fn rollout_index(&self, history: bool) -> std::collections::BTreeMap<String, IndexedRollout> {
        Self::index_in(&self.root.join("sessions"), history)
    }

    // Only discovery and exact-ID reads can see the archive directory.
    // A restored active rollout takes precedence over a retained copy.
    pub(crate) fn history_index(&self) -> HistoryIndex {
        let mut active = self.rollout_index(true);
        let archive = self.root.join("archived_sessions");
        if archive.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            for (id, record) in Self::index_in(&archive, true) {
                active.entry(id).or_insert(record);
            }
        }
        HistoryIndex {
            archive,
            rows: active,
        }
    }

    fn index_in(
        directory: &Path,
        history: bool,
    ) -> std::collections::BTreeMap<String, IndexedRollout> {
        let mut out = Vec::new();
        collect(directory, &mut out, 0, history);
        // thread/revert leaves immutable older rollouts behind. Resolve
        // discovery, preview and replay to the same newest record.
        let mut threads = std::collections::BTreeMap::<String, IndexedRollout>::new();
        for rollout in out {
            let Some(id) = rollout
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(uuid_in_name)
            else {
                continue;
            };
            let replace = threads.get(id).is_none_or(|old| {
                // A live JSONL always wins over a retained packed copy.
                let rank = |path: &Path| (!is_compressed(path), mtime_ms(path));
                (rank(&rollout.path), &rollout.path) > (rank(&old.path), &old.path)
            });
            if replace {
                threads.insert(id.to_owned(), rollout);
            }
        }
        threads
    }

    /// Desktop and CLI share rollouts even when no standalone CLI is installed.
    /// Read metadata through the same resolver used by native transcript reads.
    pub(crate) fn stored_sessions(&self) -> crate::session_import::NativeSessions {
        let titles = self.stored_titles();
        let database_titles = self.database_titles();
        let mut sessions = crate::session_import::NativeSessions {
            subagents: self.delegated_thread_ids(),
            ..Default::default()
        };
        let nested_exec = std::cell::OnceCell::new();
        let archive = self.root.join("archived_sessions");
        let states = self.database_archives();
        for (named, rollout) in self.history_index().rows {
            let Some(meta) = read_meta(&rollout.path).filter(|meta| meta.session_id == named)
            else {
                continue;
            };
            if meta.is_subagent
                || sessions.subagents.contains(&named)
                || meta.is_exec
                    && meta.cwd.as_ref().is_some_and(|cwd| {
                        nested_exec
                            .get_or_init(|| self.exec_children())
                            .contains(&(named.clone(), cwd.clone()))
                    })
            {
                sessions.subagents.insert(named);
                continue;
            }
            let title = titles.get(&meta.session_id).cloned().or_else(|| {
                let (cwd, title) = database_titles.get(&meta.session_id)?;
                (meta.cwd.as_deref().map(Path::new) == Some(cwd.as_path())).then(|| title.clone())
            });
            let archived = if rollout.path.starts_with(&archive) {
                Some(true)
            } else {
                let cwd = meta.cwd.as_deref().map(Path::new);
                states
                    .get(&named)
                    .filter(|(dir, _)| Some(dir.as_path()) == cwd)
                    .map(|(_, state)| *state)
            };
            sessions.roots.push(khor_acp::CatalogSession {
                id: named,
                cwd: meta.cwd.map(PathBuf::from).unwrap_or_default(),
                title,
                updated_at: super::modified_at(&rollout.path),
                archived,
            });
        }
        sessions
    }

    /// Codex records delegated threads in its own state database. The rollout
    /// header can lag this relation or use the parent's originator, so the
    /// database edge is the authoritative child marker when it is available.
    /// Discovery is read-only and deliberately tolerant of older databases
    /// that predate `thread_spawn_edges`.
    fn delegated_thread_ids(&self) -> std::collections::HashSet<String> {
        let mut ids = std::collections::HashSet::new();
        for connection in self.state_databases() {
            let Ok(mut statement) = connection.prepare(
                "SELECT child_thread_id FROM thread_spawn_edges
                 WHERE child_thread_id IS NOT NULL AND trim(child_thread_id) <> ''",
            ) else {
                continue;
            };
            let Ok(rows) = statement.query_map([], |row| row.get::<_, String>(0)) else {
                continue;
            };
            ids.extend(rows.filter_map(Result::ok));
        }
        ids
    }

    /// Prefer the newest state schema. Older or absent tables are optional.
    fn state_databases(&self) -> impl Iterator<Item = rusqlite::Connection> {
        self.databases("state_")
    }

    fn databases(&self, prefix: &str) -> impl Iterator<Item = rusqlite::Connection> {
        let mut paths: Vec<_> = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                let version = path
                    .file_name()?
                    .to_str()?
                    .strip_prefix(prefix)?
                    .strip_suffix(".sqlite")?
                    .parse::<u32>()
                    .ok()?;
                Some((version, path))
            })
            .collect();
        paths.sort_unstable_by_key(|(version, _)| std::cmp::Reverse(*version));
        paths.into_iter().filter_map(|(_, path)| {
            let connection = rusqlite::Connection::open_with_flags(
                path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .ok()?;
            connection.busy_timeout(std::time::Duration::ZERO).ok()?;
            Some(connection)
        })
    }

    // A thread can be marked archived before its rollout moves. Use the
    // newest schema with this field, independently of title availability.
    fn database_archives(&self) -> std::collections::HashMap<String, (PathBuf, bool)> {
        for db in self.state_databases() {
            let Ok(mut stmt) =
                db.prepare("SELECT id,cwd,archived FROM threads WHERE archived IN (0,1)")
            else {
                continue;
            };
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (PathBuf::from(r.get::<_, String>(1)?), r.get::<_, bool>(2)?),
                ))
            }) {
                return rows.flatten().collect();
            }
        }
        Default::default()
    }

    /// Desktop titles can exist only in the state database. Bind each name
    /// to its native thread and recorded workspace before using it. Codex can
    /// use a whole prompt as the title, so keep that metadata field bounded.
    fn database_titles(&self) -> std::collections::HashMap<String, (PathBuf, String)> {
        let mut titles = std::collections::HashMap::new();
        for connection in self.state_databases() {
            let statement = connection.prepare(
                "SELECT id, cwd, substr(coalesce(nullif(trim(name), ''), title), 1, 256) FROM threads",
            ).or_else(|_| connection.prepare("SELECT id, cwd, substr(title, 1, 256) FROM threads"));
            let Ok(mut statement) = statement else {
                continue;
            };
            let Ok(rows) = statement.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            }) else {
                continue;
            };
            for (id, cwd, title) in rows.filter_map(Result::ok) {
                if !title.trim().is_empty() {
                    titles.entry(id).or_insert((PathBuf::from(cwd), title));
                }
            }
        }
        titles
    }

    // Unlike the legacy "title" column, "name" is not a first-prompt fallback.
    pub(crate) fn thread_name(&self, id: &str) -> Option<String> {
        self.state_databases().find_map(|db| {
            db.query_row(
                "SELECT substr(name, 1, 256) FROM threads WHERE id = ?1 AND trim(name) <> ''",
                [id],
                |row| row.get(0),
            )
            .ok()
        })
    }

    /// Only live roots are relevant to a terminal. Query their full IDs on
    /// one read-only connection rather than reading the history title index.
    pub(crate) fn terminal_names(
        &self,
        ids: &[String],
    ) -> Option<std::collections::HashMap<String, (String, String)>> {
        use rusqlite::OptionalExtension;
        if ids.is_empty() {
            return None;
        }
        let db = self.state_databases().next()?;
        let mut stmt = db
            .prepare(
                "SELECT cwd, substr(coalesce(nullif(trim(name), ''), title, ''), 1, 49)
                 FROM threads WHERE id = ?1",
            )
            .or_else(|_| {
                db.prepare(
                    "SELECT cwd, substr(coalesce(title, ''), 1, 49) FROM threads WHERE id = ?1",
                )
            })
            .ok()?;
        let mut names = std::collections::HashMap::new();
        for id in ids {
            if let Some(name) = stmt
                .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()
                .ok()?
            {
                names.insert(id.clone(), name);
            }
        }
        Some(names)
    }

    /// Official append-only name index: the newest complete update wins.
    /// https://github.com/openai/codex/blob/main/codex-rs/rollout/src/session_index.rs
    pub(crate) fn stored_titles(&self) -> std::collections::HashMap<String, String> {
        use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
        let mut out = std::collections::HashMap::new();
        let Ok(mut file) = std::fs::File::open(self.root.join("session_index.jsonl")) else {
            return out;
        };
        const BUDGET: u64 = 4 * 1024 * 1024;
        let start = file
            .metadata()
            .map(|meta| meta.len().saturating_sub(BUDGET))
            .unwrap_or(0);
        if file.seek(SeekFrom::Start(start)).is_err() {
            return out;
        }
        let mut reader = BufReader::new(file.take(BUDGET));
        if start > 0 {
            let mut partial = String::new();
            let _ = reader.read_line(&mut partial);
        }
        for line in reader.lines().map_while(Result::ok) {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if let (Some(id), Some(title)) = (value["id"].as_str(), value["thread_name"].as_str()) {
                if !title.trim().is_empty() {
                    out.insert(id.to_owned(), title.to_owned());
                }
            }
        }
        out
    }

    /// The rollout a process is writing: nearest start inside the
    /// window, confirmed by working directory when both are known.
    fn rollout_of<'a>(
        &self,
        proc: &Proc,
        rollouts: &'a [Rollout],
        taken: &[&'a Path],
        delegated: &std::collections::HashSet<String>,
    ) -> Join<'a> {
        let mut candidates: Vec<&Rollout> = rollouts
            .iter()
            .filter(|r| !taken.contains(&r.path.as_path()))
            .filter(|r| {
                let d = r.started_ms - proc.started_ms;
                (JOIN_EARLIEST_MS..=JOIN_LATEST_MS).contains(&d)
            })
            .collect();
        if candidates.is_empty() {
            return Join::NoSession;
        }
        candidates.sort_by_key(|r| (r.started_ms - proc.started_ms).abs());
        let mut unreadable = false;
        for r in candidates {
            let Some(meta) = read_meta(&r.path) else {
                unreadable = true;
                continue;
            };
            if meta.is_subagent || delegated.contains(&meta.session_id) {
                continue;
            }
            // The clock put them together; the directory confirms it.
            // Only when both sides know their cwd — sysinfo cannot
            // always read another process's, and an unknown must not
            // veto a match the clock already made.
            match (&proc.cwd, &meta.cwd) {
                (Some(a), Some(b)) if Path::new(b) != a.as_path() => continue,
                _ => return Join::Session(r, meta),
            }
        }
        // A candidate that would not open is the vendor's file moving;
        // one that opened and named another directory is simply not
        // this process's, and a process left with only those is a
        // process that started no session of its own.
        if unreadable {
            Join::Unreadable
        } else {
            Join::NoSession
        }
    }
}

/// Results of the legacy process/start-time join. A host without a
/// matching rollout is not counted as an unreadable session.
enum Join<'a> {
    Session(&'a Rollout, Meta),
    /// No rollout started anywhere near this process: a host, not a
    /// session. Not a row and not a count.
    NoSession,
    /// A rollout in the window, and khor could not read it — the
    /// 适配器过时 signal, counted.
    Unreadable,
}

impl Codex {
    /// The vendor's **full** thread id behind a lossy khor leaf — the
    /// rollout's own filename (`claude::full_session_id`'s twin: a row
    /// id truncates the uuid, resume wants the whole thing, and the
    /// file is the one place that never forgot it). This answering at
    /// all is also the vendor verdict: whichever store resolves a leaf
    /// owns the session (`Node::takeover`'s fork).
    pub fn full_session_id(&self, leaf: &str) -> Option<String> {
        let path = self.rollout_of_leaf(leaf)?;
        uuid_in_name(path.file_name()?.to_str()?).map(str::to_owned)
    }

    pub(crate) fn unique_history(
        &self,
        leaf: &str,
        exact: Option<&str>,
    ) -> Result<Option<(String, PathBuf)>, ()> {
        // A compressed history requires the complete ID from a catalog or
        // an admitted observation. Never resurrect it by a short TUI leaf.
        let mut chosen = None;
        if let Some(id) = exact {
            if crate::live::clean_leaf(id) != leaf {
                return Ok(None);
            }
            return Ok(self
                .history_index()
                .path(id)
                .map(|p| (id.to_owned(), p.to_owned())));
        }
        for (native, rollout) in self.rollout_index(false) {
            if crate::live::clean_leaf(&native) != leaf {
                continue;
            }
            if chosen.is_some() {
                return Err(());
            }
            chosen = Some((native, rollout.path));
        }
        Ok(chosen)
    }
    /// A writer belongs to a thread, possibly inside a shared daemon. It is
    /// never permission to terminate that daemon or guess a terminal PID.
    pub(crate) fn has_writer(&self, uuid: &str) -> Result<bool, String> {
        writer_owned(
            &self
                .root
                .join("thread-writer-locks")
                .join(format!("{uuid}.lock")),
        )
        .map_err(|error| error.to_string())
    }

    /// A qualifying probe requires the real coordination file even when the
    /// writer file has disappeared. Absence alone is never an observed release.
    pub(crate) fn import_writer_owned(&self, uuid: &str) -> Result<bool, String> {
        if uuid.len() != 36
            || uuid.bytes().enumerate().any(|(at, byte)| {
                if [8, 13, 18, 23].contains(&at) {
                    byte != b'-'
                } else {
                    !byte.is_ascii_hexdigit()
                }
            })
        {
            return Err("Invalid Codex writer identity".into());
        }
        let directory = self.root.join("thread-writer-locks");
        let coordination =
            std::fs::File::open(directory.join(".coordination.lock")).map_err(|e| e.to_string())?;
        coordination
            .khor_try_lock_shared()
            .map_err(|e| e.to_string())?;
        let _coordination = FileLease::from_locked(coordination);
        let file = match std::fs::File::open(directory.join(format!("{uuid}.lock"))) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.to_string()),
        };
        match file.khor_try_lock_shared() {
            Ok(()) => file
                .khor_unlock()
                .map(|()| false)
                .map_err(|e| e.to_string()),
            Err(FileTryLockError::WouldBlock) => Ok(true),
            Err(FileTryLockError::Error(error)) => Err(error.to_string()),
        }
    }

    /// The rollout behind a lossy khor leaf, by name alone.
    fn rollout_of_leaf(&self, leaf: &str) -> Option<PathBuf> {
        self.rollouts().into_iter().map(|r| r.path).find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .and_then(uuid_in_name)
                .is_some_and(|u| crate::live::clean_leaf(u) == leaf)
        })
    }

    /// The newest sentence in a leaf's rollout, as one preview line —
    /// claude's [`super::claude::Claude::last_said`] with codex's
    /// reading of the lines, and the same cache.
    pub fn last_said(&self, leaf: &str) -> Option<String> {
        let path = self.rollout_of_leaf(leaf)?;
        Self::last_said_at(path)
    }

    pub(crate) fn last_said_at(path: PathBuf) -> Option<String> {
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
        super::claude::cached_heard(path, (mtime, None), |path, before| {
            super::claude::read_newest(path, before, |bytes| Some(sidebar_said(path, bytes)))
        })
    }

    /// An older host may still be showing the preceding message when a
    /// reply lands. Check only the last public utterance as of the frame,
    /// and only if a newer one accounts for the mismatch.
    pub(crate) fn said_at_snapshot(path: &Path, at_ms: i64, latest: &str) -> Option<String> {
        let slot = state_cache(path);
        let metadata = std::fs::metadata(path).ok()?;
        if let Some(saved) = slot.snapshot.lock().ok()?.as_ref()
            && saved.at_ms == at_ms
            && saved.latest == latest
            && same_rollout(&saved.metadata, &metadata)
            && saved.metadata.len() == metadata.len()
            && saved.metadata.modified().ok()? == metadata.modified().ok()?
        {
            return saved.said.clone();
        }
        // Share the preview reader's 64 KiB starting window and 16 MiB
        // ceiling. A single tool result can span many small windows.
        let mut newer = false;
        let said = super::claude::read_newest(path, None, |window| {
            for line in String::from_utf8_lossy(window).lines().rev() {
                let Ok(record) = serde_json::from_str::<StateRecord>(line) else {
                    continue;
                };
                if record.kind != "event_msg"
                    || !matches!(
                        record.payload.kind.as_str(),
                        "agent_message" | "user_message" | "item_completed"
                    )
                {
                    continue;
                }
                let Some(said) = sidebar_said(path, line.as_bytes()) else {
                    continue;
                };
                let when = record
                    .timestamp?
                    .parse::<jiff::Timestamp>()
                    .ok()?
                    .as_millisecond();
                if when <= at_ms {
                    return newer.then_some(Some(said));
                }
                if !newer && said != latest {
                    return None;
                }
                newer = true;
            }
            Some(None)
        })
        .and_then(|reading| reading.said);
        *slot.snapshot.lock().ok()? = Some(SnapshotSpeech {
            at_ms,
            metadata,
            latest: latest.to_owned(),
            said: said.clone(),
        });
        said
    }

    /// Only active, unpacked records may supply a writer. Random IDs also
    /// require a matching native header.
    pub fn rollout_path(&self, uuid: &str) -> Option<PathBuf> {
        let random_id = history_v4(uuid);
        let path = self.rollout_index(random_id).remove(uuid)?.path;
        if is_compressed(&path) || random_id && read_meta(&path)?.session_id != uuid {
            return None;
        }
        Some(path)
    }

    /// **Every directory this vendor remembers working in**, for the
    /// wizard's 「常去的地方」 (`khor_node::place`). One entry per
    /// rollout: `(cwd, 1, when the session started)`.
    ///
    /// **One per rollout, not one per directory** — unlike claude, this
    /// vendor files everything under a date, so there is no grouping on
    /// disk to borrow and each file has to say where it ran. Newest
    /// first and capped at [`PLACES_SCAN`]: the list this feeds is
    /// 「最近去过哪儿」, and the tail of a long history cannot change
    /// its head.
    pub fn places(&self) -> Vec<(PathBuf, u32, i64)> {
        let mut rollouts = self.rollouts();
        rollouts.sort_by_key(|r| std::cmp::Reverse(r.started_ms));
        rollouts.truncate(PLACES_SCAN);
        rollouts
            .iter()
            .filter_map(|r| Some((PathBuf::from(read_meta(&r.path)?.cwd?), 1, r.started_ms)))
            .collect()
    }

    /// The working directory the rollout's own first line records —
    /// what a takeover resumes into, wherever the resumer stands.
    pub fn recorded_cwd(&self, uuid: &str) -> Option<PathBuf> {
        let meta = read_meta(&self.rollout_path(uuid)?)?;
        meta.cwd.map(PathBuf::from)
    }

    /// For an import the user selected a particular profile, thread and
    /// workspace. Check the current header before asking App Server to write.
    /// App Server itself can unpack cold histories during thread/resume.
    pub(crate) fn import_matches(&self, uuid: &str, cwd: &Path) -> bool {
        let delegated = self.delegated_thread_ids();
        let states = self.database_archives();
        self.rollout_index(true)
            .get(uuid)
            .filter(|row| row.path.symlink_metadata().is_ok_and(|m| m.is_file()))
            .and_then(|row| read_meta(&row.path))
            .is_some_and(|meta| {
                meta.session_id == uuid
                    && !meta.is_subagent
                    && !delegated.contains(uuid)
                    && !states.get(uuid).is_some_and(|(dir, archived)| {
                        *archived && meta.cwd.as_deref().map(Path::new) == Some(dir.as_path())
                    })
                    && meta.cwd.as_deref().is_some_and(|recorded| {
                        crate::session_import::matches_launch(cwd, Path::new(recorded))
                    })
            })
    }

    /// After acquiring the writer, bind replay to the plain rollout the
    /// provider returned. Read complete JSONL records from this one handle.
    /// An unreadable record must not create a partial writable journal.
    pub(crate) fn import_transcript(
        &self,
        uuid: &str,
        cwd: &Path,
        reported: &Path,
    ) -> Result<Vec<super::claude::Utterance>, String> {
        use std::io::{BufRead, BufReader, Read};
        const MAX_LINE: u64 = 16 * 1024 * 1024;
        const MAX_VISIBLE_INPUT: usize = 128 * 1024 * 1024;
        const CONFLICT: &str = "Codex import does not match the selected thread";
        const INVALID: &str = "Codex could not replay the complete original history";
        let path = self.rollout_path(uuid).ok_or(CONFLICT)?;
        if !path.symlink_metadata().is_ok_and(|m| m.is_file())
            || !reported.is_absolute()
            || reported.canonicalize().map_err(|_| CONFLICT)?
                != path.canonicalize().map_err(|_| CONFLICT)?
        {
            return Err(CONFLICT.into());
        }
        if !self.import_matches(uuid, cwd) {
            return Err(CONFLICT.into());
        }
        let mut input = BufReader::new(std::fs::File::open(path).map_err(|_| INVALID)?);
        let mut line = String::new();
        let mut out = Vec::new();
        let mut header = false;
        let mut visible_input = 0;
        loop {
            line.clear();
            let n = input
                .by_ref()
                .take(MAX_LINE + 1)
                .read_line(&mut line)
                .map_err(|_| INVALID)?;
            if n == 0 {
                break;
            }
            if n as u64 > MAX_LINE || !line.ends_with('\n') {
                return Err(INVALID.into());
            }
            if !header {
                let meta = parse_meta(&line).ok_or(INVALID)?;
                if meta.session_id != uuid
                    || meta.is_subagent
                    || self.delegated_thread_ids().contains(uuid)
                    || !meta.cwd.as_deref().is_some_and(|recorded| {
                        crate::session_import::matches_launch(cwd, Path::new(recorded))
                    })
                {
                    return Err(CONFLICT.into());
                }
                header = true;
                continue;
            }
            serde_json::from_str::<serde::de::IgnoredAny>(&line).map_err(|_| INVALID)?;
            let events = utterances_of(&line);
            if !events.is_empty() {
                visible_input += n;
                if visible_input > MAX_VISIBLE_INPUT {
                    return Err(INVALID.into());
                }
                out.extend(events);
            }
        }
        if !header {
            return Err(INVALID.into());
        }
        Ok(out)
    }

    /// The conversation as the rollout tells it, in the shared replay
    /// shapes ([`super::claude::Utterance`] — one mapping, two vendors,
    /// so both pasts read alike). `event_msg` lines carry the words
    /// (`user_message` / `agent_message`); tool acts are the
    /// `response_item` call lines. Reasoning is encrypted in the file
    /// and stays unread.
    pub fn transcript(&self, uuid: &str) -> Result<Vec<super::claude::Utterance>, String> {
        let path = self
            .rollout_path(uuid)
            .ok_or_else(|| khor_catalog::msg::takeover_no_record(uuid))?;
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        Ok(utterances_of(&text))
    }

    /// A bounded raw window for paginated history. Fragments and oversized
    /// records remain explicit; this does not change the legacy follow cursor.
    pub fn transcript_window(
        &self,
        uuid: &str,
        before: Option<u64>,
    ) -> Result<super::transcript_window::TranscriptWindow, String> {
        let path = self
            .rollout_path(uuid)
            .ok_or_else(|| khor_catalog::msg::takeover_no_record(uuid))?;
        let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        super::transcript_window::read_window(&mut file, before).map_err(|e| e.to_string())
    }

    /// The same conversation, **followed**: what the rollout has said
    /// since byte `from`, and where to continue.
    ///
    /// # Why this exists at all
    ///
    /// Without it a codex row read its whole record once and then never
    /// again — `Node::transcript_follow` answered `following: false`
    /// for it, and the pane stopped where the first read stopped. A
    /// conversation that is still going, painted once and then frozen,
    /// is worse than one that says it cannot be followed: nothing on
    /// screen says which.
    ///
    /// **The reason recorded for not doing it was wrong**, and it is
    /// worth saying so rather than quietly fixing it: the note said
    /// codex's rollout "is a different shape" and cannot seek. It is
    /// line-delimited JSON, exactly what claude's is for this purpose —
    /// the *contents* of the lines differ, and that difference is
    /// entirely inside [`utterances_of`], which both paths already
    /// share. A claim about one layer was used to close a question at
    /// another.
    ///
    /// The three cases and their answers are claude's, deliberately —
    /// see [`super::claude::Claude::transcript_since`], which has the
    /// argument in full. Grow: the new lines, `at` at the new end.
    /// Stay: nothing, `at` unchanged. Shrink or be replaced: the file
    /// whole with `rewound`, because byte 400 of a new file is not byte
    /// 400 of the old one. A half-written last line is left for next
    /// time — `at` stops at the last newline.
    pub fn transcript_since(&self, uuid: &str, from: u64) -> Result<super::claude::Follow, String> {
        use super::claude::Follow;
        use std::io::{Read, Seek, SeekFrom};
        let path = self
            .rollout_path(uuid)
            .ok_or_else(|| khor_catalog::msg::takeover_no_record(uuid))?;
        let mut f = std::fs::File::open(&path).map_err(|e| e.to_string())?;
        let len = f.metadata().map_err(|e| e.to_string())?.len();
        let rewound = len < from;
        let start = if rewound { 0 } else { from };
        if len == start {
            return Ok(Follow {
                said: Vec::new(),
                at: len,
                rewound,
                following: true,
            });
        }
        f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        f.take(len - start)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        let end = match buf.iter().rposition(|b| *b == b'\n') {
            Some(i) => i + 1,
            None => {
                return Ok(Follow {
                    said: Vec::new(),
                    at: start,
                    rewound,
                    following: true,
                });
            }
        };
        let text = String::from_utf8_lossy(&buf[..end]);
        Ok(Follow {
            said: utterances_of(&text),
            at: start + end as u64,
            rewound,
            following: true,
        })
    }
}

/// A compaction can exceed the directory's entire JSON structure budget.
/// Read the envelope and verify the replacement array without reconstructing
/// nested messages, images, or tool results. IgnoredAny is zero-sized.
pub(crate) fn is_compaction_snapshot(reader: impl std::io::Read) -> serde_json::Result<bool> {
    #[derive(serde::Deserialize)]
    struct Snapshot {
        #[serde(rename = "type")]
        kind: String,
        #[serde(rename = "payload")]
        _payload: Replacement,
    }
    #[derive(serde::Deserialize)]
    struct Replacement {
        #[serde(rename = "replacement_history")]
        _history: Vec<serde::de::IgnoredAny>,
    }
    serde_json::from_reader::<_, Snapshot>(reader).map(|record| record.kind == "compacted")
}

/// These Codex records have no replay utterance. Compaction snapshots hold
/// model context. Completed tool summaries mirror tools whose calls and
/// outputs the replay parser reads from response_item.
pub(crate) fn is_replay_metadata(record: &serde_json::Value) -> bool {
    let payload = &record["payload"];
    match record["type"].as_str() {
        // Rollout headers can include an entire tool catalog. Only a header
        // with the same identity fields used by read_meta is known metadata.
        Some("session_meta") => session_meta_id(payload).is_some(),
        Some("turn_context") => {
            ["turn_id", "cwd", "model"].iter().all(|key| {
                payload[*key]
                    .as_str()
                    .is_some_and(|value| !value.is_empty())
            }) && payload["sandbox_policy"].is_object()
        }
        Some("world_state") => payload["full"].is_boolean() && payload["state"].is_object(),
        Some("token_usage_record") => {
            payload["thread_id"].is_string()
                && payload["turn_id"].is_string()
                && payload["usage"].is_object()
        }
        Some("compacted") => {
            payload["message"].is_string() || payload["replacement_history"].is_array()
        }
        Some("response_item") if payload["type"] == "reasoning" => {
            payload["encrypted_content"].is_string()
                && payload["summary"].as_array().is_some_and(Vec::is_empty)
        }
        Some("event_msg") if payload["type"] == "agent_message" => {
            payload["message"] == EXTERNAL_SESSION_IMPORTED
        }
        Some("event_msg") if payload["type"] == "token_count" => payload["info"].is_object(),
        Some("event_msg") if payload["type"] == "item_completed" => {
            is_replay_receipt(&payload["item"])
        }
        _ => false,
    }
}

// A page boundary may split a short event too. Use the same positive
// identification for its reassembled form as for large deferred records.
fn is_replay_receipt(item: &serde_json::Value) -> bool {
    if !item["id"].as_str().is_some_and(|id| !id.is_empty()) {
        return false;
    }
    match item["type"].as_str() {
        Some("CommandExecution" | "McpToolCall" | "FileChange") => true,
        Some("ImageView") => item["path"].is_string(),
        Some("WebSearch") => item["query"].is_string() || item["action"].is_object(),
        Some("FunctionCallOutput") => item["name"].is_string() && item["output"].is_string(),
        Some("Extension") => match item["kind"].as_str() {
            Some("web.search") => item["action"].is_object() && item["results"].is_array(),
            Some("clock.sleep") => item["durationMs"].is_u64(),
            _ => false,
        },
        Some("Reasoning") => {
            item["summary_text"].as_array().is_some_and(Vec::is_empty)
                && item["raw_content"].is_array()
        }
        Some("AgentMessage") => item["content"].as_array().is_some_and(|content| {
            matches!(content.as_slice(), [text]
                if matches!(text["type"].as_str(), Some("text" | "Text"))
                    && text["text"] == EXTERNAL_SESSION_IMPORTED)
        }),
        _ => false,
    }
}

fn generated_image(item: &serde_json::Value) -> Option<super::claude::Utterance> {
    if item["kind"] != "image_gen.generation" || item["status"] != "completed" {
        return None;
    }
    let data = item["result"].as_str()?;
    let mime = if data.starts_with("iVBORw0KGgo") {
        "image/png"
    } else if data.starts_with("/9j/") {
        "image/jpeg"
    } else if data.starts_with("UklGR") {
        "image/webp"
    } else {
        return None;
    };
    Some(super::claude::Utterance::Content {
        user: false,
        block: serde_json::json!({"type":"image","mimeType":mime,"data":data}),
    })
}

// A native web action has both its call and its outcome in one record.
// The matching WebSearch completion is a receipt, not a second invocation.
fn web_action(payload: &serde_json::Value, out: &mut Vec<super::claude::Utterance>) {
    use super::claude::Utterance;
    let Some(id) = payload["id"].as_str().filter(|id| !id.is_empty()) else {
        return;
    };
    let action = &payload["action"];
    let name = match action["type"].as_str() {
        Some("open_page" | "find_in_page") => "WebFetch",
        Some("search") | None => "WebSearch",
        _ => return,
    };
    out.push(Utterance::Tool(serde_json::json!({
        "type":"tool_use","id":id,"name":name,"input":action
    })));
    if matches!(payload["status"].as_str(), Some("completed" | "failed")) {
        out.push(Utterance::ToolDone(serde_json::json!({
            "type":"tool_result","tool_use_id":id,"is_error":payload["status"]=="failed"
        })));
    }
}

fn tool_output(content: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match content {
        Value::String(_) => content.clone(),
        Value::Array(parts) => Value::Array(
            parts
                .iter()
                .map(|part| {
                    if part["type"] == "input_image"
                        && let Some(mut image) =
                            part["image_url"].as_str().and_then(super::media::image)
                    {
                        // Model inputs belong in tool details. Only the generation
                        // event above publishes a standalone image in the transcript.
                        image["annotations"] = serde_json::json!({"audience":["assistant"]});
                        return image;
                    }
                    part.clone()
                })
                .collect(),
        ),
        _ => Value::String(content.to_string()),
    }
}

/// Read only the provider's public message field. A structured failure can
/// also carry API diagnostics and request metadata that are not screen text.
fn public_diagnostic(payload: &serde_json::Value) -> Option<super::claude::Utterance> {
    use super::claude::{DiagnosticSeverity, Utterance};
    let kind = payload["type"].as_str()?;
    let nonblank = |value: &str| !value.trim().is_empty();
    let reason = &payload["error"];
    let detail = reason["message"]
        .as_str()
        .or_else(|| reason.as_str())
        .filter(|s| nonblank(s));
    let message = payload["message"].as_str().filter(|s| nonblank(s));
    let (severity, text) = match kind {
        "warning" => (DiagnosticSeverity::Warning, message?),
        "error" => (DiagnosticSeverity::Error, message.or(detail)?),
        "turn_failed" => (DiagnosticSeverity::Error, detail.or(message)?),
        "task_complete" | "turn_complete" | "turn_aborted" => (DiagnosticSeverity::Error, detail?),
        _ => return None,
    };
    Some(Utterance::Diagnostic {
        severity,
        text: text.to_owned(),
    })
}

/// Codex paints these standalone links as paths relative to the project.
/// Format them before clipping the sidebar line, without changing replay.
fn sidebar_said(path: &Path, bytes: &[u8]) -> Option<String> {
    fn citation(line: &str) -> Option<&str> {
        let (file, purpose) = line
            .strip_prefix(":codex-file-citation{path=\"")?
            .strip_suffix("\"}")?
            .split_once("\" purpose=\"")?;
        (!file.is_empty() && !purpose.is_empty() && !file.contains('"') && !purpose.contains('"'))
            .then_some(file)
    }
    super::claude::said_in(bytes, utterances_of, |text| {
        if !text.contains(":codex-file-citation{") {
            return khor_core::plain(text);
        }
        let cwd = std::cell::LazyCell::new(|| read_meta(path).and_then(|m| m.cwd));
        text.lines()
            .map(|line| {
                let Some(file) = citation(line) else {
                    return khor_core::plain(line);
                };
                cwd.as_deref()
                    .and_then(|root| Path::new(file).strip_prefix(root).ok())
                    .and_then(Path::to_str)
                    .filter(|relative| !relative.is_empty())
                    .unwrap_or(file)
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Only source-proven public message semantics travel with the visible block.
fn public_message(text: String, phase: Option<&str>, id: Option<&str>) -> super::claude::Utterance {
    use super::claude::Utterance;
    let kind = match phase {
        Some("commentary") => "commentary",
        Some("partial_answer") => "partial_answer",
        Some("final_answer") => "final_answer",
        Some("reasoning_summary") => "reasoning_summary",
        _ => return Utterance::Agent(text),
    };
    Utterance::Content {
        user: false,
        block: serde_json::json!({"type":"text","text":text,
        "_meta":{"io.khor.message":{"source":"codex-rollout","kind":kind,"id":id}}}),
    }
}

fn push_public_message(
    out: &mut Vec<super::claude::Utterance>,
    external: &mut super::claude::ExternalAgentMarkers,
    text: String,
    phase: Option<&str>,
    id: Option<&str>,
) {
    if let Some(markers) = super::claude::external_agent_markers(&text, external) {
        out.extend(markers);
    } else {
        out.push(public_message(text, phase, id));
    }
}

/// The rollout's lines as the shared replay shapes — **the one place
/// codex's file format is read**, so the whole record and a followed
/// tail cannot drift into two readings of the same bytes.
///
/// `event_msg` lines carry legacy or paginated visible messages;
/// tool acts are the `response_item` call lines. Reasoning is not replayed.
pub(crate) fn utterances_of(text: &str) -> Vec<super::claude::Utterance> {
    use super::claude::Utterance;
    let mut out = Vec::new();
    let mut external = super::claude::ExternalAgentMarkers::default();
    for line in text.lines() {
        {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            match v["type"].as_str() {
                Some("event_msg") => {
                    let p = &v["payload"];
                    if let Some(diagnostic) = public_diagnostic(p) {
                        out.push(diagnostic);
                        continue;
                    }
                    match (p["type"].as_str(), p["message"].as_str()) {
                        (Some("user_message"), Some(m)) => out.push(Utterance::User(m.to_owned())),
                        (Some("agent_message"), Some(m)) if m != EXTERNAL_SESSION_IMPORTED => {
                            push_public_message(
                                &mut out,
                                &mut external,
                                m.to_owned(),
                                p["phase"].as_str(),
                                p["id"].as_str(),
                            );
                        }
                        (Some("item_completed"), _) => {
                            let item = &p["item"];
                            let kind = item["type"].as_str();
                            if kind == Some("Extension") {
                                out.extend(generated_image(item));
                            }
                            if kind == Some("ContextCompaction")
                                && let Some(id) = item["id"].as_str().filter(|id| !id.is_empty())
                            {
                                out.push(Utterance::Compaction(id.to_owned()));
                            }
                            if matches!(kind, Some("UserMessage" | "AgentMessage")) {
                                let text = item["content"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter(|c| matches!(c["type"].as_str(), Some("text" | "Text")))
                                    .filter_map(|c| c["text"].as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                if !text.is_empty()
                                    && !(kind == Some("AgentMessage")
                                        && text == EXTERNAL_SESSION_IMPORTED)
                                {
                                    if kind == Some("UserMessage") {
                                        out.push(Utterance::User(text));
                                    } else {
                                        push_public_message(
                                            &mut out,
                                            &mut external,
                                            text,
                                            item["phase"].as_str(),
                                            item["id"].as_str(),
                                        );
                                    }
                                }
                                for content in item["content"].as_array().into_iter().flatten() {
                                    if matches!(
                                        content["type"].as_str(),
                                        Some("image" | "Image" | "input_image")
                                    ) && let Some(block) =
                                        content["image_url"].as_str().and_then(super::media::image)
                                    {
                                        out.push(Utterance::Content {
                                            user: kind == Some("UserMessage"),
                                            block,
                                        });
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Some("response_item") => {
                    let p = &v["payload"];
                    if p["type"] == "web_search_call" {
                        web_action(p, &mut out);
                    } else if let Some(name) = tool_call_name(p) {
                        let input = decoded_tool_input(p);
                        // Shaped as claude's `tool_use` block so
                        // that both vendors' pasts go through the
                        // one translation (`cagent::said`). codex
                        // records an id and arguments under its own
                        // names; they are carried across rather
                        // than dropped, so an opened line shows
                        // what was actually run here too.
                        out.push(Utterance::Tool(serde_json::json!({
                            "type": "tool_use",
                            "id": p["call_id"].as_str().unwrap_or(name),
                            "name": name,
                            "input": input,
                        })));
                    } else if matches!(
                        p["type"].as_str(),
                        Some(
                            "function_call_output"
                                | "custom_tool_call_output"
                                | "local_shell_call_output"
                        )
                    ) {
                        if let Some(id) = p["call_id"].as_str() {
                            let decoded = p["output"].as_str().and_then(|text| {
                                serde_json::from_str::<serde_json::Value>(text).ok()
                            });
                            let output = decoded
                                .as_ref()
                                .filter(|value| value.get("output").is_some())
                                .unwrap_or(&p["output"]);
                            let content = output.get("output").unwrap_or(output);
                            let failed = p["is_error"].as_bool() == Some(true)
                                || p["status"] == "failed"
                                || p["exit_code"]
                                    .as_i64()
                                    .or_else(|| output["metadata"]["exit_code"].as_i64())
                                    .is_some_and(|code| code != 0);
                            out.push(Utterance::ToolDone(serde_json::json!({
                                "type":"tool_result","tool_use_id":id,"is_error":failed,
                                "content":tool_output(content)
                            })));
                        }
                    } else if p["type"] == "reasoning" {
                        // Raw content and encrypted_content are never display data.
                        for summary in p["summary"].as_array().into_iter().flatten() {
                            if matches!(summary["type"].as_str(), Some("summary_text" | "text"))
                                && let Some(text) =
                                    summary["text"].as_str().filter(|s| !s.trim().is_empty())
                            {
                                out.push(public_message(
                                    text.to_owned(),
                                    Some("reasoning_summary"),
                                    p["id"].as_str(),
                                ));
                            }
                        }
                    } else if p["type"] == "message" {
                        for content in p["content"].as_array().into_iter().flatten() {
                            if p["role"] == "assistant"
                                && content["type"] == "refusal"
                                && let Some(text) =
                                    content["refusal"].as_str().filter(|s| !s.trim().is_empty())
                            {
                                out.push(Utterance::Agent(text.to_owned()));
                            }
                            if matches!(
                                content["type"].as_str(),
                                Some("input_image" | "output_image")
                            ) && let Some(block) =
                                content["image_url"].as_str().and_then(super::media::image)
                            {
                                out.push(Utterance::Content {
                                    user: p["role"] == "user",
                                    block,
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// Both normal replay and bounded scaffold preparation select the same
/// recorded input. A null arguments field deliberately falls back to input.
fn tool_call_name(payload: &serde_json::Value) -> Option<&str> {
    matches!(
        payload["type"].as_str(),
        Some("custom_tool_call" | "function_call" | "local_shell_call")
    )
    .then(|| payload["name"].as_str())
    .flatten()
}
fn tool_input_field(payload: &serde_json::Value) -> Option<(&'static str, &serde_json::Value)> {
    payload
        .get("arguments")
        .filter(|value| !value.is_null())
        .map(|value| ("arguments", value))
        .or_else(|| payload.get("input").map(|value| ("input", value)))
}
fn decoded_tool_input(payload: &serde_json::Value) -> serde_json::Value {
    decoded_tool_input_state(payload).0
}
fn decoded_tool_input_state(payload: &serde_json::Value) -> (serde_json::Value, bool) {
    let input = tool_input_field(payload).map(|(_, value)| value);
    if let Some(decoded) = input
        .and_then(|value| value.as_str())
        .and_then(|text| serde_json::from_str(text).ok())
    {
        return (decoded, true);
    }
    (input.cloned().unwrap_or(serde_json::Value::Null), false)
}
/// A long encoded input must first prepare its inner JSON with the same
/// bounded lexer. This is a field-selection fact, not a second vendor parser.
pub(crate) fn scaffold_json_input(value: &serde_json::Value) -> Option<(String, bool)> {
    let payload = &value["payload"];
    if value["type"].as_str() != Some("response_item") {
        return None;
    }
    tool_call_name(payload)?;
    let (field, input) = tool_input_field(payload)?;
    input.as_str()?;
    Some((
        format!("/payload/{field}"),
        decoded_tool_input_state(payload).1,
    ))
}

/// This vendor's name, which is also the category its rows carry — and,
/// since `crate::usage`, the category its spending carries too. Named
/// once for the reason [`super::claude::VENDOR`] gives: two spellings of
/// one vendor put one session in two groups, and nothing would report an
/// error about it.
pub const VENDOR: &str = "codex";

impl Adaptor for Codex {
    fn vendor(&self) -> &'static str {
        VENDOR
    }

    fn sweep(&self, procs: &Procs) -> Sweep {
        let mut sweep = Sweep::default();
        // The process table is the whole machine's, while the root is
        // this node's. When khor is not pointed at a codex home at all —
        // a second instance, a test — the codex running over there is
        // none of its business, and counting it would report "khor
        // cannot read this vendor" when the truth is "khor is not
        // looking at it".
        if !self.root.join("sessions").is_dir() && !self.root.join("thread-writer-locks").is_dir() {
            return sweep;
        }
        let locks = self.root.join("thread-writer-locks");
        match std::fs::metadata(&locks) {
            Ok(meta) if meta.is_dir() => return self.sweep_writers(&locks, procs),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => {
                sweep.unmapped += 1;
                return sweep;
            }
        }
        let live = procs.named(PROCESS_NAME);
        if live.is_empty() {
            // Nothing running means nothing to show. The transcripts on
            // disk are history and history is not a row.
            return sweep;
        }
        let rollouts = self.rollouts();
        let delegated = self.delegated_thread_ids();
        let mut taken: Vec<&Path> = Vec::new();
        for (pid, proc) in live {
            let (rollout, meta) = match self.rollout_of(proc, &rollouts, &taken, &delegated) {
                Join::Session(r, m) => (r, m),
                // A host, not a session (`Join::NoSession`).
                Join::NoSession => continue,
                // A codex is running and khor cannot read the session it
                // started: an old-format transcript, a layout change.
                // Counted, never guessed at.
                Join::Unreadable => {
                    sweep.unmapped += 1;
                    continue;
                }
            };
            taken.push(&rollout.path);
            let reading = discovered_state(&rollout.path, rollout.started_ms);
            let (word, at_ms) = reading.unwrap_or((State::Idle, rollout.started_ms));
            sweep.rows.push(Sighting {
                state_pending: reading.is_none(),
                vendor_session_id: meta.session_id.clone(),
                title: title_of(meta.cwd.as_deref()),
                word,
                at_ms,
                // Only the legacy join can identify a process.
                pids: vec![pid],
                // The rollout's own first line, already read for the
                // title one field up.
                cwd: meta.cwd,
            });
        }
        sweep
    }
}

impl Codex {
    fn sweep_writers(&self, locks: &Path, _procs: &Procs) -> Sweep {
        let mut sweep = Sweep::default();
        // Surface access failures instead of silently showing an idle machine.
        if std::fs::read_dir(locks).is_err() {
            sweep.unmapped += 1;
            return sweep;
        }
        let mut rollout_ids = std::collections::BTreeSet::new();
        let delegated = self.delegated_thread_ids();
        for rollout in self.rollouts() {
            let Some(id) = rollout
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(uuid_in_name)
            else {
                continue;
            };
            rollout_ids.insert(id.to_owned());
            match writer_owned(&locks.join(format!("{id}.lock"))) {
                Ok(false) => continue,
                Err(_) => {
                    sweep.unmapped += 1;
                    continue;
                }
                Ok(true) => {}
            }
            let Some(meta) = read_meta(&rollout.path).filter(|meta| meta.session_id == id) else {
                sweep.unmapped += 1;
                continue;
            };
            // Keep the ID in rollout_ids so the lock-only pass cannot
            // reintroduce a child as a pending terminal selection.
            if meta.is_subagent || delegated.contains(id) {
                continue;
            }
            let reading = discovered_state(&rollout.path, rollout.started_ms);
            let (word, at_ms) = reading.unwrap_or((State::Idle, rollout.started_ms));
            sweep
                .terminal_rollouts
                .insert(meta.session_id.clone(), rollout.path);
            sweep.terminal_threads.push(meta.session_id.clone());
            sweep.rows.push(Sighting {
                state_pending: reading.is_none(),
                vendor_session_id: meta.session_id.clone(),
                title: title_of(meta.cwd.as_deref()),
                word,
                at_ms,
                pids: Vec::new(),
                cwd: meta.cwd,
            });
        }
        // A new TUI thread can own its writer before its first rollout is
        // materialized. Do not invent a row yet; native selection must name it.
        if let Ok(entries) = std::fs::read_dir(locks) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(id) = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|id| id.len() == 36 && crate::codex_terminal::metadata_title(id))
                else {
                    continue;
                };
                if path.extension().and_then(|s| s.to_str()) != Some("lock")
                    || rollout_ids.contains(id)
                    || delegated.contains(id)
                {
                    continue;
                }
                match writer_owned(&path) {
                    Ok(true) => sweep.pending_threads.push(id.to_owned()),
                    Ok(false) => {}
                    Err(_) => sweep.unmapped += 1,
                }
            }
        }
        // A writer proves thread liveness, never which terminal selected it.
        // A native title may bind it later in codex_terminal::select.
        sweep
    }
}

/// Probe an existing lock without waiting or changing its contents. Shared
/// probes do not conflict with other observers; Codex holds an exclusive lock.
fn writer_owned(path: &Path) -> std::io::Result<bool> {
    if !path.try_exists()? {
        return Ok(false);
    }
    // Codex checks its writer lock while holding this coordination lock.
    // Join that protocol so our short shared probe cannot make a concurrent
    // resume/create fail with "thread already has an active rollout writer".
    let coordination = std::fs::File::open(path.with_file_name(".coordination.lock"))?;
    match coordination.khor_try_lock_shared() {
        Ok(()) => {}
        Err(FileTryLockError::WouldBlock) => return Err(std::io::ErrorKind::WouldBlock.into()),
        Err(FileTryLockError::Error(e)) => return Err(e),
    }
    let _coordination = FileLease::from_locked(coordination);
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    match file.khor_try_lock_shared() {
        Ok(()) => file.khor_unlock().map(|()| false),
        Err(FileTryLockError::WouldBlock) => Ok(true),
        Err(FileTryLockError::Error(e)) => Err(e),
    }
}

/// The first line of a rollout: what session this is.
struct Meta {
    session_id: String,
    cwd: Option<String>,
    is_subagent: bool,
    is_exec: bool,
}

fn session_meta_id(payload: &serde_json::Value) -> Option<&str> {
    payload["id"]
        .as_str()
        .or_else(|| payload["session_id"].as_str())
        .filter(|id| !id.is_empty())
}

pub(crate) fn is_compressed(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "zst")
}

/// Resolve the directory from the exact file selected by a read-only
/// observation, including an archived rollout or a decompressed snapshot.
pub(crate) fn history_cwd(path: &Path, id: &str) -> Option<PathBuf> {
    let meta = read_meta(path)?;
    if meta.session_id != id {
        return None;
    }
    meta.cwd.map(PathBuf::from)
}

fn read_meta(path: &Path) -> Option<Meta> {
    use std::io::{BufRead, BufReader, Read};
    let file = std::fs::File::open(path).ok()?;
    let mut reader: Box<dyn BufRead> = if is_compressed(path) {
        // Bound compressed input too, including a run of empty frames.
        let input = BufReader::new(file.take(3 * 1024 * 1024));
        Box::new(BufReader::new(super::packed_reader(input).ok()?))
    } else {
        Box::new(BufReader::new(file))
    };
    let mut first = String::new();
    let bounded = is_compressed(path)
        || path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(uuid_in_name)
            .is_some_and(history_v4);
    if bounded {
        reader
            .by_ref()
            .take(1024 * 1024)
            .read_line(&mut first)
            .ok()?;
        if !first.ends_with('\n') {
            return None;
        }
    } else {
        reader.read_line(&mut first).ok()?;
    }
    let mut meta = parse_meta(&first)?;
    if !meta.is_subagent {
        meta.is_subagent = delegated_bootstrap(reader, &meta.session_id);
    }
    Some(meta)
}

// Injected startup context uses the user role. Match complete blocks only,
// including the TUI variant with no workspace path in the heading.
fn bootstrap_context(text: &str) -> bool {
    let text = text.trim();
    if text == "<environment_context/>"
        || text.starts_with("<environment_context>") && text.ends_with("</environment_context>")
    {
        return true;
    }
    let Some((heading, body)) = text.split_once('\n') else {
        return false;
    };
    let heading = heading.trim_end();
    (heading == "# AGENTS.md instructions" || heading.starts_with("# AGENTS.md instructions for "))
        && body.trim_start().starts_with("<INSTRUCTIONS>")
        && body.ends_with("</INSTRUCTIONS>")
}

/// Some Codex TUI versions inherit a user header and omit the SQLite spawn
/// edge. Their initial create_thread receipt still identifies the parent.
/// Stop at real activity so a parent's later receipt cannot hide that parent.
fn delegated_bootstrap(reader: impl std::io::BufRead, native: &str) -> bool {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::new(reader.take(512 * 1024));
    let mut line = String::new();
    for _ in 0..64 {
        line.clear();
        if reader.read_line(&mut line).ok().is_none_or(|n| n == 0) || !line.ends_with('\n') {
            return false;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
            return false;
        };
        let p = &value["payload"];
        let receipt = if value["type"] == "response_item" && p["type"] == "function_call_output" {
            Some(p)
        } else if value["type"] == "event_msg"
            && p["type"] == "item_completed"
            && p["item"]["type"] == "FunctionCallOutput"
        {
            Some(&p["item"])
        } else {
            None
        };
        if let Some(receipt) = receipt {
            if receipt["namespace"] != "codex_tui" || receipt["name"] != "create_thread" {
                return false;
            }
            let Some(output) = receipt["output"].as_str() else {
                return false;
            };
            let Some(body) = output
                .trim()
                .strip_prefix("<codex_delegation>")
                .and_then(|s| s.strip_suffix("</codex_delegation>"))
            else {
                return false;
            };
            let Some((parent, input)) = body
                .trim()
                .strip_prefix("<source_thread_id>")
                .and_then(|s| s.split_once("</source_thread_id>"))
            else {
                return false;
            };
            return parent != native
                && parent.len() == 36
                && parent.bytes().enumerate().all(|(index, byte)| match index {
                    8 | 13 | 18 | 23 => byte == b'-',
                    _ => byte.is_ascii_hexdigit(),
                })
                && (uuid_v7_ms(parent).is_some() || history_v4(parent))
                && input
                    .trim()
                    .strip_prefix("<input>")
                    .and_then(|s| s.strip_suffix("</input>"))
                    .is_some();
        }
        if value["type"] == "response_item" && p["type"] == "message" && p["role"] == "user" {
            let context = p["content"].as_array().is_some_and(|parts| {
                !parts.is_empty()
                    && parts.iter().all(|part| {
                        part["type"] == "input_text"
                            && part["text"].as_str().is_some_and(bootstrap_context)
                    })
            });
            if !context {
                return false;
            }
        }
        let activity = if value["type"] == "event_msg" {
            matches!(p["type"].as_str(), Some("user_message" | "agent_message"))
                || p["type"] == "item_completed"
                    && matches!(
                        p["item"]["type"].as_str(),
                        Some(
                            "UserMessage"
                                | "AgentMessage"
                                | "Reasoning"
                                | "CommandExecution"
                                | "McpToolCall"
                        )
                    )
        } else if value["type"] == "response_item" {
            matches!(
                p["type"].as_str(),
                Some("function_call" | "custom_tool_call" | "local_shell_call" | "reasoning")
            ) || p["type"] == "message" && p["role"] == "assistant"
        } else {
            false
        };
        if activity {
            return false;
        }
    }
    false
}

pub(crate) fn matches_header(first: &str, native: &str) -> bool {
    parse_meta(first).is_some_and(|meta| meta.session_id == native)
}

fn parse_meta(first: &str) -> Option<Meta> {
    let v: serde_json::Value = serde_json::from_str(first).ok()?;
    // The older format's first line has no envelope at all; refusing by
    // type here is what keeps those files from being half-read.
    if v["type"].as_str() != Some("session_meta") {
        return None;
    }
    let p = &v["payload"];
    let id = session_meta_id(p)?;
    if history_v4(id) {
        // Only an explicit thread ID and dated envelope qualify. A shared
        // session_id alone cannot establish the original thread.
        if p["id"].as_str() != Some(id) {
            return None;
        }
        v["timestamp"].as_str()?.parse::<jiff::Timestamp>().ok()?;
    }
    Some(Meta {
        session_id: id.to_owned(),
        cwd: p["cwd"].as_str().map(str::to_owned),
        // originator is inherited by spawned threads. The source records
        // that role explicitly, independently of the shared session_id.
        is_exec: p["source"] == "exec" && p["originator"] == "codex_exec",
        is_subagent: !p["source"]["subagent"].is_null()
            || p["source"] == "subagent"
            || matches!(
                p["thread_source"].as_str(),
                Some("subagent" | "guardian_review")
            ),
    })
}

// Discovery is called by both the list and background recording. Reading the
// entire rollout into a String and materializing every JSON value on each call
// made a 666 MiB rollout exhaust application memory (2026-10-22). Only these
// small fields are needed; serde skips tool results, images and context without
// constructing their strings or object trees.
#[derive(serde::Deserialize, Default)]
struct StateRecord {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    timestamp: Option<String>,
    #[serde(default)]
    payload: StatePayload,
}

#[derive(serde::Deserialize, Default)]
struct StatePayload {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    error: Option<serde::de::IgnoredAny>,
}

/// A streaming view of exactly one JSONL record, including its terminator.
/// Even a multi-megabyte line never becomes a multi-megabyte allocation.
struct StateLine<'a, R> {
    reader: &'a mut R,
    bytes: u64,
    complete: bool,
    chunk_left: usize,
}

impl<R: std::io::BufRead> std::io::Read for StateLine<'_, R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.complete || out.is_empty() {
            return Ok(0);
        }
        let buf = self.reader.fill_buf()?;
        if self.chunk_left == 0 {
            self.chunk_left = buf
                .iter()
                .position(|b| *b == b'\n')
                .map_or(buf.len(), |i| i + 1);
        }
        let n = self.chunk_left.min(out.len());
        out[..n].copy_from_slice(&buf[..n]);
        self.complete = n > 0 && buf[n - 1] == b'\n';
        self.reader.consume(n);
        self.chunk_left -= n;
        self.bytes += n as u64;
        Ok(n)
    }
}

struct StateCursor {
    metadata: std::fs::Metadata,
    upto: u64,
    // Earlier bytes remain unknown until a bounded backward refresh finds
    // the last state event or reaches the start of the rollout.
    prefix: Option<u64>,
    word: Option<(State, Option<i64>)>,
    answer: Option<(State, Option<i64>)>,
    used: std::time::Instant,
    #[cfg(test)]
    scanned: u64,
}

fn same_rollout(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (a.dev(), a.ino()) == (b.dev(), b.ino())
    }
    #[cfg(not(unix))]
    {
        a.created().ok() == b.created().ok()
    }
}

#[derive(Default)]
struct StateCache {
    cursors: std::collections::HashMap<PathBuf, StateCursor>,
    last_read_succeeded: bool,
}

impl StateCache {
    fn read(&mut self, path: &Path) -> Option<(State, i64)> {
        self.last_read_succeeded = false;
        self.read_inner(path)
    }

    fn read_inner(&mut self, path: &Path) -> Option<(State, i64)> {
        use std::io::{BufRead, Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(path).ok()?;
        let metadata = file.metadata().ok()?;
        let previous = self
            .cursors
            .get_mut(path)
            .filter(|c| same_rollout(&c.metadata, &metadata));
        if let Some(c) = previous.as_ref()
            && c.metadata.len() == metadata.len()
            && c.metadata.modified().ok() == metadata.modified().ok()
        {
            let c = self.cursors.get_mut(path)?;
            c.used = std::time::Instant::now();
            #[cfg(test)]
            {
                c.scanned = 0;
            }
            self.last_read_succeeded = true;
            return c
                .answer
                .and_then(|(w, at)| Some((w, at.or_else(|| mtime_ms(path))?)));
        }
        // Cold/open discovery reads a recent bounded window. A missing state
        // stays unknown while an isolated background reader fills the prefix.
        const WINDOW: u64 = 1024 * 1024;
        let previous = previous.filter(|c| metadata.len() > c.metadata.len());
        let end = metadata.len();
        let incremental = previous.as_ref().filter(|c| end - c.upto <= WINDOW);
        let from = incremental.map_or(end.saturating_sub(WINDOW), |c| c.upto);
        let mut word = incremental.and_then(|c| c.word);
        let mut prefix = incremental.and_then(|c| c.prefix);
        file.seek(SeekFrom::Start(from)).ok()?;
        let mut reader = std::io::BufReader::new(file.take(end - from));
        let mut upto = from;
        if incremental.is_none() && from > 0 {
            // Discard the first fragment without allocating a huge tool result.
            loop {
                let chunk = reader.fill_buf().ok()?;
                if chunk.is_empty() {
                    break;
                }
                let newline = chunk.iter().position(|b| *b == b'\n');
                let consumed = newline.map_or(chunk.len(), |i| i + 1);
                reader.consume(consumed);
                upto += consumed as u64;
                if newline.is_some() {
                    break;
                }
            }
            prefix = Some(from);
        }
        let mut provisional = None;
        #[cfg(test)]
        let mut scanned = 0;
        loop {
            let mut line = StateLine {
                reader: &mut reader,
                bytes: 0,
                complete: false,
                chunk_left: 0,
            };
            let record = serde_json::from_reader::<_, StateRecord>(&mut line).ok();
            // Malformed records must not prevent later valid state events.
            std::io::copy(&mut line, &mut std::io::sink()).ok()?;
            #[cfg(test)]
            {
                scanned += line.bytes;
            }
            if line.bytes == 0 {
                break;
            }
            if let Some(r) = record.filter(|r| r.kind == "event_msg")
                && let Some(mut w) = word_of(&r.payload.kind)
            {
                if matches!(
                    r.payload.kind.as_str(),
                    "turn_aborted" | "task_complete" | "turn_complete"
                ) && r.payload.error.is_some()
                {
                    w = State::Errored;
                }
                let at = r
                    .timestamp
                    .and_then(|t| t.parse::<jiff::Timestamp>().ok())
                    .map(|t| t.as_millisecond());
                if line.complete {
                    word = Some((w, at));
                } else {
                    provisional = Some((w, at));
                }
            }
            if !line.complete {
                break;
            }
            upto += line.bytes;
        }
        let answer = provisional.or(word);
        if word.is_some() {
            prefix = None;
        }
        if from == 0 && incremental.is_none() {
            prefix = None;
        }
        // One process normally sees a handful of active threads. Old paths
        // must not turn a long-running registry into another unbounded cache.
        if self.cursors.len() >= 256
            && !self.cursors.contains_key(path)
            && let Some(old) = self
                .cursors
                .iter()
                .min_by_key(|(_, c)| c.used)
                .map(|(p, _)| p.clone())
        {
            self.cursors.remove(&old);
        }
        self.cursors.insert(
            path.to_owned(),
            StateCursor {
                metadata,
                upto,
                prefix,
                word,
                answer,
                used: std::time::Instant::now(),
                #[cfg(test)]
                scanned,
            },
        );
        self.last_read_succeeded = true;
        answer.and_then(|(w, at)| Some((w, at.or_else(|| mtime_ms(path))?)))
    }
}

struct SnapshotSpeech {
    at_ms: i64,
    metadata: std::fs::Metadata,
    latest: String,
    said: Option<String>,
}

#[derive(Default)]
struct StateSlot {
    cache: std::sync::Mutex<StateCache>,
    snapshot: std::sync::Mutex<Option<SnapshotSpeech>>,
    scanning: std::sync::atomic::AtomicBool,
}

// The registry lock covers lookup only; each file has an independent cursor.
fn state_cache(path: &Path) -> std::sync::Arc<StateSlot> {
    type Slot = std::sync::Arc<StateSlot>;
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Slot>>> =
        std::sync::OnceLock::new();
    let mut entries = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if !entries.contains_key(path) && entries.len() >= 256 {
        if let Some(old) = entries
            .iter()
            .find(|(_, slot)| std::sync::Arc::strong_count(slot) == 1)
            .map(|(path, _)| path.clone())
        {
            entries.remove(&old);
        }
    }
    entries.entry(path.to_owned()).or_default().clone()
}

#[cfg(test)]
fn last_word(path: &Path) -> Option<(State, i64)> {
    state_cache(path)
        .cache
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .read(path)
}

// Walk complete JSONL boundaries backwards using a fixed buffer. The newest
// useful event usually precedes a large tool-result record; locating its start
// requires reading bytes but never parsing all older history or buffering a line.
fn newest_state_cursor(path: &Path) -> Option<StateCursor> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let end = metadata.len();
    let mut offset = end;
    let mut line_end = end;
    let mut upto = None;
    let mut provisional = None;
    let mut word = None;
    let mut buffer = [0u8; 64 * 1024];
    'scan: while offset > 0 {
        let start = offset.saturating_sub(buffer.len() as u64);
        let len = (offset - start) as usize;
        file.seek(SeekFrom::Start(start)).ok()?;
        file.read_exact(&mut buffer[..len]).ok()?;
        for index in (0..len).rev() {
            if buffer[index] != b'\n' {
                continue;
            }
            let after = start + index as u64 + 1;
            upto.get_or_insert(after);
            if after < line_end {
                if let Some(event) = state_in_range(&mut file, after, line_end)? {
                    if line_end == end && upto == Some(after) {
                        provisional = Some(event);
                    } else {
                        word = Some(event);
                        break 'scan;
                    }
                }
                line_end = after;
            }
        }
        offset = start;
    }
    if word.is_none() && line_end > 0 {
        if let Some(event) = state_in_range(&mut file, 0, line_end)? {
            if upto.is_none() {
                provisional = Some(event);
            } else {
                word = Some(event);
            }
        }
    }
    let after = file.metadata().ok()?;
    if after.len() < end
        || (after.len() == end && after.modified().ok() != metadata.modified().ok())
    {
        return None;
    }
    Some(StateCursor {
        metadata,
        upto: upto.unwrap_or(0),
        prefix: None,
        word,
        answer: provisional.or(word),
        used: std::time::Instant::now(),
        #[cfg(test)]
        scanned: end - offset,
    })
}

// Read just the discriminator first. Returning early from this visitor avoids
// parsing megabytes of irrelevant response_item payload after its type field.
fn state_in_range(
    file: &mut std::fs::File,
    start: u64,
    end: u64,
) -> Option<Option<(State, Option<i64>)>> {
    use std::io::{Read, Seek, SeekFrom};
    struct EventKind<'a>(&'a mut Option<bool>);
    impl<'de> serde::de::Visitor<'de> for EventKind<'_> {
        type Value = ();
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("record object")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            while let Some(key) = map.next_key::<String>()? {
                if key == "type" {
                    *self.0 = Some(map.next_value::<String>()? == "event_msg");
                    // A successful map visitor must consume its closing brace.
                    // Abort explicitly after capturing the discriminator so a
                    // large irrelevant payload is never traversed here.
                    return Err(serde::de::Error::custom("state discriminator captured"));
                }
                map.next_value::<serde::de::IgnoredAny>()?;
            }
            Ok(())
        }
    }
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut reader = std::io::BufReader::new((&mut *file).take(end - start));
    let mut decoder = serde_json::Deserializer::from_reader(&mut reader);
    let mut captured = None;
    let result = serde::de::Deserializer::deserialize_map(&mut decoder, EventKind(&mut captured));
    if result.as_ref().is_err_and(serde_json::Error::is_io) {
        return None;
    }
    if captured != Some(true) {
        return Some(None);
    }
    file.seek(SeekFrom::Start(start)).ok()?;
    let reader = std::io::BufReader::new((&mut *file).take(end - start));
    let record = match serde_json::from_reader::<_, StateRecord>(reader) {
        Ok(record) if record.kind == "event_msg" => record,
        Err(error) if error.is_io() => return None,
        _ => return Some(None),
    };
    let Some(mut state) = word_of(&record.payload.kind) else {
        return Some(None);
    };
    if matches!(
        record.payload.kind.as_str(),
        "turn_aborted" | "task_complete" | "turn_complete"
    ) && record.payload.error.is_some()
    {
        state = State::Errored;
    }
    let at = record
        .timestamp
        .and_then(|time| time.parse::<jiff::Timestamp>().ok())
        .map(|time| time.as_millisecond());
    Some(Some((state, at)))
}

fn merge_state_prefix(cache: &mut StateCache, path: &Path, fresh: StateCursor) {
    if cache.cursors.get(path).is_some_and(|current| {
        current.prefix.is_some()
            && same_rollout(&current.metadata, &fresh.metadata)
            && (current.metadata.len() != fresh.metadata.len()
                || current.metadata.modified().ok() == fresh.metadata.modified().ok())
    }) {
        // Retain the scanned snapshot even if this rollout grew meanwhile.
        // The next foreground read validates and resumes its append cursor.
        cache.cursors.insert(path.to_owned(), fresh);
    }
}

fn fill_state_prefix(path: &Path, slot: &std::sync::Arc<StateSlot>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static RUNNING: AtomicUsize = AtomicUsize::new(0);
    if slot.scanning.swap(true, Ordering::AcqRel) {
        return;
    }
    if RUNNING
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n < 2).then_some(n + 1)
        })
        .is_err()
    {
        slot.scanning.store(false, Ordering::Release);
        return;
    }
    let path = path.to_owned();
    let worker_slot = slot.clone();
    let result = std::thread::Builder::new()
        .name("codex-state-prefix".into())
        .spawn(move || {
            if let Some(fresh) = newest_state_cursor(&path) {
                let mut cache = worker_slot.cache.lock().unwrap_or_else(|p| p.into_inner());
                merge_state_prefix(&mut cache, &path, fresh);
            }
            worker_slot.scanning.store(false, Ordering::Release);
            RUNNING.fetch_sub(1, Ordering::AcqRel);
        });
    if result.is_err() {
        slot.scanning.store(false, Ordering::Release);
        RUNNING.fetch_sub(1, Ordering::AcqRel);
    }
}

fn discovered_state(path: &Path, started_ms: i64) -> Option<(State, i64)> {
    let slot = state_cache(path);
    let mut cache = slot.cache.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(word) = cache.read(path) {
        return Some(word);
    }
    if !cache.last_read_succeeded {
        return None;
    }
    let cursor = cache.cursors.get(path)?;
    if cursor.prefix.is_none() {
        return Some((State::Idle, started_ms));
    }
    drop(cache);
    fill_state_prefix(path, &slot);
    None
}

fn mtime_ms(path: &Path) -> Option<i64> {
    let m = std::fs::metadata(path).ok()?.modified().ok()?;
    let d = m.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(d.as_millis() as i64)
}

/// A codex session's title is its working directory's name — the
/// transcript carries no session name of its own the way claude's status
/// file does.
fn title_of(cwd: Option<&str>) -> String {
    cwd.and_then(|c| Path::new(c).file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| PROCESS_NAME.to_owned())
}

/// Walks the `<year>/<month>/<day>` tree. Depth-capped: the layout is
/// three levels and a symlink loop under someone's home must not hang a
/// session list.
fn collect(dir: &Path, out: &mut Vec<IndexedRollout>, depth: usize, history: bool) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            collect(&path, out, depth + 1, history);
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_compressed(&path) && !history {
            continue;
        }
        let Some(id) = uuid_in_name(name) else {
            continue;
        };
        let v7_start = uuid_v7_ms(id);
        if v7_start.is_some() || (history && ft.is_file() && v4_history_name(name, id)) {
            out.push(IndexedRollout { path, v7_start });
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn atlas_exec_children_require_a_matching_parent_command() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("sessions/2026/12/12");
        std::fs::create_dir_all(&dir).unwrap();
        let id = "12345678-1234-7234-8234-123456789abc";
        let parent = "22345678-1234-7234-8234-123456789abc";
        let cwd = home.path().to_str().unwrap();
        let file = dir.join(format!("rollout-2026-12-12T10-00-00-{id}.jsonl"));
        let header = serde_json::json!({"type":"session_meta","payload":{
            "id":id,"cwd":cwd,"source":"exec","originator":"codex_exec","thread_source":"user"
        }});
        std::fs::write(&file, format!("{header}\n")).unwrap();
        let state = rusqlite::Connection::open(home.path().join("state_5.sqlite")).unwrap();
        state.execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY, cwd TEXT, source TEXT, model TEXT, created_at_ms INTEGER, updated_at_ms INTEGER, first_user_message TEXT);").unwrap();
        let prompt = "Check the referenced project for changes and report the results to the coordinating task. ".repeat(3);
        state
            .execute(
                "INSERT INTO threads VALUES(?1,?2,'exec','deepseek-flash',1000400,1002000,?3)",
                rusqlite::params![id, cwd, prompt],
            )
            .unwrap();
        state
            .execute(
                "INSERT INTO threads VALUES(?1,?2,'vscode','other',900000,1009000,'Root')",
                [parent, cwd],
            )
            .unwrap();
        let codex = Codex::at(home.path().into());
        let child = || codex.stored_sessions().subagents.contains(id);
        assert!(!child(), "exec alone is a valid standalone session");
        let history =
            rusqlite::Connection::open(home.path().join("thread_history_1.sqlite")).unwrap();
        history.execute_batch("CREATE TABLE thread_turns(thread_id TEXT,turn_id TEXT,started_at INTEGER,completed_at INTEGER,PRIMARY KEY(thread_id,turn_id));
            CREATE TABLE thread_items(thread_id TEXT,turn_id TEXT,started_at_ms INTEGER,item_type TEXT,item_json TEXT);
            CREATE INDEX idx_thread_items_by_turn_page ON thread_items(thread_id,turn_id);").unwrap();
        history
            .execute("INSERT INTO thread_turns VALUES(?1,'t',999,1002)", [parent])
            .unwrap();
        let set = |cmd: &str, time: i64, directory: &str| {
            let record = serde_json::json!({"type":"commandExecution","cwd":directory,"command":cmd,"source":"unifiedExecStartup","aggregatedOutput":prompt});
            history.execute("DELETE FROM thread_items", []).unwrap();
            history
                .execute(
                    "INSERT INTO thread_items VALUES(?1,'t',?2,'commandExecution',?3)",
                    rusqlite::params![parent, time, record.to_string()],
                )
                .unwrap();
        };
        let cmd = format!("printf '{prompt}' | codex exec --model deepseek-flash -");
        set(&cmd, 1000000, cwd);
        assert!(child());
        set(
            &format!("cd .; codex exec -m deepseek-flash '{prompt}'"),
            1000000,
            cwd,
        );
        assert!(child());
        set(&cmd, 900000, cwd);
        assert!(!child());
        set(&cmd, 1000000, "/another");
        assert!(!child());
        set(
            &cmd.replace("deepseek-flash", "deepseek-flash-other"),
            1000000,
            cwd,
        );
        assert!(!child());
        set("codex exec -m deepseek-flash 'other'", 1000000, cwd);
        assert!(!child(), "outputs are not launch arguments");
        set(
            &format!("echo 'codex exec -m deepseek-flash {prompt}'"),
            1000000,
            cwd,
        );
        assert!(!child());
    }

    #[test]
    fn external_agent_messages_use_the_shared_tool_renderer() {
        let call = serde_json::json!({
            "type":"event_msg",
            "payload":{"type":"agent_message","message":"[external_agent_tool_call: Bash]\ncommand: printf ok\n[/external_agent_tool_call]"}
        });
        let result = serde_json::json!({
            "type":"event_msg",
            "payload":{"type":"agent_message","message":"[external_agent_tool_result]\nok\n[/external_agent_tool_result]"}
        });
        let updates = utterances_of(&format!("{}\n{}", call, result))
            .into_iter()
            .filter_map(crate::cagent::replayed)
            .map(|update| serde_json::to_value(update).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0]["sessionUpdate"], "tool_call");
        assert_eq!(updates[1]["sessionUpdate"], "tool_call_update");
        assert_eq!(updates[1]["status"], "completed");
    }

    #[test]
    fn native_exec_envelopes_keep_the_literal_command_in_the_tool_title() {
        let record = serde_json::json!({"type":"response_item","payload":{
            "type":"custom_tool_call","name":"exec","call_id":"exec-call",
            "input":r#"const r=await tools.exec_command({cmd:"git status --short"});"#
        }})
        .to_string();
        let mut said = utterances_of(&record);
        let update =
            serde_json::to_value(crate::cagent::replayed(said.pop().unwrap()).unwrap()).unwrap();
        assert_eq!(update["title"], "git status --short");
        assert_eq!(
            update["name"], "exec",
            "the source tool identity is retained"
        );
        assert_eq!(update["kind"], "execute");
        assert!(
            update["rawInput"]
                .as_str()
                .unwrap()
                .contains("tools.exec_command")
        );
    }

    #[test]
    fn native_image_and_tool_output_use_the_shared_replay_semantics() {
        let image = serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user","content":[
            {"type":"input_image","image_url":"data:image/png;base64,aW1hZ2U="}
        ]}});
        let result = serde_json::json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"call-7","output":"{\"output\":\"permission denied\",\"metadata\":{\"exit_code\":1}}"}});
        let updates = utterances_of(&format!("{image}\n{result}\n"))
            .into_iter()
            .filter_map(crate::cagent::replayed)
            .map(|update| serde_json::to_value(update).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0]["content"]["type"], "image");
        assert_eq!(updates[1]["toolCallId"], "call-7");
        assert_eq!(updates[1]["status"], "failed");
        assert_eq!(
            updates[1]["content"][0]["content"]["text"],
            "permission denied"
        );
    }

    use super::*;

    fn fixture_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vendors/codex/.codex")
    }

    fn codex_proc(started_ms: i64, cwd: Option<&str>) -> Proc {
        Proc {
            name: PROCESS_NAME.into(),
            started_ms,
            cwd: cwd.map(PathBuf::from),
            ppid: None,
        }
    }

    /// A v4 uuid's leading bits are random; decoding them as a timestamp
    /// lands in the year 5657, which is exactly the kind of number that
    /// looks like data until someone joins on it.
    #[test]
    fn only_a_v7_uuid_carries_a_timestamp() {
        assert_eq!(
            uuid_v7_ms("019fd755-e464-7aaa-8aaa-aaaaaaaaaaaa"),
            Some(1_786_024_158_308)
        );
        assert_eq!(
            uuid_v7_ms("aaaaaaaa-bbbb-40cc-8ddd-eeeeeeeeeeee"),
            None,
            "v4"
        );
        assert_eq!(uuid_v7_ms("not-a-uuid"), None);
        assert_eq!(
            uuid_in_name("rollout-2026-08-06T21-49-18-019fd755-e464-7aaa-8aaa-aaaaaaaaaaaa.jsonl"),
            Some("019fd755-e464-7aaa-8aaa-aaaaaaaaaaaa")
        );
        assert_eq!(uuid_in_name("session_index.jsonl"), None);
    }

    #[test]
    fn session_import_codex_v4_is_only_an_exact_dated_history() {
        let root = tempfile::tempdir().unwrap();
        let sessions = root.path().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let codex = Codex::at(root.path().to_owned());
        let id = "aaaaaaaa-bbbb-40cc-8ddd-eeeeeeeeeeee";
        let leaf = crate::live::clean_leaf(id);
        let path = sessions.join(format!("rollout-2026-08-06T21-49-18-{id}.jsonl"));
        let meta = serde_json::json!({"timestamp":"2026-08-06T13:49:18Z","type":"session_meta",
            "payload":{"id":id,"cwd":root.path()}});
        let user = serde_json::json!({"type":"event_msg","payload":{"type":"user_message","message":"visible"}});
        let history = format!("{meta}\n{user}\n");
        std::fs::write(&path, &history).unwrap();
        assert!(codex.rollouts().is_empty());
        assert!(codex.full_session_id(&leaf).is_none());
        assert!(codex.unique_history(&leaf, None).unwrap().is_none());
        assert_eq!(codex.stored_sessions().roots[0].id, id);
        assert_eq!(
            codex.unique_history(&leaf, Some(id)).unwrap(),
            Some((id.to_owned(), path.clone()))
        );
        assert!(codex.import_matches(id, root.path()));
        assert!(!codex.import_matches(id, &sessions));
        assert_eq!(
            codex
                .import_transcript(id, root.path(), &path)
                .unwrap()
                .len(),
            1
        );
        assert!(codex.import_transcript(id, root.path(), &sessions).is_err());
        for invalid in [
            history.replace(id, "other"),
            history.replace("2026-08-06T13:49:18Z", "not-a-time"),
            history.replace("\"id\"", "\"session_id\""),
            meta.to_string(),
            format!("{}{}", " ".repeat(1024 * 1024), history),
        ] {
            std::fs::write(&path, invalid).unwrap();
            assert!(codex.stored_sessions().roots.is_empty());
            assert!(codex.unique_history(&leaf, Some(id)).unwrap().is_none());
            assert!(!codex.import_matches(id, root.path()));
            assert!(codex.rollout_path(id).is_none());
        }
        assert!(!history_v4("aaaaaaaa-bbbb-40cc-cddd-eeeeeeeeeeee"));
        assert!(!history_v4("aaaaaaaa-bbbb-40cc-8ddd-eeeeeeeeeee/"));
        assert!(!v4_history_name(&format!("rollout-noise-{id}.jsonl"), id));
        assert!(!v4_history_name(
            &format!("rollout-2026-08-06T21-49-18-{id}.jsonl.zst"),
            id
        ));
    }

    #[test]
    fn session_import_codex_archive_is_readable_only_by_exact_id_and_never_a_writer() {
        let tmp = tempfile::tempdir().unwrap();
        let codex = Codex::at(tmp.path().into());
        let id = "019fd755-e464-7aaa-8aaa-aaaaaaaaaaaa";
        let leaf = crate::live::clean_leaf(id);
        let archive = tmp.path().join("archived_sessions");
        std::fs::create_dir_all(&archive).unwrap();
        let name = format!("rollout-2026-08-06T21-49-18-{id}.jsonl");
        let path = archive.join(&name);
        let meta = serde_json::json!({"type":"session_meta","payload":{"id":id,"cwd":tmp.path()}});
        std::fs::write(&path, format!("{meta}\n")).unwrap();
        let archived = || {
            codex
                .stored_sessions()
                .roots
                .iter()
                .map(|r| r.archived)
                .collect::<Vec<_>>()
        };
        assert_eq!(archived(), vec![Some(true)]);
        assert_eq!(codex.history_index().path(id), Some(path.as_path()));
        assert_eq!(
            codex.unique_history(&leaf, Some(id)).unwrap().unwrap().1,
            path
        );
        assert!(codex.unique_history(&leaf, None).unwrap().is_none());
        assert!(!codex.import_matches(id, tmp.path()));
        assert!(codex.rollout_path(id).is_none());
        let sessions = tmp.path().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let active = sessions.join(&name);
        std::fs::rename(&path, &active).unwrap();
        let db = rusqlite::Connection::open(tmp.path().join("state_5.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT, cwd TEXT, title TEXT, archived INTEGER)")
            .unwrap();
        db.execute(
            "INSERT INTO threads VALUES(?1,?2,NULL,1)",
            [id, tmp.path().to_str().unwrap()],
        )
        .unwrap();
        assert_eq!(archived(), vec![Some(true)]);
        assert!(!codex.import_matches(id, tmp.path()));
        db.execute("UPDATE threads SET archived=0", []).unwrap();
        std::fs::copy(&active, &path).unwrap();
        assert_eq!(archived(), vec![Some(false)]);
        assert_eq!(codex.history_index().path(id), Some(active.as_path()));
        assert!(codex.import_matches(id, tmp.path()));
    }

    #[test]
    fn session_import_codex_replay_requires_matching_workspace_path_and_whole_records() {
        let root = tempfile::tempdir().unwrap();
        let sessions = root.path().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let codex = Codex::at(root.path().to_owned());
        let id = "019fd755-e464-7aaa-8aaa-aaaaaaaaaaaa";
        let path = sessions.join(format!("rollout-2026-08-06T21-49-18-{id}.jsonl"));
        let meta = serde_json::json!({"type":"session_meta","payload":{"id":id,"cwd":root.path()}});
        let user = serde_json::json!({"type":"event_msg","payload":{"type":"user_message","message":"visible"}});
        let history = format!("{meta}\n{user}\n");
        std::fs::write(&path, &history).unwrap();
        assert!(codex.import_matches(id, root.path()));
        assert!(!codex.import_matches(id, &sessions));
        assert_eq!(
            codex
                .import_transcript(id, root.path(), &path)
                .unwrap()
                .len(),
            1
        );
        assert!(codex.import_transcript(id, &sessions, &path).is_err());
        assert!(codex.import_transcript(id, root.path(), &sessions).is_err());
        for changed in [
            history.replace(id, "other"),
            format!("{history}broken\n"),
            format!("{history}{{"),
        ] {
            std::fs::write(&path, changed).unwrap();
            assert!(codex.import_transcript(id, root.path(), &path).is_err());
        }
    }

    #[test]
    fn packed_history_is_never_a_live_writer_or_a_short_leaf_match() {
        let root = tempfile::tempdir().unwrap();
        let sessions = root.path().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let codex = Codex::at(root.path().to_owned());
        let native = "019fd755-e464-7aaa-8aaa-aaaaaaaaaaaa";
        let leaf = crate::live::clean_leaf(native);
        let name = format!("rollout-2026-08-06T21-49-18-{native}.jsonl");
        let archive = sessions.join(format!("{name}.zst"));
        std::fs::write(&archive, b"metadata-only lookup").unwrap();
        assert!(codex.rollouts().is_empty());
        assert!(codex.rollout_path(native).is_none());
        assert_eq!(codex.history_index().path(native), Some(archive.as_path()));
        assert!(codex.unique_history(&leaf, None).unwrap().is_none());
        assert!(
            codex
                .history_index()
                .path(native)
                .is_some_and(super::is_compressed)
        );
        assert_eq!(
            codex.unique_history(&leaf, Some(native)).unwrap(),
            Some((native.to_owned(), archive))
        );
        let plain = sessions.join(name);
        std::fs::write(&plain, b"live thread").unwrap();
        assert!(
            !codex
                .history_index()
                .path(native)
                .is_some_and(super::is_compressed)
        );
        assert_eq!(
            codex.unique_history(&leaf, Some(native)).unwrap(),
            Some((native.to_owned(), plain))
        );
    }

    /// The graveyard control group. The fixture tree holds several
    /// historical rollouts and one that a live process is writing; only
    /// the live one may become a row.
    #[test]
    fn history_is_not_a_row_and_the_live_one_is() {
        let codex = Codex::at(fixture_root());
        assert!(
            codex.rollouts().len() >= 4,
            "the finder sees the whole tree — otherwise the emptiness below proves nothing"
        );

        let empty = codex.sweep(&Procs::default());
        assert_eq!(empty.rows.len(), 0, "no codex running, no rows");
        assert_eq!(empty.unmapped, 0);

        // The live one: started when the alpha fixture rollout says.
        let procs = Procs::of([(700, codex_proc(1_786_024_158_000, Some("/w/alpha")))]);
        let sweep = codex.sweep(&procs);
        assert_eq!(sweep.rows.len(), 1, "one live process, one row");
        assert_eq!(sweep.rows[0].title, "alpha");
        assert_eq!(sweep.rows[0].word, State::Busy);
    }

    /// Every turn event the fixture tree spells, and the narrowing that
    /// matters: codex has no approval event, so 待批 is unreachable here
    /// no matter what the transcript says.
    #[test]
    fn the_turn_events_map_and_blocked_is_not_among_them() {
        assert_eq!(word_of("task_started"), Some(State::Busy));
        assert_eq!(word_of("task_complete"), Some(State::Done));
        assert_eq!(word_of("turn_aborted"), Some(State::Idle));
        assert_eq!(word_of("error"), Some(State::Errored));
        assert_eq!(word_of("agent_message"), None);
        assert_eq!(word_of("token_count"), None);
        for event in ["task_started", "task_complete", "turn_aborted", "error"] {
            assert_ne!(
                word_of(event),
                Some(State::Blocked),
                "codex has no approval event; {event} must not stand in for one"
            );
        }
    }

    /// A running codex whose transcript khor cannot read is counted, not
    /// guessed at — and the readable one beside it still appears, which
    /// is what proves the sweep was working when it declined.
    /// Three live processes, three answers (`Join`), and only one of
    /// them is a count. This test used to call the middle one
    /// "unreadable" — a process with no rollout anywhere near it — and
    /// that conflation is what put VS Code's codex host on the author's
    /// screen as "a session khor cannot read" for a day (2026-09-01).
    #[test]
    fn an_unreadable_transcript_is_counted_and_a_host_is_not() {
        let procs = Procs::of([
            // Joins the alpha rollout: a row.
            (700, codex_proc(1_786_024_158_000, Some("/w/alpha"))),
            // Started long before any rollout in the tree: a process that
            // began no session. Not a row, not a count.
            (701, codex_proc(1_000_000_000_000, None)),
            // Started a second before the 2024-01-01 fixture rollout,
            // whose first line is not a `session_meta` envelope — the
            // old format. A rollout in the window that will not open is
            // the count's whole meaning.
            (702, codex_proc(1_704_067_200_000 - 1_000, None)),
        ]);
        let sweep = Codex::at(fixture_root()).sweep(&procs);
        assert_eq!(sweep.rows.len(), 1, "{:?}", sweep.rows);
        assert_eq!(sweep.unmapped, 1, "the old-format one, and only it");
    }

    /// A node not pointed at any codex home says nothing about the
    /// codex running on the machine — it must not report the vendor as
    /// unreadable, which is what "khor is out of date" means.
    ///
    /// Caught by the control group rather than by reasoning: an isolated
    /// instance listed one line of "1 running session khor cannot read"
    /// while the only thing wrong was that it had been pointed
    /// elsewhere.
    #[test]
    fn a_node_looking_somewhere_else_reports_no_vendor_trouble() {
        let nowhere = Codex::at(PathBuf::from("/nonexistent/khor-test/.codex"));
        let sweep = nowhere.sweep(&Procs::of([(700, codex_proc(1_786_024_158_000, None))]));
        assert_eq!(sweep.rows.len(), 0);
        assert_eq!(
            sweep.unmapped, 0,
            "not looking is not the same as not understanding"
        );
    }

    /// The working directory decides when the clock picks wrong. This
    /// process started 500ms from the gamma rollout and 2s from the beta
    /// one, so the nearest-in-time candidate is gamma — and the cwd is
    /// the only thing that stops khor filing this session under the
    /// wrong transcript.
    #[test]
    fn the_working_directory_overrules_the_nearer_clock() {
        let codex = Codex::at(fixture_root());
        let start = 1_786_024_127_000;
        let beta = codex.sweep(&Procs::of([(700, codex_proc(start, Some("/w/beta")))]));
        assert_eq!(beta.rows.len(), 1);
        assert_eq!(
            beta.rows[0].title, "beta",
            "not gamma, which the clock preferred"
        );
        assert_eq!(
            beta.rows[0].word,
            State::Done,
            "the beta transcript ends on task_complete"
        );

        // Same instant, different directory: the clock's favourite wins
        // when nothing contradicts it. Without this the assertion above
        // would also pass if cwd matching simply rejected everything.
        let gamma = codex.sweep(&Procs::of([(700, codex_proc(start, Some("/w/gamma")))]));
        assert_eq!(gamma.rows.len(), 1);
        assert_eq!(gamma.rows[0].title, "gamma");
        assert_eq!(gamma.rows[0].word, State::Busy);
    }

    #[test]
    fn a_lossy_leaf_resolves_to_its_rollout_and_the_past_reads_back() {
        // The takeover fork's premise (`Node::takeover`): whichever
        // store resolves a leaf owns the session — so resolution must
        // answer for its own uuids and stay silent for strangers'.
        let home = std::env::temp_dir().join(format!("khor-codex-adaptor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let day = home.join("sessions/2026/08/20");
        std::fs::create_dir_all(&day).unwrap();
        let full = "01a01e00-0000-7000-8000-0000000000aa";
        std::fs::write(
            day.join(format!("rollout-2026-08-20T00-00-00-{full}.jsonl")),
            concat!(
                r#"{"type":"session_meta","payload":{"session_id":"x","cwd":"/somewhere/deep"}}"#,
                "\n",
                r#"{"type":"event_msg","payload":{"type":"user_message","message":"hello from the file"}}"#,
                "\n",
                r#"{"type":"response_item","payload":{"type":"custom_tool_call","name":"shell"}}"#,
                "\n",
                r#"{"type":"event_msg","payload":{"type":"agent_message","message":"answered"}}"#,
                "\n",
            ),
        )
        .unwrap();
        let codex = Codex::at(home.clone());
        let leaf = crate::live::clean_leaf(full);
        assert_eq!(codex.full_session_id(&leaf).as_deref(), Some(full));
        assert!(
            codex.full_session_id("0000000000000000000000ff").is_none(),
            "a stranger's leaf resolves nowhere — that silence IS the vendor verdict"
        );
        assert_eq!(
            codex.recorded_cwd(full),
            Some(std::path::PathBuf::from("/somewhere/deep"))
        );
        let past = codex.transcript(full).unwrap();
        use crate::adaptor::claude::Utterance;
        assert!(
            matches!(&past[0], Utterance::User(t) if t == "hello from the file"),
            "{past:?}"
        );
        // Shaped as claude's `tool_use` block, because both vendors'
        // pasts go through one translation now (`cagent::replayed`) —
        // two of them is how a replayed tool line went on saying
        // `Bash` for as long as the live one had been improved.
        assert!(
            matches!(&past[1], Utterance::Tool(b) if b["name"] == "shell" && b["type"] == "tool_use"),
            "{past:?}"
        );
        assert!(
            matches!(&past[2], Utterance::Agent(t) if t == "answered"),
            "{past:?}"
        );
        assert_eq!(
            past.len(),
            3,
            "codex's bookkeeping lines must not leak into the past"
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[cfg(test)]
mod current {
    use super::*;
    use crate::adaptor::claude::Utterance;
    use std::fs::OpenOptions;
    use std::io::Write;

    const THREAD: &str = "019fd755-e464-7aaa-8aaa-aaaaaaaaaaaa";
    const OTHER: &str = "019fd755-e465-7aaa-8aaa-bbbbbbbbbbbb";
    const ORDINARY: &str = "019fd755-e466-7aaa-8aaa-cccccccccccc";

    struct Home(PathBuf);

    impl Home {
        fn new(label: &str) -> Self {
            let base =
                std::env::temp_dir().join(format!("khor-codex-{label}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let path = base.join(".codex");
            std::fs::create_dir_all(path.join("sessions/2026/08/06")).unwrap();
            Self(path)
        }

        fn rollout(&self, id: &str, suffix: &str, events: &str) -> PathBuf {
            let path = self
                .0
                .join("sessions/2026/08/06")
                .join(format!("rollout-2026-08-06T21-49-18-{id}{suffix}.jsonl"));
            let meta = serde_json::json!({"type":"session_meta","payload":{
                "id": id, "session_id": "shared-parent-session", "cwd":"/project",
                "history_mode":"paginated", "originator":"codex-tui"
            }});
            std::fs::write(&path, format!("{meta}\n{events}")).unwrap();
            path
        }

        fn writer(&self, id: &str) -> FileLease {
            let dir = self.0.join("thread-writer-locks");
            std::fs::create_dir_all(&dir).unwrap();
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(dir.join(".coordination.lock"))
                .unwrap();
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(dir.join(format!("{id}.lock")))
                .unwrap();
            file.try_lock().unwrap();
            FileLease::from_locked(file)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
        }
    }

    #[test]
    fn an_owned_writer_without_rollout_is_only_a_pending_selection_candidate() {
        let home = Home::new("pending-native-selection");
        let _writer = home.writer(THREAD);
        let codex = Codex::at(home.0.clone());
        let found = codex.sweep(&Procs::of([]));
        assert!(found.rows.is_empty());
        assert_eq!(found.pending_threads, vec![THREAD.to_owned()]);
        let bad = home.rollout(THREAD, "", "");
        std::fs::write(&bad, "not valid metadata\n").unwrap();
        let found = codex.sweep(&Procs::of([]));
        assert!(found.rows.is_empty());
        assert!(
            found.pending_threads.is_empty(),
            "an unreadable existing rollout is not a new idle conversation"
        );
        assert_eq!(found.unmapped, 1);
    }

    #[test]
    fn a_fresh_tui_writer_cannot_prove_its_terminal_client_pid() {
        let home = Home::new("tui-client");
        home.rollout(THREAD, "", &(item("AgentMessage", "latest answer") + "\n"));
        let _writer = home.writer(THREAD);
        // A shared daemon owns the writer, but the interactive client is
        // inside khor's terminal. Bootstrap took 66 seconds on the real TUI.
        for name in ["codex", "codex.exe", "CODEX.EXE"] {
            let procs = Procs::of([(
                700,
                Proc {
                    name: name.into(),
                    started_ms: uuid_v7_ms(THREAD).unwrap() - 66_000,
                    cwd: Some("/project".into()),
                    ppid: Some(500),
                },
            )])
            .with_commands([(700, vec![name.into()])]);
            let found = Codex::at(home.0.clone()).sweep(&procs);
            assert_eq!(found.rows.len(), 1);
            assert!(
                found.rows[0].pids.is_empty(),
                "birth time and cwd cannot identify a selected thread: {name}"
            );
        }
    }

    #[test]
    fn thread_roles_come_from_explicit_metadata_not_parentage() {
        for (mut payload, child) in [
            (serde_json::json!({"source":"subagent"}), true),
            (serde_json::json!({"thread_source":"subagent"}), true),
            (serde_json::json!({"thread_source":"guardian_review"}), true),
            (
                serde_json::json!({"source":"vscode","forked_from_id":OTHER}),
                false,
            ),
            (serde_json::json!({"source":{"subagent":null}}), false),
        ] {
            payload["id"] = serde_json::json!(THREAD);
            let row = serde_json::json!({"type":"session_meta","payload":payload});
            assert_eq!(parse_meta(&row.to_string()).unwrap().is_subagent, child);
        }
    }

    #[test]
    fn delegated_bootstrap_requires_an_initial_complete_parent_receipt() {
        let receipt = |parent: &str| {
            serde_json::json!({"type":"response_item","payload":{
            "type":"function_call_output","namespace":"codex_tui","name":"create_thread",
            "output":format!("<codex_delegation>\n<source_thread_id>{parent}</source_thread_id>\n<input>Review</input>\n</codex_delegation>")
        }}).to_string() + "\n"
        };
        let read = |text: &str| delegated_bootstrap(std::io::Cursor::new(text), OTHER);
        let valid = receipt(THREAD);
        assert!(read(&valid));
        // Some TUI versions omit the workspace from the instructions heading
        // and tag these two injected blocks as a single user message.
        let bootstrap = |heading: &str| {
            serde_json::json!({"type":"response_item","payload":{
                "type":"message","role":"user","content":[
                    {"type":"input_text","text":format!("{heading}\n\n<INSTRUCTIONS>\nNotes\n</INSTRUCTIONS>")},
                    {"type":"input_text","text":"<environment_context>\n</environment_context>"}
                ]
            }}).to_string() + "\n"
        };
        let context = bootstrap("# AGENTS.md instructions");
        assert!(read(&format!("{context}{valid}")));
        assert!(read(&format!(
            "{}{valid}",
            bootstrap("# AGENTS.md instructions for /repo")
        )));
        assert!(!read(&format!(
            "{}{valid}",
            bootstrap("# AGENTS.md instructions are wrong")
        )));
        let user = context.replace("</INSTRUCTIONS>", "</INSTRUCTIONS> My question");
        assert!(!read(&format!("{user}{valid}")));
        let payload: serde_json::Value = serde_json::from_str(&valid).unwrap();
        let completed = serde_json::json!({"type":"event_msg","payload":{
            "type":"item_completed","item":{"type":"FunctionCallOutput","namespace":"codex_tui",
                "name":"create_thread","output":payload["payload"]["output"]}
        }});
        assert!(read(&format!("{context}{completed}\n")));
        assert!(!read(&format!("{user}{completed}\n")));
        assert!(!read(&receipt(OTHER)));
        assert!(!read(&receipt("not-a-thread")));
        assert!(!read(valid.trim_end()));
        assert!(!read(&format!(
            "{}\n{valid}",
            item("UserMessage", "question")
        )));
        assert!(!read(&format!(
            "{}\n{valid}",
            serde_json::json!({"type":"response_item","payload":{
                "type":"message","role":"assistant","content":[{"type":"output_text","text":"working"}]
            }})
        )));
        let meta = "{\"type\":\"turn_context\",\"payload\":{}}\n";
        assert!(!read(&format!("{}{valid}", meta.repeat(64))));
        assert!(!read(&format!("{}{valid}", " ".repeat(512 * 1024))));
        let home = Home::new("compressed-bootstrap");
        let path = home.rollout(OTHER, "", &valid);
        let compressed = path.with_extension("jsonl.zst");
        let data = std::fs::read(&path).unwrap();
        let packed = ruzstd::encoding::compress_to_vec(
            data.as_slice(),
            ruzstd::encoding::CompressionLevel::Fastest,
        );
        std::fs::write(&compressed, packed).unwrap();
        assert!(read_meta(&compressed).unwrap().is_subagent);
        let first = data.split_inclusive(|c| *c == b'\n').next().unwrap();
        let frames = [first, context.as_bytes(), valid.as_bytes()].map(|bytes| {
            ruzstd::encoding::compress_to_vec(bytes, ruzstd::encoding::CompressionLevel::Fastest)
        });
        std::fs::write(&compressed, frames.concat()).unwrap();
        assert!(read_meta(&compressed).unwrap().is_subagent);
    }

    #[test]
    fn codex_delegation_uses_relationships_and_preserves_ordinary_exec() {
        let home = Home::new("tui-delegation");
        let codex = Codex::at(home.0.clone());
        let db = rusqlite::Connection::open(home.0.join("state_5.sqlite")).unwrap();
        db.execute_batch(
            "CREATE TABLE thread_spawn_edges(
                parent_thread_id TEXT NOT NULL,
                child_thread_id TEXT NOT NULL PRIMARY KEY,
                status TEXT NOT NULL
            )",
        )
        .unwrap();
        db.execute(
            "INSERT INTO thread_spawn_edges VALUES(?1, ?2, 'completed')",
            [THREAD, OTHER],
        )
        .unwrap();
        let marker = format!(
            "<codex_delegation>\n  <source_thread_id>{THREAD}</source_thread_id>\n  <input>Review</input>\n</codex_delegation>"
        );
        let output = serde_json::json!({"type":"response_item","payload":{
            "type":"function_call_output","namespace":"codex_tui","name":"create_thread","output":marker
        }});
        // The parent can quote the whole envelope or run the same tool later.
        let question = item("UserMessage", &marker);
        home.rollout(THREAD, "", &format!("{question}\n{output}\n"));
        let context = serde_json::json!({"type":"response_item","payload":{
            "type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context/>"}]
        }});
        let path = home.rollout(OTHER, "", &format!("{context}\n{output}\n"));
        db.execute("DELETE FROM thread_spawn_edges", []).unwrap();
        let _writer = home.writer(OTHER);
        let catalog = codex.stored_sessions();
        assert_eq!(catalog.roots.len(), 1);
        assert_eq!(catalog.roots[0].id, THREAD);
        assert!(catalog.subagents.contains(OTHER));
        assert!(codex.sweep(&Procs::of([])).rows.is_empty());
        assert!(!codex.import_matches(OTHER, Path::new("/project")));
        assert!(
            codex
                .import_transcript(OTHER, Path::new("/project"), &path)
                .is_err()
        );
        for (field, value) in [
            ("namespace", "other"),
            ("name", "read"),
            ("output", "created"),
        ] {
            let mut ordinary = output.clone();
            ordinary["payload"][field] = value.into();
            let path = home.rollout(ORDINARY, "", &format!("{ordinary}\n"));
            let body = std::fs::read_to_string(&path).unwrap();
            let (first, rest) = body.split_once('\n').unwrap();
            let mut meta: serde_json::Value = serde_json::from_str(first).unwrap();
            meta["payload"]["source"] = "exec".into();
            meta["payload"]["originator"] = "codex_exec".into();
            std::fs::write(path, format!("{meta}\n{rest}")).unwrap();
            assert_eq!(codex.stored_sessions().roots.len(), 2);
            assert!(
                codex
                    .stored_sessions()
                    .roots
                    .iter()
                    .any(|row| row.id == ORDINARY)
            );
        }
    }

    #[test]
    fn codex_desktop_titles_and_import_markers_preserve_real_messages() {
        let home = Home::new("desktop-titles");
        let codex = Codex::at(home.0.clone());
        let db = rusqlite::Connection::open(home.0.join("state_5.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT PRIMARY KEY,cwd TEXT,name TEXT,title TEXT)")
            .unwrap();
        db.execute(
            "INSERT INTO threads VALUES(?1, '/project', NULL, 'Desktop title')",
            [THREAD],
        )
        .unwrap();
        db.execute(
            "INSERT INTO threads VALUES(?1, '/elsewhere', NULL, 'Foreign title')",
            [OTHER],
        )
        .unwrap();
        let marker = "<EXTERNAL SESSION IMPORTED>";
        let answer = item("AgentMessage", "real reply");
        let legacy = serde_json::json!({"type":"event_msg","payload":{"type":"agent_message","message":marker}});
        home.rollout(THREAD, "", &format!("{answer}\n{legacy}\n"));
        home.rollout(OTHER, "", &(item("UserMessage", "actual question") + "\n"));
        let catalog = codex.stored_sessions();
        assert_eq!(catalog.roots[0].title.as_deref(), Some("Desktop title"));
        assert_eq!(
            catalog.roots[1].title, None,
            "a different workspace cannot supply the title"
        );
        assert_eq!(
            codex.last_said(&crate::live::clean_leaf(THREAD)).as_deref(),
            Some("real reply")
        );
        assert!(utterances_of(&item("AgentMessage", marker)).is_empty());
        assert!(
            matches!(&utterances_of(&item("UserMessage", marker))[0], Utterance::User(t) if t == marker)
        );
        assert!(!utterances_of(&item("AgentMessage", &format!("Quoted {marker}"))).is_empty());
    }

    #[test]
    fn codex_database_metadata_is_optional_and_read_only() {
        let home = Home::new("database-metadata");
        let codex = Codex::at(home.0.clone());
        home.rollout(THREAD, "", "");
        let file = home.0.join("state_5.sqlite");
        assert_eq!(codex.stored_sessions().roots.len(), 1);
        assert!(!file.exists());
        let db = rusqlite::Connection::open(&file).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT, cwd TEXT, title TEXT)")
            .unwrap();
        db.execute(
            "INSERT INTO threads VALUES(?1, '/project', 'Legacy title')",
            [THREAD],
        )
        .unwrap();
        std::fs::write(home.0.join("state_99.sqlite"), "invalid SQLite").unwrap();
        assert_eq!(
            codex.stored_sessions().roots[0].title.as_deref(),
            Some("Legacy title")
        );
        let newer = rusqlite::Connection::open(home.0.join("state_10.sqlite")).unwrap();
        newer
            .execute_batch("CREATE TABLE threads(id TEXT, cwd TEXT, name TEXT, title TEXT)")
            .unwrap();
        newer
            .execute(
                "INSERT INTO threads VALUES(?1, '/project', 'Renamed session', 'First prompt')",
                [THREAD],
            )
            .unwrap();
        assert_eq!(
            codex.stored_sessions().roots[0].title.as_deref(),
            Some("Renamed session")
        );
        newer
            .execute(
                "UPDATE threads SET name = '', title = ?1",
                ["长".repeat(1000)],
            )
            .unwrap();
        assert_eq!(
            codex.stored_sessions().roots[0]
                .title
                .as_ref()
                .unwrap()
                .chars()
                .count(),
            256
        );
        newer.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let began = std::time::Instant::now();
        assert_eq!(codex.stored_sessions().roots.len(), 1);
        assert!(began.elapsed() < std::time::Duration::from_secs(1));
        newer.execute_batch("ROLLBACK").unwrap();
        assert!(codex.state_databases().all(|connection| {
            connection
                .execute_batch("CREATE TABLE must_not_be_created(value TEXT)")
                .is_err()
        }));
    }

    #[test]
    fn subagent_writers_never_become_session_rows_or_terminal_candidates() {
        let home = Home::new("tui-subagents");
        let parent = home.rollout(THREAD, "", &(item("AgentMessage", "parent answer") + "\n"));
        let child = home.rollout(OTHER, "", &(item("AgentMessage", "child answer") + "\n"));
        // Real daemon-backed sessions can say vscode while retaining their
        // TUI originator. Children inherit that originator and cwd too.
        for (path, source) in [
            (parent, serde_json::json!("vscode")),
            (
                child,
                serde_json::json!({"subagent":{"thread_spawn":{
                    "parent_thread_id": THREAD, "depth": 1, "agent_path": "/root/review"
                }}}),
            ),
        ] {
            let body = std::fs::read_to_string(&path).unwrap();
            let (first, rest) = body.split_once('\n').unwrap();
            let mut meta: serde_json::Value = serde_json::from_str(first).unwrap();
            meta["payload"]["source"] = source;
            std::fs::write(path, format!("{meta}\n{rest}")).unwrap();
        }
        let parent_writer = home.writer(THREAD);
        let _child_writer = home.writer(OTHER);
        let codex = Codex::at(home.0.clone());
        for name in ["codex", "codex.exe", "CODEX.EXE"] {
            let procs = Procs::of([(
                700,
                Proc {
                    name: name.into(),
                    started_ms: uuid_v7_ms(THREAD).unwrap() - 66_000,
                    cwd: Some("/project".into()),
                    ppid: Some(500),
                },
            )])
            .with_commands([(700, vec![name.into()])]);
            let sweep = codex.sweep(&procs);
            assert_eq!(sweep.rows.len(), 1);
            assert_eq!(sweep.rows[0].vendor_session_id, THREAD);
            assert!(sweep.rows[0].pids.is_empty());
            assert_eq!(sweep.terminal_threads, [THREAD]);
            assert!(sweep.pending_threads.is_empty());
            assert_eq!(sweep.unmapped, 0);
            assert_eq!(
                codex.last_said(&crate::live::clean_leaf(THREAD)).as_deref(),
                Some("parent answer")
            );
        }
        drop(parent_writer);
        let procs = Procs::of([(
            700,
            Proc {
                name: "codex".into(),
                started_ms: uuid_v7_ms(OTHER).unwrap() - 66_000,
                cwd: Some("/project".into()),
                ppid: Some(500),
            },
        )])
        .with_commands([(700, vec!["codex".into()])]);
        let sweep = codex.sweep(&procs);
        assert!(sweep.rows.is_empty());
        assert!(sweep.terminal_threads.is_empty());
        assert!(sweep.pending_threads.is_empty());
        assert!(codex.has_writer(OTHER).unwrap());
        assert!(codex.rollout_path(OTHER).is_some());
    }

    #[test]
    fn legacy_process_join_does_not_claim_a_subagent_rollout() {
        let home = Home::new("legacy-subagent");
        let path = home.rollout(THREAD, "", "");
        let body = std::fs::read_to_string(&path).unwrap();
        let mut meta: serde_json::Value = serde_json::from_str(body.trim()).unwrap();
        meta["payload"]["source"] = serde_json::json!({"subagent":"review"});
        std::fs::write(path, format!("{meta}\n")).unwrap();
        let procs = Procs::of([(
            700,
            Proc {
                name: "codex".into(),
                started_ms: uuid_v7_ms(THREAD).unwrap(),
                cwd: Some("/project".into()),
                ppid: None,
            },
        )]);
        let found = Codex::at(home.0.clone()).sweep(&procs);
        assert!(found.rows.is_empty());
        assert_eq!(
            found.unmapped, 0,
            "a known child is not an unreadable terminal"
        );
    }

    #[test]
    fn a_writer_is_not_assigned_to_an_ambiguous_or_noninteractive_client() {
        let home = Home::new("tui-client-refusals");
        let path = home.rollout(THREAD, "", "");
        let _writer = home.writer(THREAD);
        let proc = Proc {
            name: "codex".into(),
            started_ms: uuid_v7_ms(THREAD).unwrap() - 66_000,
            cwd: Some("/project".into()),
            ppid: None,
        };
        let base = Procs::of([(700, proc.clone())]).with_commands([(700, vec!["codex".into()])]);
        let codex = Codex::at(home.0.clone());
        for argv in [
            vec!["codex", "app-server"],
            vec!["codex", "exec"],
            vec!["codex", "resume", THREAD],
        ] {
            let table = base
                .clone()
                .with_commands([(700, argv.into_iter().map(str::to_owned).collect())]);
            assert!(codex.sweep(&table).rows[0].pids.is_empty());
        }
        assert!(
            codex.sweep(&Procs::of([(700, proc.clone())])).rows[0]
                .pids
                .is_empty(),
            "unknown command line"
        );
        for changed in [
            Proc {
                cwd: None,
                ..proc.clone()
            },
            Proc {
                cwd: Some("/other".into()),
                ..proc.clone()
            },
            Proc {
                started_ms: uuid_v7_ms(THREAD).unwrap() + 60_000,
                ..proc.clone()
            },
        ] {
            let table = Procs::of([(700, changed)]).with_commands([(700, vec!["codex".into()])]);
            assert!(codex.sweep(&table).rows[0].pids.is_empty());
        }
        let two = Procs::of([(700, proc.clone()), (701, proc)])
            .with_commands([(700, vec!["codex".into()]), (701, vec!["codex".into()])]);
        assert!(
            codex.sweep(&two).rows[0].pids.is_empty(),
            "two clients in one directory"
        );
        // A daemon can have several TUI-originated threads loaded in one cwd.
        home.rollout(OTHER, "", "");
        let other_writer = home.writer(OTHER);
        assert!(
            codex.sweep(&base).rows.iter().all(|r| r.pids.is_empty()),
            "two loaded threads in one directory"
        );
        drop(other_writer);
        let body = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, body.replace("codex-tui", "Codex Desktop")).unwrap();
        assert!(
            codex.sweep(&base).rows[0].pids.is_empty(),
            "a desktop thread is not the terminal's"
        );
    }

    #[test]
    fn sidebar_renders_codex_file_citations_before_clipping_only_the_display_text() {
        use std::io::Write;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("history.jsonl");
        let cwd = tmp.path().join("workspace");
        let relative = "reports/最终版本/summary.pdf";
        let directive = format!(
            r#":codex-file-citation{{path="{}" purpose="result"}}"#,
            cwd.join(relative).display()
        );
        let answer = format!("已完成所有核对。\n\n{directive}\n\n请查看。");
        let mut file = std::fs::File::create(&path).unwrap();
        let header = serde_json::json!({"type":"session_meta","payload":{"id":"test","cwd":cwd}});
        writeln!(file, "{header}").unwrap();
        let first = serde_json::json!({
            "timestamp":"2026-12-31T07:29:03Z","type":"event_msg",
            "payload": {"type": "item_completed", "item": {
                "type": "AgentMessage", "phase": "final_answer",
                "content": [{"type": "Text", "text": answer}]
            }}
        });
        writeln!(file, "{first}").unwrap();
        let expected = format!("已完成所有核对。 {relative} 请查看。");
        assert_eq!(Codex::last_said_at(path.clone()), Some(expected.clone()));
        let next = serde_json::json!({
            "timestamp":"2026-12-31T07:29:13Z","type":"event_msg",
            "payload":{"type":"user_message","message":"Follow up"}
        });
        writeln!(file, "{next}").unwrap();
        let at = "2026-12-31T07:29:08Z"
            .parse::<jiff::Timestamp>()
            .unwrap()
            .as_millisecond();
        assert_eq!(
            Codex::said_at_snapshot(&path, at, "Follow up"),
            Some(expected)
        );
        let original = utterances_of(&first.to_string());
        assert!(
            matches!(&original[..], [Utterance::Content { block, .. }] if block["text"] == answer)
        );
    }

    #[test]
    fn sidebar_frame_can_precede_a_large_tool_result_and_several_replies() {
        use std::io::Write;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("messages.jsonl");
        let mut file = std::fs::File::create(&path).unwrap();
        let at = "2026-12-31T07:29:03Z"
            .parse::<jiff::Timestamp>()
            .unwrap()
            .as_millisecond();
        let say = |time, text| {
            serde_json::json!({
                "type":"event_msg","timestamp":time,"payload":{"type":"agent_message","message":text}
            })
        };
        writeln!(file, "{}", say("2026-12-31T07:25:47Z", "already on screen")).unwrap();
        let tool = serde_json::json!({
            "type": "response_item",
            "payload": {"type": "function_call_output", "output": "x".repeat(3 * 1024 * 1024)}
        });
        writeln!(file, "{tool}").unwrap();
        writeln!(file, "{}", say("2026-12-31T07:29:10Z", "progress")).unwrap();
        writeln!(file, "{}", say("2026-12-31T07:29:12Z", "latest")).unwrap();
        assert_eq!(
            Codex::said_at_snapshot(&path, at, "latest").as_deref(),
            Some("already on screen")
        );
        assert!(Codex::said_at_snapshot(&path, at + 11_000, "latest").is_none());
        assert!(Codex::said_at_snapshot(&path, at, "unrelated").is_none());
    }

    #[test]
    fn blank_agent_items_preserve_the_last_spoken_preview() {
        use crate::adaptor::claude::newest_said;

        let home = Home::new("blank-agent-preview");
        let path = home.rollout(THREAD, "", &(item("UserMessage", "question") + "\n"));
        let first = newest_said(&path, None, utterances_of).unwrap();
        assert_eq!(first.said.as_deref(), Some("question"));

        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{}", item("AgentMessage", " ")).unwrap();
        writeln!(file, "{}", item("AgentMessage", "---")).unwrap();
        assert_eq!(
            newest_said(&path, None, utterances_of)
                .unwrap()
                .said
                .as_deref(),
            Some("question"),
        );
        let during_tools = newest_said(&path, Some(&first), utterances_of).unwrap();
        assert_eq!(during_tools.said.as_deref(), Some("question"));

        writeln!(file, "{}", item("AgentMessage", "answer")).unwrap();
        assert_eq!(
            newest_said(&path, Some(&during_tools), utterances_of)
                .unwrap()
                .said
                .as_deref(),
            Some("answer"),
        );
    }

    #[test]
    fn session_list_preview_follows_public_replies_on_first_read_and_append() {
        use crate::adaptor::claude::newest_said;

        let home = Home::new("public-reply-preview");
        let path = home.rollout(THREAD, "", &(item("UserMessage", "question") + "\n"));
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        let mut previous = newest_said(&path, None, utterances_of).unwrap();
        assert_eq!(previous.said.as_deref(), Some("question"));
        for (event, expected) in [
            (
                serde_json::json!({"type":"event_msg","payload":{
                    "type":"agent_message","phase":"commentary","message":"Checking"
                }}),
                "Checking",
            ),
            (
                serde_json::json!({"type":"event_msg","payload":{
                    "type":"agent_message","phase":"partial_answer","message":"First result"
                }}),
                "First result",
            ),
            (
                serde_json::json!({"type":"event_msg","payload":{
                    "type":"item_completed","item":{"type":"AgentMessage","phase":"final_answer",
                    "content":[{"type":"Text","text":"**All done**\nnow"}]}
                }}),
                "All done now",
            ),
            (
                serde_json::json!({"type":"response_item","payload":{
                    "type":"reasoning","summary":[{"type":"summary_text","text":"Not a reply"}]
                }}),
                "All done now",
            ),
            (
                serde_json::json!({"type":"response_item","payload":{
                    "type":"function_call_output","call_id":"tool","output":"internal result"
                }}),
                "All done now",
            ),
            (
                serde_json::json!({"type":"event_msg","payload":{
                    "type":"agent_message","phase":"final_answer","message":"  "
                }}),
                "All done now",
            ),
            (
                serde_json::json!({"type":"event_msg","payload":{
                    "type":"user_message","message":"Follow-up"
                }}),
                "Follow-up",
            ),
        ] {
            writeln!(file, "{event}").unwrap();
            previous = newest_said(&path, Some(&previous), utterances_of).unwrap();
            assert_eq!(previous.said.as_deref(), Some(expected), "append {event}");
            let cold = newest_said(&path, None, utterances_of).unwrap();
            assert_eq!(cold.said.as_deref(), Some(expected), "cold {event}");
        }
    }

    #[test]
    fn a_pending_state_keeps_writer_identity_and_a_visible_unknown_row() {
        use crate::adaptor::Discovery;
        use crate::live::LiveKind;
        let home = Home::new("pending-state-row");
        let path = home.rollout(THREAD, "", "");
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(&vec![b'x'; 2 * 1024 * 1024]).unwrap();
        let _writer = home.writer(THREAD);
        // Hold off the optional background fill to observe the cold answer.
        let slot = state_cache(&path);
        slot.scanning
            .store(true, std::sync::atomic::Ordering::Release);
        let codex = Codex::at(home.0.clone());
        let sweep = codex.sweep(&Procs::default());
        assert_eq!(sweep.terminal_threads, vec![THREAD.to_owned()]);
        assert_eq!(sweep.rows.len(), 1);
        assert!(sweep.rows[0].state_pending);
        let base = home.0.parent().unwrap();
        let kind = LiveKind::new(base.to_path_buf(), khor_core::DeviceId([9; 32])).discovering(
            std::sync::Arc::new(Discovery::at(base).with_procs(Procs::default())),
        );
        let rows = kind.rows(|_| 0);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].state.is_none());
        assert!(!rows[0].dead);
        slot.scanning
            .store(false, std::sync::atomic::Ordering::Release);
    }

    #[test]
    fn a_writer_backed_row_updates_its_preview_state_and_unread_without_a_pid() {
        use crate::adaptor::Discovery;
        use crate::live::LiveKind;
        use khor_core::DeviceId;
        use std::sync::Arc;

        let home = Home::new("live-row");
        let path = home.rollout(THREAD, "", &(item("UserMessage", "question") + "\n"
            + "{\"timestamp\":\"2026-08-06T13:49:19Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n"));
        let file = OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))
            .unwrap();
        drop(file);
        let writer = home.writer(THREAD);
        let base = home.0.parent().unwrap();
        let kind = LiveKind::new(base.to_path_buf(), DeviceId([9; 32]))
            .discovering(Arc::new(Discovery::at(base).with_procs(Procs::default())));
        let first = kind.rows(|_| 0);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].state.unwrap().state, State::Busy);

        let mut f = OpenOptions::new().append(true).open(path).unwrap();
        let mut answer: serde_json::Value =
            serde_json::from_str(&item("AgentMessage", "latest answer")).unwrap();
        answer["payload"]["item"]["phase"] = "final_answer".into();
        writeln!(f, "{answer}").unwrap();
        writeln!(
            f,
            "{}",
            serde_json::json!({"timestamp":"2026-08-06T13:49:20Z",
            "type":"event_msg","payload":{"type":"task_complete"}})
        )
        .unwrap();
        drop(f);
        let next = kind.rows(|_| 0);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].last.as_deref(), Some("latest answer"));
        assert_eq!(
            (next[0].state.unwrap().state, next[0].unread),
            (State::Done, 1)
        );
        let seen_at = "2026-08-06T13:49:20Z"
            .parse::<jiff::Timestamp>()
            .unwrap()
            .as_millisecond();
        let seen = kind.rows(|_| seen_at);
        assert_eq!(
            (seen[0].state.unwrap().state, seen[0].unread),
            (State::Idle, 0)
        );
        drop(writer);
        assert!(kind.rows(|_| 0).is_empty());
    }

    /// Manual, read-only check against a running Codex home. Does not print messages.
    #[test]
    #[ignore = "set KHOR_CODEX_PROBE_HOME to a real Codex home with loaded threads"]
    fn installed_codex_probe() {
        let root = std::env::var_os("KHOR_CODEX_PROBE_HOME").expect("explicit probe home required");
        let codex = Codex::at(root.into());
        let start = std::time::Instant::now();
        let found = codex.sweep(&Procs::snapshot());
        assert_eq!(found.unmapped, 0);
        assert!(
            !found.rows.is_empty(),
            "start a Codex thread before running the probe"
        );
        let busy = found.rows.iter().filter(|r| r.word == State::Busy).count();
        if let Ok(pid) = std::env::var("KHOR_CODEX_PROBE_PID") {
            let pid: u32 = pid.parse().unwrap();
            let thread =
                std::env::var("KHOR_CODEX_PROBE_THREAD").expect("explicit expected thread");
            assert!(
                found
                    .rows
                    .iter()
                    .any(|r| r.vendor_session_id == thread && r.pids.contains(&pid)),
                "the running TUI must be associated with its actual thread"
            );
        }
        let mut conversations = 0;
        for row in &found.rows {
            let said = codex.transcript(&row.vendor_session_id).unwrap();
            if said
                .iter()
                .any(|u| matches!(u, Utterance::User(_) | Utterance::Agent(_)))
            {
                conversations += 1;
            }
        }
        println!(
            "loaded_threads={} busy={} conversations_with_visible_messages={} elapsed_ms={}",
            found.rows.len(),
            busy,
            conversations,
            start.elapsed().as_millis()
        );
        assert!(conversations > 0);
    }

    #[test]
    fn daemon_threads_and_resumed_sessions_do_not_depend_on_a_process_clock() {
        let home = Home::new("writers");
        home.rollout(
            THREAD,
            "",
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        );
        home.rollout(
            OTHER,
            "_019fd755-e466-7aaa-8aaa-cccccccccccc",
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}\n",
        );
        let first_writer = home.writer(THREAD);
        let second_writer = home.writer(OTHER);
        let codex = Codex::at(home.0.clone());
        // A daemon can predate both threads; its cwd and PID cannot identify them.
        let found = codex.sweep(&Procs::default());
        assert_eq!(found.unmapped, 0);
        assert_eq!(
            found.rows.len(),
            2,
            "both writer-owned threads must be discovered"
        );
        assert!(
            found
                .rows
                .iter()
                .any(|r| r.vendor_session_id == THREAD && r.word == State::Busy)
        );
        assert!(
            found
                .rows
                .iter()
                .any(|r| r.vendor_session_id == OTHER && r.word == State::Done)
        );
        assert!(
            found.rows.iter().all(|r| r.pids.is_empty()),
            "a lock does not identify a frontend PID"
        );
        assert_eq!(
            codex
                .full_session_id(&crate::live::clean_leaf(OTHER))
                .as_deref(),
            Some(OTHER)
        );

        // A released lock file may survive a crash. It must not keep history alive,
        // even if an unrelated process happens to match the old start-time heuristic.
        drop(first_writer);
        drop(second_writer);
        let procs = Procs::of([(
            7,
            Proc {
                name: "codex".into(),
                started_ms: uuid_v7_ms(THREAD).unwrap(),
                cwd: None,
                ppid: None,
            },
        )]);
        assert!(codex.sweep(&procs).rows.is_empty());
        assert!(
            home.0
                .join(format!("thread-writer-locks/{THREAD}.lock"))
                .exists(),
            "probing must not remove Codex's files"
        );
    }

    #[test]
    fn an_owned_but_unreadable_rollout_is_reported() {
        let home = Home::new("unreadable-writer");
        let path = home.rollout(THREAD, "", "");
        std::fs::write(path, "{\"type\":\"unknown_meta\"}\n").unwrap();
        let _writer = home.writer(THREAD);
        let found = Codex::at(home.0.clone()).sweep(&Procs::default());
        assert!(found.rows.is_empty());
        assert_eq!(found.unmapped, 1);
    }

    #[test]
    fn discovery_never_probes_writer_locks_during_a_codex_ownership_change() {
        let home = Home::new("coordination");
        home.rollout(THREAD, "", "");
        let _writer = home.writer(THREAD);
        let coordination = OpenOptions::new()
            .read(true)
            .write(true)
            .open(home.0.join("thread-writer-locks/.coordination.lock"))
            .unwrap();
        coordination.try_lock().unwrap();
        // Nonblocking: a concurrent resume owns the coordinator, so skip the
        // probe. Never compete for the per-thread lock it is about to acquire.
        assert_eq!(
            writer_owned(&home.0.join(format!("thread-writer-locks/{THREAD}.lock")))
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::WouldBlock
        );
        drop(coordination);
        assert_eq!(
            Codex::at(home.0.clone())
                .sweep(&Procs::default())
                .rows
                .len(),
            1
        );
    }

    #[test]
    fn reverted_threads_have_one_row_and_replay_the_new_rollout() {
        let home = Home::new("reverted");
        let old = home.rollout(THREAD, "", &(item("AgentMessage", "old") + "\n"));
        // Make selection deterministic even on filesystems with coarse mtimes.
        let file = OpenOptions::new().write(true).open(&old).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))
            .unwrap();
        drop(file);
        home.rollout(
            THREAD,
            "_019fd755-e466-7aaa-8aaa-cccccccccccc",
            &(item("AgentMessage", "reverted") + "\n"),
        );
        let _writer = home.writer(THREAD);
        let codex = Codex::at(home.0.clone());
        assert_eq!(codex.sweep(&Procs::default()).rows.len(), 1);
        assert!(matches!(&codex.transcript(THREAD).unwrap()[..],
            [Utterance::Agent(s)] if s == "reverted"));
    }

    fn item(kind: &str, text: &str) -> String {
        let tag = if kind == "UserMessage" {
            "text"
        } else {
            "Text"
        };
        serde_json::json!({"type":"event_msg","payload":{"type":"item_completed",
        "turn_id":"turn", "item":{"type":kind,"id":"item", "content":[
            {"type":tag,"text":text}, {"type":"image","image_url":"hidden"}
        ]}}})
        .to_string()
    }

    #[test]
    fn replay_preserves_public_phases_and_summaries_without_reading_private_content() {
        let text = concat!(
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"agent_message\",\"message\":\"part\",\"phase\":\"partial_answer\"}}\n",
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"reasoning\",\"summary\":[{\"type\":\"summary_text\",\"text\":\"public\"}],\"content\":[{\"text\":\"private\"}],\"encrypted_content\":\"ciphertext\"}}\n",
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"private\"}}\n"
        );
        let messages = utterances_of(text);
        assert_eq!(messages.len(), 3);
        for (index, kind) in [(0, "partial_answer"), (1, "reasoning_summary")] {
            let Utterance::Content { block, .. } = &messages[index] else {
                panic!("semantic block missing")
            };
            assert_eq!(block["_meta"]["io.khor.message"]["kind"], kind);
            assert!(!block.to_string().contains("private"));
        }
        assert_eq!(messages[2], Utterance::User("private".into()));
    }

    #[test]
    fn paginated_messages_follow_incrementally_and_tool_input_is_preserved() {
        let home = Home::new("paginated");
        let path = home.rollout(THREAD, "", &(item("UserMessage", "question") + "\n"));
        let codex = Codex::at(home.0.clone());
        let first = codex.transcript_since(THREAD, 0).unwrap();
        assert!(matches!(&first.said[..], [Utterance::User(s)] if s == "question"));
        let tool = serde_json::json!({"type":"response_item","payload":{
            "type":"custom_tool_call","name":"apply_patch","call_id":"call",
            "input":"*** Begin Patch\n*** End Patch"
        }});
        let mut f = OpenOptions::new().append(true).open(path).unwrap();
        writeln!(f, "{tool}\n{}", item("AgentMessage", "answer")).unwrap();
        // response_item messages duplicate visible events and can also contain
        // injected context; they must not become a second visible utterance.
        writeln!(f, "{}", serde_json::json!({"type":"response_item","payload":{
            "type":"message","role":"assistant","content":[{"type":"output_text","text":"answer"}]
        }})).unwrap();
        drop(f);
        let tail = codex.transcript_since(THREAD, first.at).unwrap();
        assert_eq!(tail.said.len(), 2);
        assert!(matches!(&tail.said[0], Utterance::Tool(v)
            if v["input"] == "*** Begin Patch\n*** End Patch"));
        assert!(matches!(&tail.said[1], Utterance::Agent(s) if s == "answer"));
        assert_eq!(codex.transcript(THREAD).unwrap().len(), 3);
        assert!(
            codex
                .transcript_since(THREAD, tail.at)
                .unwrap()
                .said
                .is_empty()
        );
    }

    #[test]
    fn state_time_is_the_event_time_and_not_later_bookkeeping() {
        let home = Home::new("event-time");
        let path = home.rollout(THREAD, "", concat!(
            "{\"timestamp\":\"2026-08-06T13:49:19.123Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}\n",
            "{\"timestamp\":\"2026-08-07T13:00:00Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\"}}\n"));
        let expected = "2026-08-06T13:49:19.123Z"
            .parse::<jiff::Timestamp>()
            .unwrap()
            .as_millisecond();
        assert_eq!(last_word(&path), Some((State::Done, expected)));
    }

    #[cfg(unix)]
    #[test]
    fn cold_state_read_is_bounded_on_a_multi_gigabyte_rollout() {
        use std::io::{Seek, SeekFrom, Write};
        let home = Home::new("state-sparse-tail");
        let path = home.rollout(THREAD, "", "");
        let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(3 * 1024 * 1024 * 1024).unwrap();
        file.seek(SeekFrom::End(0)).unwrap();
        writeln!(
            file,
            "\n{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\"}}}}"
        )
        .unwrap();
        let mut cache = StateCache::default();
        assert_eq!(cache.read(&path).unwrap().0, State::Done);
        assert!(cache.cursors[&path].scanned <= 1024 * 1024);
        assert!(cache.cursors[&path].prefix.is_none());
    }

    #[test]
    fn unknown_prefix_is_not_idle_and_full_recovery_keeps_the_latest_event() {
        use std::io::Write;
        let home = Home::new("state-unknown-prefix");
        let path = home.rollout(
            THREAD,
            "",
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        );
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        // The newest state itself is larger than the tail budget. A tail
        // fragment must never override it with an older completion or Idle.
        write!(
            file,
            "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\",\"ignored\":\""
        )
        .unwrap();
        file.write_all(&vec![b'x'; 2 * 1024 * 1024]).unwrap();
        writeln!(file, "\"}}}}\ninvalid-record").unwrap();
        let mut cache = StateCache::default();
        assert_eq!(cache.read(&path), None);
        assert!(cache.cursors[&path].prefix.is_some());
        let recovered = newest_state_cursor(&path).unwrap();
        assert_eq!(recovered.answer.unwrap().0, State::Done);
        assert!(recovered.prefix.is_none());
    }

    #[test]
    fn backward_state_scan_preserves_partial_and_invalid_record_semantics() {
        let home = Home::new("state-reverse-lines");
        let path = home.rollout(
            THREAD,
            "",
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}\n",
        );
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        write!(file, "{{\"type\":\"response_item\",\"payload\":\"").unwrap();
        file.write_all(&vec![b'x'; 2 * 1024 * 1024 + 17]).unwrap();
        writeln!(file, "\"}}\ninvalid-record").unwrap();
        write!(
            file,
            "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_started\"}}"
        )
        .unwrap();
        let incomplete = newest_state_cursor(&path).unwrap();
        assert_eq!(incomplete.answer.unwrap().0, State::Done);
        write!(file, "}}").unwrap();
        let provisional = newest_state_cursor(&path).unwrap();
        assert_eq!(provisional.answer.unwrap().0, State::Busy);
        assert_eq!(provisional.word.unwrap().0, State::Done);
        writeln!(file, "invalid-after-object").unwrap();
        let invalid = newest_state_cursor(&path).unwrap();
        assert_eq!(invalid.answer.unwrap().0, State::Done);
    }

    #[test]
    fn a_growing_rollout_reuses_a_completed_prefix_instead_of_rescanning_history() {
        let home = Home::new("state-prefix-growth");
        let path = home.rollout(
            THREAD,
            "",
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        );
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(&vec![b'x'; 2 * 1024 * 1024]).unwrap();
        writeln!(file).unwrap();
        let mut cache = StateCache::default();
        assert!(cache.read(&path).is_none());
        let snapshot = newest_state_cursor(&path).unwrap();
        let snapshot_end = snapshot.upto;
        writeln!(
            file,
            "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"token_count\"}}}}"
        )
        .unwrap();
        assert!(cache.read(&path).is_none());
        merge_state_prefix(&mut cache, &path, snapshot);
        assert_eq!(cache.read(&path).unwrap().0, State::Busy);
        assert_eq!(
            cache.cursors[&path].scanned,
            file.metadata().unwrap().len() - snapshot_end
        );
        let old = newest_state_cursor(&path).unwrap();
        writeln!(
            file,
            "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\"}}}}"
        )
        .unwrap();
        assert_eq!(cache.read(&path).unwrap().0, State::Done);
        merge_state_prefix(&mut cache, &path, old);
        assert_eq!(cache.read(&path).unwrap().0, State::Done);
    }

    #[test]
    fn independent_rollouts_do_not_share_the_state_reader_lock() {
        let home = Home::new("state-file-locks");
        let first = home.0.join("one.jsonl");
        let second = home.0.join("two.jsonl");
        std::fs::write(
            &second,
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        )
        .unwrap();
        let first_slot = state_cache(&first);
        let _held = first_slot.cache.lock().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || sender.send(discovered_state(&second, 0)).unwrap());
        assert_eq!(
            receiver
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap()
                .unwrap()
                .0,
            State::Busy
        );
        worker.join().unwrap();
    }

    #[test]
    fn state_cache_only_reads_new_bytes_and_revisits_partial_records() {
        use std::io::Write;
        let home = Home::new("state-cursor");
        let path = home.rollout(
            THREAD,
            "",
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        );
        let mut cache = StateCache::default();
        assert_eq!(cache.read(&path).unwrap().0, State::Busy);
        assert!(cache.cursors[&path].scanned > 0);
        assert_eq!(cache.read(&path).unwrap().0, State::Busy);
        assert_eq!(
            cache.cursors[&path].scanned, 0,
            "unchanged files are not reparsed"
        );
        let before = cache.cursors[&path].upto;
        let tail = "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}";
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        write!(f, "{tail}").unwrap();
        f.flush().unwrap();
        assert_eq!(cache.read(&path).unwrap().0, State::Busy);
        assert_eq!(cache.cursors[&path].upto, before);
        writeln!(f, "}}").unwrap();
        f.flush().unwrap();
        assert_eq!(cache.read(&path).unwrap().0, State::Done);
        assert_eq!(cache.cursors[&path].scanned, tail.len() as u64 + 2);
        // A complete JSON record without its final newline is still visible,
        // but its bytes remain uncommitted until the writer terminates it.
        write!(
            f,
            "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_started\"}}}}"
        )
        .unwrap();
        f.flush().unwrap();
        assert_eq!(cache.read(&path).unwrap().0, State::Busy);
        assert_eq!(cache.read(&path).unwrap().0, State::Busy);
    }

    #[test]
    fn state_scan_skips_large_irrelevant_content_and_recovers_after_bad_lines() {
        use std::io::Write;
        let home = Home::new("state-large");
        let path = home.rollout(THREAD, "", "");
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        write!(
            f,
            "{{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"text\":\""
        )
        .unwrap();
        let chunk = [b'x'; 8192];
        for _ in 0..2048 {
            f.write_all(&chunk).unwrap();
        }
        writeln!(f, "\"}}}}\nnot-json\n{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\",\"error\":null}}}}").unwrap();
        f.flush().unwrap();
        let mut cache = StateCache::default();
        assert_eq!(cache.read(&path).unwrap().0, State::Done);
        assert_eq!(cache.cursors[&path].upto, f.metadata().unwrap().len());
        assert_eq!(cache.read(&path).unwrap().0, State::Done);
        assert_eq!(cache.cursors[&path].scanned, 0);
    }

    #[test]
    fn state_cache_restarts_on_rotation_and_same_length_rewrite() {
        let home = Home::new("state-replace");
        let path = home.rollout(
            THREAD,
            "",
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}\n",
        );
        let mut cache = StateCache::default();
        assert_eq!(cache.read(&path).unwrap().0, State::Done);
        std::fs::rename(&path, path.with_extension("old")).unwrap();
        std::fs::write(
            &path,
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        )
        .unwrap();
        assert_eq!(cache.read(&path).unwrap().0, State::Busy);
        let previous = cache.cursors[&path].metadata.modified().unwrap();
        std::fs::write(
            &path,
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"turn_aborted\"}}\n",
        )
        .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(previous + std::time::Duration::from_secs(1))
            .unwrap();
        assert_eq!(cache.read(&path).unwrap().0, State::Idle);
    }

    #[test]
    fn turn_aliases_and_abort_errors_keep_their_distinct_states() {
        assert_eq!(word_of("turn_started"), Some(State::Busy));
        assert_eq!(word_of("turn_complete"), Some(State::Done));
        let home = Home::new("abort-error");
        for event in ["turn_aborted", "task_complete", "turn_complete"] {
            let line = serde_json::json!({"timestamp":"2026-08-06T13:49:20Z",
                "type":"event_msg","payload":{"type":event,"reason":"interrupted",
                    "error":{"message":"transport failed"}}});
            let path = home.rollout(THREAD, "", &(line.to_string() + "\n"));
            assert_eq!(last_word(&path).unwrap().0, State::Errored, "{event}");
        }
    }

    #[test]
    fn windows_executable_names_are_recognized_without_accepting_helpers() {
        let codex = Codex::at(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vendors/codex/.codex"),
        );
        for name in ["codex.exe", "CODEX.EXE"] {
            let found = codex.sweep(&Procs::of([(
                7,
                Proc {
                    name: name.into(),
                    started_ms: 1_786_024_158_000,
                    cwd: Some("/w/alpha".into()),
                    ppid: None,
                },
            )]));
            assert_eq!(found.rows.len(), 1, "{name}");
        }
    }
}

#[cfg(test)]
mod following {
    use super::*;
    use crate::adaptor::claude::Utterance;

    /// A rollout this test owns, so it can grow and be replaced.
    fn rollout(dir: &std::path::Path, uuid: &str, lines: &[&str]) -> PathBuf {
        let day = dir.join("sessions").join("2026").join("09").join("01");
        std::fs::create_dir_all(&day).unwrap();
        let p = day.join(format!("rollout-2026-09-01T00-00-00-{uuid}.jsonl"));
        std::fs::write(&p, lines.join("\n") + "\n").unwrap();
        p
    }

    fn said(m: &str) -> String {
        format!(r#"{{"type":"event_msg","payload":{{"type":"agent_message","message":"{m}"}}}}"#)
    }

    fn words(said: &[Utterance]) -> Vec<String> {
        said.iter()
            .filter_map(|u| match u {
                Utterance::Agent(t) => Some(t.clone()),
                _ => None,
            })
            .collect()
    }

    /// **A codex conversation can be followed**, which until now it
    /// could not: `transcript_follow` answered `following: false` for
    /// one, so the pane read it once and then froze — a conversation
    /// still going, painted static, with nothing on screen saying it
    /// had stopped being read.
    ///
    /// The three things a file can do between two reads, each with the
    /// answer claude's reader gives (`claude::transcript_since`).
    #[test]
    fn a_rollout_that_grows_is_read_from_where_the_last_read_stopped() {
        let dir = std::env::temp_dir().join(format!("khor-codex-follow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let uuid = "019fd755-1111-7aaa-8aaa-aaaaaaaaaaaa";
        let path = rollout(&dir, uuid, &[&said("one")]);
        let codex = Codex::at(dir.clone());

        let first = codex.transcript_since(uuid, 0).unwrap();
        assert_eq!(words(&first.said), ["one"]);
        assert!(first.following, "a rollout is followable");
        assert!(!first.rewound);

        // **Grow**: only what is new comes back, and the whole point is
        // that it is only what is new — the control is that "one" is
        // *not* in the second answer.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        use std::io::Write;
        writeln!(f, "{}", said("two")).unwrap();
        drop(f);
        let second = codex.transcript_since(uuid, first.at).unwrap();
        assert_eq!(words(&second.said), ["two"], "the tail, not the file");
        assert!(second.at > first.at);

        // **Stay put**: nothing to say, and `at` does not move.
        let third = codex.transcript_since(uuid, second.at).unwrap();
        assert!(third.said.is_empty());
        assert_eq!(third.at, second.at);

        // **Shrink or be replaced**: byte 400 of a new file is not byte
        // 400 of the old one, so continuing would splice two
        // conversations. The whole file comes back, marked `rewound`.
        std::fs::write(&path, said("fresh") + "\n").unwrap();
        let fourth = codex.transcript_since(uuid, second.at).unwrap();
        assert!(fourth.rewound, "a shorter file must not be continued into");
        assert_eq!(words(&fourth.said), ["fresh"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A half-written last line is left for next time.** The writer
    /// appends a whole JSON object per line but not atomically, so a
    /// read can land mid-object; parsing what is there and skipping the
    /// rest would drop that utterance for good.
    #[test]
    fn a_line_the_writer_has_not_finished_is_waited_for() {
        let dir = std::env::temp_dir().join(format!("khor-codex-partial-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let uuid = "019fd755-2222-7aaa-8aaa-aaaaaaaaaaaa";
        let path = rollout(&dir, uuid, &[&said("whole")]);
        let codex = Codex::at(dir.clone());
        let first = codex.transcript_since(uuid, 0).unwrap();
        assert_eq!(words(&first.said), ["whole"]);

        // Half an object, no newline yet.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        use std::io::Write;
        write!(f, "{}", &said("torn")[..20]).unwrap();
        drop(f);
        let mid = codex.transcript_since(uuid, first.at).unwrap();
        assert!(mid.said.is_empty(), "a fragment is not an utterance");
        assert_eq!(mid.at, first.at, "and the fragment is read again next time");

        // Finished: it arrives whole, exactly once.
        std::fs::write(&path, said("whole") + "\n" + &said("torn") + "\n").unwrap();
        let done = codex.transcript_since(uuid, mid.at).unwrap();
        assert_eq!(words(&done.said), ["torn"], "once the line is whole, once");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **The whole read and the followed read are one reading of the
    /// file.** Two parsers over one format drift, and the drift shows
    /// up as a conversation that says different things depending on
    /// whether the pane happened to be open while it was written.
    ///
    /// That is why `transcript` and `transcript_since` both go through
    /// `utterances_of` and neither has a loop of its own — this asserts
    /// the property that arrangement exists for.
    #[test]
    fn reading_it_whole_and_reading_it_in_two_halves_say_the_same_thing() {
        let dir = std::env::temp_dir().join(format!("khor-codex-same-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let uuid = "019fd755-3333-7aaa-8aaa-aaaaaaaaaaaa";
        let path = rollout(&dir, uuid, &[&said("a"), &said("b"), &said("c")]);
        let codex = Codex::at(dir.clone());

        let whole = words(&codex.transcript(uuid).unwrap());
        assert_eq!(
            whole,
            ["a", "b", "c"],
            "the control: the record really has three lines"
        );

        // Split at the first line's end, so this is genuinely two reads
        // of one record rather than one read and an empty one.
        let cut = std::fs::read_to_string(&path).unwrap().find('\n').unwrap() as u64 + 1;
        let head = codex.transcript_since(uuid, 0).unwrap();
        let tail = codex.transcript_since(uuid, cut).unwrap();
        assert_eq!(
            words(&head.said),
            whole,
            "from zero, the follow reads it all"
        );
        assert_eq!(
            words(&tail.said),
            ["b", "c"],
            "and from a cut, only what is past it"
        );

        let mut halves = vec!["a".to_owned()];
        halves.extend(words(&tail.said));
        assert_eq!(halves, whole, "one format, one reading");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
