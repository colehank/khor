//! Explicit accessor, execution device, and independent authorized exit.
#[cfg(unix)]
mod terminal_input;
#[cfg(unix)]
use khor_host::peer::{PeerHost, Result};

#[cfg(unix)]
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    use serde_json::json;
    use std::{path::Path, sync::Arc};
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let mut network = None;
    let mut active_reprobe = false;
    loop {
        match args.first().map(String::as_str) {
            Some("--prefetch-peer-initial") => {
                return Err("--prefetch-peer-initial requires khor-peer terminal-via".into());
            }
            Some("--active-direct-reprobe") => {
                active_reprobe = true;
                args.remove(0);
            }
            Some("--network") => {
                if network.is_some() || args.len() < 4 {
                    return Err("--network requires one private config and command".into());
                }
                network = Some(khor_host::peer::NetworkConfig::load(Path::new(&args[1]))?);
                args.drain(..2);
            }
            _ => break,
        }
    }
    if args.len() < 2 {
        return Err("khor-route init|id DATA; pair|revoke DATA PEER; serve DATA BIND [RUNTIME]; catalog DATA BIND DEVICE HINT; file DATA BIND DEVICE HINT RESOURCE GENERATION OFFSET [REVISION]; local-file DATA RESOURCE GENERATION OFFSET [REVISION]".into());
    }
    if active_reprobe && (args[0] != "terminal" || !network.as_ref().is_some_and(|n| n.automatic()))
    {
        return Err(
            "--active-direct-reprobe requires an explicit auto_direct_relay terminal".into(),
        );
    }
    let data = Path::new(&args[1]);
    let host = if args[0] == "init" {
        PeerHost::initialize(data)?
    } else {
        PeerHost::open(data)?
    }
    .with_network(network.unwrap_or_default())
    .with_catalog(data)?;
    let value = match args[0].as_str() {
        "init" | "id" if args.len() == 2 => json!({"id":host.id().to_string()}),
        "pair" | "revoke" if args.len() == 3 => {
            host.set_pair(args[2].parse()?, args[0] == "pair")?;
            json!({"paired":args[0]=="pair"})
        }
        "serve" | "serve-browser" if (3..=4).contains(&args.len()) => {
            let host = if args.len() == 4 {
                host.with_terminal(Path::new(&args[3]))?
            } else {
                host
            };
            let _owner = host.prepare_catalog_service()?;
            let endpoint = Arc::new(host.bind_address(args[2].parse()?).await?.enable_routing());
            let host = host.with_routing(endpoint.clone())?;
            let admin = if args[0] == "serve-browser" {
                Some(khor_host::peer::routing::BrowserAdmin::bind(
                    host.clone(),
                    data,
                )?)
            } else {
                None
            };
            println!(
                "{}",
                json!({"id":host.id().to_string(),"addresses":endpoint.addresses(),
                    "exit_administration":host.exit_administration_status()})
            );
            use std::io::Write;
            std::io::stdout().flush()?;
            let serving = host.serve(&endpoint, async {
                let _ = tokio::signal::ctrl_c().await;
            });
            if let Some(admin) = admin {
                tokio::select! { result=serving=>result?, result=admin.serve()=>result?, }
            } else {
                serving.await?;
            }
            return Ok(());
        }
        "catalog" if args.len() == 5 => {
            let endpoint = host.bind_address(args[2].parse()?).await?;
            let client = host
                .connect_address(&endpoint, args[3].parse()?, args[4].parse()?)
                .await?;
            let result = client.catalog().await;
            client.close();
            endpoint.close().await;
            serde_json::to_value(result?)?
        }
        "file" if (8..=9).contains(&args.len()) => {
            let endpoint = host.bind_address(args[2].parse()?).await?;
            let mut client = host
                .routing_connect_address(&endpoint, args[3].parse()?, args[4].parse()?)
                .await?;
            let result = client
                .file(khor_host::peer::routing::FileRead {
                    resource: args[5].clone(),
                    generation: args[6].clone(),
                    offset: args[7].parse()?,
                    revision: args.get(8).cloned(),
                })
                .await;
            client.close();
            endpoint.close().await;
            serde_json::to_value(result?)?
        }
        "local-fetch" | "local-receipt" if args.len() == 4 => {
            let endpoint = Arc::new(host.bind_address(args[2].parse()?).await?);
            let path = Path::new(&args[3]);
            let metadata = std::fs::symlink_metadata(path)?;
            if !metadata.is_file() || metadata.len() > 8192 {
                return Err("invalid request file".into());
            }
            let request = serde_json::from_slice(&std::fs::read(path)?)?;
            let result = host
                .local_fetch(endpoint.clone(), request, args[0] == "local-receipt")
                .await;
            endpoint.close().await;
            serde_json::to_value(result?)?
        }
        "local-file" if (5..=6).contains(&args.len()) => {
            serde_json::to_value(host.read_selected_file(
                host.id(),
                &args[2],
                &args[3],
                args[4].parse()?,
                args.get(5).map(String::as_str),
            )?)?
        }
        "terminal" if args.len() == 9 => {
            use khor_workbench::routing::{Selection, Target};
            let capability = if args[8] == "read" {
                "view"
            } else if matches!(args[8].as_str(), "write" | "resume") {
                "input"
            } else {
                return Err("terminal mode is read|write|resume".into());
            };
            let selection = Selection::new(
                host.id().to_string(),
                Target::new(
                    args[3].clone(),
                    args[5].clone(),
                    capability.into(),
                    args[6].clone(),
                ),
                None,
            )
            .ok_or("invalid terminal selection")?;
            let endpoint = host.bind_address(args[2].parse()?).await?;
            let (mut terminal, mut reply) = host
                .connect_selected_terminal(
                    &endpoint,
                    selection,
                    args[4].parse()?,
                    args[7].clone(),
                    args[8] == "resume",
                )
                .await?;
            if let Some(value) = reply.value.as_object_mut() {
                value.remove("grant");
            }
            println!("{}", serde_json::to_value(&reply)?);
            use std::io::Write;
            std::io::stdout().flush()?;
            if reply.ok {
                let mut input = terminal_input::Input::new(65536, true);
                loop {
                    let line = match input
                        .next(terminal.supports_renewal(), terminal.keep_alive_at())
                        .await?
                    {
                        terminal_input::Event::Command(line) => line,
                        terminal_input::Event::Renew => {
                            let ack = khor_host::peer::RequestAck::default();
                            match input
                                .during_renewal(
                                    terminal.supports_renewal(),
                                    &ack,
                                    terminal.keep_alive_with_ack(&ack),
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
                    let action = serde_json::from_slice(&line)?;
                    let mut reply = if active_reprobe {
                        terminal.act_before(action, true, line.deadline()).await?
                    } else {
                        terminal.act_before(action, false, line.deadline()).await?
                    };
                    if let Some(value) = reply.value.as_object_mut() {
                        value.remove("grant");
                    }
                    println!("{}", serde_json::to_value(reply)?);
                    std::io::stdout().flush()?;
                }
            }
            terminal.close();
            endpoint.close().await;
            return Ok(());
        }
        "publish-exit" if args.len() == 4 => {
            serde_json::to_value(host.publish_route_exit(&args[2], args[3].parse()?)?)?
        }
        "publish-route" if args.len() == 8 => {
            let exit = khor_host::peer::routing::ExitInfo {
                node: args[3].clone(),
                resource: args[5].clone(),
                generation: args[6].clone(),
                target: args[7].parse()?,
            };
            serde_json::to_value(host.publish_execution_route(&args[2], exit, &args[4])?)?
        }
        "grant-exit" if args.len() == 6 => {
            host.grant_route_exit_confirmed(
                &args[2],
                args[3].parse()?,
                args[4].parse()?,
                args[5].parse()?,
            )
            .await?;
            json!({"granted":true})
        }
        "grant-route" if args.len() == 5 => {
            host.grant_execution_route(&args[2], args[3].parse()?, args[4].parse()?)?;
            json!({"granted":true})
        }
        "routes" | "fetch" | "receipt"
            if (args[0] == "routes" && args.len() == 5)
                || (args[0] != "routes" && args.len() == 6) =>
        {
            let endpoint = host.bind_address(args[2].parse()?).await?;
            let mut client = host
                .routing_connect_address(&endpoint, args[3].parse()?, args[4].parse()?)
                .await?;
            let result = if args[0] == "routes" {
                client
                    .routes()
                    .await
                    .and_then(|r| Ok(serde_json::to_value(r)?))
            } else {
                // Private bounded JSON holds only a pinned choice, request ID and relative path.
                let path = Path::new(&args[5]);
                let metadata = std::fs::symlink_metadata(path)?;
                if !metadata.is_file() || metadata.len() > 8192 {
                    return Err("invalid request file".into());
                }
                let request = serde_json::from_slice(&std::fs::read(path)?)?;
                client
                    .fetch(request, args[0] == "receipt")
                    .await
                    .and_then(|r| Ok(serde_json::to_value(r)?))
            };
            client.close();
            endpoint.close().await;
            result?
        }
        _ => return Err("unsupported route command or arguments".into()),
    };
    println!("{value}");
    Ok(())
}

#[cfg(not(unix))]
fn main() {
    eprintln!("khor-route requires a Unix peer store");
    std::process::exit(1);
}
