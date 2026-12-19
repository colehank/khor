//! Explicit identity/status CLI and a narrow trusted gateway to an existing local PTY.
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
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    use serde_json::json;
    use std::{net::SocketAddr, path::Path, time::Duration};
    let args: Vec<_> = std::env::args().skip(1).collect();
    let usage = "khor-peer init|id DATA; pair|revoke DATA PEER_ID; serve DATA BIND_IP:PORT; probe DATA BIND_IP:PORT PEER_ID PEER_IP:PORT [COUNT INTERVAL_MS]; probe-hints DATA BIND_IP:PORT PEER_ID (one IP:PORT per stdin line); serve-terminal DATA BIND RUNTIME; grant-terminal DATA RUNTIME PEER_ID SESSION read|write; revoke-terminal DATA PEER_ID SESSION; terminal DATA BIND SERVER_ID HINT SESSION GENERATION ATTACHMENT read|write|resume (JSON lines on stdin); publish-inbox DATA ID; publish-exit DATA ID IP:PORT; share-session DATA RUNTIME SUBJECT SESSION view[,export] TTL --raw-output; share-machine DATA SUBJECT IDS RIGHTS TTL; revoke-share DATA GRANT; serve-sharing DATA BIND RUNTIME; guest DATA BIND SERVER_ID HINT GRANT; inbox|unpublish DATA ID";
    if args.len() < 2 {
        return Err(usage.into());
    }
    let data = Path::new(&args[1]);
    let host = if args[0] == "init" {
        PeerHost::initialize(data)?
    } else {
        PeerHost::open(data)?
    };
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
            let endpoint = host.bind(args[2].parse()?).await?;
            print_json(
                json!({"id": host.id().to_string(), "mode":"direct-private", "addresses":endpoint.addresses()}),
            )?;
            host.serve(&endpoint, async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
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
            let endpoint = host.bind(args[2].parse()?).await?;
            print_json(
                json!({"id":host.id().to_string(),"mode":"sharing-direct-private","addresses":endpoint.addresses()}),
            )?;
            host.serve(&endpoint, async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
        }
        "guest" if args.len() == 6 => {
            use khor_host::peer::sharing::{Action, Command};
            let endpoint = host.bind(args[2].parse()?).await?;
            let result = async {
                let client = host
                    .guest_connect(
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
            let host = host.with_terminal(Path::new(&args[3]))?;
            let endpoint = host.bind(args[2].parse()?).await?;
            print_json(
                json!({"id":host.id().to_string(),"mode":"terminal-direct-private","addresses":endpoint.addresses()}),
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
            let endpoint = host.bind(args[2].parse()?).await?;
            let result = async {
                let mut client = host
                    .terminal_connect(&endpoint, args[3].parse()?, args[4].parse()?)
                    .await?;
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
                print_json(serde_json::to_value(&reply)?)?;
                if !reply.ok {
                    return Err("terminal attachment denied or busy".into());
                }
                let mut input = tokio::io::stdin();
                for _ in 0..127 {
                    let Some(line) = terminal_line(&mut input).await? else {
                        break;
                    };
                    let action: Action = serde_json::from_slice(&line)?;
                    let reply = client.act(action).await?;
                    print_json(serde_json::to_value(reply)?)?;
                }
                client.close();
                Result::Ok(())
            }
            .await;
            endpoint.close().await;
            result
        }
        "probe" if args.len() == 5 || args.len() == 7 => {
            let bind: SocketAddr = args[2].parse()?;
            let peer: DeviceId = args[3].parse()?;
            let address: SocketAddr = args[4].parse()?;
            let count: u32 = if args.len() == 7 { args[5].parse()? } else { 1 };
            let interval: u64 = if args.len() == 7 { args[6].parse()? } else { 0 };
            if !(1..=128).contains(&count) || interval > 20_000 {
                return Err("count 1..128, interval 0..20000 ms".into());
            }
            let endpoint = host.bind(bind).await?;
            let result = async {
                let connection = host.connect(&endpoint, peer, address).await?;
                for sequence in 0..count {
                    if sequence != 0 {
                        tokio::time::sleep(Duration::from_millis(interval)).await;
                    }
                    let reply = connection.status().await?;
                    print_json(json!({"ok":true,"sequence":sequence,"reply":reply,"transport":connection.transport()}))?;
                }
                connection.close();
                Result::Ok(())
            }
            .await;
            endpoint.close().await;
            result
        }
        "probe-hints" if args.len() == 4 => {
            use tokio::io::AsyncReadExt;
            let peer: DeviceId = args[3].parse()?;
            let endpoint = host.bind(args[2].parse()?).await?;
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
                    let address: SocketAddr = std::str::from_utf8(&line)?.trim().parse()?;
                    let result = async {
                        let connection = host.connect(&endpoint, peer, address).await?;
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

#[cfg(not(unix))]
fn main() {
    eprintln!("P2.1 private identity storage currently requires Unix");
    std::process::exit(1);
}

#[cfg(unix)]
async fn terminal_line(input: &mut tokio::io::Stdin) -> Result<Option<Vec<u8>>> {
    use tokio::io::AsyncReadExt;
    let mut line = Vec::new();
    loop {
        let mut byte = [0];
        if input.read(&mut byte).await? == 0 {
            return Ok((!line.is_empty()).then_some(line));
        }
        if byte[0] == b'\n' {
            return Ok(Some(line));
        }
        if line.len() >= 8192 {
            return Err("terminal command too large".into());
        }
        line.push(byte[0]);
    }
}

#[cfg(unix)]
fn permissions(
    text: &str,
) -> Result<std::collections::BTreeSet<khor_host::peer::sharing::Permission>> {
    Ok(serde_json::from_value(serde_json::json!(
        text.split(',').collect::<Vec<_>>()
    ))?)
}
