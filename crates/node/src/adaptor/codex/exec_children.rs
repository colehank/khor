//! A tool can invoke a standalone Codex CLI without creating a spawn edge.
//! Use positive evidence in the parent's local command log. Missing tables,
//! locks, short prompts and unmatched launches leave independent CLI runs alone.
use super::Codex;
use rusqlite::{Connection, params};
use std::collections::HashSet;

impl Codex {
    pub(super) fn exec_children(&self) -> HashSet<(String, String)> {
        let mut children = HashSet::new();
        let Some(history) = self.databases("thread_history_").next() else {
            return children;
        };
        for state in self.state_databases() {
            let Ok(mut runs) = state.prepare(
                "SELECT id, cwd, created_at_ms, model, substr(first_user_message,1,96)
                 FROM threads WHERE source='exec' AND created_at_ms > 0
                 AND model <> '' AND cwd <> '' ORDER BY created_at_ms DESC LIMIT 256",
            ) else {
                continue;
            };
            let Ok(runs) = runs.query_map([], |row| {
                Ok(Launch {
                    id: row.get(0)?,
                    cwd: row.get(1)?,
                    at: row.get(2)?,
                    model: row.get(3)?,
                    prefix: row.get(4)?,
                })
            }) else {
                continue;
            };
            for run in runs.filter_map(Result::ok) {
                if run.prefix.trim().chars().count() >= 64
                    && run.parent_command(&state, &history).unwrap_or(false)
                {
                    children.insert((run.id, run.cwd));
                }
            }
        }
        children
    }
}

struct Launch {
    id: String,
    cwd: String,
    at: i64,
    model: String,
    prefix: String,
}

impl Launch {
    // The history DB can be several GiB. Seek by parent and turn first;
    // never scan arbitrary message text or join on model or time alone.
    fn parent_command(&self, state: &Connection, history: &Connection) -> rusqlite::Result<bool> {
        let mut parents = state.prepare(
            "SELECT id FROM threads WHERE id<>?1 AND cwd=?2 AND created_at_ms<=?3
             AND updated_at_ms>=?3 AND source<>'exec' ORDER BY created_at_ms DESC LIMIT 12",
        )?;
        let mut commands = history.prepare(
            "SELECT i.item_json FROM thread_turns t
             CROSS JOIN thread_items i INDEXED BY idx_thread_items_by_turn_page
             WHERE t.thread_id=?1 AND t.started_at<=?2/1000
             AND (t.completed_at IS NULL OR t.completed_at>=(?2-2000)/1000)
             AND i.thread_id=t.thread_id AND i.turn_id=t.turn_id
             AND i.item_type='commandExecution' AND i.started_at_ms BETWEEN ?2-2000 AND ?2
             AND length(CAST(i.item_json AS BLOB))<=524288 LIMIT 8",
        )?;
        let ids = parents.query_map(params![self.id, self.cwd, self.at], |r| {
            r.get::<_, String>(0)
        })?;
        for parent in ids {
            let mut items = commands.query(params![parent?, self.at])?;
            while let Some(item) = items.next()? {
                let Ok(record) =
                    serde_json::from_str::<serde_json::Value>(&item.get::<_, String>(0)?)
                else {
                    continue;
                };
                if record["type"] == "commandExecution"
                    && record["source"] == "unifiedExecStartup"
                    && record["cwd"].as_str() == Some(self.cwd.as_str())
                    && record["command"]
                        .as_str()
                        .is_some_and(|cmd| self.matches(cmd))
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn matches(&self, command: &str) -> bool {
        // Match the actual invocation, never an echoed command or its output.
        command.contains(&self.prefix)
            && command
                .match_indices("codex exec ")
                .any(|(index, invocation)| {
                    let before = command[..index].trim_end();
                    if !before.is_empty() && !before.ends_with([';', '|', '&']) {
                        return false;
                    }
                    let mut args = command[index + invocation.len()..].split_ascii_whitespace();
                    matches!(args.next(), Some("-m" | "--model"))
                        && args.next() == Some(self.model.as_str())
                })
    }
}
