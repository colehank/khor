use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command as Process, Stdio},
};

fn wait(view: &mut Viewer, step: &str, done: impl Fn(&Viewer, Instant) -> bool) {
    wait_driven(view, step, done, false);
}
fn wait_terminal_setup(view: &mut Viewer, step: &str, done: impl Fn(&Viewer, Instant) -> bool) {
    wait_driven(view, step, done, true);
}
fn wait_driven(
    view: &mut Viewer,
    step: &str,
    done: impl Fn(&Viewer, Instant) -> bool,
    terminal_setup: bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut evidence = trace::Span::start(match step {
        "read progress" => "test-progress",
        "observe" => "test-observe",
        "granted" => "test-granted",
        "read first" => "test-read-first",
        "take control" => "test-take-control",
        "receipt" => "test-receipt",
        "revoked" => "test-revoked",
        "client gate" => "test-client-gate",
        _ => "unknown",
    });
    loop {
        let now = Instant::now();
        if terminal_setup {
            view.test_terminal_setup_tick(now);
        } else {
            view.tick(1, now);
        }
        if done(view, now) {
            evidence.end("ok");
            return;
        }
        if now >= deadline {
            evidence.end("expired");
        }
        assert!(
            now < deadline,
            "{step}: {} / {} / {}",
            view.notice(),
            view.terminal_notice(),
            view.terminal(now).map_or("", Screen::notice)
        );
        std::thread::sleep(Duration::from_millis(40));
    }
}
#[test]
#[ignore = "requires KHOR_TASK_TEST_BINS with real khor-peer, khor-task, khor-node and khor-session-host"]
fn independent_reader_explicitly_takes_over_once_and_loses_only_the_terminal() {
    let helper = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/desktop/task_control.py");
    let mut lab = Process::new("python3")
        .arg("-S")
        .arg(helper)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = lab.stdin.take().unwrap();
    let mut output = BufReader::new(lab.stdout.take().unwrap()).lines();
    let data: serde_json::Value = serde_json::from_str(&output.next().unwrap().unwrap()).unwrap();
    let mut step = |request: &str, answer: &str| {
        let mut evidence = trace::Span::start(match request {
            "transfer" => "test-transfer",
            "revoke" => "test-revoke",
            "end" => "test-end",
            _ => "unknown",
        });
        writeln!(input, "{request}").unwrap();
        assert_eq!(output.next().unwrap().unwrap(), answer);
        evidence.end("ok");
    };
    let mut args = Arguments::default();
    for (name, key) in [
        ("identity", "identity"),
        ("node", "node"),
        ("hint", "address"),
    ] {
        args.set(
            &format!("--receipt-{name}"),
            data[key].as_str().unwrap().into(),
        )
        .unwrap();
    }
    args.set("--receipt-bind", "127.0.0.1:0".into()).unwrap();
    let mut view = Viewer::new(args.finish().unwrap().unwrap()).unwrap();
    view.lookup(&data["task"].to_string(), 1, Instant::now());
    wait(&mut view, "read progress", |v, n| {
        v.task_view(n)
            .is_some_and(|t| t.context.current().is_some())
    });
    let now = Instant::now();
    let task = view.task_view(now).unwrap();
    assert!(task.context.plan.is_none());
    let row = task.context.current().unwrap();
    assert!(!row.writable);
    let b = row.binding.clone();
    assert!(!view.open_terminal(&b, true, now));
    assert!(view.open_terminal(&b, false, now));
    wait(&mut view, "observe", |v, n| {
        v.terminal(n).is_some_and(|s| s.snapshot(n).is_some())
    });
    assert!(!view.open_terminal(&b, true, Instant::now()));
    assert!(!view.send_line(&b, "exit", Instant::now()));
    step("transfer", "transferred");
    wait(&mut view, "granted", |v, n| {
        v.task_view(n)
            .is_some_and(|t| t.context.current().is_some_and(|s| s.writable))
    });
    view.stop_terminal();
    assert!(!view.open_terminal(&b, true, Instant::now()));
    assert!(view.open_terminal(&b, false, Instant::now()));
    wait(&mut view, "read first", |v, n| {
        v.terminal(n).is_some_and(|s| s.ready(n))
    });
    assert!(view.open_terminal(&b, true, Instant::now()));
    wait(&mut view, "take control", |v, n| {
        v.terminal(n).is_some_and(|s| s.can_send(n))
    });
    assert!(!view.send_line(&b, "bad\nline", Instant::now()));
    let line = "printf '%sX' $$ >> desktop-proof";
    assert!(view.send_line(&b, line, Instant::now()));
    assert!(!view.send_line(&b, line, Instant::now()));
    wait(&mut view, "receipt", |v, n| {
        v.terminal(n).is_some_and(|s| s.last == "已送达")
    });
    step("revoke", "revoked");
    wait(&mut view, "revoked", |v, n| {
        v.terminal(n).is_none()
            && v.task_view(n)
                .is_some_and(|t| t.context.sessions.is_empty())
    });
    assert!(!view.open_terminal(&b, false, Instant::now()));
    assert!(!view.send_line(&b, line, Instant::now()));
    drop(view);
    step("end", "original-once");
    assert!(lab.wait().unwrap().success());
}

