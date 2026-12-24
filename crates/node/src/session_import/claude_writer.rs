//! Claude AIR sessionWriterGuard. A registry entry is a writer observation,
//! not a distributed lock. Re-read at load, before publication and at prompt.
use super::*;
use std::{collections::HashMap, io::Read};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    pid: u32,
    session_id: String,
    proc_start: Option<serde_json::Value>,
    pid_domain: Option<String>,
}

// A shared Claude configuration can span multiple PID namespaces.
#[cfg(target_os = "linux")]
fn pid_domain() -> Option<String> {
    let machine = std::fs::read_to_string("/etc/machine-id").ok()?;
    let namespace = std::fs::read_link("/proc/self/ns/pid").ok()?;
    Some(format!("linux:{}:{}", machine.trim(), namespace.display()))
}

#[cfg(not(target_os = "linux"))]
fn pid_domain() -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
fn start(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    Some(
        stat.rsplit_once(')')?
            .1
            .split_whitespace()
            .nth(19)?
            .to_owned(),
    )
}

#[cfg(target_os = "macos")]
fn start(pid: u32) -> Option<String> {
    let output = std::process::Command::new("/bin/ps")
        .env("LC_ALL", "C")
        .args(["-p", &pid.to_string(), "-o", "lstart="])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn start(_: u32) -> Option<String> {
    None
}

#[derive(Default)]
pub(crate) struct Writers {
    sessions: HashMap<String, Vec<u32>>,
    uncertain: bool,
}

impl Writers {
    pub(crate) fn scan(root: &Path) -> Self {
        let mut writers = Self::default();
        if writers
            .read(&crate::adaptor::claude_home(root).join("sessions"))
            .is_err()
        {
            writers.uncertain = true;
        }
        writers
    }

    fn read(&mut self, dir: &Path) -> Result<(), ()> {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(()),
        };
        let domain = pid_domain();
        for (i, entry) in entries.enumerate() {
            if i >= 8192 {
                return Err(());
            }
            let entry = entry.map_err(|_| ())?;
            let path = entry.path();
            let Some(pid) = path
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(|s| s.strip_suffix(".json"))
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            if pid == 0 || pid > i32::MAX as u32 || !crate::link::pid_alive(pid) {
                continue;
            }
            if !entry.file_type().map_err(|_| ())?.is_file() {
                self.uncertain = true;
                continue;
            }
            let mut bytes = Vec::new();
            let Ok(mut file) = std::fs::File::open(path) else {
                self.uncertain = true;
                continue;
            };
            if (&mut file).take(65537).read_to_end(&mut bytes).is_err() || bytes.len() > 65536 {
                self.uncertain = true;
                continue;
            }
            let Ok(record) = serde_json::from_slice::<Record>(&bytes) else {
                self.uncertain = true;
                continue;
            };
            if let (Some(local), Some(other)) = (&domain, &record.pid_domain)
                && other != local
            {
                continue;
            }
            if record.pid != pid || record.session_id.is_empty() {
                self.uncertain = true;
                continue;
            }
            // A stale record with a reused PID is not a live writer. Where
            // birth cannot be read, conservatively count the live PID.
            if let Some(stamp) = record.proc_start
                && let Some(actual) = start(pid)
            {
                let stamp = match stamp {
                    serde_json::Value::String(s) => s,
                    serde_json::Value::Number(n) => n.to_string(),
                    _ => {
                        self.uncertain = true;
                        continue;
                    }
                };
                if stamp.split_whitespace().ne(actual.split_whitespace()) {
                    continue;
                }
            } else if file
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age.as_secs() > 24 * 60 * 60)
            {
                continue;
            }
            self.sessions
                .entry(record.session_id)
                .or_default()
                .push(pid);
        }
        Ok(())
    }

    pub(crate) fn state(&self, id: &str, own: Option<u32>) -> RecoveryExecution {
        if self
            .sessions
            .get(id)
            .is_some_and(|pids| pids.iter().any(|pid| Some(*pid) != own))
        {
            RecoveryExecution::Live
        } else if self.uncertain {
            RecoveryExecution::Unknown
        } else {
            RecoveryExecution::Ended
        }
    }

    pub(super) fn sole_writer(&self, id: &str) -> bool {
        !self.uncertain && self.sessions.get(id).is_some_and(|pids| pids.len() == 1)
    }

    pub(crate) fn registered(&self, id: &str, pid: u32) -> bool {
        self.sessions
            .get(id)
            .is_some_and(|pids| pids.contains(&pid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_import_claude_checks_full_ids_reused_pid_and_foreign_writer() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let sessions = crate::adaptor::claude_home(root).join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let pid = std::process::id();
        let file = sessions.join(format!("{pid}.json"));
        let write = |stamp: Option<String>| {
            std::fs::write(
                &file,
                serde_json::json!({"pid":pid,"sessionId":"one","procStart":stamp}).to_string(),
            )
            .unwrap()
        };
        write(start(pid));
        let writers = Writers::scan(root);
        assert_eq!(writers.state("one", None), RecoveryExecution::Live);
        assert_eq!(writers.state("two", None), RecoveryExecution::Ended);
        assert_eq!(writers.state("one", Some(pid)), RecoveryExecution::Ended);
        assert_eq!(writers.state("one", Some(pid + 1)), RecoveryExecution::Live);
        assert!(writers.registered("one", pid));
        assert!(writers.sole_writer("one"));
        assert!(!writers.sole_writer("two"));
        let mut contested = writers;
        contested.sessions.get_mut("one").unwrap().push(pid + 1);
        assert!(!contested.sole_writer("one"));
        assert_eq!(contested.state("one", Some(pid)), RecoveryExecution::Live);
        if pid_domain().is_some() {
            std::fs::write(
                &file,
                serde_json::json!({"pid":pid,"sessionId":"one","pidDomain":"linux:other:pid:[1]"})
                    .to_string(),
            )
            .unwrap();
            assert_eq!(
                Writers::scan(root).state("one", None),
                RecoveryExecution::Ended
            );
        }
        if start(pid).is_some() {
            write(Some("previous".into()));
            assert_eq!(
                Writers::scan(root).state("one", None),
                RecoveryExecution::Ended
            );
        }
        std::fs::write(&file, "{").unwrap();
        assert_eq!(
            Writers::scan(root).state("one", None),
            RecoveryExecution::Unknown
        );
    }
}
