use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command as Process, Stdio},
};

fn wait(view: &mut Viewer, step: &str, done: impl Fn(&Viewer, Instant) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let now = Instant::now();
        view.tick(1, now);
        if done(view, now) {
            return;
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
        writeln!(input, "{request}").unwrap();
        assert_eq!(output.next().unwrap().unwrap(), answer);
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
