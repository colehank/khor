//! Explicit trusted-device forwarding CLI. No shell creation or remote control plane.
use super::peer_local_read as local_read;
use super::*;
use khor_host::peer::{peer_relay, terminal};
use serde_json::json;
use std::{io::Read, os::unix::fs::OpenOptionsExt, path::Path};

async fn service_shutdown(
    interrupt: impl std::future::Future<Output = ()>,
    terminate: impl std::future::Future<Output = ()>,
) {
    tokio::select! {
        _ = interrupt => {},
        _ = terminate => {},
    }
}

// Existing opt-in diagnostics only; no new remote messages or error semantics.
fn lifecycle(
    stage: &'static str,
    operation: &'static str,
    error_class: Option<&'static str>,
    started: std::time::Instant,
) {
    use std::sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    };
    static ENABLED: OnceLock<bool> = OnceLock::new();
    static USED: AtomicUsize = AtomicUsize::new(0);
    if !*ENABLED.get_or_init(|| std::env::var("KHOR_DIAG_TRACE").is_ok_and(|v| v == "1")) {
        return;
    }
    let mut count = USED.load(Ordering::Relaxed);
    loop {
        if count > 64 {
            return;
        }
        match USED.compare_exchange_weak(count, count + 1, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(current) => count = current,
        }
    }
    let value = if count == 64 {
        json!({"incomplete":true})
    } else {
        json!({"stage":stage,"operation":operation,"error_class":error_class,"elapsed_us":started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64})
    };
    eprintln!("{}", json!({"terminal_via_lifecycle":value}));
}
async fn observed_action<T>(
    operation: impl std::future::Future<Output = Result<T>>,
    mut observe: impl FnMut(&'static str, Option<&'static str>),
) -> Result<T> {
    observe("action_started", None);
    let result = operation.await;
    let class = result.as_ref().err().map(|error| {
        if error.is::<tokio::time::error::Elapsed>() {
            "deadline"
        } else {
            "operation_failed"
        }
    });
    observe(
        if result.is_ok() {
            "action_reply"
        } else {
            "action_failed"
        },
        class,
    );
    result
}
fn operation_name(action: &terminal::Action) -> &'static str {
    match action {
        terminal::Action::Attach { .. } => "attach",
        terminal::Action::Read { .. } => "read",
        terminal::Action::Input { .. } => "input",
        terminal::Action::Receipt { .. } => "receipt",
        terminal::Action::Detach => "detach",
        terminal::Action::WriteReady => "write_ready",
        terminal::Action::KeepAlive => "keep_alive",
    }
}

