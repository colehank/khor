use khor_task_store::{Output, Store, durable::*};
fn actor() -> Principal {
    Principal {
        device: "visitor".into(),
        admission: "original".into(),
    }
}
fn owner() -> Principal {
    Principal {
        device: "owner".into(),
        admission: "owner".into(),
    }
}
fn definition() -> Definition {
    Definition {
        goal: "private goal".into(),
        criteria: vec!["evidence".into()],
        input: Some(Input {
            bytes: b"private input".to_vec(),
            source: None,
        }),
        execution: Some(Execution {
            node: "owner".into(),
            capability: "http-get".into(),
        }),
    }
}
fn outputs() -> Vec<Output> {
    vec![Output {
        kind: ArtifactKind::HttpResponse,
        bytes: vec![255; MAX_BODY],
    }]
}
#[test]
fn immutable_claim_result_and_separate_body_permissions_survive_restart() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("store");
    let store = Store::initialize(&path, "owner").unwrap();
    let actor = actor();
    let owner = owner();
    let authority = digest(b"original route proof");
    let task = store
        .submit(
            &actor,
            &store.identity().generation,
            "submit",
            &definition(),
        )
        .unwrap()
        .progress
        .task;
    assert!(matches!(
        store.begin_run(&owner, &task, 1, "owner-run", "owner-operation", &authority),
        Err(Error::NotVisible)
    ));
    let run = store
        .begin_run(&actor, &task, 1, "start", "operation", &authority)
        .unwrap();
    assert!(run.applied);
    assert!(
        !store
            .begin_run(&actor, &task, 1, "start", "operation", &authority)
            .unwrap()
            .applied
    );
    assert!(matches!(
        store.begin_run(&actor, &task, 1, "start", "different", &authority),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        store.begin_run(&actor, &task, 1, "second", "another", &authority),
        Err(Error::NotReady)
    ));
    assert!(matches!(
        store.claim_run(&owner, &task, &run.run.id, &authority),
        Err(Error::NotVisible)
    ));
    let claim = store
        .claim_run(&actor, &task, &run.run.id, &authority)
        .unwrap();
    assert_eq!(claim.definition.input.unwrap().bytes, b"private input");
    assert!(matches!(
        store.claim_run(&actor, &task, &run.run.id, &authority),
        Err(Error::AlreadyClaimed)
    ));
    let mut newer = definition();
    newer.input.as_mut().unwrap().bytes = b"new revision".to_vec();
    store.revise(&actor, &task, 1, "edit", &newer).unwrap();
    store.mark_unknown(&actor, &task, &run.run.id).unwrap();
    store.close().unwrap();
    let store = Store::open(&path, "owner").unwrap();
    assert_eq!(
        store.inspect_run(&actor, &task, &run.run.id).unwrap().phase,
        RunPhase::NeedsReconciliation
    );
    assert!(matches!(
        store.claim_run(&actor, &task, &run.run.id, &authority),
        Err(Error::AlreadyClaimed)
    ));
    assert!(matches!(
        store.complete_run(
            &actor,
            &task,
            &run.run.id,
            &digest(b"new authorization"),
            &outputs()
        ),
        Err(Error::NotVisible)
    ));
    let done = store
        .complete_run(&actor, &task, &run.run.id, &authority, &outputs())
        .unwrap();
    assert_eq!(done.phase, RunPhase::Completed);
    assert_eq!(done.task_revision, 1);
    assert_eq!(
        store
            .complete_run(&actor, &task, &run.run.id, &authority, &outputs())
            .unwrap(),
        done
    );
    assert!(matches!(
        store.complete_run(
            &actor,
            &task,
            &run.run.id,
            &authority,
            &[Output {
                kind: ArtifactKind::HttpResponse,
                bytes: vec![1]
            }]
        ),
        Err(Error::Conflict)
    ));
    let progress = store.inspect(&actor, &task).unwrap();
    assert_eq!(progress.phase, TaskPhase::Ready);
    assert_ne!(progress.input_version.as_ref(), Some(&done.input_version));
    let reference = &done.artifacts[0].reference;
    assert_eq!(
        store
            .body(&actor, reference, Some(&authority), 100)
            .unwrap(),
        vec![255; MAX_BODY]
    );
    assert!(matches!(
        store.body(&actor, reference, Some(&digest(b"new authorization")), 100),
        Err(Error::NotVisible)
    ));
    store.set_progress_access(&owner, &task, false).unwrap();
    assert!(matches!(
        store.inspect(&actor, &task),
        Err(Error::NotVisible)
    ));
    assert!(store.body(&actor, reference, Some(&authority), 100).is_ok());
    store.set_body_access(&owner, reference, false).unwrap();
    assert!(matches!(
        store.body(&actor, reference, Some(&authority), 100),
        Err(Error::NotVisible)
    ));
    store
        .grant_body(&owner, &actor, reference, 100, Some(200))
        .unwrap();
    assert!(store.body(&actor, reference, None, 199).is_ok());
    assert!(matches!(
        store.body(&actor, reference, None, 200),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        store.inspect(&actor, &task),
        Err(Error::NotVisible)
    ));
    store.set_body_access(&owner, reference, false).unwrap();
    assert!(matches!(
        store.body(&actor, reference, None, 101),
        Err(Error::NotVisible)
    ));
    store
        .grant_body(&owner, &actor, reference, 100, Some(200))
        .unwrap();
    store.close().unwrap();
    let store = Store::open(&path, "owner").unwrap();
    assert!(matches!(
        store.body(&actor, reference, None, 101),
        Err(Error::NotVisible)
    ));
    assert_eq!(
        store.body(&owner, reference, None, 101).unwrap().len(),
        MAX_BODY
    );
}
#[test]
fn concurrent_claims_only_one_and_old_pending_is_not_requeued() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("store");
    let store = Store::initialize(&path, "owner").unwrap();
    let actor = actor();
    let proof = digest(b"proof");
    let task = store
        .submit(
            &actor,
            &store.identity().generation,
            "submit",
            &definition(),
        )
        .unwrap()
        .progress
        .task;
    let run = store
        .begin_run(&actor, &task, 1, "start", "operation", &proof)
        .unwrap()
        .run;
    let claims = std::thread::scope(|scope| {
        let mut handles = vec![];
        for _ in 0..20 {
            handles.push(scope.spawn(|| store.claim_run(&actor, &task, &run.id, &proof).is_ok()));
        }
        handles
            .into_iter()
            .map(|h| usize::from(h.join().unwrap()))
            .sum::<usize>()
    });
    assert_eq!(claims, 1);
    store.close().unwrap();
    let store = Store::open(&path, "owner").unwrap();
    assert_eq!(
        store.inspect(&actor, &task).unwrap().phase,
        TaskPhase::NeedsReconciliation
    );
    assert!(matches!(
        store.begin_run(&actor, &task, 1, "start2", "operation2", &proof),
        Err(Error::NotReady)
    ));
    let task2 = store
        .submit(
            &actor,
            &store.identity().generation,
            "submit2",
            &definition(),
        )
        .unwrap()
        .progress
        .task;
    let pending = store
        .begin_run(&actor, &task2, 1, "start", "reserved-op", &proof)
        .unwrap()
        .run;
    store.close().unwrap();
    let store = Store::open(&path, "owner").unwrap();
    assert!(matches!(
        store.claim_run(&actor, &task2, &pending.id, &proof),
        Err(Error::AlreadyClaimed)
    ));
    store.abandon_pending(&actor, &task2, &pending.id).unwrap();
    assert!(matches!(
        store.begin_run(&actor, &task2, 1, "new-start", "reserved-op", &proof),
        Err(Error::Conflict)
    ));
}

