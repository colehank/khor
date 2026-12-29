//! A launch name is stable. Only an explicitly unnamed agent may replace it
//! once. The synced rename remains the last overlay on all of these names.
use super::{Meta, RegistryRow, RowGate, RunKey, Session, clean_leaf};
use crate::adaptor::{claude::Claude, codex::Codex};
use crate::agent_fleet::launch_label;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Naming {
    Fixed,
    Pending(String),
    Named(String),
}

impl Naming {
    pub(super) fn for_agent(title: &str, agent: &str) -> Self {
        if title.trim().is_empty() && !agent.starts_with("launcher:") {
            Self::Pending(agent.to_owned())
        } else {
            Self::Fixed
        }
    }
}

pub(crate) fn initial(cwd: &str, method: &str) -> String {
    let folder = cwd
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(cwd);
    if folder.is_empty() {
        method.into()
    } else {
        format!("{folder} · {method}")
    }
}

pub(crate) fn terminal(cwd: &Path, title: &str, argv: Option<&[String]>) -> (String, Naming) {
    if !title.trim().is_empty() {
        return (title.trim().to_owned(), Naming::Fixed);
    }
    let dir = cwd.to_string_lossy();
    // Installed TUI choices carry a structured executable. Free-form shell
    // text (including wrappers and aliases) is deliberately never parsed.
    if let Some([program]) = argv
        && let Some(agent) = crate::agent_fleet::fleet()
            .agents
            .into_iter()
            .find(|a| a.program.as_deref() == Some(program.as_str()))
    {
        return (
            initial(&dir, launch_label(&agent.id)),
            Naming::Pending(agent.id),
        );
    }
    (initial(&dir, "Shell"), Naming::Fixed)
}

pub(super) fn display(meta: &Meta) -> String {
    match &meta.naming {
        Some(Naming::Named(title)) => title.clone(),
        Some(Naming::Pending(agent)) if meta.title.is_empty() => initial(
            meta.place.as_deref().unwrap_or_default(),
            launch_label(agent),
        ),
        _ => meta.title.clone(),
    }
}

pub(crate) fn valid(title: &str) -> Option<String> {
    let title = title.trim();
    if title.is_empty()
        || title.chars().take(161).count() > 160
        || title.chars().any(char::is_control)
        || [
            "untitled",
            "untitled session",
            "new session",
            "new chat",
            "未命名会话",
            "新会话",
        ]
        .iter()
        .any(|s| title.eq_ignore_ascii_case(s))
    {
        return None;
    }
    Some(title.to_owned())
}

// Re-check under the same row gate as the host. Never let a stale sweep
// overwrite a newer run, a replacement row, or a previously accepted name.
fn adopt(dir: &Path, title: &str, current: impl FnOnce(&Meta) -> bool) -> Option<String> {
    let gate = RowGate::try_acquire(dir).ok()?;
    let mut meta = gate.read_meta().ok()?;
    if !matches!(meta.naming, Some(Naming::Pending(_)))
        || !current(&meta)
        || title == display(&meta)
        || meta
            .gui_native
            .as_ref()
            .is_some_and(|n| n.native_id == title)
    {
        return None;
    }
    meta.naming = Some(Naming::Named(title.to_owned()));
    gate.write_meta(&meta).ok()?;
    gate.sync_meta().ok()?;
    Some(title.to_owned())
}

impl RunKey {
    pub(crate) fn adopt_title(&self, title: &str) {
        adopt(&self.directory, title, |meta| {
            meta.id == self.session.0
                && meta.gui_native.as_ref() == Some(&self.native)
                && meta
                    .gui_run
                    .as_ref()
                    .is_some_and(|run| run.id == self.run_id)
        });
    }
}

