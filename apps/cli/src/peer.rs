//! Explicit identity/status CLI and a narrow trusted gateway to an existing local PTY.
#[cfg(all(unix, feature = "peer-relay"))]
mod peer_forward;
#[cfg(all(unix, any(feature = "peer-relay", feature = "ssh-carrier")))]
mod peer_local_read;
#[cfg(all(unix, feature = "ssh-carrier"))]
mod peer_ssh;
#[cfg(unix)]
mod peer_terminal;
#[cfg(unix)]
mod terminal_input;
#[cfg(unix)]
use khor_host::peer::{DeviceId, PeerHost, Result};

#[cfg(unix)]
fn print_json(value: serde_json::Value) -> Result<()> {
    use std::io::Write;
    println!("{value}");
    std::io::stdout().flush()?;
    Ok(())
}

#[cfg(unix)]
fn read_choice_shutdown(stage: &'static str, started: std::time::Instant, enabled: bool) {
    if enabled && std::env::var("KHOR_DIAG_TRACE").is_ok_and(|v| v == "1") {
        eprintln!(
            "{}",
            serde_json::json!({"read_choice_shutdown": {
                "stage": stage,
                "elapsed_us": started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
            }})
        );
    }
}

#[cfg(unix)]
fn validate_read_candidate_lease_flag(enabled: bool, command: &str) -> Result<()> {
    if enabled && (!cfg!(feature = "peer-relay") || command != "serve-terminal-relay") {
        return Err("--allow-read-candidate-lease only accepts short readonly leases on an explicit peer-relay terminal target; source selection uses --foreground-read-choice".into());
    }
    Ok(())
}

#[cfg(unix)]
fn validate_ssh_gateway_flag(enabled: bool, command: &str) -> Result<()> {
    if enabled
        && (!cfg!(feature = "ssh-carrier")
            || !(command == "serve-terminal"
                || (command == "serve-terminal-relay" && cfg!(feature = "peer-relay"))))
    {
        return Err("--allow-ssh-carrier requires an existing Unix serve-terminal Gateway and ssh-carrier feature".into());
    }
    Ok(())
}
#[cfg(unix)]
fn enable_ssh_gateway(host: PeerHost, enabled: bool) -> Result<PeerHost> {
    if !enabled {
        return Ok(host);
    }
    #[cfg(feature = "ssh-carrier")]
    {
        host.with_ssh_carrier()
    }
    #[cfg(not(feature = "ssh-carrier"))]
    {
        Err("SSH carrier feature is disabled".into())
    }
}
#[cfg(unix)]
fn validate_fixed_stdio(args: &[String]) -> Result<()> {
    if args.len() != 1 || args[0] != "ssh-carrier-stdio" {
        return Err("fixed SSH stdio service accepts no arguments or options".into());
    }
    Ok(())
}
#[cfg(unix)]
fn display_mode(mode: &str) -> &str {
    match mode {
        "relay_only" => "relay-only",
        "auto_direct_relay" => "auto-direct-relay",
        "native_auto_relay_pool" => "native-auto-relay-pool",
        _ => "direct-private",
    }
}

