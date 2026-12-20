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
        // This is a core persistence fixture, not an external business execution.
        let definition = Definition {
            goal: "retain evidence".into(),
            criteria: vec!["original version".into()],
            input: Some(Input {
                bytes: b"process-input".to_vec(),
                source: None,
            }),
            execution: Some(Execution {
                node: "owner".into(),
                capability: "http-get".into(),
            }),
        };
        let task = store
            .submit(
                &actor(),
                &store.identity().generation,
                "execution-task",
                &definition,
            )
            .unwrap()
            .progress
            .task;
        let proof = digest(b"private process fixture");
        let first = store
            .begin_run(&actor(), &task, 1, "completed-run", "operation-one", &proof)
            .unwrap()
            .run;
        store.claim_run(&actor(), &task, &first.id, &proof).unwrap();
        let done = store
            .complete_run(
                &actor(),
                &task,
                &first.id,
                &proof,
                &[khor_task_store::Output {
                    kind: ArtifactKind::TextReport,
                    bytes: b"persistent-result".to_vec(),
                }],
            )
            .unwrap();
        let second = store
            .begin_run(
                &actor(),
                &task,
                1,
                "interrupted-run",
                "operation-two",
                &proof,
            )
            .unwrap()
            .run;
        store
            .claim_run(&actor(), &task, &second.id, &proof)
            .unwrap();
        std::fs::write(
            root.join("execution.json"),
            serde_json::to_vec(&(
                task,
                second.id,
                done.artifacts[0].reference.clone(),
                done.input_version,
            ))
            .unwrap(),
        )
        .unwrap();
    } else if mode == "hold" {
        std::fs::write(root.join("ready"), b"ready").unwrap();
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
    } else if mode == "query" {
        let (task, run, reference, input_version): (TaskRef, String, ArtifactRef, String) =
            serde_json::from_slice(&std::fs::read(root.join("execution.json")).unwrap()).unwrap();
        let progress = store.inspect(&actor(), &task).unwrap();
        assert_eq!(progress.phase, TaskPhase::NeedsReconciliation);
        assert_eq!(progress.input_version.as_ref(), Some(&input_version));
        let original = store
            .lookup_run(&actor(), &task, "interrupted-run")
            .unwrap()
            .unwrap();
        assert_eq!(original.id, run);
        assert!(matches!(
            store.claim_run(&actor(), &task, &run, &digest(b"private process fixture")),
            Err(Error::AlreadyClaimed)
        ));
        let owner = Principal {
            device: "owner".into(),
            admission: "owner".into(),
        };
        assert_eq!(
            store.body(&owner, &reference, None, 0).unwrap(),
            b"persistent-result"
        );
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
