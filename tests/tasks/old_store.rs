//! This fixture is compiled against the unmodified P5.1 library, not the candidate.
use khor_task_store::{Store, durable::*};
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() == 4 {
        let path = std::path::Path::new(&args[1]);
        let node = args[2].to_str().unwrap();
        let task: TaskRef = serde_json::from_slice(&std::fs::read(&args[3]).unwrap()).unwrap();
        let store = Store::open(path, node).unwrap();
        let owner = Principal {
            device: node.into(),
            admission: "owner".into(),
        };
        let reserved = store.usage(&owner).unwrap().reserved_bytes;
        assert!(reserved > 0);
        store.set_progress_access(&owner, &task, false).unwrap();
        store.set_progress_access(&owner, &task, true).unwrap();
        assert!(
            store
                .submit(
                    &owner,
                    &store.identity().generation,
                    "old-native-add",
                    &Definition::default()
                )
                .unwrap()
                .applied
        );
        assert_eq!(store.usage(&owner).unwrap().reserved_bytes, reserved);
        store.close().unwrap();
        println!("old native writer preserved unknown operation reservations");
        return;
    }
    let path = std::path::PathBuf::from(std::env::args_os().nth(1).expect("private store path"));
    let store = Store::open(&path, "home").unwrap();
    let actor = Principal {
        device: "initiator".into(),
        admission: "original-admission".into(),
    };
    let owner = Principal {
        device: "home".into(),
        admission: "owner".into(),
    };
    let original = store.lookup(&actor, "task").unwrap().unwrap();
    assert_eq!(original.phase, TaskPhase::ResultsAvailable);
    let artifact = &original.latest_run.as_ref().unwrap().artifacts[0].reference;
    assert_eq!(
        store.body(&owner, artifact, None, 100).unwrap(),
        b"version-one"
    );
    store
        .set_progress_access(&owner, &original.task, false)
        .unwrap();
    store
        .set_progress_access(&owner, &original.task, true)
        .unwrap();
    assert!(
        store
            .submit(
                &actor,
                &store.identity().generation,
                "old-reader-add",
                &Definition::default()
            )
            .unwrap()
            .applied
    );
    store.close().unwrap();
    println!("unmodified P5.1 library read and mutated only its original records");
}
