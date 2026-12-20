//! Explicit durable commands; private operation files are never echoed or retried.
#[cfg(unix)]
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> khor_host::peer::Result<()> {
    use khor_host::peer::{
        PeerHost,
        routing::tasks::{TaskAction, TaskAdmin},
    };
    use std::{
        io::Read,
        os::unix::fs::{MetadataExt, OpenOptionsExt},
        path::Path,
        sync::Arc,
    };
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let network = if args.first().is_some_and(|s| s == "--network") {
        if args.len() < 4 {
            return Err("--network requires a private config and command".into());
        }
        let config = khor_host::peer::NetworkConfig::load(Path::new(&args[1]))?;
        args.drain(..2);
        config
    } else {
        Default::default()
    };
    if args.len() < 2 {
        return Err("khor-task init DATA; serve DATA BIND [RUNTIME]; admin DATA PRIVATE_ACTION_FILE; call DATA BIND DEVICE HINT PRIVATE_ACTION_FILE".into());
    }
    let data = Path::new(&args[1]);
    let host = PeerHost::open(data)?
        .with_network(network)
        .with_catalog(data)?;
    let directory = data.join("tasks");
    if args[0] == "init" && args.len() == 2 {
        host.initialize_tasks(&directory)?;
        println!("{{\"initialized\":true}}");
        return Ok(());
    }
    if args[0] == "serve" && (3..=4).contains(&args.len()) {
        let host = if args.len() == 4 {
            host.with_terminal(Path::new(&args[3]))?
        } else {
            host
        };
        let _owner = host.prepare_catalog_service()?;
        let endpoint = Arc::new(host.bind_address(args[2].parse()?).await?.enable_routing());
        let host = host
            .with_routing(endpoint.clone())?
            .with_tasks(&directory)?;
        println!(
            "{}",
            serde_json::json!({"id":host.id().to_string(),"addresses":endpoint.addresses()})
        );
        use std::io::Write;
        std::io::stdout().flush()?;
        host.serve(&endpoint, async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
        return Ok(());
    }
    let file = match args[0].as_str() {
        "admin" if args.len() == 3 => &args[2],
        "call" if args.len() == 6 => &args[5],
        _ => return Err("unsupported task command or arguments".into()),
    };
    let metadata = std::fs::symlink_metadata(file)?;
    let owner = std::fs::symlink_metadata(data)?.uid();
    if !metadata.is_file()
        || metadata.len() > 128 * 1024
        || metadata.mode() & 0o077 != 0
        || metadata.uid() != owner
        || metadata.nlink() != 1
    {
        return Err("task action requires a private bounded regular file".into());
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file)?;
    let opened = file.metadata()?;
    if metadata.dev() != opened.dev() || metadata.ino() != opened.ino() || !opened.is_file() {
        return Err("task action file changed".into());
    }
    let mut bytes = Vec::new();
    file.take(128 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 128 * 1024 {
        return Err("task action file exceeded budget".into());
    }
    let action: TaskAction =
        serde_json::from_slice(&bytes).map_err(|_| "invalid private task action")?;
    let reply = if args[0] == "admin" {
        TaskAdmin::request(&directory, &action).await
    } else {
        let endpoint = host.bind_address(args[2].parse()?).await?;
        let client = host
            .routing_connect_address(&endpoint, args[3].parse()?, args[4].parse()?)
            .await?;
        let reply = client.task(&action).await;
        client.close();
        endpoint.close().await;
        reply
    };
    println!("{}", serde_json::to_value(reply)?);
    Ok(())
}
#[cfg(not(unix))]
fn main() {
    eprintln!("khor-task requires a Unix peer host; the core store supports native Windows");
    std::process::exit(1);
}
