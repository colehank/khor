//! The official SDK owns ACP framing. Only initialize and the upstream read extension are sent.
use super::{
    Shared, State,
    buffer::Log,
    source::{Evidence, Stored},
};
use agent_client_protocol::v1::schema::{
    ContentBlock, ErrorCode, InitializeRequest, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SessionNotification, SessionUpdate, ToolCallStatus,
};
use agent_client_protocol::{
    Client, JsonRpcRequest, JsonRpcResponse, Lines, Result as AcpResult, schema::ProtocolVersion,
};
use futures::{FutureExt, SinkExt, TryStreamExt};
use khor_protocol::{CliReadState, CliTranscriptEvent, TranscriptRole, TranscriptToolState};
use serde::{Deserialize, Serialize};
use std::{
    io,
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio_util::{
    codec::{FramedRead, FramedWrite, LinesCodec},
    compat::{FuturesAsyncReadCompatExt, FuturesAsyncWriteCompatExt},
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonRpcRequest)]
#[request(method = "_session/read", response = ReadResponse)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReadRequest {
    session_id: String,
    cwd: String,
    replay_from: Replay,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Replay {
    Start,
    Cursor {
        #[serde(rename = "cursorId")]
        cursor_id: String,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonRpcResponse)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReadResponse {
    cursor_id: Option<String>,
}
pub(super) struct Control {
    epoch: u64,
    stopped: AtomicBool,
    child: Mutex<Option<async_process::Child>>,
    deadline: Mutex<Option<Instant>>,
    wake: async_channel::Sender<()>,
    receive: async_channel::Receiver<()>,
}
impl Control {
    pub(super) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        if let Ok(mut child) = self.child.try_lock()
            && let Some(child) = child.as_mut()
        {
            let _ = child.kill();
        }
        let _ = self.wake.try_send(());
    }
}
pub(super) fn hint(shared: &Arc<Shared>) {
    if let Ok(state) = shared.state.lock()
        && let Some(control) = &state.child
    {
        let _ = control.wake.try_send(());
    }
}
pub(super) fn ensure(shared: &Arc<Shared>) {
    let next = {
        let Ok(mut state) = shared.state.lock() else {
            return;
        };
        let now = Instant::now();
        if shared.stopped.load(Ordering::Acquire)
            || state.publishing
            || !state.life.has_readers()
            || !state.life.fresh(now)
            || state.retry_after.is_some_and(|at| now < at)
        {
            return;
        }
        if state.child.as_ref().is_some_and(|control| {
            control.epoch == state.life.epoch() && !control.stopped.load(Ordering::Acquire)
        }) {
            return;
        }
        let Some(config) = state.config.clone() else {
            return;
        };
        let (wake, receive) = async_channel::bounded(1);
        let control = Arc::new(Control {
            epoch: state.life.epoch(),
            stopped: AtomicBool::new(false),
            child: Mutex::new(None),
            deadline: Mutex::new(None),
            wake,
            receive,
        });
        let previous = state.child.replace(control.clone());
        (config, control, previous)
    };
    let (config, control, previous) = next;
    if let Some(previous) = previous {
        previous.stop();
    }
    let shared = shared.clone();
    std::thread::spawn(move || run(shared, config, control));
}
fn current(shared: &Shared, config: &Stored, control: &Arc<Control>) -> bool {
    !shared.stopped.load(Ordering::Acquire)
        && !control.stopped.load(Ordering::Acquire)
        && shared
            .state
            .lock()
            .is_ok_and(|state| state_current(&state, config, control))
}
fn state_current(state: &State, config: &Stored, control: &Arc<Control>) -> bool {
    !control.stopped.load(Ordering::Acquire)
        && !state.publishing
        && state
            .config
            .as_ref()
            .is_some_and(|item| item.binding == config.binding)
        && state.life.epoch() == control.epoch
        && state.life.has_readers()
        && state.life.fresh(Instant::now())
        && state
            .child
            .as_ref()
            .is_some_and(|item| Arc::ptr_eq(item, control))
}
fn source_current(shared: &Shared, config: &Stored, control: &Arc<Control>) -> bool {
    let started = Instant::now();
    let evidence = config.evidence(&shared.dir, &shared.session, &shared.start);
    if let Ok(mut state) = shared.state.lock()
        && state
            .config
            .as_ref()
            .is_some_and(|item| item.binding == config.binding)
    {
        if evidence == Evidence::Changed {
            state.life.retire(&config.binding.id);
            state.opens.clear();
            state.provider = CliReadState::Revoked;
            state.log = Arc::new(Log::default());
        } else {
            let confirmed = evidence == Evidence::Confirmed && !state.publishing;
            state.life.checked(&config.binding.id, started, confirmed);
        }
    }
    if evidence != Evidence::Confirmed {
        control.stop();
        return false;
    }
    current(shared, config, control)
}
struct Stage {
    active: bool,
    failed: bool,
    log: Log,
}
impl Stage {
    fn record(&mut self, native_id: &str, message: SessionNotification) -> AcpResult<()> {
        if !self.active || message.session_id.to_string() != native_id {
            return Ok(());
        }
        let user = matches!(&message.update, SessionUpdate::UserMessageChunk(_));
        let accepted = match message.update {
            SessionUpdate::AgentMessageChunk(chunk) | SessionUpdate::UserMessageChunk(chunk) => {
                let role = if user {
                    TranscriptRole::User
                } else {
                    TranscriptRole::Assistant
                };
                match chunk.content {
                    ContentBlock::Text(text) => self.log.text(role, &text.text),
                    _ => self.log.push(CliTranscriptEvent::Notice {
                        message: "此条非文本内容尚未展开".into(),
                    }),
                }
            }
            SessionUpdate::ToolCall(tool) => self.log.push(CliTranscriptEvent::Tool {
                id: tool.tool_call_id.to_string(),
                title: tool.title.chars().take(512).collect(),
                state: tool_state(tool.status),
            }),
            SessionUpdate::ToolCallUpdate(tool) => self.log.push(CliTranscriptEvent::Tool {
                id: tool.tool_call_id.to_string(),
                title: tool
                    .fields
                    .title
                    .unwrap_or_else(|| "工具更新".into())
                    .chars()
                    .take(512)
                    .collect(),
                state: tool
                    .fields
                    .status
                    .map_or(TranscriptToolState::Unknown, tool_state),
            }),
            _ => true,
        };
        if accepted {
            Ok(())
        } else {
            self.failed = true;
            Err(agent_client_protocol::Error::internal_error())
        }
    }
}
fn run(shared: Arc<Shared>, config: Arc<Stored>, control: Arc<Control>) {
    let result = execute(&shared, &config, &control);
    control.stop();
    // Terminate the owned reader before waiting for any actor/transport cleanup.
    let owned = control.child.lock().ok().and_then(|mut child| child.take());
    if let Some(mut child) = owned {
        let _ = child.kill();
        let _ = futures::executor::block_on(child.status());
    }
    if let Ok(mut state) = shared.state.lock()
        && state
            .child
            .as_ref()
            .is_some_and(|item| Arc::ptr_eq(item, &control))
    {
        state.child = None;
        if state.provider != CliReadState::Revoked {
            let unsupported = state.provider == CliReadState::Unsupported;
            if !unsupported {
                state.provider = CliReadState::Unconfirmed;
            }
            if result.is_err() || unsupported {
                state.retry_after =
                    Some(Instant::now() + Duration::from_secs(if unsupported { 30 } else { 1 }));
            }
        }
    }
}
fn execute(shared: &Arc<Shared>, config: &Arc<Stored>, control: &Arc<Control>) -> AcpResult<()> {
    if !source_current(shared, config, control) {
        return Ok(());
    }
    let mut command = async_process::Command::new(&config.spec.program);
    command
        .args(&config.spec.args)
        .current_dir(&config.cwd_path)
        .env_clear()
        .env("HOME", &config.spec.home)
        .env(
            "TMPDIR",
            std::env::var_os("TMPDIR")
                .filter(|path| std::path::Path::new(path).is_absolute())
                .unwrap_or_else(|| shared.dir.clone().into_os_string()),
        )
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("LANG", "C.UTF-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .map_err(|_| agent_client_protocol::Error::internal_error())?;
    let input = child
        .stdin
        .take()
        .ok_or_else(agent_client_protocol::Error::internal_error)?;
    let output = child
        .stdout
        .take()
        .ok_or_else(agent_client_protocol::Error::internal_error)?;
    *control
        .child
        .lock()
        .map_err(|_| agent_client_protocol::Error::internal_error())? = Some(child);
    if !current(shared, config, control) {
        control.stop();
        return Ok(());
    }
    let timer = control.clone();
    std::thread::spawn(move || {
        while !timer.stopped.load(Ordering::Acquire) {
            if timer
                .deadline
                .lock()
                .is_ok_and(|deadline| deadline.is_some_and(|at| Instant::now() >= at))
            {
                timer.stop();
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let outgoing = FramedWrite::new(
        input.compat_write(),
        LinesCodec::new_with_max_length(2 * 1024 * 1024),
    )
    .with(|line: String| {
        futures::future::ready(Ok::<String, tokio_util::codec::LinesCodecError>(line))
    })
    .sink_map_err(|_| io::Error::other("reader transport unavailable"));
    let incoming = FramedRead::new(
        output.compat(),
        LinesCodec::new_with_max_length(2 * 1024 * 1024),
    )
    .map_err(|_| io::Error::other("reader frame unavailable"));
    let stage = Arc::new(Mutex::new(Stage {
        active: false,
        failed: false,
        log: Log::default(),
    }));
    let notified = stage.clone();
    let native_id = config.binding.native_id.clone();
    let shared = shared.clone();
    let config = config.clone();
    let control = control.clone();
    futures::executor::block_on(Client.v1().name("khor-cli-read-observer")
        .on_receive_notification(async move |message: SessionNotification, _| {
            notified.lock().map_err(|_| agent_client_protocol::Error::internal_error())?
                .record(&native_id, message)
        }, agent_client_protocol::on_receive_notification!())
        .on_receive_request(async |_: RequestPermissionRequest, responder, _| {
            responder.respond(RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled))
        }, agent_client_protocol::on_receive_request!())
        .connect_with(Lines::new(outgoing, incoming), async move |connection| {
            *control.deadline.lock().map_err(|_| agent_client_protocol::Error::internal_error())? = Some(Instant::now() + Duration::from_secs(6));
            let mut initialize = InitializeRequest::new(ProtocolVersion::V1);
            initialize.client_capabilities = serde_json::from_value(serde_json::json!({"session":{"cursors":{}}}))
                .map_err(|_| agent_client_protocol::Error::internal_error())?;
            let initialized = connection.send_request(initialize).block_task().await?;
            if initialized.protocol_version != ProtocolVersion::V1 { return Err(agent_client_protocol::Error::internal_error()); }
            let supported = initialized.meta.as_ref().and_then(|meta| meta.get("sessionRead"))
                .and_then(|value| value.get("supported")).and_then(|value| value.as_bool()) == Some(true);
            if !supported {
                if let Ok(mut state) = shared.state.lock() && state_current(&state, &config, &control) { state.provider = CliReadState::Unsupported; }
                return Ok(());
            }
            if !source_current(&shared, &config, &control) { return Ok(()); }
            if let Ok(mut state) = shared.state.lock() && state_current(&state, &config, &control) {
                state.agent_name = initialized.agent_info.as_ref().and_then(|info| label(&info.name));
                state.agent_version = initialized.agent_info.as_ref().and_then(|info| label(&info.version));
            }
            loop {
                if !source_current(&shared, &config, &control) { return Ok(()); }
                let cursor = shared.state.lock().map_err(|_| agent_client_protocol::Error::internal_error())?.cursor.clone();
                { let mut stage = stage.lock().map_err(|_| agent_client_protocol::Error::internal_error())?;stage.active = true;stage.failed = false;stage.log = Log::default(); }
                *control.deadline.lock().map_err(|_| agent_client_protocol::Error::internal_error())? = Some(Instant::now() + Duration::from_secs(6));
                let read = connection.send_request(ReadRequest { session_id: config.binding.native_id.clone(), cwd: config.cwd_path.clone(),
                    replay_from: cursor.clone().map_or(Replay::Start, |cursor_id| Replay::Cursor { cursor_id }) }).block_task().fuse();
                futures::pin_mut!(read);
                let response = loop {
                    futures::select_biased! {
                        result = read => break result,
                        _ = control.receive.recv().fuse() => { if !current(&shared, &config, &control) { return Ok(()); } }
                    }
                };
                *control.deadline.lock().map_err(|_| agent_client_protocol::Error::internal_error())? = None;
                let staged = { let mut stage = stage.lock().map_err(|_| agent_client_protocol::Error::internal_error())?;
                    stage.active = false;
                    if stage.failed { return Err(agent_client_protocol::Error::internal_error()); }
                    std::mem::take(&mut stage.log) };
                match response {
                    Ok(response) => {
                        if !source_current(&shared, &config, &control) { return Ok(()); }
                        let full = cursor.is_none() || response.cursor_id.is_none();
                        let previous = shared.state.lock().map_err(|_| agent_client_protocol::Error::internal_error())?.log.clone();
                        let changed = full || staged.end > 0;
                        let next = if full { staged } else { let mut next = (*previous).clone();
                            if !next.append(staged) { return Err(agent_client_protocol::Error::internal_error()); }next };
                        if let Ok(mut state) = shared.state.lock() {
                            if shared.stopped.load(Ordering::Acquire) || !state_current(&state, &config, &control) { return Ok(()); }
                            if full { state.revision = state.revision.checked_add(1).ok_or_else(agent_client_protocol::Error::internal_error)?; }
                            state.log = Arc::new(next);state.cursor = response.cursor_id;
                            state.provider = CliReadState::Ready;state.provider_checked = Some(Instant::now());state.retry_after = None;
                            if changed { state.observed = SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|value| value.as_millis().min(u64::MAX as u128) as u64); }
                        }
                    }
                    Err(error) if error.code == ErrorCode::InvalidParams
                        && error.data.as_ref().and_then(|data| data.get("reason")).and_then(|value| value.as_str()) == Some("invalid_cursor")
                        && cursor.is_some() => {
                            if let Ok(mut state) = shared.state.lock() && state_current(&state, &config, &control) { state.cursor = None; }
                            continue;
                        }
                    Err(error) => return Err(error),
                }
                if control.receive.recv().await.is_err() { return Ok(()); }
            }
        }))
}
fn label(value: &str) -> Option<String> {
    (!value.is_empty() && !value.chars().any(char::is_control))
        .then(|| value.chars().take(256).collect())
}
fn tool_state(value: ToolCallStatus) -> TranscriptToolState {
    match value {
        ToolCallStatus::Pending => TranscriptToolState::Pending,
        ToolCallStatus::InProgress => TranscriptToolState::InProgress,
        ToolCallStatus::Completed => TranscriptToolState::Completed,
        ToolCallStatus::Failed => TranscriptToolState::Failed,
        _ => TranscriptToolState::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn notification(session: &str, update: serde_json::Value) -> SessionNotification {
        serde_json::from_value(serde_json::json!({"sessionId": session, "update": update})).unwrap()
    }
    #[test]
    fn foreign_and_outside_read_notifications_never_enter_the_projection() {
        let text = serde_json::json!({"sessionUpdate":"agent_message_chunk", "content":{"type":"text","text":"owned content"}});
        let mut stage = Stage {
            active: false,
            failed: false,
            log: Log::default(),
        };
        stage
            .record("owned-native", notification("owned-native", text.clone()))
            .unwrap();
        stage.active = true;
        stage
            .record("owned-native", notification("foreign-native", text.clone()))
            .unwrap();
        assert_eq!(stage.log.end, 0);
        stage
            .record("owned-native", notification("owned-native", text))
            .unwrap();
        assert_eq!(stage.log.end, 1);
        assert!(!stage.failed);
    }
    #[test]
    fn invalid_tool_identity_fails_the_whole_staged_read() {
        let mut stage = Stage {
            active: true,
            failed: false,
            log: Log::default(),
        };
        let update = serde_json::json!({"sessionUpdate":"tool_call", "toolCallId":"x".repeat(4097),
            "title":"untrusted tool", "status":"pending"});
        assert!(
            stage
                .record("owned-native", notification("owned-native", update))
                .is_err()
        );
        assert!(stage.failed);
        assert_eq!(stage.log.end, 0);
    }
}
