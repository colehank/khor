use super::*;

fn info(lab: &Lab) -> TaskActivity {
    let task = lab.run.artifacts[0].reference.task.clone();
    TaskActivity {
        task: task.clone(),
        revision: 3,
        phase: durable::TaskPhase::Ready,
        latest: "later".into(),
        run: lab.run.clone(),
        plan: Some(durable::ActivityPlan {
            goal: "make a report".to_owned(),
            criteria: vec!["ok".into()],
            exit: None,
        }),
        sessions: vec![durable::SessionBinding {
            node: task.node.clone(),
            task,
            revision: 2,
            session: "tty".into(),
            generation: "g1".into(),
        }],
        handoffs: vec![],
        display_ms: 5000,
    }
}
fn send(query: Request, info: TaskActivity, now: Instant) {
    assert!(query.query.activity);
    assert!(
        query
            .response
            .send(Ok(Readout {
                status: Status::Run(info.run.clone()),
                progress_until: now + BUDGET,
                activity: Some((info, now + BUDGET)),
                display: None
            }))
            .is_ok()
    );
}

#[test]
fn opt_in_and_filter_each_refresh_without_changing_the_run() {
    let mut lab = Lab::new();
    lab.read();
    lab.ui.toggle_activity(1, lab.now);
    let mut data = info(&lab);
    assert!(data.matches(&data.task, &lab.run.id));
    send(lab.rx.try_recv().unwrap(), data.clone(), lab.now);
    assert!(lab.ui.tick(1, lab.now));
    assert_eq!(lab.ui.activity(lab.now), Some(&data));
    send(lab.next(), data.clone(), lab.now);
    assert!(!lab.ui.tick(1, lab.now));
    data.sessions.clear();
    send(lab.next(), data.clone(), lab.now);
    assert!(lab.ui.tick(1, lab.now));
    assert!(lab.ui.activity(lab.now).unwrap().sessions.is_empty());
    let pending = lab.next();
    lab.ui.toggle_activity(1, lab.now);
    send(pending, data, lab.now);
    lab.ui.tick(1, lab.now);
    assert!(lab.ui.activity(lab.now).is_none());
    assert!(lab.ui.progress(lab.now).is_some());
    assert!(!lab.next().query.activity);
}

#[test]
fn old_host_or_expired_renewal_preserves_progress_only() {
    let mut lab = Lab::new();
    lab.read();
    lab.ui.toggle_activity(1, lab.now);
    let request = lab.rx.try_recv().unwrap();
    lab.answer(request, None);
    lab.ui.tick(1, lab.now);
    assert!(!lab.ui.expanding());
    assert!(lab.ui.notice().contains("不支持"));
    lab.ui.toggle_activity(1, lab.now);
    let mut data = info(&lab);
    data.display_ms = 3000;
    let request = lab.rx.try_recv().unwrap();
    assert!(
        request
            .response
            .send(Ok(Readout {
                status: Status::Run(data.run.clone()),
                progress_until: lab.now + BUDGET,
                activity: Some((data.clone(), lab.now + Duration::from_secs(3))),
                display: None
            }))
            .is_ok()
    );
    lab.ui.tick(1, lab.now);
    let pending = lab.next();
    lab.now += Duration::from_secs(1);
    send(pending, data, lab.now);
    assert!(lab.ui.tick(1, lab.now));
    assert!(lab.ui.notice().contains("到期"));
    assert!(lab.ui.activity(lab.now).is_none());
    assert!(!lab.ui.expanding());
    assert!(lab.ui.progress(lab.now).is_some());
}

#[test]
fn never_display_foreign_or_unverified_activity_rows() {
    let lab = Lab::new();
    let task = &lab.run.artifacts[0].reference.task;
    let mut data = info(&lab);
    data.sessions[0].generation = "".into();
    assert!(!data.matches(task, &lab.run.id));
    data.sessions[0].generation = "g2".into();
    data.sessions[0].task.store = "other".into();
    assert!(!data.matches(task, &lab.run.id));
    data = info(&lab);
    data.plan = None;
    assert!(!data.matches(task, &lab.run.id));
    data.sessions.clear();
    assert!(data.matches(task, &lab.run.id));
    data.display_ms = 5001;
    assert!(!data.matches(task, &lab.run.id));
}
