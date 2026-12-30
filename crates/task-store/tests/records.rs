use khor_task_store::{Store, durable::*};
use std::sync::Arc;

fn principal() -> Principal {
    Principal {
        device: "visitor".into(),
        admission: "original-admission".into(),
    }
}
fn definition() -> Definition {
    Definition {
        goal: "private goal; /not/a/public/path".into(),
        criteria: vec!["report".into()],
        input: Some(Input {
            bytes: b"sensitive-argument".to_vec(),
            source: Some(DeclaredSource {
                device: "provider".into(),
                revision: "declared-version".into(),
            }),
        }),
        execution: Some(Execution {
            node: "owner".into(),
            capability: "http_get".into(),
        }),
    }
}

#[test]
fn acceptance_deduplicates_and_preserves_input_versions_across_reopen() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tasks");
    let store = Store::initialize(&path, "owner").unwrap();
    let identity = store.identity().clone();
    let actor = principal();
    let first = store
        .submit(&actor, &identity.generation, "create1", &definition())
        .unwrap();
    assert!(first.applied);
    let original = first.progress.clone();
    assert!(
        !store
            .submit(&actor, &identity.generation, "create1", &definition())
            .unwrap()
            .applied
    );
    let mut changed = definition();
    changed.input.as_mut().unwrap().bytes.push(1);
    assert!(matches!(
        store.submit(&actor, &identity.generation, "create1", &changed),
        Err(Error::Conflict)
    ));
    let updated = store
        .revise(&actor, &original.task, 1, "edit1", &changed)
        .unwrap();
    assert!(updated.applied);
    assert_eq!(updated.progress.revision, 2);
    assert_ne!(updated.progress.input_version, original.input_version);
    assert_eq!(
        store.input_version(&actor, &original.task, 1).unwrap(),
        original.input_version
    );
    assert!(matches!(
        store.revise(&actor, &original.task, 1, "late", &definition()),
        Err(Error::Conflict)
    ));
    assert!(
        !store
            .revise(&actor, &original.task, 1, "edit1", &changed)
            .unwrap()
            .applied
    );
    let summary = serde_json::to_string(&updated.progress).unwrap();
    assert!(
        !summary.contains("private goal")
            && !summary.contains("sensitive-argument")
            && !summary.contains("/not/a/public/path")
            && !summary.contains("declared-version")
    );
    let epoch = store.writer_epoch();
    store.close().unwrap();
    let reopened = Store::open(&path, "owner").unwrap();
    assert_eq!(reopened.identity(), &identity);
    assert!(reopened.writer_epoch() > epoch);
    assert_eq!(
        reopened.lookup(&actor, "create1").unwrap(),
        Some(updated.progress)
    );
    assert_eq!(
        reopened.input_version(&actor, &original.task, 1).unwrap(),
        original.input_version
    );
    assert!(matches!(Store::open(&path, "owner"), Err(Error::Busy)));
}

#[test]
fn concurrent_original_submissions_return_one_task_and_empty_drafts_never_run() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tasks");
    let store = Arc::new(Store::initialize(&path, "owner").unwrap());
    let mut workers = Vec::new();
    for _ in 0..20 {
        let store = store.clone();
        workers.push(std::thread::spawn(move || {
            store
                .submit(
                    &principal(),
                    &store.identity().generation,
                    "same",
                    &Definition::default(),
                )
                .unwrap()
        }));
    }
    let results: Vec<_> = workers.into_iter().map(|w| w.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| r.applied).count(), 1);
    assert!(
        results
            .iter()
            .all(|r| r.progress.task == results[0].progress.task
                && r.progress.phase == TaskPhase::Draft
                && r.progress.latest_run.is_none())
    );
}

#[test]
fn task_identity_and_progress_access_are_not_capabilities_for_other_principals() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tasks");
    let store = Store::initialize(&path, "owner").unwrap();
    let actor = principal();
    let task = store
        .submit(
            &actor,
            &store.identity().generation,
            "create",
            &definition(),
        )
        .unwrap()
        .progress
        .task;
    let mut foreign = actor.clone();
    foreign.admission = "new-admission".into();
    // A newly submitted task retains the old view bit but is creator-only
    // until the owner explicitly shares progress.
    assert_eq!(store.inspect(&actor, &task).unwrap().task, task);
    assert!(matches!(
        store.inspect(&foreign, &task),
        Err(Error::NotVisible)
    ));
    let mut wrong = task.clone();
    wrong.store = "another-store".into();
    assert!(matches!(
        store.inspect(&actor, &wrong),
        Err(Error::WrongStore)
    ));
    assert!(matches!(
        store.set_progress_access(&actor, &task, false),
        Err(Error::NotVisible)
    ));
    let owner = Principal {
        device: "owner".into(),
        admission: "owner".into(),
    };
    store.set_progress_access(&owner, &task, false).unwrap();
    assert!(matches!(
        store.inspect(&actor, &task),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        store.inspect(&foreign, &task),
        Err(Error::NotVisible)
    ));
    foreign.device = "another".into();
    assert!(matches!(
        store.inspect(&foreign, &task),
        Err(Error::NotVisible)
    ));
    store.set_progress_access(&owner, &task, true).unwrap();
    assert_eq!(store.inspect(&actor, &task).unwrap().task, task);
    // A paired non-creator is admitted by Host and can inspect only after the
    // owner explicitly enables progress visibility. The task identity alone
    // remains insufficient while the flag is disabled above.
    let viewer = Principal {
        device: "viewer-device".into(),
        admission: "viewer-admission".into(),
    };
    assert_eq!(store.inspect(&viewer, &task).unwrap().task, task);
    // The explicit visibility marker is persisted in META, so an old-style
    // Head row remains readable while the grant survives a writer restart.
    store.close().unwrap();
    let reopened = Store::open(&path, "owner").unwrap();
    assert_eq!(reopened.inspect(&viewer, &task).unwrap().task, task);
    reopened.set_progress_access(&owner, &task, false).unwrap();
    assert!(matches!(
        reopened.inspect(&viewer, &task),
        Err(Error::NotVisible)
    ));
}

