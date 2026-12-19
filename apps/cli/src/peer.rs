//! Explicit, noninteractive P2.1 acceptance CLI. Never opens a local Runtime or shell.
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
    let usage = "khor-peer init|id DATA; pair|revoke DATA PEER_ID; serve DATA BIND_IP:PORT; probe DATA BIND_IP:PORT PEER_ID PEER_IP:PORT [COUNT INTERVAL_MS]; probe-hints DATA BIND_IP:PORT PEER_ID (one IP:PORT per stdin line)";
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
