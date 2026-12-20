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