#[cfg(unix)]
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    use serde_json::json;
    use std::{path::Path, time::Duration};
    let process_started = std::time::Instant::now();
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "ssh-carrier-stdio") {
        validate_fixed_stdio(&args)?;
        #[cfg(feature = "ssh-carrier")]
        {
            return khor_host::peer::ssh_carrier::stdio().await;
        }
        #[cfg(not(feature = "ssh-carrier"))]
        {
            return Err("SSH carrier feature is disabled".into());
        }
    }
    let mut network = None;
    let mut observe = false;
    let mut prefetch_peer_initial = false;
    let mut active_reprobe = false;
    let mut fallback_path = None;
    let mut foreground_read_choice = false;
    let mut allow_read_candidate_lease = false;
    let mut allow_ssh_carrier = false;
    let mut local_read_outcome_v1 = false;
    loop {
        match args.first().map(String::as_str) {
            Some("--allow-ssh-carrier") => {
                allow_ssh_carrier = true;
                args.remove(0);
            }
            Some("--local-read-outcome-v1") => {
                local_read_outcome_v1 = true;
                args.remove(0);
            }
            Some("--allow-read-candidate-lease") => {
                allow_read_candidate_lease = true;
                args.remove(0);
            }
            Some("--foreground-read-choice") => {
                foreground_read_choice = true;
                args.remove(0);
            }
            Some("--peer-relay-fallback") => {
                if fallback_path.is_some() || args.len() < 3 {
                    return Err(
                        "--peer-relay-fallback requires one explicit configuration file".into(),
                    );
                }
                fallback_path = Some(args[1].clone());
                args.drain(..2);
            }
            Some("--prefetch-peer-initial") => {
                prefetch_peer_initial = true;
                args.remove(0);
            }
            Some("--active-direct-reprobe") => {
                active_reprobe = true;
                args.remove(0);
            }
            Some("--observe-network") => {
                observe = true;
                args.remove(0);
            }
            Some("--network") => {
                if network.is_some() || args.len() < 4 {
                    return Err(
                        "--network requires one private configuration file and command".into(),
                    );
                }
                network = Some(khor_host::peer::NetworkConfig::load(Path::new(&args[1]))?);
                args.drain(..2);
            }
            _ => break,
        }
    }
    if args.first().is_some_and(|arg| arg == "ssh-carrier-stdio") {
        return Err("fixed SSH stdio service accepts no options".into());
    }
    let mut diagnostic = NetworkDiagnostic::new(process_started, network.as_ref());
    diagnostic.enabled |= observe;
    let usage = "khor-peer init|id DATA; pair|revoke DATA PEER_ID; serve DATA BIND_IP:PORT; probe|catalog DATA BIND_IP:PORT PEER_ID PEER_IP:PORT [COUNT INTERVAL_MS]; probe-hints DATA BIND_IP:PORT PEER_ID (one IP:PORT per stdin line); serve-terminal DATA BIND RUNTIME; grant-terminal DATA RUNTIME PEER_ID SESSION read|write; revoke-terminal DATA PEER_ID SESSION; terminal DATA BIND SERVER_ID HINT SESSION GENERATION ATTACHMENT read|write|resume (JSON lines on stdin); publish-resource DATA file|agent|quota ID SOURCE; grant-resource DATA KIND ID SUBJECT TTL_MS (0 revokes); publish-inbox DATA ID; publish-exit DATA ID IP:PORT; share-session DATA RUNTIME SUBJECT SESSION view[,export] TTL --raw-output; share-machine DATA SUBJECT IDS RIGHTS TTL; revoke-share DATA GRANT; serve-sharing DATA BIND RUNTIME; guest DATA BIND SERVER_ID HINT GRANT; inbox|unpublish DATA ID";
    if args.len() < 2 {
        return Err(usage.into());
    }
    validate_read_candidate_lease_flag(allow_read_candidate_lease, &args[0])?;
    validate_ssh_gateway_flag(allow_ssh_carrier, &args[0])?;
    if args[0] == "terminal-ssh" && (!cfg!(feature = "ssh-carrier") || network.is_some()) {
        return Err("terminal-ssh requires ssh-carrier and one explicit SSH host, without IP/Relay policy overrides".into());
    }
    if local_read_outcome_v1
        && !((cfg!(feature = "peer-relay") && args[0] == "terminal-via")
            || (cfg!(feature = "ssh-carrier") && args[0] == "terminal-ssh"))
    {
        return Err("--local-read-outcome-v1 requires explicit terminal-via or terminal-ssh; local safe Read only".into());
    }
    if prefetch_peer_initial && (!cfg!(feature = "peer-relay") || args[0] != "terminal-via") {
        return Err("--prefetch-peer-initial requires peer-relay terminal-via".into());
    }
    if active_reprobe && (args[0] != "terminal" || !network.as_ref().is_some_and(|n| n.automatic()))
    {
        return Err(
            "--active-direct-reprobe requires an explicit auto_direct_relay terminal".into(),
        );
    }
    if fallback_path.is_some()
        && (!cfg!(feature = "peer-relay")
            || args[0] != "terminal"
            || !network.as_ref().is_some_and(|n| n.automatic())
            || active_reprobe
            || prefetch_peer_initial)
    {
        return Err("--peer-relay-fallback requires an explicit auto_direct_relay terminal without other experimental selection flags".into());
    }
    if foreground_read_choice && fallback_path.is_none() {
        return Err("--foreground-read-choice requires --peer-relay-fallback".into());
    }
    let fallback_plan: Option<serde_json::Value> = {
        #[cfg(feature = "peer-relay")]
        {
            fallback_path
                .as_deref()
                .map(peer_forward::fallback_config)
                .transpose()?
        }
        #[cfg(not(feature = "peer-relay"))]
        {
            None
        }
    };
    #[cfg(feature = "ssh-carrier")]
    let ssh_stdio = if args[0] == "terminal-ssh" {
        peer_ssh::validate_args(&args)?;
        Some(khor_host::peer::ssh_carrier::command_stdio()?)
    } else {
        None
    };
    let data = Path::new(&args[1]);
    let host = if args[0] == "init" {
        PeerHost::initialize(data)?
    } else {
        PeerHost::open(data)?
    }
    .with_network(
        network
            .unwrap_or_default()
            .with_discovery_diagnostics(observe),
    )
    .with_catalog(data)?;
    let _catalog_owner = if matches!(
        args[0].as_str(),
        "serve" | "serve-terminal" | "serve-sharing"
    ) {
        host.prepare_catalog_service()?
    } else {
        None
    };
    #[cfg(feature = "peer-relay")]
    if peer_forward::handles(&args[0]) {
        return peer_forward::run(
            host,
            &args,
            peer_forward::Options {
                observe,
                process_started,
                prefetch_initial: prefetch_peer_initial,
                allow_read_candidate_lease,
                local_read_outcome_v1,
                allow_ssh_carrier,
            },
        )
        .await;
    }
    #[cfg(feature = "ssh-carrier")]
    if let Some((input, output)) = ssh_stdio {
        return peer_ssh::run(host, &args, local_read_outcome_v1, input, output).await;
    }
    match args[0].as_str() {
        "init" | "id" if args.len() == 2 => print_json(json!({"id": host.id().to_string()})),
        "pair" | "revoke" if args.len() == 3 => {
            let peer: DeviceId = args[2].parse()?;
            host.set_pair(peer, args[0] == "pair")?;
            print_json(
                json!({"id": host.id().to_string(), "peer": peer.to_string(), "paired": args[0] == "pair"}),
            )
        }
        "serve" if args.len() == 3 => {
            let ready_started = std::time::Instant::now();
            let endpoint = host.bind_address(args[2].parse()?).await?;
            diagnostic.endpoint_ready = ready_started.elapsed();
            print_json(
                diagnostic.ready(json!({"id": host.id().to_string(), "mode":display_mode(endpoint.mode()), "addresses":endpoint.addresses()})),
            )?;
            host.serve(&endpoint, async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
        }
        "rollback-pairing" if args.len() == 2 => {
            host.rollback_pairing_record()?;
            print_json(json!({"pairing_version":1}))
        }
        "publish-resource" if args.len() == 5 => {
            host.publish_resource(&args[2], &args[3], Path::new(&args[4]))?;
            print_json(json!({"published":true}))
        }
        "workspace-discovery" if args.len() == 5 => {
            let enabled = match args[4].as_str() {
                "on" => true,
                "off" => false,
                _ => return Err("workspace-discovery requires on or off".into()),
            };
            let batch = host.set_workspace_discovery(&args[2], args[3].parse()?, enabled)?;
            print_json(json!({"enabled":enabled,"batch":batch}))
        }
        "workspace-list" if args.len() == 8 => {
            let peer: DeviceId = args[3].parse()?;
            let endpoint = host.bind_address(args[2].parse()?).await?;
            let result = async {
                let connection = host
                    .routing_connect_address(&endpoint, peer, args[4].parse()?)
                    .await?;
                let target = khor_host::peer::routing::WorkspaceList {
                    version: 1,
                    node: peer.to_string(),
                    workspace: args[5].clone(),
                    generation: args[6].clone(),
                    batch: args[7].clone(),
                };
                let reply = connection.workspace_list(target).await;
                connection.close();
                print_json(serde_json::to_value(reply?)?)
            }
            .await;
            endpoint.close().await;
            result
        }
        "grant-resource" if args.len() == 6 => {
            host.grant_resource(&args[2], &args[3], args[4].parse()?, args[5].parse()?)?;
            print_json(json!({"granted":true}))
        }
        "publish-inbox" if args.len() == 3 => print_json(host.publish_inbox(&args[2])?),
        "publish-exit" if args.len() == 4 => {
            print_json(host.publish_exit(&args[2], args[3].parse()?)?)
        }
        "unpublish" if args.len() == 3 => {
            host.unpublish(&args[2])?;
            print_json(json!({"unpublished":true}))
        }
        "inbox" if args.len() == 3 => print_json(host.inbox(&args[2])?),
        "share-machine" if args.len() == 6 => print_json(host.share_machine(
            args[2].parse()?,
            &args[3].split(',').map(String::from).collect::<Vec<_>>(),
            permissions(&args[4])?,
            args[5].parse()?,
        )?),
        "share-session" if args.len() == 8 && args[7] == "--raw-output" => {
            print_json(host.share_session(
                Path::new(&args[2]),
                args[3].parse()?,
                &args[4],
                permissions(&args[5])?,
                args[6].parse()?,
            )?)
        }
        "revoke-share" if args.len() == 3 => {
            host.revoke_share(&args[2])?;
            print_json(json!({"revoked":true}))
        }
        "serve-sharing" if args.len() == 4 => {
            let host = host.with_sharing(Path::new(&args[3]))?;
            let ready_started = std::time::Instant::now();
            let endpoint = host.bind_address(args[2].parse()?).await?;
            diagnostic.endpoint_ready = ready_started.elapsed();
            print_json(
                diagnostic.ready(json!({"id":host.id().to_string(),"mode":format!("sharing-{}",display_mode(endpoint.mode())),"addresses":endpoint.addresses()})),
            )?;
            host.serve(&endpoint, async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
        }
        "guest" if args.len() == 6 => {
            use khor_host::peer::sharing::{Action, Command};
            let ready_started = std::time::Instant::now();
            let endpoint = host.bind_address(args[2].parse()?).await?;
            diagnostic.endpoint_ready = ready_started.elapsed();
            let result = async {
                let client = host
                    .guest_connect_address(
                        &endpoint,
                        args[3].parse()?,
                        args[4].parse()?,
                        args[5].clone(),
                    )
                    .await?;
                let reply = client
                    .call(Command {
                        target: None,
                        action: Action::Inspect,
                    })
                    .await?;
                print_json(serde_json::to_value(&reply)?)?;
                if !reply.ok {
                    return Err("guest grant denied or expired".into());
                }
                let mut input = tokio::io::stdin();
                for _ in 0..127 {
                    let Some(line) = terminal_line(&mut input).await? else {
                        break;
                    };
                    let command: Command = serde_json::from_slice(&line)?;
                    print_json(serde_json::to_value(client.call(command).await?)?)?;
                }
                client.close();
                Result::Ok(())
            }
            .await;
            endpoint.close().await;
            result
        }
        "serve-terminal" if args.len() == 4 => {
            let host =
                enable_ssh_gateway(host.with_terminal(Path::new(&args[3]))?, allow_ssh_carrier)?;
            let ready_started = std::time::Instant::now();
            let endpoint = host.bind_address(args[2].parse()?).await?;
            diagnostic.endpoint_ready = ready_started.elapsed();
            print_json(
                diagnostic.ready(json!({"id":host.id().to_string(),"mode":format!("terminal-{}",display_mode(endpoint.mode())),"addresses":endpoint.addresses()})),
            )?;
            host.serve(&endpoint, async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
        }
        "grant-terminal" if args.len() == 6 => {
            let write = match args[5].as_str() {
                "read" => false,
                "write" => true,
                _ => return Err("grant mode read|write".into()),
            };
            let scope =
                host.grant_terminal(Path::new(&args[2]), args[3].parse()?, &args[4], write)?;
            print_json(
                json!({"session":scope.session,"generation":scope.generation,"writable":write}),
            )
        }
        "revoke-terminal" if args.len() == 4 => {
            host.revoke_terminal(args[2].parse()?, &args[3])?;
            print_json(json!({"revoked":true}))
        }
        "terminal" if args.len() == 9 => {
            use khor_host::peer::terminal::{Action, Scope};
            let (write, resume) = match args[8].as_str() {
                "read" => (false, false),
                "write" => (true, false),
                "resume" => (true, true),
                _ => return Err("view mode read|write|resume".into()),
            };
            let ready_started = std::time::Instant::now();
            let endpoint = std::sync::Arc::new(host.bind_address(args[2].parse()?).await?);
            diagnostic.endpoint_ready = ready_started.elapsed();
            let fallback_enabled = fallback_plan.is_some();
            let terminal_run = async {
                let dial_started = std::time::Instant::now();
                let mut client = host
                    .terminal_connect_address(&endpoint, args[3].parse()?, args[4].parse()?)
                    .await?;
                diagnostic.dial = dial_started.elapsed();
                let before = diagnostic.with_route_evidence(
                    diagnostic.snapshot(|| serde_json::to_value(client.diagnostics()))?,
                    serde_json::to_value(client.route_evidence())?,
                )?;
                let response_started = std::time::Instant::now();
                let reply = client
                    .attach(
                        Scope {
                            session: args[5].clone(),
                            generation: args[6].clone(),
                            attachment: args[7].clone(),
                        },
                        write,
                        resume,
                    )
                    .await?;
                let response = response_started.elapsed();
                let after = diagnostic.with_route_evidence(
                    diagnostic.snapshot(|| serde_json::to_value(client.diagnostics()))?,
                    serde_json::to_value(client.route_evidence())?,
                )?;
                print_json(diagnostic.response(
                    serde_json::to_value(&reply)?,
                    response,
                    before,
                    after,
                ))?;
                if !reply.ok {
                    return Err("terminal attachment denied or busy".into());
                }
                let mut client = peer_terminal::Client::new(
                    client,
                    endpoint.clone(),
                    fallback_plan,
                    foreground_read_choice,
                )?;
                let mut input = terminal_input::Input::new(8192, false);
                loop {
                    let line = match input
                        .next(client.supports_renewal(), client.keep_alive_at())
                        .await?
                    {
                        terminal_input::Event::Command(line) => line,
                        terminal_input::Event::Renew => {
                            let ack = khor_host::peer::RequestAck::default();
                            match input
                                .during_renewal(
                                    client.supports_renewal(),
                                    &ack,
                                    client.keep_alive_with_ack(&ack),
                                )
                                .await?
                            {
                                terminal_input::Renewal::Command(line) => line,
                                terminal_input::Renewal::Eof => break,
                                terminal_input::Renewal::Completed(alive) => {
                                    if !alive {
                                        eprintln!(
                                            "terminal view renewal denied; current view retained"
                                        );
                                    }
                                    continue;
                                }
                            }
                        }
                        terminal_input::Event::Eof => break,
                    };
                    let action: Action = serde_json::from_slice(&line)?;
                    let before = diagnostic.with_route_evidence(
                        diagnostic.snapshot(|| serde_json::to_value(client.diagnostics()))?,
                        serde_json::to_value(client.route_evidence())?,
                    )?;
                    let response_started = line.admitted();
                    let outcome = client
                        .act_before(action, active_reprobe, line.deadline())
                        .await;
                    let reply = match outcome {
                        Ok(reply) => reply,
                        Err(error) => {
                            if let Some(context) = client.failure_context() {
                                eprintln!("{}", json!({"network_failure":context}));
                            }
                            return Err(error);
                        }
                    };
                    let response = response_started.elapsed();
                    let after = diagnostic.with_route_evidence(
                        diagnostic.snapshot(|| serde_json::to_value(client.diagnostics()))?,
                        serde_json::to_value(client.route_evidence())?,
                    )?;
                    print_json(diagnostic.response(
                        serde_json::to_value(reply)?,
                        response,
                        before,
                        after,
                    ))?;
                }
                client.close().await
            };
            let result = if fallback_enabled {
                tokio::select! {
                    biased;
                    result=terminal_run => result,
                    stopped=tokio::signal::ctrl_c() => {
                        stopped?;
                        read_choice_shutdown("signal_received", process_started, foreground_read_choice);
                        Ok(())
                    },
                }
            } else {
                terminal_run.await
            };
            read_choice_shutdown(
                "foreground_dropped_endpoint_close_started",
                process_started,
                foreground_read_choice,
            );
            endpoint.close().await;
            read_choice_shutdown(
                "endpoint_close_finished",
                process_started,
                foreground_read_choice,
            );
            result
        }
        "probe" | "catalog" if args.len() == 5 || args.len() == 7 => {
            let bind: khor_host::peer::Address = args[2].parse()?;
            let peer: DeviceId = args[3].parse()?;
            let address: khor_host::peer::Address = args[4].parse()?;
            let count: u32 = if args.len() == 7 { args[5].parse()? } else { 1 };
            let interval: u64 = if args.len() == 7 { args[6].parse()? } else { 0 };
            if !(1..=128).contains(&count) || interval > 20_000 {
                return Err("count 1..128, interval 0..20000 ms".into());
            }
            let ready_started = std::time::Instant::now();
            let endpoint = host.bind_address(bind).await?;
            diagnostic.endpoint_ready = ready_started.elapsed();
            let result = async {
                let dial_started = std::time::Instant::now();
                let connection = host.connect_address(&endpoint, peer, address).await?;
                diagnostic.dial = dial_started.elapsed();
                for sequence in 0..count {
                    if sequence != 0 {
                        tokio::time::sleep(Duration::from_millis(interval)).await;
                    }
                    let before = diagnostic.with_route_evidence(
                        diagnostic.snapshot(|| serde_json::to_value(connection.diagnostics()))?,
                        serde_json::to_value(connection.route_evidence())?,
                    )?;
                    let response_started = std::time::Instant::now();
                    let reply = async {
                        Result::Ok(if args[0] == "catalog" {
                            serde_json::to_value(connection.catalog().await?)?
                        } else {
                            serde_json::to_value(connection.status().await?)?
                        })
                    }
                    .await;
                    let reply = match reply {
                        Ok(reply) => reply,
                        Err(error) => {
                            if let Some(context) = connection.failure_context() {
                                eprintln!("{}", json!({"network_failure":context}));
                            }
                            return Err(error);
                        }
                    };
                    let response = response_started.elapsed();
                    let transport = if diagnostic.enabled {
                        connection.diagnostics()
                    } else {
                        connection.transport()
                    };
                    let after = diagnostic.with_route_evidence(
                        diagnostic.snapshot(|| serde_json::to_value(&transport))?,
                        serde_json::to_value(connection.route_evidence())?,
                    )?;
                    print_json(diagnostic.response(
                        json!({"ok":true,"sequence":sequence,"reply":reply,"transport":transport}),
                        response,
                        before,
                        after,
                    ))?;
                }
                connection.close();
                Result::Ok(())
            }
            .await;
            endpoint.close().await;
            result
        }
        "probe-hints" if args.len() == 4 => {
            if diagnostic.enabled {
                return Err(
                    "probe-hints only accepts direct_private IP hints; use probe for relay_only"
                        .into(),
                );
            }
            use tokio::io::AsyncReadExt;
            let peer: DeviceId = args[3].parse()?;
            let ready_started = std::time::Instant::now();
            let endpoint = host.bind_address(args[2].parse()?).await?;
            diagnostic.endpoint_ready = ready_started.elapsed();
            let mut input = tokio::io::stdin();
            let result = async {
                let mut failed = false;
                for sequence in 0..16 {
                    let mut line = Vec::new();
                    loop {
                        let mut byte = [0];
                        if input.read(&mut byte).await? == 0 {
                            if line.is_empty() {
                                return if failed { Err("one or more address probes failed".into()) } else { Ok(()) };
                            }
                            break;
                        }
                        if byte[0] == b'\n' { break; }
                        if line.len() == 127 { return Err("address line too long".into()); }
                        line.push(byte[0]);
                    }
                    let address: khor_host::peer::Address = std::str::from_utf8(&line)?.trim().parse()?;
                    let result = async {
                        let connection = host.connect_address(&endpoint, peer, address).await?;
                        let reply = connection.status().await;
                        let transport = connection.transport();
                        connection.close();
                        reply.map(|reply| (reply, transport))
                    }.await;
                    match result {
                        Ok((reply, transport)) => print_json(json!({"ok":true,"sequence":sequence,"reply":reply,"transport":transport}))?,
                        Err(_) => { failed = true; print_json(json!({"ok":false,"sequence":sequence,"error":"connection or authorization failed"}))?; },
                    }
                }
                if failed { Err("one or more address probes failed".into()) } else { Ok(()) }
            }.await;
            endpoint.close().await;
            result
        }
        _ => Err(usage.into()),
    }
}

#[cfg(windows)]
fn main() -> khor_host::peer::Result<()> {
    use khor_host::peer::PeerHost;
    use std::path::Path;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let reply = match args.as_slice() {
        [op, data] if matches!(op.as_str(), "init" | "id") => {
            let host = if op == "init" {
                PeerHost::initialize(Path::new(data))?
            } else {
                PeerHost::open(Path::new(data))?
            };
            serde_json::json!({"id":host.id().to_string()})
        }
        [op, data, id] if matches!(op.as_str(), "pair" | "revoke") => {
            let host = PeerHost::open(Path::new(data))?;
            let peer = id.parse()?;
            host.set_pair(peer, op == "pair")?;
            serde_json::json!({"id":host.id().to_string(),"peer":peer.to_string(),"paired":op=="pair"})
        }
        _ => return Err("Windows client supports init|id DATA, pair|revoke DATA PEER_ID".into()),
    };
    println!("{reply}");
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn main() {
    eprintln!("P2.1 private identity storage currently requires Unix");
    std::process::exit(1);
}

#[cfg(unix)]
async fn terminal_line(input: &mut tokio::io::Stdin) -> Result<Option<Vec<u8>>> {
    terminal_input::line(input, &mut Vec::new(), 8192).await
}

#[cfg(unix)]
fn permissions(
    text: &str,
) -> Result<std::collections::BTreeSet<khor_host::peer::sharing::Permission>> {
    Ok(serde_json::from_value(serde_json::json!(
        text.split(',').collect::<Vec<_>>()
    ))?)
}

#[cfg(unix)]
struct NetworkDiagnostic {
    enabled: bool,
    mode: &'static str,
    relay: Option<String>,
    started: std::time::Instant,
    endpoint_ready: std::time::Duration,
    dial: std::time::Duration,
    first_response: Option<std::time::Duration>,
}
#[cfg(unix)]
impl NetworkDiagnostic {
    fn snapshot(
        &self,
        capture: impl FnOnce() -> serde_json::Result<serde_json::Value>,
    ) -> Result<serde_json::Value> {
        if self.enabled {
            Ok(capture()?)
        } else {
            Ok(serde_json::Value::Null)
        }
    }
    fn with_route_evidence(
        &self,
        mut value: serde_json::Value,
        evidence: serde_json::Value,
    ) -> Result<serde_json::Value> {
        if self.enabled {
            value["route_evidence"] = evidence;
        }
        Ok(value)
    }
    fn new(started: std::time::Instant, config: Option<&khor_host::peer::NetworkConfig>) -> Self {
        Self {
            enabled: config.is_some(),
            mode: config.map_or("direct_private", |c| c.mode()),
            relay: config.and_then(|c| c.relay_url()).map(ToString::to_string),
            started,
            endpoint_ready: std::time::Duration::ZERO,
            dial: std::time::Duration::ZERO,
            first_response: None,
        }
    }
    fn ready(&self, mut value: serde_json::Value) -> serde_json::Value {
        if self.enabled {
            let addresses = value["addresses"].clone();
            value["_network"] = self.info(
                std::time::Duration::ZERO,
                serde_json::Value::Null,
                serde_json::json!({"local_addresses":addresses,"paths":[]}),
            );
        }
        value
    }
    fn response(
        &mut self,
        mut value: serde_json::Value,
        response: std::time::Duration,
        before: serde_json::Value,
        after: serde_json::Value,
    ) -> serde_json::Value {
        if self.enabled {
            self.first_response
                .get_or_insert_with(|| self.started.elapsed());
            value["_network"] = self.info(response, before, after);
        }
        value
    }
    fn info(
        &self,
        response: std::time::Duration,
        before: serde_json::Value,
        after: serde_json::Value,
    ) -> serde_json::Value {
        serde_json::json!({"mode":self.mode,"relay_url":self.relay,"udp_bound":after["local_addresses"].as_array().is_some_and(|v|!v.is_empty()),"timing_ms":{"endpoint_ready":self.endpoint_ready.as_secs_f64()*1000.0,"dial":self.dial.as_secs_f64()*1000.0,"response":response.as_secs_f64()*1000.0,"first_response":self.first_response.map(|d|d.as_secs_f64()*1000.0),"overall":self.started.elapsed().as_secs_f64()*1000.0},"before":before,"after":after})
    }
}

#[cfg(all(test, unix))]
mod read_candidate_policy_tests {
    use super::*;
    #[test]
    fn lease_acceptance_flag_does_not_enable_source_or_ordinary_service() {
        assert!(validate_read_candidate_lease_flag(false, "terminal").is_ok());
        assert_eq!(
            validate_read_candidate_lease_flag(true, "serve-terminal-relay").is_ok(),
            cfg!(feature = "peer-relay")
        );
        for command in [
            "terminal",
            "terminal-via",
            "serve-peer-relay",
            "serve-terminal",
            "serve",
            "init",
        ] {
            assert!(validate_read_candidate_lease_flag(true, command).is_err());
        }
    }
}

#[cfg(all(test, unix))]
mod ssh_role_tests {
    use super::*;
    #[test]
    fn fixed_stdio_has_no_path_or_option_role_and_gateway_is_explicit() {
        assert!(validate_fixed_stdio(&["ssh-carrier-stdio".into()]).is_ok());
        for args in [
            vec!["ssh-carrier-stdio".into(), "DATA".into()],
            vec!["--allow-ssh-carrier".into(), "ssh-carrier-stdio".into()],
            vec!["terminal-ssh".into()],
        ] {
            assert!(validate_fixed_stdio(&args).is_err());
        }
        assert!(validate_ssh_gateway_flag(false, "serve").is_ok());
        assert_eq!(
            validate_ssh_gateway_flag(true, "serve-terminal").is_ok(),
            cfg!(feature = "ssh-carrier")
        );
        assert_eq!(
            validate_ssh_gateway_flag(true, "serve-terminal-relay").is_ok(),
            cfg!(all(feature = "ssh-carrier", feature = "peer-relay"))
        );
        for role in [
            "terminal",
            "terminal-via",
            "terminal-ssh",
            "ssh-carrier-stdio",
            "serve-peer-relay",
            "init",
        ] {
            assert!(validate_ssh_gateway_flag(true, role).is_err());
        }
    }
}
