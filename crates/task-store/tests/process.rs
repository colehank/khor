//! Subprocess tests use only the test binary and private fixtures, on Linux and Windows.
use khor_task_store::{Store, durable::*};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn actor() -> Principal {
    Principal {
        device: "visitor".into(),
        admission: "original-admission".into(),
    }
}
#[test]
fn child_fixture() {
    let Ok(mode) = std::env::var("KHOR_TASK_STORE_TEST_CHILD") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("KHOR_TASK_STORE_TEST_ROOT").unwrap());
    let path = root.join("store");
    let store = if mode == "initialize" {
        Store::initialize(&path, "owner").unwrap()
    } else {
        Store::open(&path, "owner").unwrap()
    };
    if mode == "initialize" {
        let accepted = store
            .submit(
                &actor(),
                &store.identity().generation,
                "original-request",
                &Definition::default(),
            )
            .unwrap();
        assert!(
            accepted.applied
                && accepted.progress.phase == TaskPhase::Draft
                && accepted.progress.latest_run.is_none()
        );
        std::fs::write(
            root.join("accepted.json"),
            serde_json::to_vec(&accepted.progress).unwrap(),
        )
        .unwrap();
    } else if mode == "hold" {
        std::fs::write(root.join("ready"), b"ready").unwrap();
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
    } else if mode == "query" {
        let prior: Progress =
            serde_json::from_slice(&std::fs::read(root.join("accepted.json")).unwrap()).unwrap();
        assert_eq!(
            store.lookup(&actor(), "original-request").unwrap(),
            Some(prior)
        );
        assert!(
            !store
                .submit(
                    &actor(),
                    &store.identity().generation,
                    "original-request",
                    &Definition::default()
                )
                .unwrap()
                .applied
        );
    } else {
        panic!("unknown test fixture mode");
    }
    store.close().unwrap();
}

fn child(root: &std::path::Path, mode: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "child_fixture", "--nocapture"])
        .env("KHOR_TASK_STORE_TEST_CHILD", mode)
        .env("KHOR_TASK_STORE_TEST_ROOT", root)
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    command
}

#[test]
fn actual_process_exit_crash_and_reopen_preserve_the_original_task() {
    let root = tempfile::tempdir().unwrap();
    assert!(child(root.path(), "initialize").status().unwrap().success());
    assert!(child(root.path(), "query").status().unwrap().success());
    let mut owner = child(root.path(), "hold")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !root.path().join("ready").exists() {
        assert!(Instant::now() < deadline, "owner did not start");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(matches!(
        Store::open(&root.path().join("store"), "owner"),
        Err(Error::Busy)
    ));
    owner.kill().unwrap();
    owner.wait().unwrap();
    assert!(child(root.path(), "query").status().unwrap().success());
}