pub fn handles(command: &str) -> bool {
    matches!(
        command,
        "forward-allow"
            | "forward-revoke"
            | "forward-reset"
            | "serve-peer-relay"
            | "serve-terminal-relay"
            | "terminal-via"
    )
}
fn config(path: &str) -> Result<serde_json::Value> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err("forwarding configuration must be a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(4097).read_to_end(&mut bytes)?;
    if bytes.len() > 4096 {
        return Err("forwarding configuration limit".into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}
pub fn fallback_config(path: &str) -> Result<serde_json::Value> {
    let value = config(path)?;
    let plan: terminal::SinglePeerFallback = serde_json::from_value(value.clone())?;
    plan.validate()?;
    Ok(value)
}
fn setup_failure(
    report: Option<&peer_relay::SetupDiagnostics>,
    error: &(dyn std::error::Error + Send + Sync + 'static),
) {
    if let Some(report) = report {
        let class = if error.is::<tokio::time::error::Elapsed>() {
            "deadline"
        } else {
            "operation_failed"
        };
        eprintln!(
            "{}",
            json!({"peer_relay_setup_failure":{"error_class":class,"outcome":"unconfirmed","setup":report.snapshot()}})
        );
    }
}
pub struct Options {
    pub observe: bool,
    pub process_started: std::time::Instant,
    pub prefetch_initial: bool,
    pub allow_read_candidate_lease: bool,
    pub local_read_outcome_v1: bool,
    pub allow_ssh_carrier: bool,
}
pub async fn run(host: PeerHost, args: &[String], options: Options) -> Result<()> {
    let Options {
        observe,
        process_started,
        prefetch_initial,
        allow_read_candidate_lease,
        local_read_outcome_v1,
        allow_ssh_carrier,
    } = options;
    let usage = "forward-allow DATA target|middle CONFIG_FILE TTL_MS; forward-revoke DATA GRANT; forward-reset DATA; serve-peer-relay DATA BIND; serve-terminal-relay DATA BIND RUNTIME; terminal-via DATA BIND MIDDLE_ID HINT MIDDLE_GRANT TARGET_ID SESSION GENERATION ATTACHMENT read|write|resume";
    match args[0].as_str() {
        "forward-allow" if args.len() == 5 => {
            let value = config(&args[3])?;
            let ttl = args[4].parse()?;
            let info = match args[2].as_str() {
                "target" => host.grant_forward_target(serde_json::from_value(value)?, ttl)?,
                "middle" => host.grant_forward_middle(serde_json::from_value(value)?, ttl)?,
                _ => return Err(usage.into()),
            };
            print_json(serde_json::to_value(info)?)
        }
        "forward-revoke" if args.len() == 3 => {
            host.revoke_forward(&args[2])?;
            print_json(json!({"revoked":true}))
        }
        "forward-reset" if args.len() == 2 => {
            host.reset_forward_epoch()?;
            print_json(json!({"forwarding_epoch_reset":true}))
        }
        "serve-peer-relay" | "serve-terminal-relay" => {
            let host = match (args[0].as_str(), args.len()) {
                ("serve-peer-relay", 3) => host,
                ("serve-terminal-relay", 4) => host.with_terminal(Path::new(&args[3]))?,
                _ => return Err(usage.into()),
            }
            .with_peer_relay()?;
            let host = if allow_read_candidate_lease {
                host.with_read_candidate_leases()?
            } else {
                host
            };
            let host = super::enable_ssh_gateway(host, allow_ssh_carrier)?;
            // Install before Ready. SIGTERM is cooperative service shutdown;
            // SIGKILL remains an unannounced-loss control with no handler.
            let mut terminate =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
            let endpoint = host.bind_address(args[2].parse()?).await?;
            print_json(
                json!({"id":host.id().to_string(),"mode":"explicit-peer-relay","addresses":endpoint.addresses()}),
            )?;
            host.serve(
                &endpoint,
                service_shutdown(
                    async {
                        let _ = tokio::signal::ctrl_c().await;
                    },
                    async {
                        let _ = terminate.recv().await;
                    },
                ),
            )
            .await
        }
        "terminal-via" if args.len() == 11 => {
            let (write, resume) = match args[10].as_str() {
                "read" => (false, false),
                "write" => (true, false),
                "resume" => (true, true),
                _ => return Err(usage.into()),
            };
            let report =
                observe.then(|| peer_relay::SetupDiagnostics::starting_at(process_started));
            let endpoint = match peer_relay::SetupDiagnostics::measure(
                report.as_ref(),
                peer_relay::SetupPhase::EndpointBind,
                host.bind_address(args[2].parse()?),
            )
            .await
            {
                Ok(endpoint) => endpoint,
                Err(error) => {
                    setup_failure(report.as_ref(), error.as_ref());
                    return Err(error);
                }
            };
            let started = std::time::Instant::now();
            let mut flow = match host
                .terminal_via_with_options(
                    &endpoint,
                    args[3].parse()?,
                    args[4].parse()?,
                    &args[5],
                    peer_relay::Scope {
                        source: host.id().to_string(),
                        target: args[6].clone(),
                        session: args[7].clone(),
                        generation: args[8].clone(),
                    },
                    peer_relay::ConnectOptions {
                        diagnostics: report.clone(),
                        prefetch_initial,
                    },
                )
                .await
            {
                Ok(flow) => flow,
                Err(error) => {
                    setup_failure(report.as_ref(), error.as_ref());
                    return Err(error);
                }
            };
            let mut last_operation = "none";
            let mut local_failure = None;
            let result=async {
                let client=flow.client();
                let reply=match peer_relay::SetupDiagnostics::measure(report.as_ref(),peer_relay::SetupPhase::TerminalAttach,
                    client.attach(terminal::Scope {session:args[7].clone(),generation:args[8].clone(),attachment:args[9].clone()},write,resume)).await {
                    Ok(reply)=>reply,
                    Err(error)=>{setup_failure(report.as_ref(),error.as_ref());return Err(error);}
                };
                let mut value=serde_json::to_value(&reply)?;
                value["_network"]=json!({"carrier":"peer_relay","inner":client.diagnostics(),"connect_and_attach_ms":started.elapsed().as_secs_f64()*1000.});
                if let Some(report)=&report {value["_network"]["setup"]=report.snapshot();}
                print_json(value)?;
                if !reply.ok { return Err("terminal attachment denied or busy".into()); }
                let mut input=terminal_input::Input::new(8192,false);
                loop {
                    let event=input.next(flow.client().supports_renewal(),flow.client().keep_alive_at()).await?;
                    let event=match event {
                        terminal_input::Event::Renew=>{
                            let ack=khor_host::peer::RequestAck::default();
                            let client=flow.client();
                            match input.during_renewal(client.supports_renewal(),&ack,client.keep_alive_with_ack(&ack)).await? {
                                terminal_input::Renewal::Command(line)=>terminal_input::Event::Command(line),
                                terminal_input::Renewal::Eof=>terminal_input::Event::Eof,
                                terminal_input::Renewal::Completed(alive)=>{if !alive {eprintln!("terminal view renewal denied");}continue;}
                            }
                        },
                        event=>event,
                    };
                    match event {
                        terminal_input::Event::Eof=>break,
                        terminal_input::Event::Renew=>return Err("unexpected nested terminal renewal".into()),
                        terminal_input::Event::Command(line)=>{
                            let admitted = local_read_outcome_v1.then(||line.admitted());
                            let action:terminal::Action=serde_json::from_slice(&line)?;
                            let at=line.admitted();
                            last_operation=operation_name(&action);
                            let operation=async {
                                match action {
                                    terminal::Action::Read{cursor}=>{
                                        if let Some(admitted)=admitted {
                                            let result=local_read::read(admitted,flow.read_before(cursor,line.deadline())).await;
                                            if let Err(error)=&result {local_failure=Some(local_read::outcome(error.as_ref()));}
                                            result
                                        } else {flow.read_before(cursor,line.deadline()).await}
                                    },
                                    action=>flow.client().act_before(action,false,line.deadline()).await,
                                }
                            };
                            let reply=observed_action(operation, |stage,class|lifecycle(stage,last_operation,class,process_started)).await?;
                            let mut value=serde_json::to_value(reply)?;
                            value["_network"]=json!({"carrier":"peer_relay","inner":flow.client().diagnostics(),"response_ms":at.elapsed().as_secs_f64()*1000.});
                            print_json(value)?;
                            lifecycle("response_published",last_operation,None,process_started);
                        }
                    }
                }
                Result::Ok(())
            }.await;
            let retiring = async move {
                lifecycle(
                    "carrier_close_started",
                    last_operation,
                    None,
                    process_started,
                );
                let closed = flow.close().await;
                lifecycle(
                    "carrier_close_finished",
                    last_operation,
                    closed.as_ref().err().map(|error| {
                        if error.is::<tokio::time::error::Elapsed>() {
                            "deadline"
                        } else {
                            "operation_failed"
                        }
                    }),
                    process_started,
                );
                lifecycle(
                    "endpoint_close_started",
                    last_operation,
                    None,
                    process_started,
                );
                endpoint.close().await;
                lifecycle(
                    "endpoint_close_finished",
                    last_operation,
                    None,
                    process_started,
                );
                closed
            };
            let closed = if let Some(outcome) = local_failure {
                local_read::publish_while_retiring(retiring, || local_read::publish(outcome)).await
            } else {
                retiring.await
            };
            result.and(closed)
        }
        _ => Err(usage.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn action_boundary_reports_the_original_error_before_retirement() {
        let mut stages = Vec::new();
        let original = std::io::Error::from(std::io::ErrorKind::Interrupted);
        let result = observed_action(
            async { Err::<(), _>(Box::new(original) as Box<dyn std::error::Error + Send + Sync>) },
            |stage, class| stages.push((stage, class)),
        )
        .await;
        assert_eq!(
            result
                .unwrap_err()
                .downcast_ref::<std::io::Error>()
                .unwrap()
                .kind(),
            std::io::ErrorKind::Interrupted
        );
        assert_eq!(
            stages,
            vec![
                ("action_started", None),
                ("action_failed", Some("operation_failed"))
            ]
        );
        stages.push(("carrier_close_started", None));
        assert_eq!(stages[1].0, "action_failed");
        let mut completed = Vec::new();
        assert_eq!(
            observed_action(async { Ok(7) }, |stage, class| completed
                .push((stage, class)))
            .await
            .unwrap(),
            7
        );
        assert_eq!(
            completed,
            vec![("action_started", None), ("action_reply", None)]
        );
    }
    #[tokio::test]
    async fn action_boundary_retains_real_timeout_type_and_diagnostic_class() {
        let timeout = tokio::time::timeout(std::time::Duration::ZERO, std::future::pending::<()>())
            .await
            .unwrap_err();
        let mut events = Vec::new();
        let value = observed_action(
            async { Err::<(), _>(Box::new(timeout) as Box<dyn std::error::Error + Send + Sync>) },
            |stage, class| events.push((stage, class)),
        )
        .await;
        assert!(value.unwrap_err().is::<tokio::time::error::Elapsed>());
        assert_eq!(
            events,
            vec![
                ("action_started", None),
                ("action_failed", Some("deadline"))
            ]
        );
    }
    #[tokio::test]
    async fn service_shutdown_accepts_interrupt_or_terminate() {
        tokio::time::timeout(
            std::time::Duration::from_millis(100),
            service_shutdown(async {}, std::future::pending()),
        )
        .await
        .expect("interrupt did not start existing service shutdown");
        tokio::time::timeout(
            std::time::Duration::from_millis(100),
            service_shutdown(std::future::pending(), async {}),
        )
        .await
        .expect("terminate did not start existing service shutdown");
    }
}