#[test]
fn missing_corrupt_and_unsupported_stores_are_never_initialized_by_lookup() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tasks");
    assert!(Store::open(&path, "owner").is_err());
    assert!(!path.exists());
    let store = Store::initialize(&path, "owner").unwrap();
    store
        .submit(
            &principal(),
            &store.identity().generation,
            "create",
            &definition(),
        )
        .unwrap();
    store.close().unwrap();
    let header = std::fs::read(path.join("store.json")).unwrap();
    let database = std::fs::read(path.join("tasks.redb")).unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&header).unwrap();
    for version in [1, 999] {
        value["version"] = version.into();
        std::fs::write(path.join("store.json"), serde_json::to_vec(&value).unwrap()).unwrap();
        assert!(matches!(
            Store::open(&path, "owner"),
            Err(Error::Unsupported)
        ));
        assert_eq!(std::fs::read(path.join("tasks.redb")).unwrap(), database);
    }
    std::fs::write(path.join("store.json"), &header).unwrap();
    assert!(matches!(
        Store::open(&path, "different-owner"),
        Err(Error::WrongStore)
    ));
    std::fs::rename(path.join("tasks.redb"), path.join("preserved.redb")).unwrap();
    assert!(Store::open(&path, "owner").is_err());
    assert!(Store::initialize(&path, "owner").is_err());
    assert!(!path.join("tasks.redb").exists());
    std::fs::write(path.join("tasks.redb"), b"corrupt").unwrap();
    assert!(Store::open(&path, "owner").is_err());
    assert_eq!(std::fs::read(path.join("tasks.redb")).unwrap(), b"corrupt");
}

#[test]
fn discovery_filters_visibility_admission_and_never_returns_private_definition() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::initialize(&root.path().join("tasks"), "owner").unwrap();
    let actor = principal();
    let reader = Principal {
        device: "reader".into(),
        admission: "reader1".into(),
    };
    let owner = Principal {
        device: "owner".into(),
        admission: "owner".into(),
    };
    let task = store
        .submit(
            &actor,
            &store.identity().generation,
            "discover",
            &definition(),
        )
        .unwrap()
        .progress
        .task;
    assert_eq!(
        store.discover(&actor, None, |_| true).unwrap(),
        vec![task.clone()]
    );
    assert!(store.discover(&reader, None, |_| true).unwrap().is_empty());
    store.set_progress_access(&owner, &task, true).unwrap();
    assert_eq!(
        store.discover(&reader, None, |_| true).unwrap(),
        vec![task.clone()]
    );
    assert!(store.discover(&reader, None, |_| false).unwrap().is_empty());
    assert_eq!(
        store.discover(&reader, Some(&task), |_| false),
        Err(Error::NotVisible)
    );
    assert!(
        store
            .discover(&reader, Some(&task), |_| true)
            .unwrap()
            .is_empty()
    );
    let encoded = serde_json::to_string(&store.discover(&reader, None, |_| true).unwrap()).unwrap();
    assert!(!encoded.contains("private goal") && !encoded.contains("sensitive-argument"));
    store.set_progress_access(&owner, &task, false).unwrap();
    assert!(store.discover(&reader, None, |_| true).unwrap().is_empty());
    assert_eq!(
        store.discover(&reader, Some(&task), |_| true),
        Err(Error::NotVisible)
    );
}

#[test]
fn discovery_pages_stably_past_sixty_four_tasks() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::initialize(&root.path().join("tasks"), "owner").unwrap();
    let actor = principal();
    for index in 0..65 {
        store
            .submit(
                &actor,
                &store.identity().generation,
                &format!("request{index}"),
                &definition(),
            )
            .unwrap();
    }
    let first = store.discover(&actor, None, |_| true).unwrap();
    assert_eq!(first.len(), 64);
    assert!(first.windows(2).all(|p| p[0].task < p[1].task));
    let second = store.discover(&actor, first.last(), |_| true).unwrap();
    assert_eq!(second.len(), 1);
    assert!(second[0].task > first.last().unwrap().task);
    assert!(
        store
            .discover(&actor, second.last(), |_| true)
            .unwrap()
            .is_empty()
    );
}
