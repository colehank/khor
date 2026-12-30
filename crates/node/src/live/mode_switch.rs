//! Release only a Khor-owned import. Keep the previous run intact until the
//! replacement is admitted; never send a command through the user's shell.
use super::*;
use crate::session_content::Observation;
use std::time::{Duration, Instant};

const CHANGED: &str = "Session import is unavailable: identity_conflict";
const BUSY: &str = "Session import is unavailable: switch_busy";

fn generation(meta: &Meta) -> String {
    format!(
        "{}:{}:{:?}:{}",
        meta.id,
        meta.started_ms,
        meta.pid,
        meta.gui_run.as_ref().map_or("", |r| r.id.as_str())
    )
}

/// Roll back the visible row on a failed preflight or launch. An uncertain
/// new execution takes precedence over exposing a second recoverable row.
pub(crate) struct Parked {
    dir: PathBuf,
    observation: Option<PathBuf>,
    receipt: PathBuf,
    next: PathBuf,
    committed: bool,
}
impl Parked {
    pub(crate) fn commit(&mut self) {
        self.committed = true;
    }
}
impl Drop for Parked {
    fn drop(&mut self) {
        if self.committed || self.next.join("meta.json").exists() {
            return;
        }
        if !self.dir.exists() {
            let _ = fs::rename(self.receipt.join("previous-run"), &self.dir);
        }
        if let Some(path) = &self.observation
            && !path.exists()
        {
            let _ = fs::rename(self.receipt.join("previous-observation"), path);
        }
    }
}

impl LiveKind {
    pub(crate) fn switch_stamp(&self, id: &SessionId) -> Option<String> {
        let meta = read_meta(&self.dir(id)?).ok()?;
        (meta.id == id.0
            && ((id.0.starts_with("observe/")
                && meta.kind == khor_core::kind::GUI
                && meta.gui_run.is_some())
                || (id.0.starts_with("tui/")
                    && meta.kind == khor_core::kind::TUI
                    && meta.gui_run.is_none())))
        .then(|| generation(&meta))
    }

