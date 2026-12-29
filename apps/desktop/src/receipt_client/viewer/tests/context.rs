use super::*;

fn context(task: &TaskRef) -> TaskContext {
    TaskContext {
        progress: durable::Progress {
            task: task.clone(),
            revision: 1,
            phase: durable::TaskPhase::Draft,
            input_version: None,
            latest_run: None,
        },
        plan: None,
        sessions: vec![durable::VisibleSession {
            binding: durable::SessionBinding {
                task: task.clone(),
                revision: 1,
                node: task.node.clone(),
                session: "tty".into(),
                generation: "g1".into(),
            },
            writable: false,
        }],
    }
}

#[test]
fn a_reference_without_run_never_guesses_execution_or_falls_back_to_a_different_device() {
    let mut lab = Lab::new();
    let reference = lab.run.artifacts[0].reference.task.clone();
    let input = serde_json::to_string_pretty(&reference).unwrap();
    lab.ui.lookup(&input, 1, lab.now);
    let request = lab.rx.try_recv().unwrap();
    assert!(
        request.query.locator.run.is_none()
            && request.query.body.is_none()
            && !request.query.activity
    );
    let info = context(&reference);
    let answer = |query: Request, value: TaskContext, now: Instant| {
        assert!(
            query
                .response
                .send(Ok(Readout {
                    status: Status::Task(Box::new(OpenTask {
                        context: value,
                        supported: true
                    })),
                    activity: None,
                    display: None,
                    progress_until: now + BUDGET
                }))
                .is_ok()
        );
    };
    answer(request, info.clone(), lab.now);
    assert!(lab.ui.tick(1, lab.now));
    assert!(lab.ui.progress(lab.now).is_none());
    assert!(
        lab.ui
            .task_view(lab.now)
            .unwrap()
            .context
            .current()
            .is_some()
    );
    lab.ui.open_preview(&lab.run.artifacts[0], 1, lab.now);
    assert!(lab.rx.try_recv().is_err());
    let mut changed = info.clone();
    changed.progress.revision = 2;
    answer(lab.next(), changed, lab.now);
    assert!(lab.ui.tick(1, lab.now));
    assert!(
        lab.ui
            .task_view(lab.now)
            .unwrap()
            .context
            .current()
            .is_none()
    );
    let late = lab.next();
    lab.ui.edited(2);
    assert!(late.response.send(Err(Failure::Unavailable)).is_err());
    assert!(lab.ui.task_view(lab.now).is_none());
    assert!(Locator::parse(&input.replace(&reference.node, "other"), lab.ui.target).is_none());
}

#[test]
fn inspect_only_legacy_peers_and_strict_context_are_never_interchangeable() {
    let lab = Lab::new();
    let task = &lab.run.artifacts[0].reference.task;
    let mut advertisement = json!({"identity":{"node":task.node,"generation":task.store}});
    assert!(!supports(confirmed(advertisement.clone()), task, "task_context").unwrap());
    assert!(matches!(
        context_action(task, false),
        TaskAction::Inspect { .. }
    ));
    let mut data = context(task);
    let old = confirmed(json!(data.progress));
    let visible = read_context(old, task, false).unwrap();
    assert!(!visible.supported && visible.context.sessions.is_empty());
    assert!(read_context(confirmed(json!(data)), task, false).is_err());
    advertisement["task_context"] = json!(1);
    assert!(supports(confirmed(advertisement.clone()), task, "task_context").unwrap());
    assert!(matches!(
        context_action(task, true),
        TaskAction::Context { .. }
    ));
    assert!(read_context(confirmed(json!(data.progress)), task, true).is_err());
    assert!(read_context(confirmed(json!(data)), task, true).is_ok());
    data.sessions[0].binding.task.store = "changed".into();
    assert!(read_context(confirmed(json!(data)), task, true).is_err());
    advertisement["identity"]["generation"] = json!("changed");
    assert!(supports(confirmed(advertisement), task, "task_context").is_err());
}
