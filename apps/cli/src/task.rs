#[cfg(any(unix, windows))]
mod task_result;
#[cfg(any(unix, windows))]
mod terminal_input;
// Explicit durable commands; private operation files are never echoed or retried.
#[cfg(any(unix, windows))]
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> khor_host::peer::Result<()> {
    command_entry().await
}

#[cfg(any(unix, windows))]
fn command_entry() -> impl std::future::Future<Output = khor_host::peer::Result<()>> {
    // Make the Task dispatcher allocation explicit at this process boundary,
    // independently of tokio's size-based block_on boxing. The thin carrier's
    // type size does not bound nested debug poll/construction stack peaks.
    // No task, thread, request, deadline, or native stack setting is changed.
    Box::pin(run())
}

#[cfg(any(unix, windows))]
async fn run() -> khor_host::peer::Result<()> {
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
    if !task_result::windows_command(&args) {
        return Err("Windows client supports restricted call, terminal, or result DATA BIND DEVICE HINT TASK_JSON RUN [ARTIFACT_INDEX]".into());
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
                                    eprintln!("task terminal renewal denied");
                                }
                                continue;
                            }
                        }
                    }
                    terminal_input::Event::Eof => break,
                };
                let mut reply = terminal
                    .act_before(serde_json::from_slice(&line)?, false, line.deadline())
                    .await?;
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
    if args[0] == "result" {
        println!("{}", task_result::read(&host, &args).await?);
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

#[cfg(all(test, any(unix, windows)))]
mod future_layout_tests {
    use super::*;
    use khor_host::peer::{Address, DeviceId, DirectEndpoint, PeerHost};
    use std::future::Future;

    fn no_args<F, R>(_: F) -> usize
    where
        F: FnOnce() -> R,
        R: Future,
    {
        std::mem::size_of::<R>()
    }

    fn connect<F, R>(_: F) -> usize
    where
        F: FnOnce(&'static PeerHost, &'static DirectEndpoint, DeviceId, Address) -> R,
        R: Future,
    {
        std::mem::size_of::<R>()
    }

    fn selected<F, R>(_: F) -> usize
    where
        F: FnOnce(
            &'static PeerHost,
            &'static DirectEndpoint,
            khor_workbench::routing::Selection,
            Address,
            String,
            bool,
        ) -> R,
        R: Future,
    {
        std::mem::size_of::<R>()
    }

    #[test]
    fn task_dispatch_entry_is_heap_bounded() {
        // These generic factories are NEVER called: only their actual opaque
        // return types are measured. No host, endpoint, network, Task or input
        // is constructed, and no future is polled, boxed or placed on a stack.
        let entry = no_args(command_entry);
        let dispatch = no_args(run);
        let routing = connect(PeerHost::routing_connect_address);
        let terminal = connect(PeerHost::terminal_connect_address);
        let selected = selected(PeerHost::connect_selected_terminal);
        eprintln!(
            "task_future_layout entry_bytes={entry} dispatch_bytes={dispatch} routing_connect_bytes={routing} terminal_connect_bytes={terminal} selected_attach_bytes={selected}"
        );
        // Bound the outer block_on carrier, independently of the OS stack size
        // and without weakening any operation, deadline or authorization.
        assert!(
            entry <= 1024,
            "Task dispatch entry carries {entry} bytes inline"
        );
    }
}
