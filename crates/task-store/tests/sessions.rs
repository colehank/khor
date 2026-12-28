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
    assert_eq!(store.task_session(&actor, &task).unwrap(), Some(binding));
    let mut repaired = actor.clone();
    repaired.admission = "epoch2".into();
    assert_eq!(store.task_session(&repaired, &task), Err(Error::NotVisible));
    store.revise(&actor, &task, 1, "edit", &definition).unwrap();
    assert_eq!(store.task_session(&actor, &task), Err(Error::Conflict));
}
