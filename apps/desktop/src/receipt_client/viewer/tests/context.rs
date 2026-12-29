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

fn answer_context(request: Request, value: TaskContext, until: Instant) {
    assert!(
        request
            .response
            .send(Ok(Readout {
                status: Status::Task(Box::new(OpenTask {
                    context: value,
                    supported: true
                })),
                activity: None,
                display: None,
                progress_until: until,
            }))
            .is_ok()
    );
}

fn empty_frame() -> khor_protocol::Output {
    khor_protocol::Output {
        start: 0,
        next: 0,
        gap: false,
        bytes: vec![],
        exited: false,
        input_ready: None,
    }
}

#[test]
fn context_refresh_cannot_extend_a_frame_or_revive_an_expired_controller() {
    for timely in [true, false] {
        let mut lab = Lab::new();
        let task = lab.run.artifacts[0].reference.task.clone();
        let info = context(&task);
        let binding = info.current().unwrap().binding.clone();
        let start = lab.now;
        lab.ui
            .lookup(&serde_json::to_string(&task).unwrap(), 1, start);
        answer_context(lab.rx.try_recv().unwrap(), info.clone(), start + BUDGET);
        lab.ui.tick(1, start);
        let (port, mut sessions) = mpsc::channel(1);
        lab.ui.terminal.queue = Some(port);
        assert!(lab.ui.open_terminal(&binding, false, start));
        let mut connection = sessions.try_recv().unwrap();
        lab.ui.tick(1, start);
        assert!(connection.test_output(empty_frame()));
        lab.ui.tick(1, start);
        let second = start + Duration::from_millis(600);
        lab.ui.tick(1, second);
        assert!(connection.test_output(empty_frame()));
        lab.ui.tick(1, second);
        // Last frame's original deadline is 5.6s, Context's is still 5.0s.
        lab.ui.tick(1, start + Duration::from_millis(1200));
        let issued = start + REFRESH;
        lab.ui.tick(1, issued);
        let fresh = lab.rx.try_recv().unwrap();
        if !timely {
            lab.ui.tick(1, start + BUDGET);
            assert!(lab.ui.task_view(start + BUDGET).is_none());
        }
        let arrived = start + Duration::from_millis(if timely { 4900 } else { 5100 });
        answer_context(fresh, info, issued + BUDGET); // Never start lifetime at reply arrival.
        lab.ui.tick(1, arrived);
        assert!(lab.ui.task_view(arrived).is_some());
        assert_eq!(
            lab.ui
                .terminal(arrived)
                .is_some_and(|screen| screen.ready(arrived)),
            timely
        );
        assert!(!lab.ui.send_line(&binding, "exit", arrived));
        if timely {
            let original_frame_until = second + BUDGET;
            lab.ui.tick(1, original_frame_until);
            assert!(lab.ui.task_view(original_frame_until).is_some());
            assert!(
                lab.ui.terminal(original_frame_until).is_none(),
                "fresh Context extended the old frame"
            );
        }
        assert!(
            !connection.test_output(empty_frame()),
            "late frame restored a retired controller"
        );
    }
}

#[test]
fn explicit_identity_or_grant_loss_clears_even_unexpired_context_and_frame() {
    for error in [Failure::Changed, Failure::Denied] {
        let mut lab = Lab::new();
        let task = lab.run.artifacts[0].reference.task.clone();
        let info = context(&task);
        let binding = info.current().unwrap().binding.clone();
        let start = lab.now;
        lab.ui
            .lookup(&serde_json::to_string(&task).unwrap(), 1, start);
        answer_context(lab.rx.try_recv().unwrap(), info, start + BUDGET);
        lab.ui.tick(1, start);
        let (port, mut sessions) = mpsc::channel(1);
        lab.ui.terminal.queue = Some(port);
        assert!(lab.ui.open_terminal(&binding, false, start));
        let mut connection = sessions.try_recv().unwrap();
        lab.ui.tick(1, start);
        assert!(connection.test_output(empty_frame()));
        lab.ui.tick(1, start);
        let issued = start + REFRESH;
        lab.ui.tick(1, issued);
        let fresh = lab.rx.try_recv().unwrap();
        assert!(fresh.response.send(Err(error)).is_ok());
        let arrived = start + Duration::from_millis(2600);
        lab.ui.tick(1, arrived);
        assert!(lab.ui.task_view(arrived).is_none());
        assert!(lab.ui.terminal(arrived).is_none());
        assert!(!lab.ui.send_line(&binding, "exit", arrived));
    }
}

#[test]
fn terminal_fixture_setup_does_not_dispatch_follow_or_extend_any_proof() {
    for manual_setup in [true, false] {
        let mut lab = Lab::new();
        let task = lab.run.artifacts[0].reference.task.clone();
        let info = context(&task);
        let binding = info.current().unwrap().binding.clone();
        let start = lab.now;
        lab.ui
            .lookup(&serde_json::to_string(&task).unwrap(), 1, start);
        answer_context(lab.rx.try_recv().unwrap(), info, start + BUDGET);
        lab.ui.tick(1, start);
        let (port, mut sessions) = mpsc::channel(1);
        lab.ui.terminal.queue = Some(port);
        assert!(lab.ui.open_terminal(&binding, false, start));
        let mut connection = sessions.try_recv().unwrap();
        lab.ui.test_terminal_setup_tick(start);
        assert!(connection.test_output(empty_frame()));
        lab.ui.test_terminal_setup_tick(start);
        let visible_until = lab.ui.terminal(start).unwrap().test_visible_until();
        let progress_until = lab.ui.test_progress_until();
        let follow_next = lab.ui.follow.as_ref().unwrap().next;
        if manual_setup {
            lab.ui.test_terminal_setup_tick(start + REFRESH);
            assert!(
                lab.rx.try_recv().is_err(),
                "setup dispatched an unrelated automatic Context"
            );
            assert_eq!(lab.ui.follow.as_ref().unwrap().next, follow_next);
        } else {
            // Ordinary production tick must retain the independent automatic
            // follow path. This is not a globally disabled refresh timer.
            lab.ui.tick(1, start + REFRESH);
            let refresh = lab
                .rx
                .try_recv()
                .expect("normal tick did not dispatch automatic follow");
            assert!(
                refresh.query.locator.task == task
                    && refresh.query.locator.run.is_none()
                    && refresh.query.body.is_none()
                    && !refresh.query.activity
            );
            assert_eq!(refresh.deadline, start + REFRESH + BUDGET);
        }
        assert_eq!(lab.ui.test_progress_until(), progress_until);
        assert_eq!(
            lab.ui
                .terminal(start + REFRESH)
                .unwrap()
                .test_visible_until(),
            visible_until
        );
        assert_eq!(progress_until, Some(start + BUDGET));
        assert_eq!(visible_until, Some(start + BUDGET));
        lab.ui.test_terminal_setup_tick(start + BUDGET);
        assert!(lab.ui.task_view(start + BUDGET).is_none());
        assert!(lab.ui.terminal(start + BUDGET).is_none());
        assert!(
            !connection.test_output(empty_frame()),
            "setup revived a frame after the original proof expired"
        );
    }
}
