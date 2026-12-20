//! Explicit trusted-device forwarding CLI. No shell creation or remote control plane.
use super::*;
use khor_host::peer::{peer_relay, terminal};
use serde_json::json;
use std::{io::Read, os::unix::fs::OpenOptionsExt, path::Path};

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
pub async fn run(
    host: PeerHost,
    args: &[String],
    observe: bool,
    process_started: std::time::Instant,
    prefetch_initial: bool,
) -> Result<()> {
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
            let endpoint = host.bind_address(args[2].parse()?).await?;
            print_json(
                json!({"id":host.id().to_string(),"mode":"explicit-peer-relay","addresses":endpoint.addresses()}),
            )?;
            host.serve(&endpoint, async {
                let _ = tokio::signal::ctrl_c().await;
            })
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
                    match input.next(client.supports_renewal(),client.keep_alive_at()).await? {
                        terminal_input::Event::Eof=>break,
                        terminal_input::Event::Renew=>{if !client.keep_alive().await? { eprintln!("terminal view renewal denied"); }},
                        terminal_input::Event::Command(line)=>{
                            let action:terminal::Action=serde_json::from_slice(&line)?;
                            let at=std::time::Instant::now();
                            let reply=client.act(action).await?;
                            let mut value=serde_json::to_value(reply)?;
                            value["_network"]=json!({"carrier":"peer_relay","inner":client.diagnostics(),"response_ms":at.elapsed().as_secs_f64()*1000.});
                            print_json(value)?;
                        }
                    }
                }
                Result::Ok(())
            }.await;
            let closed = flow.close().await;
            endpoint.close().await;
            result.and(closed)
        }
        _ => Err(usage.into()),
    }
}
