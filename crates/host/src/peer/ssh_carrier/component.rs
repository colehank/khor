//! Opt-in real fixed-service/PTY component. Explicitly NOT an SSH/sshd proof.
use super::*;
use std::{
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
};
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Transport {
    FixedServiceStdioNotSsh,
    PrivateOpenssh,
}
impl Transport {
    fn label(self) -> &'static str {
        match self {
            Self::FixedServiceStdioNotSsh => "fixed_service_stdio_not_ssh",
            Self::PrivateOpenssh => "private_openssh",
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionScope {
    id: String,
    generation: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    version: u32,
    transport: Transport,
    root: PathBuf,
    source: PathBuf,
    target: PathBuf,
    target_home: PathBuf,
    peer: PathBuf,
    address: std::net::SocketAddr,
    session: SessionScope,
    beta: SessionScope,
}
fn stage(value: &str) {
    println!("KHOR_SSH_STAGE:{value}");
    std::io::stdout().flush().unwrap();
}
fn ack(expected: &str) -> Result<()> {
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    if line.trim() != expected {
        return error("component controller did not confirm original stage");
    }
    Ok(())
}
fn receipt_observation(reply: &terminal::Reply, started: Instant, query: usize) {
    let class = if !reply.ok {
        "refused"
    } else {
        match reply.value["state"].as_str() {
            Some("delivered") => "delivered",
            Some("unknown") => "unknown",
            _ => "other",
        }
    };
    println!(
        "KHOR_SSH_RECEIPT:{}",
        serde_json::json!({"query":query,"class":class,"elapsed_ms":started.elapsed().as_secs_f64()*1000.})
    );
    std::io::stdout().flush().unwrap();
}
fn receipt_offset(query: usize) -> Duration {
    Duration::from_millis(if query == 0 { 20 } else { query as u64 * 1000 })
}
fn scope(session: &SessionScope) -> terminal::Scope {
    terminal::Scope {
        session: session.id.clone(),
        generation: session.generation.clone(),
        attachment: "ssh-component".into(),
    }
}
fn identity(reply: &terminal::Reply, session: &SessionScope) {
    assert!(reply.ok, "original session attachment refused");
    let value = &reply.value["session"];
    assert!(
        value["id"] == session.id && value["generation"] == session.generation,
        "original PTY identity changed"
    );
}
async fn component(source: &PeerHost, target: &PeerHost, plan: &Plan) -> Result<SshTerminal> {
    let destination = Target {
        device: target.id.to_string(),
        session: plan.session.id.clone(),
        generation: plan.session.generation.clone(),
    };
    if matches!(plan.transport, Transport::PrivateOpenssh) {
        return source.terminal_over_ssh("owned-test", destination).await;
    }
    let started = Instant::now();
    let setup = started + REQUEST;
    let until = started + LIFETIME;
    tokio::time::timeout_at(setup.into(), source.authorize(target.id)).await??;
    let store = source.store.clone();
    let slot = tokio::time::timeout_at(
        setup.into(),
        source.record_io(move || store.peer_relay_slot()),
    )
    .await??;
    let mut command = tokio::process::Command::new(&plan.peer);
    command
        .arg("ssh-carrier-stdio")
        .env("HOME", &plan.target_home);
    let (owned, reader, writer) = Owned::launch(command, slot)?;
    source
        .connect_ssh_owned(destination, reader, writer, setup, until, owned)
        .await
}
fn occupied(store: &PrivateStore) -> Result<usize> {
    let mut free = Vec::new();
    for _ in 0..8 {
        match store.peer_relay_slot() {
            Ok(slot) => free.push(slot),
            Err(error) if error.to_string() == "device peer relay capacity exhausted" => break,
            Err(error) => return Err(error),
        }
    }
    Ok(8 - free.len())
}
async fn reclaimed(source: &PeerHost, target: &PeerHost, admitted: Instant) -> Result<f64> {
    let until = admitted + Duration::from_secs(8);
    tokio::time::timeout_at(until.into(), async {
        loop {
            if Instant::now() >= until {
                return error("original resource gate expired before sample");
            }
            let counts = [occupied(&source.store)?, occupied(&target.store)?];
            if Instant::now() >= until {
                return error("resource sample completed beyond original gate");
            }
            if counts == [0, 0] {
                return Ok(admitted.elapsed().as_secs_f64() * 1000.);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?
}
fn inside(root: &Path, path: &Path) -> Result<()> {
    if !path.canonicalize()?.starts_with(root) {
        return error("component path is outside its private fixture");
    }
    Ok(())
}
async fn run_component(expected: Transport) -> Result<()> {
    let path = std::env::var_os("KHOR_QA_SSH_COMPONENT_PLAN")
        .ok_or("run the private component.py fixture")?;
    let path = PathBuf::from(path);
    let parent = path.parent().ok_or("component plan parent missing")?;
    khor_protocol::check_private_dir(parent)?;
    if !std::fs::symlink_metadata(&path)?.is_file() {
        return error("component plan must be an owned regular file");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path)?
        .take(16385)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 16384 {
        return error("component plan oversized");
    }
    let plan: Plan = serde_json::from_slice(&bytes)?;
    if plan.version != 1 || plan.transport != expected {
        return error("unsupported component plan");
    }
    let root = plan.root.canonicalize()?;
    khor_protocol::check_private_dir(&root)?;
    for path in [&plan.source, &plan.target] {
        inside(&root, path)?;
        khor_protocol::check_private_dir(path)?;
    }
    khor_protocol::check_private_dir(&plan.target_home)?;
    match plan.transport {
        Transport::FixedServiceStdioNotSsh => inside(&root, &plan.target_home)?,
        Transport::PrivateOpenssh => {
            let home = plan.target_home.canonicalize()?;
            let current = std::env::var_os("HOME").ok_or("private SSH HOME missing")?;
            if Path::new(&current).canonicalize()? != home
                || root == home
                || !root.starts_with(&home)
            {
                return error("private SSH fixture must remain inside its explicit current HOME");
            }
        }
    }
    let source = PeerHost::open(&plan.source)?;
    let target = PeerHost::open(&plan.target)?;
    let endpoint = source.bind("127.0.0.1:0".parse()?).await?;
    let mut native = source
        .terminal_connect(&endpoint, target.id, plan.address)
        .await?;
    identity(
        &native.attach(scope(&plan.session), false, false).await?,
        &plan.session,
    );
    let native_connection = native.component_connection_marker();
    let mut ssh = component(&source, &target, &plan).await?;
    identity(
        &ssh.client()
            .attach(scope(&plan.session), true, false)
            .await?,
        &plan.session,
    );
    let carried = ssh.client().diagnostics();
    assert_eq!(carried.mode, "ssh");
    assert!(carried.local_addresses.is_empty() && !carried.paths.is_empty());
    assert!(carried.paths.iter().all(|path| path.kind == "ssh"));
    assert!(
        !native.attach(scope(&plan.session), true, false).await?.ok,
        "a second Gateway admitted a competing writer"
    );
    let mut readonly = component(&source, &target, &plan).await?;
    identity(
        &readonly
            .client()
            .attach(scope(&plan.session), false, false)
            .await?,
        &plan.session,
    );
    assert!(
        readonly
            .client()
            .act(terminal::Action::Input {
                request: "denied".into(),
                bytes: b"printf Y >> effects\n".to_vec()
            })
            .await
            .is_err(),
        "readonly view acquired input permission"
    );
    readonly.close().await?;
    assert!(ssh.client().act(terminal::Action::WriteReady).await?.value["writable"] == true);
    let input_started = Instant::now();
    let mut delivered = ssh
        .client()
        .act(terminal::Action::Input {
            request: "1".into(),
            bytes: b"printf X >> effects; printf '\\nSSH-COMPONENT\\n'\n".to_vec(),
        })
        .await?;
    let input_until = input_started + Duration::from_secs(8);
    let mut receipts = 0;
    receipt_observation(&delivered, input_started, 0);
    while !delivered.ok || delivered.value["state"] != "delivered" {
        if Instant::now() >= input_until || receipts == 8 {
            tokio::time::sleep_until(input_until.into()).await;
            return error("original input receipt remained unconfirmed");
        }
        tokio::time::sleep_until((input_started + receipt_offset(receipts)).into()).await;
        if Instant::now() >= input_until {
            return error("original input receipt deadline before query");
        }
        receipts += 1;
        delivered = tokio::time::timeout_at(
            input_until.into(),
            ssh.client().act(terminal::Action::Receipt {
                request: "1".into(),
            }),
        )
        .await??;
        receipt_observation(&delivered, input_started, receipts);
    }
    if Instant::now() >= input_until {
        return error("original input confirmed after receipt gate");
    }
    stage("input_confirmed");
    let output_until = Instant::now() + Duration::from_secs(8);
    let mut output_seen = false;
    for _ in 0..8 {
        let reply = tokio::time::timeout_at(output_until.into(), ssh.read(0)).await??;
        assert!(reply.ok, "original SSH read refused");
        let bytes: Vec<u8> = serde_json::from_value(reply.value["bytes"].clone())?;
        if bytes
            .windows(b"SSH-COMPONENT".len())
            .any(|part| part == b"SSH-COMPONENT")
        {
            output_seen = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        Instant::now() < output_until,
        "output observation completed late"
    );
    assert!(
        output_seen,
        "real PTY output did not reach fixed-service carrier"
    );
    identity(
        &native.attach(scope(&plan.beta), false, false).await?,
        &plan.beta,
    );
    assert!(native.act(terminal::Action::KeepAlive).await?.ok);
    stage("arm_cancel_read");
    ack("ARMED")?;
    let pending = tokio::spawn(async move { ssh.read(0).await });
    if let Err(error) = ack("ARRIVED") {
        pending.abort();
        let _ = pending.await;
        return Err(error);
    }
    let cancel_started = Instant::now();
    pending.abort();
    match pending.await {
        Err(error) => assert!(error.is_cancelled()),
        Ok(_) => panic!("cancelled original read unexpectedly completed"),
    }
    identity(
        &native.attach(scope(&plan.session), true, true).await?,
        &plan.session,
    );
    assert!(
        native.act(terminal::Action::WriteReady).await?.value["writable"] == true,
        "native writer did not survive cancelled SSH read"
    );
    assert_eq!(native.component_connection_marker(), native_connection);
    stage("cancelled_native_preserved");
    ack("RELEASED")?;
    let cancel_release_ms = reclaimed(&source, &target, cancel_started).await?;
    let mut final_view = component(&source, &target, &plan).await?;
    identity(
        &final_view
            .client()
            .attach(scope(&plan.session), false, false)
            .await?,
        &plan.session,
    );
    target.revoke_terminal(source.id, &plan.session.id)?;
    if let Ok(reply) = final_view.read(0).await {
        assert!(!reply.ok, "revoked SSH grant still read protected output");
    }
    identity(
        &native.attach(scope(&plan.beta), false, false).await?,
        &plan.beta,
    );
    assert!(native.act(terminal::Action::KeepAlive).await?.ok);
    assert_eq!(native.component_connection_marker(), native_connection);
    let closed = Instant::now();
    final_view.close().await?;
    let release_ms = reclaimed(&source, &target, closed).await?;
    native.close();
    endpoint.close().await;
    println!(
        "KHOR_SSH_COMPONENT:{}",
        serde_json::json!({"passed":true,"transport":plan.transport.label(),"production_ssh_path":matches!(plan.transport, Transport::PrivateOpenssh),"original_pty":true,"source_input_calls":1,"original_receipt_queries":receipts,"readonly_input_denied":true,"shared_writer_exclusion":true,"cancel_preserved_native_connection":true,"revoked_read_denied":true,"other_session_preserved":true,"cancel_release_ms":cancel_release_ms,"final_release_ms":release_ms})
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the private component.py fixture and matching binaries; no SSH"]
async fn real_fixed_service_pty_component_not_ssh() -> Result<()> {
    run_component(Transport::FixedServiceStdioNotSsh).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit isolated private SSH environment and fixed owned-test service"]
async fn real_private_openssh_pty_component() -> Result<()> {
    run_component(Transport::PrivateOpenssh).await
}

#[test]
fn plan_accepts_public_scope_without_internal_endpoint_or_credentials() {
    let scope: SessionScope = serde_json::from_value(serde_json::json!({
        "id":"owned-session", "generation":"owned-generation"
    }))
    .unwrap();
    assert_eq!(scope.id, "owned-session");
    for value in [
        serde_json::json!({"id":"owned-session"}),
        serde_json::json!({"id":"owned-session", "generation":"owned-generation", "endpoint":{}}),
    ] {
        assert!(serde_json::from_value::<SessionScope>(value).is_err());
    }
}

#[test]
fn receipt_schedule_keeps_eight_queries_inside_original_gate() {
    let expected = [20, 1000, 2000, 3000, 4000, 5000, 6000, 7000];
    for (query, milliseconds) in expected.into_iter().enumerate() {
        assert_eq!(receipt_offset(query), Duration::from_millis(milliseconds));
        assert!(receipt_offset(query) < Duration::from_secs(8));
    }
}
