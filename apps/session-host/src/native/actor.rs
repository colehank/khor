//! Stable ACP SDK transport and the single owned agent process.
use super::*;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, InitializeRequest, NewSessionRequest, PromptRequest,
    RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse,
    SessionNotification, SessionUpdate, TextContent,
};
use agent_client_protocol::{Client, Lines, schema::ProtocolVersion};
use futures::{SinkExt, TryStreamExt};
use std::{io, time::Instant};
use tokio_util::{
    codec::{FramedRead, FramedWrite, LinesCodec},
    compat::{FuturesAsyncReadCompatExt, FuturesAsyncWriteCompatExt},
};
pub(super) fn run(
    dir: PathBuf,
    start: NativeStart,
    endpoint: Endpoint,
    state: Arc<Mutex<State>>,
    receiver: async_channel::Receiver<Command>,
) -> Result<()> {
    let mut command = async_process::Command::new(&start.start.program);
    command
        .args(&start.start.args)
        .current_dir(&start.start.cwd)
        .env_clear()
        .env("HOME", &start.home)
        .env("PATH", "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin")
        .env("LANG", "en_US.UTF-8")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn()?;
    let pid = child.id();
    let input = child.stdin.take().ok_or("missing native input")?;
    let output = child.stdout.take().ok_or("missing native output")?;
    let child = Arc::new(Mutex::new(child));
    let owned = child.clone();
    let downstream = child.clone();
    state.lock().unwrap().stop = Some(Box::new(move || {
        if let Ok(mut child) = downstream.lock() {
            let _ = child.kill();
        }
    }));
    let (initialized_sender, initialized_receiver) = std::sync::mpsc::channel();
    let starting = child.clone();
    // A silent executable must not leave an unpublished execution profile alive.
    let startup_guard = std::thread::spawn(move || {
        if initialized_receiver
            .recv_timeout(Duration::from_secs(10))
            .is_err()
            && let Ok(mut child) = starting.lock()
        {
            let _ = child.kill();
        }
    });
    let outgoing = FramedWrite::new(input.compat_write(), LinesCodec::new_with_max_length(FRAME))
        .with(|line: String| {
            futures::future::ready(Ok::<String, tokio_util::codec::LinesCodecError>(line))
        })
        .sink_map_err(|_| io::Error::other("native write unavailable"));
    let incoming = FramedRead::new(output.compat(), LinesCodec::new_with_max_length(FRAME))
        .map_err(|_| io::Error::other("native frame unavailable"));
    let notified = state.clone();
    let permission = state.clone();
    let shared = state.clone();
    let store = dir.clone();
    let (disk, disk_worker) = Disk::start();
    let lane = disk.clone();
    let result = futures::executor::block_on(
        Client
            .v1()
            .name("khor-runtime-native")
            .on_receive_notification(
                async move |message: SessionNotification, _| {
                    let mut state = notified
                        .lock()
                        .map_err(|_| agent_client_protocol::Error::internal_error())?;
                    let source = message.session_id.to_string();
                    match message.update {
                        SessionUpdate::AgentMessageChunk(chunk) => {
                            if let ContentBlock::Text(text) = chunk.content {
                                state.text(&source, &text.text);
                            }
                        }
                        SessionUpdate::ToolCall(tool) => state.native_event(
                            &source,
                            NativeEvent::Tool {
                                id: tool.tool_call_id.to_string(),
                                title: tool.title.chars().take(512).collect(),
                                status: format!("{:?}", tool.status),
                            },
                        ),
                        _ => {}
                    }
                    Ok(())
                },
                agent_client_protocol::on_receive_notification!(),
            )
            .on_receive_request(
                async move |request: RequestPermissionRequest, responder, _| {
                    if let Ok(mut state) = permission.lock() {
                        state.native_event(
                            &request.session_id.to_string(),
                            NativeEvent::Notice {
                                message: "此会话尚未允许工具操作，本次请求已拒绝".into(),
                            },
                        );
                    }
                    responder.respond(RequestPermissionResponse::new(
                        RequestPermissionOutcome::Cancelled,
                    ))
                },
                agent_client_protocol::on_receive_request!(),
            )
            .connect_with(Lines::new(outgoing, incoming), async move |connection| {
                let initialized = connection
                    .send_request(InitializeRequest::new(ProtocolVersion::V1))
                    .block_task()
                    .await?;
                if initialized.protocol_version != ProtocolVersion::V1 {
                    return Err(agent_client_protocol::Error::internal_error());
                }
                let created = connection
                    .send_request(NewSessionRequest::new(PathBuf::from(&start.start.cwd)))
                    .block_task()
                    .await?;
                let native_id = created.session_id;
                if !valid_native_id(&native_id.to_string()) {
                    return Err(agent_client_protocol::Error::internal_error());
                }
                let info = initialized.agent_info;
                let binding = NativeBinding {
                    version: 1,
                    generation: endpoint.generation.clone(),
                    native_id: native_id.to_string(),
                    agent_name: info.as_ref().and_then(|v| safe_label(v.name.clone())),
                    agent_version: info.and_then(|v| safe_label(v.version)),
                };
                let session = Session {
                    id: dir.file_name().unwrap().to_string_lossy().into(),
                    generation: endpoint.generation.clone(),
                    host_pid: std::process::id(),
                    shell_pid: pid,
                    endpoint: endpoint.clone(),
                };
                if owned.lock().unwrap().try_status().ok().flatten().is_some() {
                    return Err(agent_client_protocol::Error::internal_error());
                }
                let published_dir = dir.clone();
                let published_start = start.clone();
                let published_session = session.clone();
                let published_binding = binding.clone();
                lane.call(move || {
                    save(&published_dir.join("start.json"), &published_start.start)?;
                    save(&published_dir.join("native.json"), &published_binding)?;
                    save(&published_dir.join("session.json"), &published_session)
                })
                .await
                .map_err(|_| agent_client_protocol::Error::internal_error())?;
                {
                    let mut state = shared.lock().unwrap();

                    state.bind(binding.clone());
                    state.connected = true;
                }
                let facts = authority::Facts {
                    dir: dir.clone(),
                    start: start.clone(),
                    session: session.clone(),
                    binding: binding.clone(),
                };
                let _watch = authority::Watch::start(facts, shared.clone());
                let cancellation = connection.clone();
                let cancellation_id = native_id.clone();
                shared.lock().unwrap().cancel = Some(Box::new(move || {
                    cancellation
                        .send_notification(CancelNotification::new(cancellation_id.clone()))
                        .is_ok()
                }));
                let _ = initialized_sender.send(());
                while let Ok(command) = receiver.recv().await {
                    match command {
                        Command::End => break,
                        Command::Receipt {
                            request,
                            intent,
                            reply,
                        } => {
                            let directory = dir.clone();
                            let reference = request.clone();
                            let record = lane
                                .call(move || {
                                    load::<NativeReceipt>(&receipt_path(&directory, &reference))
                                })
                                .await
                                .ok();
                            let value = {
                                let state = shared.lock().unwrap();
                                state.receipts.get(&request).cloned().or(record)
                            };
                            let result = match value {
                                Some(value)
                                    if value.valid()
                                        && value.generation == binding.generation
                                        && value.native_id == binding.native_id
                                        && value.request == request
                                        && value.intent == intent =>
                                {
                                    value
                                }
                                _ => unknown(&binding, &request, &intent, String::new()),
                            };
                            let _ = reply.send(result);
                        }
                        Command::Prompt {
                            native_id: target,
                            request,
                            offer,
                            intent,
                            text,
                            reply,
                        } => {
                            let hash = digest(text.as_bytes());
                            let mut record = unknown(&binding, &request, &intent, hash.clone());
                            // Resolve durable state without holding the view/notification mutex.
                            let directory = dir.clone();
                            let reference = request.clone();
                            let disk_record = lane
                                .call(move || {
                                    let path = receipt_path(&directory, &reference);
                                    match std::fs::symlink_metadata(&path) {
                                        Err(error) if error.kind() == io::ErrorKind::NotFound => {
                                            Ok(None)
                                        }
                                        Err(error) => Err(error.into()),
                                        Ok(_) => load::<NativeReceipt>(&path).map(Some),
                                    }
                                })
                                .await;
                            {
                                let mut state = shared.lock().unwrap();
                                let disk_record = match disk_record {
                                    Ok(value) => value,
                                    Err(_) => {
                                        let _ = reply.send(record);
                                        continue;
                                    }
                                };
                                if let Some(previous) =
                                    state.receipts.get(&request).or(disk_record.as_ref())
                                {
                                    if !previous.valid()
                                        || previous.generation != binding.generation
                                        || previous.native_id != binding.native_id
                                        || previous.request != request
                                    {
                                        state.blocked = true;
                                        let _ = reply.send(record);
                                        continue;
                                    }
                                    let result =
                                        if previous.intent == intent && previous.digest == hash {
                                            previous.clone()
                                        } else {
                                            record.state = NativeReceiptState::NotAccepted;
                                            record.clone()
                                        };
                                    let _ = reply.send(result);
                                    continue;
                                }
                                let sequence = request.parse::<u64>().ok();
                                if sequence.is_some_and(|value| value <= state.highwater) {
                                    let _ = reply.send(record);
                                    continue;
                                }
                                let alive = owned
                                    .lock()
                                    .unwrap()
                                    .try_status()
                                    .ok()
                                    .is_some_and(|value| value.is_none());
                                if target != binding.native_id
                                    || !state.ready()
                                    || !alive
                                    || offer != state.offer
                                    || sequence != state.highwater.checked_add(1)
                                {
                                    record.state = NativeReceiptState::NotAccepted;
                                    let _ = reply.send(record);
                                    continue;
                                }
                                state.preparing = true;
                            }
                            let directory = dir.clone();
                            let definition = start.clone();
                            let descriptor = session.clone();
                            let identity = binding.clone();
                            record.state = NativeReceiptState::Waiting;
                            let persisted = record.clone();
                            let prepared = lane
                                .call(move || {
                                    if !source_matches(
                                        &directory,
                                        &definition,
                                        &descriptor,
                                        &identity,
                                    )? {
                                        return Ok(false);
                                    }
                                    save(
                                        &receipt_path(&directory, &persisted.request),
                                        &persisted,
                                    )?;
                                    source_matches(&directory, &definition, &descriptor, &identity)
                                })
                                .await;
                            {
                                let mut state = shared.lock().unwrap();
                                state.preparing = false;
                                match prepared {
                                    Ok(true) => {}
                                    Ok(false) => {
                                        state.withdraw();
                                        record.state = NativeReceiptState::NotAccepted;
                                        state.remember(record.clone());
                                        let _ = reply.send(record);
                                        continue;
                                    }
                                    Err(_) => {
                                        // This actor has not published to ACP. Preserve that exact
                                        // live rejection without wedging a sound reader on I/O busy.
                                        record.state = NativeReceiptState::NotAccepted;
                                        state.highwater = request.parse::<u64>().unwrap();
                                        state.offer = token().map_err(|_| {
                                            agent_client_protocol::Error::internal_error()
                                        })?;
                                        state.remember(record.clone());
                                        let _ = reply.send(record);
                                        continue;
                                    }
                                }
                                if state.blocked
                                    || !state.connected
                                    || owned
                                        .lock()
                                        .unwrap()
                                        .try_status()
                                        .ok()
                                        .is_none_or(|status| status.is_some())
                                {
                                    record.state = NativeReceiptState::NotAccepted;
                                    state.remember(record.clone());
                                    let _ = reply.send(record);
                                    continue;
                                }
                                state.highwater = request.parse::<u64>().unwrap();
                                state.offer = token()
                                    .map_err(|_| agent_client_protocol::Error::internal_error())?;
                                state.working = Some((request.clone(), intent.clone()));
                                state.remember(record.clone());
                                state.event(NativeEvent::User {
                                    request: request.clone(),
                                    text: text.clone(),
                                });
                            }
                            let completed = shared.clone();
                            let directory = dir.clone();
                            let reference = record.clone();
                            let persistence = lane.clone();
                            let publication = connection
                                .prepare_request(PromptRequest::new(
                                    native_id.clone(),
                                    vec![ContentBlock::Text(TextContent::new(text))],
                                ))
                                .on_receiving_result(async move |result| {
                                    let mut record = reference;
                                    if completed.lock().unwrap().working.as_ref()
                                        != Some(&(record.request.clone(), record.intent.clone()))
                                    {
                                        return Ok(());
                                    }
                                    let reason = result
                                        .as_ref()
                                        .ok()
                                        .and_then(|value| {
                                            serde_json::to_value(value.stop_reason).ok()
                                        })
                                        .and_then(|value| {
                                            serde_json::from_value::<NativeStopReason>(value).ok()
                                        });
                                    record.state = if reason == Some(NativeStopReason::EndTurn) {
                                        NativeReceiptState::Completed
                                    } else if reason.is_some() {
                                        NativeReceiptState::Stopped
                                    } else {
                                        NativeReceiptState::Unknown
                                    };
                                    record.stop_reason = reason;
                                    let saved = record.clone();
                                    let reference = record.request.clone();
                                    if persistence
                                        .call(move || {
                                            save(&receipt_path(&directory, &reference), &saved)
                                        })
                                        .await
                                        .is_err()
                                    {
                                        record.state = NativeReceiptState::Unknown;
                                        record.stop_reason = None;
                                    }
                                    let mut state = completed.lock().unwrap();
                                    if state.working.as_ref()
                                        != Some(&(record.request.clone(), record.intent.clone()))
                                    {
                                        return Ok(());
                                    }
                                    state
                                        .receipts
                                        .insert(record.request.clone(), record.clone());
                                    state.working = None;
                                    state.blocked = record.state == NativeReceiptState::Unknown;
                                    state.event(NativeEvent::TurnEnded {
                                        request: record.request,
                                        reason,
                                    });
                                    Ok(())
                                });
                            if publication.is_err() {
                                let mut state = shared.lock().unwrap();
                                state.blocked = true;
                                record.state = NativeReceiptState::Unknown;
                                state.remember(record.clone());
                            }
                            let _ = reply.send(record);
                        }
                    }
                }
                Ok(())
            }),
    );
    let _ = child.lock().unwrap().kill();
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut exited = false;
    while Instant::now() < deadline {
        if child.lock().unwrap().try_status()?.is_some() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    {
        let mut state = state.lock().unwrap();
        state.stop = None;
        state.cancel = None;
        state.connected = false;
        state.exited = exited;
        state.blocked = true;
    }
    let _ = startup_guard.join();
    drop(disk);
    let _ = disk_worker.join();
    let (records, final_output) = {
        let mut state = state.lock().unwrap();
        state.cancel = None;
        state.connected = false;
        state.exited = exited;
        state.blocked = true;
        let mut records = Vec::new();
        for receipt in state.receipts.values_mut() {
            if receipt.state == NativeReceiptState::Waiting {
                receipt.state = NativeReceiptState::Unknown;
                records.push(receipt.clone());
            }
        }
        let output = if state.binding.is_some() {
            let mut output = state.output(state.start)?;
            if !state.revoked {
                output.events = state
                    .events
                    .iter()
                    .map(|(event, _)| event.clone())
                    .collect();
                output.next = state.next;
            }
            Some(output)
        } else {
            None
        };
        (records, output)
    };
    for receipt in records {
        let _ = save(&receipt_path(&store, &receipt.request), &receipt);
    }
    if let Some(output) = final_output {
        let _ = save(&store.join("native-final.json"), &output);
    }
    result.map_err(|_| "native profile connection ended".into())
}