#[test]
fn viewing_progress_or_an_artifact_never_grants_task_control() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::initialize(&root.path().join("tasks"), "owner").unwrap();
    let actor = actor();
    let owner = owner();
    let viewer = Principal {
        device: "observer".into(),
        admission: "initial".into(),
    };
    let repaired = Principal {
        device: viewer.device.clone(),
        admission: "new".into(),
    };
    let other_epoch = Principal {
        device: actor.device.clone(),
        admission: "new".into(),
    };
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
    let authority = digest(b"resource proof");
    let run = store
        .begin_run(&actor, &task, 1, "start", "operation", &authority)
        .unwrap()
        .run;
    let denied = |principal: &Principal| {
        assert!(matches!(
            store.revise(principal, &task, 1, "edit", &definition()),
            Err(Error::NotVisible)
        ));
        assert!(matches!(
            store.execution_definition(principal, &task, 1),
            Err(Error::NotVisible)
        ));
        assert!(matches!(
            store.begin_run(principal, &task, 1, "try", "other", &authority),
            Err(Error::NotVisible)
        ));
        assert!(matches!(
            store.abandon_pending(principal, &task, &run.id),
            Err(Error::NotVisible)
        ));
        assert!(matches!(
            store.reconciliation(principal, &task, &run.id),
            Err(Error::NotVisible)
        ));
        assert!(matches!(
            store.mark_unknown(principal, &task, &run.id),
            Err(Error::NotVisible)
        ));
        assert!(matches!(
            store.complete_run(principal, &task, &run.id, &authority, &outputs()),
            Err(Error::NotVisible)
        ));
    };
    store.set_progress_access(&owner, &task, true).unwrap();
    assert_eq!(store.inspect(&viewer, &task).unwrap().revision, 1);
    denied(&viewer);
    denied(&other_epoch);
    store.claim_run(&actor, &task, &run.id, &authority).unwrap();
    denied(&viewer);
    store.mark_unknown(&actor, &task, &run.id).unwrap();
    denied(&viewer);
    assert!(store.reconciliation(&owner, &task, &run.id).is_ok());
    let completed = store
        .complete_run(&owner, &task, &run.id, &authority, &outputs())
        .unwrap();
    let reference = &completed.artifacts[0].reference;
    store
        .grant_body(&owner, &viewer, reference, 100, Some(200))
        .unwrap();
    assert!(store.body(&viewer, reference, None, 101).is_ok());
    denied(&viewer);
    for (subject, time) in [(&viewer, 200), (&repaired, 101)] {
        assert!(matches!(
            store.body(subject, reference, None, time),
            Err(Error::NotVisible)
        ));
        assert_eq!(store.inspect(subject, &task).unwrap().revision, 1);
        denied(subject);
    }
    store.set_progress_access(&owner, &task, false).unwrap();
    assert!(store.body(&viewer, reference, None, 101).is_ok());
    denied(&viewer);
    store.set_progress_access(&owner, &task, true).unwrap();
    assert!(
        store
            .revise(&actor, &task, 1, "edit", &definition())
            .unwrap()
            .applied
    );
}