type Source = (&'static str, String);

/// Use only exact native identities from the current process-tree sweep.
/// Directory proximity and shortened vendor leaves are not unique.
#[derive(Default)]
pub(super) struct Sources(HashMap<usize, Option<Source>>);
impl Sources {
    pub(super) fn observe(&mut self, seat: usize, category: &'static str, id: &str) {
        self.record(seat, (category, id.to_owned()));
    }
    fn record(&mut self, seat: usize, source: Source) {
        self.0
            .entry(seat)
            .and_modify(|previous| {
                if previous.as_ref() != Some(&source) {
                    *previous = None;
                }
            })
            .or_insert(Some(source));
    }
    pub(super) fn seat(&mut self, to: usize, from: usize) {
        if let Some(source) = self.0.get(&from) {
            match source {
                Some(source) => self.record(to, source.clone()),
                None => {
                    self.0.insert(to, None);
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Probes(Mutex<HashMap<PathBuf, Instant>>);

impl Probes {
    // Listing sessions is a hot path. Bound native metadata reads, share the
    // name index across rows, and stop probing once a name has been saved.
    pub(super) fn refresh(
        &self,
        root: &Path,
        rows: &[RegistryRow],
        out: &mut [Session],
        sources: Sources,
        claude: &Claude,
        codex: &Codex,
    ) {
        let mut index = None;
        let mut budget = 4;
        for (k, row) in rows.iter().enumerate() {
            let Some(Naming::Pending(agent)) = &row.naming else {
                continue;
            };
            let (vendor, id) = if let Some(native) = &row.native {
                (native.agent.as_str(), native.native_id.as_str())
            } else if let Some(Some((vendor, id))) = sources.0.get(&k) {
                (*vendor, id.as_str())
            } else {
                continue;
            };
            if id.is_empty()
                || !matches!(vendor, "codex" | "claude" | "dsh")
                || agent != vendor
                || !self.due(&row.dir)
            {
                continue;
            }
            let title = match vendor {
                "codex" => index
                    .get_or_insert_with(|| codex.stored_titles())
                    .get(id)
                    .cloned()
                    .or_else(|| codex.thread_name(id)),
                "claude" => claude
                    .unique_transcript_path(&clean_leaf(id), Some(id))
                    .ok()
                    .flatten()
                    .and_then(|(path, _)| {
                        crate::adaptor::claude::read_transcript_title(&path, false)
                    }),
                "dsh" => row.row.place.as_deref().and_then(|cwd| {
                    crate::dsh_sessions::native_title(
                        &crate::adaptor::dsh_home(root),
                        id,
                        Path::new(cwd),
                    )
                }),
                _ => None,
            };
            if let Some(name) = title.as_deref().and_then(valid).filter(|s| s != id)
                && let Some(title) = adopt(&row.dir, &name, |meta| {
                    meta.id == row.row.id.0
                        && meta.naming == row.naming
                        && meta.gui_native == row.native
                        && meta.started_ms == row.started_ms
                })
            {
                out[k].title = title;
            }
            budget -= 1;
            if budget == 0 {
                break;
            }
        }
    }

    fn due(&self, dir: &Path) -> bool {
        let Ok(mut probes) = self.0.lock() else {
            return false;
        };
        let now = Instant::now();
        if probes.len() > 256 {
            probes.retain(|_, time| now.duration_since(*time) < Duration::from_secs(10));
        }
        if probes
            .get(dir)
            .is_some_and(|last| now.duration_since(*last) < Duration::from_secs(10))
        {
            return false;
        }
        probes.insert(dir.to_owned(), now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn naming_conflicting_native_bindings_are_never_guessed() {
        let mut sources = Sources::default();
        sources.observe(0, "claude", "first");
        sources.observe(0, "claude", "second");
        sources.seat(1, 0);
        sources.observe(1, "claude", "first");
        assert_eq!(sources.0.get(&1), Some(&None));
        assert_eq!(valid("  New Session "), None);
        assert_eq!(valid("  讨论会话排序 "), Some("讨论会话排序".into()));
    }
}
