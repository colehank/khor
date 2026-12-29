use super::*;

fn screen(now: Instant) -> (Screen, mpsc::Receiver<Command>) {
    let (queue, requests) = mpsc::channel(2);
    let task = TaskRef {
        node: "device".into(),
        store: "store".into(),
        task: "one".into(),
    };
    let screen = Screen {
        binding: SessionBinding {
            task,
            revision: 1,
            node: "device".into(),
            session: "session".into(),
            generation: "epoch".into(),
        },
        write: true,
        grid: new_engine(80, 24).unwrap(),
        queue,
        waiting: VecDeque::new(),
        next: now,
        cursor: 0,
        visible: Some(now + BUDGET),
        last: "",
        exited: false,
        unresolved: false,
        checks: 0,
        gap: false,
    };
    (screen, requests)
}

fn task(binding: &SessionBinding) -> OpenTask {
    OpenTask {
        supported: true,
        context: TaskContext {
            progress: durable::Progress {
                task: binding.task.clone(),
                revision: 1,
                phase: durable::TaskPhase::Draft,
                input_version: None,
                latest_run: None,
            },
            plan: None,
            sessions: vec![durable::VisibleSession {
                binding: binding.clone(),
                writable: true,
            }],
        },
    }
}

#[test]
fn a_late_frame_cannot_restore_a_changed_or_expired_controller() {
    let now = Instant::now();
    for change in 0..5 {
        let (mut s, mut requests) = screen(now);
        let mut open = task(&s.binding);
        s.advance(now).unwrap();
        let request = requests.try_recv().unwrap();
        let mut port = Port {
            current: Some(s),
            ..Port::default()
        };
        let row = &mut open.context.sessions[0];
        match change {
            0 => row.writable = false,
            1 => row.binding.generation = "replacement".into(),
            2 => open.context.progress.revision += 1,
            3 => open.context.sessions.clear(),
            _ => {}
        }
        assert!(port.tick(Some(&open), if change == 4 { now + BUDGET } else { now }));
        assert!(port.get(now).is_none());
        assert!(request.response.send(Ok(Frame::Delivered)).is_err());
    }
}

#[test]
fn one_input_during_a_read_then_only_bounded_receipt_checks() {
    let mut now = Instant::now();
    let (s, mut requests) = screen(now);
    let b = s.binding.clone();
    let mut port = Port {
        current: Some(s),
        ..Port::default()
    };
    let open = task(&b);
    port.tick(Some(&open), now);
    assert!(port.send(&b, "中文", now));
    assert!(!port.send(&b, "中文", now));
    let read = requests.try_recv().unwrap();
    assert!(matches!(read.action, Action::Read(0)));
    assert!(
        read.response
            .send(Ok(Frame::Data(Output {
                start: 0,
                next: 0,
                gap: false,
                bytes: vec![],
                exited: false,
                input_ready: None
            })))
            .is_ok()
    );
    port.tick(Some(&open), now);
    let input = requests.try_recv().unwrap();
    assert!(matches!(input.action,Action::Input(bytes) if bytes=="中文\r".as_bytes()));
    assert!(input.response.send(Ok(Frame::Pending)).is_ok());
    port.tick(Some(&open), now);
    for _ in 0..3 {
        now += Duration::from_secs(1);
        port.tick(Some(&open), now);
        let check = requests.try_recv().unwrap();
        assert!(matches!(check.action, Action::Check));
        assert!(check.response.send(Ok(Frame::Pending)).is_ok());
        port.tick(Some(&open), now);
        assert!(!port.send(&b, "again", now));
    }
    now += Duration::from_secs(1);
    port.tick(Some(&open), now);
    assert!(matches!(
        requests.try_recv().unwrap().action,
        Action::Read(0)
    ));
    assert!(port.verify(&b, now));
    assert!(matches!(requests.try_recv().unwrap().action, Action::Check));
}
