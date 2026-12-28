#[cfg(any(unix, windows))]
mod terminal_input;
// Explicit durable commands; private operation files are never echoed or retried.
#[cfg(any(unix, windows))]
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> khor_host::peer::Result<()> {
    use khor_host::peer::{PeerHost, routing::tasks::TaskAction};
    use std::path::Path;
    #[cfg(unix)]
    use std::sync::Arc;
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
    #[cfg(windows)]
    if !matches!(args.first().map(String::as_str), Some("terminal") if args.len()==8)
        && !matches!(args.first().map(String::as_str), Some("call") if args.len()==6)
    {
        return Err("Windows client supports call DATA BIND DEVICE HINT PRIVATE_ACTION_FILE or terminal DATA BIND DEVICE HINT TASK_JSON ATTACHMENT read|write|resume".into());
    }
    if args.len() < 2 {
        return Err("khor-task init DATA; serve DATA BIND [RUNTIME]; admin DATA PRIVATE_ACTION_FILE; call DATA BIND DEVICE HINT PRIVATE_ACTION_FILE; result DATA BIND DEVICE HINT TASK_JSON RUN [ARTIFACT_INDEX]; takeover DATA BIND DEVICE HINT TASK_JSON RUN; terminal DATA BIND DEVICE HINT TASK_JSON ATTACHMENT read|write|resume".into());
    }
    let data = Path::new(&args[1]);
    let host = PeerHost::open(data)?.with_network(network);
    #[cfg(unix)]
    let host = host.with_catalog(data)?;
    #[cfg(unix)]
    let directory = data.join("tasks");
    #[cfg(unix)]
    if args[0] == "init" && args.len() == 2 {
        host.initialize_tasks(&directory)?;
        println!("{{\"initialized\":true}}");
        return Ok(());
    }
    #[cfg(unix)]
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

    // Task binding is resolved on every attach. It conveys no terminal grant.
    if args[0] == "terminal" && args.len() == 8 {
        use khor_host::peer::routing::tasks::SessionBinding;
        use khor_workbench::routing::{Selection, Target};
        use std::io::Write;
        if args[5].len() > 4096 {
            return Err("task reference too large".into());
        }
        let task: khor_host::peer::routing::tasks::durable::TaskRef =
            serde_json::from_str(&args[5])?;
        task.validate()?;
        let endpoint = host.bind_address(args[2].parse()?).await?;
        let client = host
            .routing_connect_address(&endpoint, args[3].parse()?, args[4].parse()?)
            .await?;
        let write = match args[7].as_str() {
            "read" => false,
            "write" | "resume" => true,
            _ => return Err("terminal mode is read|write|resume".into()),
        };
        let reply = client
            .task(&TaskAction::Session {
                task: task.clone(),
                write,
            })
            .await;
        if reply.state != "confirmed" {
            println!("{}", serde_json::to_value(reply)?);
            return Ok(());
        }
        let value = reply
            .value
            .filter(|v| !v.is_null())
            .ok_or("task has no bound session for its current revision")?;
        let binding: SessionBinding = serde_json::from_value(value)?;
        if binding.task != task || binding.node != args[3] {
            return Err("task execution device mismatch".into());
        }
        let context = serde_json::to_value(&binding)?;
        let capability = match args[7].as_str() {
            "read" => "view",
            "write" | "resume" => "input",
            _ => return Err("terminal mode is read|write|resume".into()),
        };
        let selection = Selection::new(
            host.id().to_string(),
            Target::new(
                binding.node,
                binding.session,
                capability.into(),
                binding.generation,
            ),
            None,
        )
        .ok_or("invalid task selection")?;
        client.close();
        let (mut terminal, mut attached) = host
            .connect_selected_terminal(
                &endpoint,
                selection,
                args[4].parse()?,
                args[6].clone(),
                args[7] == "resume",
            )
            .await?;
        if let Some(value) = attached.value.as_object_mut() {
            value.remove("grant");
            value.insert("task_context".into(), context);
            value.insert(
                "recovery".into(),
                serde_json::json!(if attached.ok {
                    if args[7] == "resume" {
                        "resumed"
                    } else {
                        "attached"
                    }
                } else {
                    "denied"
                }),
            );
        }
        println!("{}", serde_json::to_value(&attached)?);
        std::io::stdout().flush()?;
        if attached.ok {
            let mut input = terminal_input::Input::new(65536, true);
            loop {
                let line = match input
                    .next(terminal.supports_renewal(), terminal.keep_alive_at())
                    .await?
                {
                    terminal_input::Event::Command(line) => line,
                    terminal_input::Event::Renew => {
                        if !terminal.keep_alive().await? {
                            eprintln!("task terminal renewal denied");
                        }
                        continue;
                    }
                    terminal_input::Event::Eof => break,
                };
                let mut reply = terminal.act(serde_json::from_slice(&line)?).await?;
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
    // Cross-device result viewing is intentionally read-only. The run summary is
    // fetched first and an optional artifact body is fetched by its exact returned
    // reference, so a caller cannot substitute a newer result or an arbitrary ID.
    #[cfg(unix)]
    if args[0] == "result" && (7..=8).contains(&args.len()) {
        let task: khor_host::peer::routing::tasks::durable::TaskRef =
            serde_json::from_str(&args[5]).map_err(|_| "invalid task reference JSON")?;
        task.validate().map_err(|_| "invalid task reference")?;
        let endpoint = host.bind_address(args[2].parse()?).await?;
        let client = host
            .routing_connect_address(&endpoint, args[3].parse()?, args[4].parse()?)
            .await?;
        let run_reply = client
            .task(&TaskAction::Run {
                task,
                run: args[6].clone(),
            })
            .await;
        let mut output = serde_json::json!({"run":run_reply});
        if args.len() == 8 && run_reply.state == "confirmed" {
            let run = run_reply.value.clone().ok_or("missing run reply")?;
            let run: khor_host::peer::routing::tasks::durable::Run =
                serde_json::from_value(run).map_err(|_| "invalid run reply")?;
            let index: usize = args[7].parse().map_err(|_| "invalid artifact index")?;
            let artifact = run
                .artifacts
                .get(index)
                .ok_or("artifact index out of range")?;
            let body = client
                .task(&TaskAction::Body {
                    reference: artifact.reference.clone(),
                })
                .await;
            output["body"] = serde_json::to_value(body)?;
        }
        println!("{}", output);
        client.close();
        endpoint.close().await;
        return Ok(());
    }

    // Takeover is a named, read-only recovery operation. It reconciles the
    // original run receipt and never submits a new external operation.
    #[cfg(unix)]
    if args[0] == "takeover" && args.len() == 7 {
        let task: khor_host::peer::routing::tasks::durable::TaskRef =
            serde_json::from_str(&args[5]).map_err(|_| "invalid task reference JSON")?;
        task.validate().map_err(|_| "invalid task reference")?;
        let endpoint = host.bind_address(args[2].parse()?).await?;
        let client = host
            .routing_connect_address(&endpoint, args[3].parse()?, args[4].parse()?)
            .await?;
        let reply = client
            .task(&TaskAction::Reconcile {
                task,
                run: args[6].clone(),
            })
            .await;
        println!("{}", serde_json::to_value(reply)?);
        client.close();
        endpoint.close().await;
        return Ok(());
    }
    #[cfg(unix)]
    if args[0] == "admin" && args.len() == 3 {
        use khor_host::peer::routing::tasks::TaskAdmin;
        let action = read_action(data, &args[2])?;
        let reply = TaskAdmin::request(&directory, &action).await;
        println!("{}", serde_json::to_value(reply)?);
        return Ok(());
    }

    if args[0] != "call" || args.len() != 6 {
        return Err("unsupported task command or arguments".into());
    }
    #[cfg(unix)]
    let action = read_action(data, &args[5])?;
    #[cfg(windows)]
    let action = TaskAction::terminal_file(Path::new(&args[5]), &args[3])?;
    let endpoint = host.bind_address(args[2].parse()?).await?;
    let client = host
        .routing_connect_address(&endpoint, args[3].parse()?, args[4].parse()?)
        .await?;
    let reply = client.task(&action).await;
    client.close();
    endpoint.close().await;
    println!("{}", serde_json::to_value(reply)?);
    Ok(())
}

#[cfg(unix)]
fn read_action(
    data: &std::path::Path,
    file: &str,
) -> khor_host::peer::Result<khor_host::peer::routing::tasks::TaskAction> {
    use khor_host::peer::routing::tasks::TaskAction;
    use std::{
        io::Read,
        os::unix::fs::{MetadataExt, OpenOptionsExt},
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
    Ok(action)
}
#[cfg(not(any(unix, windows)))]
fn main() {
    eprintln!("khor-task requires a Unix peer host; the core store supports native Windows");
    std::process::exit(1);
}
