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
    // An existing cross-node record cannot be treated as local control.
    assert!(
        store
            .task_context(&actor, &task, |_| panic!("non-local grant"))
            .unwrap()
            .sessions
            .is_empty()
    );
    next.session = "another-session".into();
    assert_eq!(store.bind_session(&actor, &next), Err(Error::Conflict));
    store.set_progress_access(&owner, &task, false).unwrap();
    assert_eq!(
        store.task_context(&observer, &task, |_| panic!(
            "no discovery before permission"
        )),
        Err(Error::NotVisible)
    );
}

#[test]
fn a_progress_reader_needs_the_original_terminal_and_current_revision() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::initialize(&root.path().join("tasks"), "owner").unwrap();
    let actor = Principal {
        device: "client".into(),
        admission: "epoch1".into(),
    };
    let observer = Principal {
        device: "observer".into(),
        admission: "viewer".into(),
    };
    let owner = Principal {
        device: "owner".into(),
        admission: "owner".into(),
    };
    let definition = Definition {
        goal: "private-plan".into(),
        execution: Some(Execution {
            node: "owner".into(),
            capability: "terminal".into(),
        }),
        ..Default::default()
    };
    let task = store
        .submit(&actor, &store.identity().generation, "create", &definition)
        .unwrap()
        .progress
        .task;
    let binding = SessionBinding {
        task: task.clone(),
        revision: 1,
        node: "owner".into(),
        session: "shell-a".into(),
        generation: "g1".into(),
    };
    store.bind_session(&actor, &binding).unwrap();
    store
        .revise(&actor, &task, 1, "update", &definition)
        .unwrap();
    let next = SessionBinding {
        revision: 2,
        session: "shell-b".into(),
        generation: "g2".into(),
        ..binding.clone()
    };
    store.bind_session(&actor, &next).unwrap();
    store.set_progress_access(&owner, &task, true).unwrap();
    let creator = store.task_context(&actor, &task, |_| Some(true)).unwrap();
    assert!(creator.matches(&task));
    assert!(creator.plan.is_some());
    assert_eq!(creator.sessions.len(), 2);
    assert_eq!(creator.current().unwrap().binding, next);
    assert!(!creator.sessions[1].writable);
    assert!(creator.current().unwrap().writable);
    let mut invalid = creator.clone();
    invalid.sessions[1].writable = true;
    assert!(!invalid.matches(&task));
    let view = store.task_context(&observer, &task, |_| None).unwrap();
    assert!(view.sessions.is_empty() && view.plan.is_none());
    let view = store
        .task_context(&observer, &task, |b| (b == &binding).then_some(true))
        .unwrap();
    assert!(view.current().is_none() && view.plan.is_none());
    assert_eq!(view.sessions.len(), 1);
    assert_eq!(view.sessions[0].binding, binding);
    assert!(!view.sessions[0].writable);
    assert_eq!(store.task_session(&observer, &task), Err(Error::NotVisible));

    assert!(!format!("{creator:?}").contains("private-plan"));
}
