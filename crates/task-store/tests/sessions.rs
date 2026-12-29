use khor_task_store::{SessionBinding, Store, durable::*};

#[test]
fn binding_is_durable_immutable_creator_scoped_and_revision_fenced() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tasks");
    let store = Store::initialize(&path, "owner").unwrap();
    let actor = Principal {
        device: "client".into(),
        admission: "epoch1".into(),
    };
    let definition = Definition {
        execution: Some(Execution {
            node: "executor".into(),
            capability: "terminal".into(),
        }),
        ..Default::default()
    };
    let task = store
        .submit(&actor, &store.identity().generation, "create", &definition)
        .unwrap()
        .progress
        .task;
    assert_eq!(store.task_session(&actor, &task).unwrap(), None);
    let binding = SessionBinding {
        task: task.clone(),
        revision: 1,
        node: "executor".into(),
        session: "session".into(),
        generation: "generation".into(),
    };
    let mut wrong = binding.clone();
    wrong.node = "other".into();
    assert_eq!(store.bind_session(&actor, &wrong), Err(Error::Invalid));
    assert_eq!(store.bind_session(&actor, &binding).unwrap(), binding);
    assert_eq!(store.bind_session(&actor, &binding).unwrap(), binding);
    wrong = binding.clone();
    wrong.generation = "replacement".into();
    assert_eq!(store.bind_session(&actor, &wrong), Err(Error::Conflict));
    store.close().unwrap();
    let store = Store::open(&path, "owner").unwrap();
    assert_eq!(
        store.task_session(&actor, &task).unwrap(),
        Some(binding.clone())
    );
    let mut repaired = actor.clone();
    repaired.admission = "epoch2".into();
    assert_eq!(store.task_session(&repaired, &task), Err(Error::NotVisible));
    let owner = Principal {
        device: "owner".into(),
        admission: "owner".into(),
    };
    store.set_progress_access(&owner, &task, false).unwrap();
    assert_eq!(store.task_session(&actor, &task), Err(Error::NotVisible));
    store.set_progress_access(&owner, &task, true).unwrap();
    store.revise(&actor, &task, 1, "edit", &definition).unwrap();
    assert_eq!(store.bind_session(&actor, &binding), Err(Error::Conflict));
    assert_eq!(store.task_session(&actor, &task).unwrap(), None);
    let mut next = binding.clone();
    next.revision = 2;
    next.generation = "new-generation".into();
    assert_eq!(store.bind_session(&actor, &next).unwrap(), next);
    assert_eq!(
        store.task_session(&actor, &task).unwrap(),
        Some(next.clone())
    );
    assert_eq!(
        store.task_sessions(&actor, &task).unwrap(),
        vec![next.clone(), binding.clone()]
    );
    assert_eq!(
        store.task_sessions(&repaired, &task),
        Err(Error::NotVisible)
    );
    let observer = Principal {
        device: "observer".into(),
        admission: "reader".into(),
    };
    assert!(store.inspect(&observer, &task).is_ok());
    assert_eq!(
        store.task_sessions(&observer, &task),
        Err(Error::NotVisible)
    );
    next.session = "another-session".into();
    assert_eq!(store.bind_session(&actor, &next), Err(Error::Conflict));
}