    pub(crate) fn park_import(
        &self,
        id: &SessionId,
        stamp: &str,
        next: &SessionId,
        receipt: PathBuf,
    ) -> Result<Parked, String> {
        let dir = self.existing_dir(id)?;
        let next = self.dir(next).ok_or(CHANGED)?;
        let gui = id.0.starts_with("observe/");
        if next.join("meta.json").exists() || receipt.join("previous-run").exists() {
            return Err(CHANGED.into());
        }
        let (meta, state) = read_pair(&dir)?;
        #[cfg(unix)]
        let mut released_group = None;
        if generation(&meta) != stamp {
            return Err(CHANGED.into());
        }
        if state.exit.is_none() {
            if matches!(state.word, State::Busy | State::Blocked) {
                return Err(BUSY.into());
            }
            let host = crate::host::read_host_file(&dir)?;
            if meta.pid != Some(host.host_pid) || host.host_pid <= 1 {
                return Err(CHANGED.into());
            }
            let addr = format!("127.0.0.1:{}", host.port);
            if gui {
                let mut conn = crate::gui_host::connect_at(&addr, &host.cookie)?;
                conn.stream
                    .set_write_timeout(Some(Duration::from_secs(1)))
                    .map_err(|e| e.to_string())?;
                crate::host::write_frame(&mut conn.stream, &crate::gui_host::GuiOp::ReleaseIdle)?;
            } else {
                #[cfg(unix)]
                {
                    // Authenticate the host and verify the child is still
                    // its foreground process group before asking it to exit.
                    let (_wire, welcome) =
                        crate::host::connect_welcomed(&addr, &host.cookie, 0, 0)?;
                    if !welcome.ok {
                        return Err(CHANGED.into());
                    }
                    let procs = crate::adaptor::Procs::snapshot();
                    let child = host.child_pid;
                    if child <= 1
                        || child > i32::MAX as u32
                        || procs.get(child).and_then(|p| p.ppid) != Some(host.host_pid)
                        || self.switch_stamp(id).as_deref() != Some(stamp)
                        || unsafe { libc::getpgid(child as i32) } != child as i32
                    {
                        return Err(CHANGED.into());
                    }
                    if unsafe { libc::kill(-(child as i32), libc::SIGTERM) } != 0 {
                        return Err(BUSY.into());
                    }
                    released_group = Some(child as i32);
                }
                #[cfg(windows)]
                self.close_windows_host(id, &dir)?;
                #[cfg(not(any(unix, windows)))]
                return Err(CHANGED.into());
            }
        }
        let deadline = Instant::now() + Duration::from_secs(7);
        loop {
            let (current, state) = read_pair(&dir)?;
            if generation(&current) != stamp {
                return Err(CHANGED.into());
            }
            // A PTY host can exit before persisting its final screen. In
            // that case require positive evidence that its entire group
            // is gone. A failed probe (e.g. EPERM) is not that evidence.
            #[cfg(unix)]
            let released = released_group.map_or(state.exit.is_some(), |group| {
                (unsafe { libc::kill(-group, 0) }) == -1
                    && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
            });
            #[cfg(not(unix))]
            let released = state.exit.is_some();
            if released && !current.pid.is_some_and(crate::link::pid_running) {
                break;
            }
            if Instant::now() >= deadline {
                return Err(BUSY.into());
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let gate = RowGate::try_acquire(&dir)?;
        if self.switch_stamp(id).as_deref() != Some(stamp) {
            return Err(CHANGED.into());
        }
        // The controlled PTY shutdown may have finished before the host
        // wrote its exit. Seal that generation before parking it so that a
        // rejected replacement restores a resumable row, not a dead socket.
        let (_, final_state) = gate.read_pair()?;
        if !gui && final_state.exit.is_none() {
            gate.write_state(State::Done, Some(0), Source::Reported, None)?;
        }
        let parked = Parked {
            observation: gui.then(|| Observation::path(&self.root, id)),
            dir,
            receipt,
            next,
            committed: false,
        };
        if let Some(path) = &parked.observation {
            fs::rename(path, parked.receipt.join("previous-observation"))
                .map_err(|e| e.to_string())?;
        }
        fs::rename(&parked.dir, parked.receipt.join("previous-run")).map_err(|e| e.to_string())?;
        Ok(parked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_import_refuses_stale_busy_and_blocked_executions() {
        let tmp = tempfile::tempdir().unwrap();
        let live = LiveKind::new(tmp.path().into(), DeviceId([9; 32]));
        let id = SessionId("tui/source".into());
        let next = SessionId(format!("observe/{}", "a".repeat(64)));
        live.register(&id, "tui", "original", None, Some("codex"))
            .unwrap();
        let stamp = live.switch_stamp(&id).unwrap();
        for state in [State::Busy, State::Blocked] {
            RowGate::acquire(&live.dir(&id).unwrap())
                .unwrap()
                .write_state(state, None, Source::Reported, None)
                .unwrap();
            let attempt = |key| {
                live.park_import(&id, key, &next, tmp.path().into())
                    .err()
                    .unwrap()
            };
            assert_eq!(attempt("stale"), CHANGED);
            assert_eq!(attempt(&stamp), BUSY);
            assert!(live.claims(&id));
        }
    }

    #[test]
    fn session_import_restores_failed_handoff_but_never_duplicates_a_new_owner() {
        let tmp = tempfile::tempdir().unwrap();
        let live = LiveKind::new(tmp.path().into(), DeviceId([9; 32]));
        let id = SessionId("tui/source".into());
        let next = SessionId(format!("observe/{}", "a".repeat(64)));
        live.register(&id, "tui", "original", None, Some("codex"))
            .unwrap();
        live.record_exit(&id, 0).unwrap();
        let stamp = live.switch_stamp(&id).unwrap();
        let park = || {
            live.park_import(&id, &stamp, &next, tmp.path().into())
                .unwrap()
        };
        let old = park();
        assert!(!live.claims(&id));
        drop(old);
        assert_eq!(live.switch_stamp(&id).as_ref(), Some(&stamp));
        let old = park();
        live.register(&next, "gui", "replacement", None, Some("codex"))
            .unwrap();
        drop(old);
        assert!(!live.claims(&id));
        assert!(live.claims(&next));
        assert!(tmp.path().join("previous-run/meta.json").exists());
    }
}
