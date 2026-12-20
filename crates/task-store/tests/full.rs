//! Fill through the normal submit API, not by altering counters or inventing rows.
use khor_task_store::{Store, durable::*};

fn definition(extra: usize) -> Definition {
    let count = if extra <= 4096 {
        0
    } else {
        extra.div_ceil(2).min(MAX_INPUT)
    };
    let payload = if count == 0 { 0 } else { 2 * count - 1 };
    Definition {
        goal: "g".repeat(extra - payload),
        input: Some(Input {
            bytes: vec![0; count],
            source: None,
        }),
        ..Default::default()
    }
}
#[test]
fn a_completely_full_store_still_revokes_and_reopens_with_access_denied() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tasks");
    let store = Store::initialize(&path, "owner").unwrap();
    let owner = Principal {
        device: "owner".into(),
        admission: "owner".into(),
    };
    let actor = Principal {
        device: "visitor".into(),
        admission: "original-admission".into(),
    };
    let first = store
        .submit(
            &actor,
            &store.identity().generation,
            "first",
            &definition(0),
        )
        .unwrap()
        .progress
        .task;
    let mut tasks = vec![first.clone()];
    let base = store.usage(&owner).unwrap().logical_bytes;
    let maximum = base + (2 * MAX_INPUT - 1 + 4096) as u64;
    let mut sequence = 0;
    loop {
        let used = store.usage(&owner).unwrap();
        let remaining = used.capacity - used.logical_bytes;
        if remaining == 0 {
            break;
        }
        let cost = if remaining > maximum + base {
            maximum
        } else if remaining > maximum {
            remaining - base
        } else {
            remaining
        };
        assert!(cost >= base);
        let bytes = (cost - base) as usize;
        sequence += 1;
        let previous = used.logical_bytes;
        tasks.push(
            store
                .submit(
                    &actor,
                    &store.identity().generation,
                    &format!("fill{sequence}"),
                    &definition(bytes),
                )
                .unwrap()
                .progress
                .task,
        );
        assert_eq!(store.usage(&owner).unwrap().logical_bytes - previous, cost);
    }
    let full = store.usage(&owner).unwrap();
    assert_eq!(full.logical_bytes, 64 * 1024 * 1024);
    assert!(matches!(
        store.submit(
            &actor,
            &store.identity().generation,
            "unaccepted",
            &definition(0)
        ),
        Err(Error::Capacity)
    ));
    assert_eq!(full.tasks, tasks.len() as u64);
    for task in &tasks {
        store.set_progress_access(&owner, task, false).unwrap();
    }
    let controlled = store.usage(&owner).unwrap();
    assert_eq!(
        controlled.logical_bytes,
        controlled.capacity + tasks.len() as u64
    );
    assert!(controlled.logical_bytes <= controlled.capacity + controlled.control_reserve);
    store.set_progress_access(&owner, &first, true).unwrap();
    assert!(store.inspect(&actor, &first).is_ok());
    store.set_progress_access(&owner, &first, false).unwrap();
    assert!(matches!(
        store.inspect(&actor, &first),
        Err(Error::NotVisible)
    ));
    store.close().unwrap();
    let reopened = Store::open(&path, "owner").unwrap();
    for task in &tasks {
        assert!(matches!(
            reopened.inspect(&actor, task),
            Err(Error::NotVisible)
        ));
    }
    assert!(matches!(
        reopened.submit(
            &actor,
            &reopened.identity().generation,
            "still-unaccepted",
            &definition(0)
        ),
        Err(Error::Capacity)
    ));
}