#[test]
#[ignore = "requires KHOR_TASK_TEST_BINS with the same real helper programs"]
fn fresh_context_completes_while_a_client_only_read_is_gated() {
    struct Helper {
        child: std::process::Child,
        input: Option<std::process::ChildStdin>,
    }
    impl Helper {
        fn finish(&mut self) -> bool {
            drop(self.input.take());
            self.child.wait().is_ok_and(|status| status.success())
        }
    }
    impl Drop for Helper {
        fn drop(&mut self) {
            // EOF uses the fixture's existing owned-process cleanup. Never
            // discover/kill a PID or leave the expected-red fixture running.
            let _ = self.finish();
        }
    }
    struct Release(Arc<test_gate::ReadGate>);
    impl Drop for Release {
        fn drop(&mut self) {
            self.0.release();
        }
    }
    let helper = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/desktop/task_control.py");
    let mut child = Process::new("python3")
        .arg("-S")
        .arg(helper)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let input = child.stdin.take();
    let mut fixture = Helper { child, input };
    let data: serde_json::Value = serde_json::from_str(&output.next().unwrap().unwrap()).unwrap();
    let mut args = Arguments::default();
    for (name, key) in [
        ("identity", "identity"),
        ("node", "node"),
        ("hint", "address"),
    ] {
        args.set(
            &format!("--receipt-{name}"),
            data[key].as_str().unwrap().into(),
        )
        .unwrap();
    }
    args.set("--receipt-bind", "127.0.0.1:0".into()).unwrap();
    let (gate, cues) = test_gate::ReadGate::new();
    let mut settings = args.finish().unwrap().unwrap();
    settings.test_read_gate = Some(gate.clone());
    let mut view = Viewer::new(settings).unwrap();
    let _release = Release(gate.clone());
    let reference = data["task"].to_string();
    view.lookup(&reference, 1, Instant::now());
    wait(&mut view, "read progress", |v, now| {
        v.task_view(now)
            .is_some_and(|t| t.context.current().is_some())
    });
    let binding = view
        .task_view(Instant::now())
        .unwrap()
        .context
        .current()
        .unwrap()
        .binding
        .clone();
    assert!(view.open_terminal(&binding, false, Instant::now()));
    let entered = std::cell::Cell::new(None);
    wait_terminal_setup(&mut view, "client gate", |_, _| {
        if let Ok(deadline) = cues.entered.try_recv() {
            entered.set(Some(deadline));
        }
        entered.get().is_some()
    });
    let read_deadline = entered.get().unwrap();
    let old_context_until = view.test_progress_until().unwrap();
    assert!(
        old_context_until < read_deadline,
        "setup did not stagger Context and frame budgets"
    );
    assert!(
        view.terminal(Instant::now())
            .is_some_and(|screen| screen.ready(Instant::now())),
        "setup frame was not current"
    );
    let frame_until = view
        .terminal(Instant::now())
        .unwrap()
        .test_visible_until()
        .unwrap();
    assert!(
        old_context_until < frame_until && frame_until < read_deadline,
        "setup did not isolate Context expiry from the last frame"
    );
    assert!(
        !view.test_pending(),
        "setup already had an unrelated Context in flight"
    );
    view.lookup(&reference, 1, Instant::now());
    assert!(
        view.test_pending(),
        "fresh Context did not enter the controlled queue"
    );
    gate.probe();
    let remaining = || old_context_until.saturating_duration_since(Instant::now());
    let control = cues
        .control
        .recv_timeout(remaining())
        .expect("direct Context control was unavailable")
        .expect("direct Context control was not authorized");
    assert!(
        control
            .context
            .current()
            .is_some_and(|row| row.binding == binding),
        "direct Context changed binding"
    );
    assert!(
        gate.held() && Instant::now() < old_context_until,
        "client gate or old proof expired before the scheduling check"
    );
    let started = cues.started.recv_timeout(remaining()).is_ok();
    let completed = started && matches!(cues.completed.recv_timeout(remaining()), Ok(true));
    let still_held = gate.held();
    let valid_window = still_held && Instant::now() < old_context_until;
    view.tick(1, Instant::now());
    let retained = !view.test_pending()
        && view
            .terminal(Instant::now())
            .is_some_and(|screen| screen.ready(Instant::now()));
    assert!(!view.send_line(&binding, "exit", Instant::now()));
    drop(view);
    let closed = cues
        .closed
        .recv_timeout(read_deadline.saturating_duration_since(Instant::now()))
        .is_ok();
    let released_on_close = !gate.held();
    gate.release();
    let clean = fixture.finish();
    drop(fixture);
    assert!(clean, "owned fixture cleanup failed");
    // Expected red on the original single worker, after owned cleanup. No
    // artificial server delay, sleep, grant mutation, Input or new endpoint.
    if !started {
        assert!(
            still_held,
            "client gate deadline elapsed before queue observation"
        );
        panic!("fresh Context starved behind the client-only blocked Read");
    }
    assert!(
        completed,
        "dispatched Context was not confirmed before the original proof deadline"
    );
    assert!(
        valid_window && retained,
        "fresh Context did not preserve the still-current frame"
    );
    assert!(
        closed && released_on_close,
        "closing the viewer left its blocked worker alive"
    );
}
