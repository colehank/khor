//! Local request timestamps for the internal iOS foreground experiment.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
    sync::{OnceLock, mpsc},
    time::Instant,
};

const FILE_LIMIT: usize = 2 * 1024 * 1024;
static WRITER: OnceLock<mpsc::SyncSender<serde_json::Value>> = OnceLock::new();
static CLOCK: OnceLock<Instant> = OnceLock::new();

pub fn enabled() -> bool {
    WRITER.get().is_some()
}

pub fn start(path: &Path) -> io::Result<()> {
    if enabled() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let path = path.to_owned();
    let previous = path.with_extension("previous.jsonl");
    let open = |path: &Path| {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(path)
    };
    let mut file = open(&path)?;
    let mut used = file.metadata()?.len().min(FILE_LIMIT as u64) as usize;
    let (tx, rx) = mpsc::sync_channel::<serde_json::Value>(256);
    std::thread::Builder::new()
        .name("khor-request-timing".into())
        .spawn(move || {
            for record in rx {
                let line = format!("{record}\n");
                if line.len() > FILE_LIMIT {
                    continue;
                }
                if used + line.len() > FILE_LIMIT {
                    drop(file);
                    if fs::rename(&path, &previous).is_err() {
                        break;
                    }
                    let Ok(next) = open(&path) else { break };
                    file = next;
                    used = 0;
                }
                if file.write_all(line.as_bytes()).is_err() {
                    break;
                }
                used += line.len();
            }
        })?;
    let _ = CLOCK.set(Instant::now());
    let _ = WRITER.set(tx);
    Ok(())
}

pub(crate) fn for_phase(phase: &str) -> Option<&'static mpsc::SyncSender<serde_json::Value>> {
    WRITER.get().filter(|_| {
        phase.starts_with("foreground_")
            || matches!(
                phase,
                "mobile_lifecycle"
                    | "mobile_path_change"
                    | "request_stream_opened"
                    | "request_dispatched"
                    | "request_response_received"
                    | "list_response_received"
                    | "path_slice_received"
            )
    })
}

pub(crate) fn monotonic_us() -> Option<u64> {
    CLOCK.get().map(|start| start.elapsed().as_micros() as u64)
}
