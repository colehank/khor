//! Single-process, JSON-only profile for unprivileged Linux x86_64/glibc.
//! Every namespace is mandatory. Never substitute a plain command on failure.

use super::{SandboxAvailability, SandboxBackend};
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const BWRAP: &str = "/usr/bin/bwrap";
const LIMIT: &str = "/usr/bin/prlimit";
const PROBE: &str = "/usr/bin/true";
const LIBS: &[&str] = &[
    "/lib64/ld-linux-x86-64.so.2",
    "/lib/x86_64-linux-gnu/libc.so.6",
    "/lib/x86_64-linux-gnu/libgcc_s.so.1",
    "/lib/x86_64-linux-gnu/libpthread.so.0",
    "/lib/x86_64-linux-gnu/libsmartcols.so.1",
];

/// bwrap resolves bind sources asynchronously after spawn. Pin the admitted
/// inode outside the replaceable package directory while its lock is held.
/// A failed hard link rejects admission, including across filesystem mounts.
pub(crate) struct ProgramPin(PathBuf);

impl ProgramPin {
    pub(crate) fn new(program: &Path) -> io::Result<Self> {
        if fs::symlink_metadata(program)?.mode() & 0o6000 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let root = program
            .parent()
            .and_then(Path::parent)
            .ok_or(io::ErrorKind::InvalidInput)?;
        let pin = root.join(format!(".helper-run-{}", crate::catalog::unique_suffix()));
        fs::hard_link(program, &pin)?;
        Ok(Self(pin))
    }

    pub(crate) fn command(&self, bytes: u64) -> Command {
        command(&self.0, bytes)
    }
}

impl Drop for ProgramPin {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn command(program: &Path, bytes: u64) -> Command {
    let mut cmd = Command::new(BWRAP);
    cmd.env_clear().args([
        "--unshare-user",
        "--unshare-ipc",
        "--unshare-uts",
        "--unshare-pid",
        "--unshare-net",
        "--new-session",
        "--die-with-parent",
        "--cap-drop",
        "ALL",
        "--chdir",
        "/",
        "--hostname",
        "khor-helper",
    ]);
    for path in LIBS {
        cmd.args(["--ro-bind", path, path]);
    }
    cmd.args(["--ro-bind", LIMIT, "/prlimit", "--ro-bind"])
        .arg(program)
        .args(["/helper", "--remount-ro", "/", "--", "/prlimit"])
        .arg(format!("--as={bytes}:{bytes}"))
        .args(["--nproc=1:1", "--core=0:0", "--", "/helper"]);
    cmd
}

fn unprivileged(status: &str) -> bool {
    // RLIMIT_NPROC is not a fork boundary for real UID zero or privileged
    // processes. Also require unchanged real, effective, saved and file UIDs.
    let Some(uid) = status.lines().find_map(|s| s.strip_prefix("Uid:")) else {
        return false;
    };
    let ids: Vec<_> = uid.split_whitespace().collect();
    ids.len() == 4
        && ids[0].parse::<u32>().is_ok_and(|id| id > 0)
        && ids.iter().all(|id| *id == ids[0])
        && status.lines().any(|line| {
            line.strip_prefix("CapEff:")
                .is_some_and(|v| v.trim() == "0000000000000000")
        })
}

fn trusted_file(path: &str) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o6022 == 0)
}

fn probe() -> bool {
    let Ok(mut process) = command(Path::new(PROBE), 64 * 1024 * 1024)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let start = Instant::now();
    loop {
        match process.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if start.elapsed() < Duration::from_millis(500) => {
                thread::sleep(Duration::from_millis(5))
            }
            _ => {
                let _ = process.kill();
                let _ = process.wait();
                return false;
            }
        }
    }
}

fn prerequisites(status: &str, tools: &[&str]) -> bool {
    unprivileged(status) && tools.iter().chain(LIBS).all(|p| trusted_file(p))
}

pub(super) fn availability() -> SandboxAvailability {
    if !fs::read_to_string("/proc/self/status")
        .is_ok_and(|status| prerequisites(&status, &[BWRAP, LIMIT, PROBE]))
        || !probe()
    {
        return SandboxAvailability {
            backend: None,
            reason: "Linux helper profile requires an unprivileged user, trusted bubblewrap/prlimit, glibc and namespace support",
        };
    }
    SandboxAvailability {
        backend: Some(SandboxBackend::LinuxBubblewrap),
        reason: "Linux single-process JSON helper profile",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_tools_and_privileged_profiles_are_refused() {
        let status = "Uid:\t1111\t1111\t1111\t1111\nCapEff:\t0000000000000000";
        assert!(unprivileged(status));
        assert!(!unprivileged(&status.replace("1111", "0")));
        assert!(!unprivileged(&status.replacen("1111", "0", 1)));
        assert!(!unprivileged(
            &status.replace("0000000000000000", "0000000000000001")
        ));
        assert!(!unprivileged(""));
        let root = tempfile::tempdir().unwrap();
        let absent = root.path().join("absent");
        assert!(!prerequisites(status, &[absent.to_str().unwrap()]));
    }

    #[test]
    fn pin_survives_package_replacement_and_cleans_up_after_exit() {
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("package");
        let file = package.join("fixture");
        fs::create_dir(&package).unwrap();
        fs::write(&file, "admitted").unwrap();
        let pin = ProgramPin::new(&file).unwrap();
        let pinned = pin.0.clone();
        fs::remove_dir_all(&package).unwrap();
        fs::create_dir(&package).unwrap();
        fs::write(&file, "replacement").unwrap();
        assert_eq!(fs::read_to_string(&pinned).unwrap(), "admitted");
        drop(pin);
        assert!(!pinned.exists());
        assert_eq!(fs::read_to_string(file).unwrap(), "replacement");
    }
}
