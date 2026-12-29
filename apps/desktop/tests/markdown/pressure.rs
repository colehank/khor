//! Controlled trusted-local helper. Test the same desktop owner handle before,
//! during and after the call. Never retry a write, only its original receipt.
use khor_desktop::{
    local_sessions::{
        InputOutcome, SessionHandle,
        markdown::{Lifetime, Lines, Package},
    },
    text_output,
};
use khor_host::{markdown::Error, package::Catalog};
use std::{
    fs,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

const ID: &str = "markdown.export";

fn acknowledge(handle: &SessionHandle, label: &str) {
    let start = Instant::now();
    let budget = Duration::from_secs(2);
    let offer = handle.write_offer().unwrap().offer.unwrap();
    let pending = handle
        .prepare_input(offer, format!("{label}\n").into_bytes())
        .unwrap();
    let mut outcome = handle.submit(&pending);
    while matches!(outcome, InputOutcome::Waiting | InputOutcome::Unconfirmed) {
        assert!(start.elapsed() < budget, "unconfirmed Shell input {label}");
        thread::sleep(Duration::from_millis(10));
        outcome = handle.receipt(&pending.receipt_reference());
    }
    assert_eq!(outcome, InputOutcome::Delivered);
    // A PTY echo cannot manufacture the ACK prefix. Require the shell loop to
    // consume this unique input and respond to it exactly once.
    let ack = format!("ACK-{label}");
    loop {
        let output = handle.read(0).unwrap();
        let text = text_output::project(&output.bytes);
        assert!(start.elapsed() < budget, "slow Shell input {label}");
        let seen = text.lines().filter(|line| *line == ack).count();
        if seen > 0 {
            assert_eq!(seen, 1);
            println!(
                "Shell {label} input to ACK: {} us",
                start.elapsed().as_micros()
            );
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn pid_exists(pid: u32) -> bool {
    assert!(pid > 1);
    let result = Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "pid="])
        .output()
        .unwrap();
    match result.status.code() {
        Some(0) => {
            assert_eq!(
                String::from_utf8(result.stdout).unwrap().trim(),
                pid.to_string()
            );
            true
        }
        Some(1) if result.stderr.is_empty() && result.stdout.is_empty() => false,
        _ => panic!("could not verify helper pid: {result:?}"),
    }
}

pub(super) fn verify(base: &Path, handle: &SessionHandle, lines: &Lines, digest: &str) {
    let root = base.join("pressure");
    khor_protocol::private_dir(&root).unwrap();
    let catalog = Catalog::at(&root);
    let package = Package::trusted_local(root.clone(), digest).unwrap();
    acknowledge(handle, "baseline");
    for case in ["revoke", "timeout", "exit", "crash", "rotate", "close"] {
        catalog.install_source(base.join("fault")).unwrap();
        let pid_path = root.join(ID).join("started");
        let marker = match case {
            "exit" => Some("fail"),
            "crash" => Some("crash"),
            "rotate" | "close" => Some("hold"),
            _ => None,
        };
        if let Some(name) = marker {
            fs::write(root.join(ID).join(name), "").unwrap();
        }
        let ticket = Lifetime::default();
        let draft = ticket
            .bind(handle.clone(), package.clone())
            .authorize()
            .unwrap();
        assert!(!pid_path.exists(), "helper started before selection");
        let start = Instant::now();
        thread::scope(|scope| {
            let worker = scope.spawn(move || draft.preview(lines));
            let pid = loop {
                if let Ok(s) = fs::read_to_string(&pid_path)
                    && let Ok(pid) = s.trim().parse::<u32>()
                {
                    break pid;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(4),
                    "helper failed to start"
                );
                thread::sleep(Duration::from_millis(5));
            };
            if !matches!(case, "exit" | "crash") {
                assert!(pid_exists(pid));
                acknowledge(handle, case);
                assert!(
                    !worker.is_finished() && pid_exists(pid),
                    "input queued behind helper"
                );
            }
            let wire = fs::read(root.join(ID).join("request.json")).unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&wire).unwrap(),
                serde_json::json!({"protocol_version":1,"package_id":ID,"request":"EXPORT-THIS"})
            );
            let expected = match case {
                "rotate" => {
                    let change = handle
                        .prepare_controller(&handle.terminal_info().unwrap())
                        .unwrap();
                    let controller = handle.acquire_controller(&change).unwrap();
                    handle.release_controller(&controller).unwrap();
                    Error::Denied
                }
                "close" => {
                    drop(ticket);
                    Error::Denied
                }
                _ => Error::Unavailable,
            };
            let release = Instant::now();
            match case {
                "revoke" => assert!(catalog.revoke_helper(ID).unwrap()),
                "rotate" | "close" => fs::write(root.join(ID).join("release"), "").unwrap(),
                _ => {}
            }
            assert_eq!(
                worker.join().unwrap().err(),
                Some(expected),
                "unexpected helper outcome for {case}"
            );
            assert!(!pid_exists(pid), "helper process not reaped");
            let elapsed = start.elapsed();
            if case == "timeout" {
                assert!(elapsed >= Duration::from_secs(5) && elapsed < Duration::from_secs(9));
            } else {
                assert!(
                    release.elapsed() < Duration::from_secs(2),
                    "helper was not stopped promptly"
                );
            }
            println!(
                "helper {case}: pid {pid} reaped in {} ms (since release {} ms)",
                elapsed.as_millis(),
                release.elapsed().as_millis()
            );
        });
        if case == "revoke" {
            assert!(
                Lifetime::default()
                    .bind(handle.clone(), package.clone())
                    .authorize()
                    .is_err()
            );
        }
        assert!(catalog.uninstall(ID).unwrap());
        assert!(!root.join(ID).exists());
        acknowledge(handle, &format!("after-{case}"));
    }
    fs::write(base.join("pressure.complete"), "").unwrap();
}