#[test]
fn accepted_output_space_and_body_revocation_remain_available_at_capacity() {
    use khor_task_store::Output;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("store");
    let store = Store::initialize(&path, "owner").unwrap();
    let owner = Principal {
        device: "owner".into(),
        admission: "owner".into(),
    };
    let actor = Principal {
        device: "visitor".into(),
        admission: "original".into(),
    };
    let ready = Definition {
        goal: "fetch".into(),
        criteria: vec!["evidence".into()],
        input: Some(Input {
            bytes: vec![],
            source: None,
        }),
        execution: Some(Execution {
            node: "owner".into(),
            capability: "http-get".into(),
        }),
    };
    let task = store
        .submit(&actor, &store.identity().generation, "work", &ready)
        .unwrap()
        .progress
        .task;
    let proof = digest(b"route proof");
    let run = store
        .begin_run(&actor, &task, 1, "run1", "operation1", &proof)
        .unwrap()
        .run;
    store.claim_run(&actor, &task, &run.id, &proof).unwrap();
    let evidence = store
        .complete_run(
            &actor,
            &task,
            &run.id,
            &proof,
            &[Output {
                kind: ArtifactKind::HttpResponse,
                bytes: vec![255; MAX_BODY],
            }],
        )
        .unwrap()
        .artifacts
        .remove(0)
        .reference;
    store
        .grant_body(&owner, &actor, &evidence, 10, Some(100))
        .unwrap();
    let pending = store
        .begin_run(&actor, &task, 1, "run2", "operation2", &proof)
        .unwrap()
        .run;
    let before = store.usage(&owner).unwrap().logical_bytes;
    let other = store
        .submit(
            &actor,
            &store.identity().generation,
            "blank",
            &definition(0),
        )
        .unwrap()
        .progress
        .task;
    let base = store.usage(&owner).unwrap().logical_bytes - before;
    let maximum = base + (2 * MAX_INPUT - 1 + 4096) as u64;
    let mut sequence = 0;
    loop {
        let used = store.usage(&owner).unwrap();
        let remaining = used.capacity - used.logical_bytes - used.reserved_bytes;
        if remaining == 0 {
            break;
        }
        let cost = if remaining > maximum + base {
            maximum
        } else if remaining > maximum {
            remaining - base
        } else {
            remaining
        };
        assert!(cost >= base);
        sequence += 1;
        store
            .submit(
                &actor,
                &store.identity().generation,
                &format!("fill{sequence}"),
                &definition((cost - base) as usize),
            )
            .unwrap();
    }
    let full = store.usage(&owner).unwrap();
    assert_eq!(full.logical_bytes + full.reserved_bytes, full.capacity);
    store.set_progress_access(&owner, &other, false).unwrap();
    store.claim_run(&actor, &task, &pending.id, &proof).unwrap();
    store.mark_unknown(&actor, &task, &pending.id).unwrap();
    let unknown = store.usage(&owner).unwrap();
    assert_eq!(
        unknown.logical_bytes + unknown.reserved_bytes,
        unknown.capacity + 1
    );
    store.set_body_access(&owner, &evidence, false).unwrap();
    assert!(matches!(
        store.body(&actor, &evidence, Some(&proof), 11),
        Err(Error::NotVisible)
    ));
    store.set_progress_access(&owner, &task, false).unwrap();
    let outputs = (0..MAX_ARTIFACTS)
        .map(|_| Output {
            kind: ArtifactKind::HttpResponse,
            bytes: vec![255; MAX_BODY],
        })
        .collect::<Vec<_>>();
    let done = store
        .complete_run(&owner, &task, &pending.id, &proof, &outputs)
        .unwrap();
    assert_eq!(done.artifacts.len(), MAX_ARTIFACTS);
    assert_eq!(store.usage(&owner).unwrap().reserved_bytes, 0);
    store
        .grant_body(&owner, &actor, &evidence, 11, None)
        .unwrap();
    store.close().unwrap();
    let store = Store::open(&path, "owner").unwrap();
    assert!(matches!(
        store.inspect(&actor, &task),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        store.body(&actor, &evidence, Some(&proof), 12),
        Err(Error::NotVisible)
    ));
    for artifact in &done.artifacts {
        assert_eq!(
            store
                .body(&owner, &artifact.reference, None, 12)
                .unwrap()
                .len(),
            MAX_BODY
        );
    }
}
