//! Application-side native content ownership. No Endpoint, identity creation or business replay.
use khor_host::peer::routing::{
    BrowserLease, BrowserOpen, BrowserStage, BrowserTiming, ProxyEvent, ProxyState,
};
use khor_workbench::browser::{BrowserSurface, Content, Exit, Network, Page};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot, watch},
};
#[cfg(all(feature = "qa", target_os = "macos"))]
pub mod native_proof;
mod renderer;
#[cfg(test)]
mod tests;
mod wire;
use wire::{Records, send};
const WAIT: Duration = Duration::from_secs(5);
static VIEWS: AtomicUsize = AtomicUsize::new(0);
type Result<T> = std::result::Result<T, &'static str>;

pub enum Selection {
    Local,
    Borrowed(BrowserOpen),
}
pub struct Configuration {
    pub url: String,
    pub selection: Selection,
    pub data: PathBuf,
    pub cache: PathBuf,
    pub helper: Renderer,
}
pub enum Renderer {
    Bundled,
    Executable(PathBuf),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Starting,
    LoadingUnconfirmed,
    ExitUnconfirmed,
    SiteUnavailable,
    RendererUnavailable,
    Closed,
}
#[derive(Clone)]
pub struct State {
    pub url: String,
    pub content: Content,
    pub problem: Option<Problem>,
    /// Recent flow observations; not a current reachability or permission promise.
    pub transport: Option<ProxyState>,
    /// Explicitly spawned helper only; QA ownership evidence, never XPC discovery.
    #[cfg(feature = "qa")]
    pub qa_native_process: Option<(u32, PathBuf)>,
}
pub enum Command {
    Navigate(String),
    Retry,
    Focus,
    /// QA-only read fence: reports state after preceding commands, without I/O.
    #[cfg(feature = "qa")]
    Barrier(oneshot::Sender<State>),
    #[cfg(all(feature = "qa", target_os = "macos"))]
    NativeProof(
        native_proof::Capability,
        native_proof::Slot,
        oneshot::Sender<Result<Value>>,
    ),
}
struct Permit;
impl Permit {
    fn take() -> Result<Self> {
        let mut count = VIEWS.load(Ordering::Acquire);
        loop {
            if count >= 4 {
                return Err("browser view capacity");
            }
            match VIEWS.compare_exchange_weak(count, count + 1, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Ok(Self),
                Err(now) => count = now,
            }
        }
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        VIEWS.fetch_sub(1, Ordering::AcqRel);
    }
}
/// The UI owns this handle. Drop cancels the renderer and its private Host lease.
pub struct BrowserClient {
    commands: mpsc::Sender<Command>,
    state: watch::Receiver<State>,
    close: Option<oneshot::Sender<()>>,
}
impl Drop for BrowserClient {
    fn drop(&mut self) {
        if let Some(close) = self.close.take() {
            let _ = close.send(());
        }
    }
}
impl BrowserClient {
    pub fn open(configuration: Configuration) -> Result<Self> {
        if !cfg!(target_os = "macos") {
            return Err("native browser unsupported on this platform");
        }
        Self::start(configuration)
    }
    fn start(configuration: Configuration) -> Result<Self> {
        let permit = Permit::take()?;
        let (commands, receiver) = mpsc::channel(4);
        let (close, done) = oneshot::channel();
        let (state, observations) = watch::channel(State {
            url: configuration.url.clone(),
            content: Content::Loading,
            problem: Some(Problem::Starting),
            transport: None,
            #[cfg(feature = "qa")]
            qa_native_process: None,
        });
        std::thread::Builder::new()
            .name("browser-view".into())
            .spawn(move || {
                let _permit = permit;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                if let Ok(runtime) = runtime {
                    runtime.block_on(async {
                        match run(configuration, receiver, done, &state).await {
                            Ok(()) | Err("closed") => state.send_modify(|s| {
                                s.content = Content::Closed;
                                s.problem = Some(Problem::Closed);
                            }),
                            Err("original browser exit unconfirmed") => state.send_modify(|s| {
                                s.content = Content::ProxyError;
                                s.problem = Some(Problem::ExitUnconfirmed);
                            }),
                            Err(_) => state.send_modify(|s| {
                                s.content = Content::Closed;
                                s.problem = Some(Problem::RendererUnavailable);
                            }),
                        }
                    });
                } else {
                    state.send_modify(|s| s.problem = Some(Problem::RendererUnavailable));
                }
            })
            .map_err(|_| "native worker unavailable")?;
        Ok(Self {
            commands,
            state: observations,
            close: Some(close),
        })
    }
    pub fn command(&self, command: Command) -> Result<()> {
        self.commands
            .try_send(command)
            .map_err(|_| "browser command capacity or closed")
    }
    pub fn observe(&self) -> watch::Receiver<State> {
        self.state.clone()
    }
}
fn parsed(text: &str) -> Result<url::Url> {
    let url = url::Url::parse(text).map_err(|_| "invalid browser URL")?;
    if text.len() > 8192
        || !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("unsupported browser URL");
    }
    Ok(url)
}
fn same_origin(url: &str, original: &url::Url, borrowed: bool) -> Result<()> {
    let url = parsed(url)?;
    if borrowed && url.origin() != original.origin() {
        return Err("browser origin needs an explicit new selection");
    }
    Ok(())
}
fn incomplete_notice_allowed(current: bool, content: Content, hard_retry_pending: bool) -> bool {
    // A soft timer may become ready just before the Retry hard timer. Never
    // interpose an invitation to wait while its first-response budget runs.
    current && content == Content::Loading && !hard_retry_pending
}
fn observe(page: &Page, state: &watch::Sender<State>, problem: Option<Problem>) {
    state.send_modify(|s| {
        s.url = page.url().into();
        s.content = page.content();
        s.problem = problem;
    });
}
async fn lease(
    configuration: &mut Configuration,
    done: &mut oneshot::Receiver<()>,
) -> Result<Option<BrowserLease>> {
    let mut timing = BrowserTiming::new(BrowserStage::DesktopLease);
    match &mut configuration.selection {
        Selection::Local => Ok(None),
        Selection::Borrowed(selected) => {
            // Reconnects must carry the original authorization scope. A
            // changed grant, pairing generation, or authority requires a new
            // user-selected BrowserOpen and never silently becomes Local.
            let active = tokio::select! { biased; _=done=>return Err("closed"), active=BrowserLease::open(&configuration.data,selected)=>active.map_err(|_|"original browser exit unconfirmed")?, };
            timing.step(BrowserStage::LeaseReady);
            timing.complete();
            selected.original_scope = Some(active.scope().into());
            Ok(Some(active))
        }
    }
}
fn selected_exit(configuration: &Configuration) -> Result<Exit> {
    match &configuration.selection {
        Selection::Local => Ok(Exit::Local),
        Selection::Borrowed(selected) => Ok(Exit::Borrowed {
            target: khor_workbench::routing::Target::new(
                selected.exit.node.clone(),
                selected.exit.resource.clone(),
                "connect".into(),
                selected.exit.generation.clone(),
            ),
            scope: selected.original_scope.clone().ok_or("missing scope")?,
        }),
    }
}
async fn run(
    mut configuration: Configuration,
    mut commands: mpsc::Receiver<Command>,
    mut done: oneshot::Receiver<()>,
    state: &watch::Sender<State>,
) -> Result<()> {
    let original = parsed(&configuration.url)?;
    let borrowed = matches!(configuration.selection, Selection::Borrowed(_));
    loop {
        match generation(&mut configuration, &mut commands, &mut done, state).await {
            Ok(()) | Err("closed") => return Ok(()),
            Err("original browser exit unconfirmed") => state.send_modify(|s| {
                s.content = Content::ProxyError;
                s.problem = Some(Problem::ExitUnconfirmed);
            }),
            Err(_) => state.send_modify(|s| s.problem = Some(Problem::RendererUnavailable)),
        }
        // A dead renderer/Host never starts another operation on its own. The
        // original scope remains in configuration across explicit retries.
        loop {
            let command = tokio::select! {biased; _=&mut done=>return Ok(()), command=commands.recv()=>command.ok_or("closed")?, };
            let url = match command {
                #[cfg(feature = "qa")]
                Command::Barrier(reply) => {
                    let _ = reply.send(state.borrow().clone());
                    continue;
                }
                #[cfg(all(feature = "qa", target_os = "macos"))]
                Command::NativeProof(_, _, reply) => {
                    let _ = reply.send(Err("proof renderer unavailable"));
                    continue;
                }
                Command::Focus => continue,
                Command::Retry => state.borrow().url.clone(),
                Command::Navigate(url) => url,
            };
            if same_origin(&url, &original, borrowed).is_ok() {
                configuration.url = url;
                break;
            }
        }
    }
}
async fn generation(
    configuration: &mut Configuration,
    commands: &mut mpsc::Receiver<Command>,
    done: &mut oneshot::Receiver<()>,
    state: &watch::Sender<State>,
) -> Result<()> {
    khor_protocol::private_dir(&configuration.cache)
        .map_err(|_| "invalid private browser cache")?;
    // Completion notice only: never cancels a healthy body or certifies exit
    // failure. This budget is independent of explicit Retry's hard watchdog.
    let mut loading_until = Some(tokio::time::Instant::now() + WAIT);
    let mut loading_warned = false;
    let original = parsed(&configuration.url)?;
    let borrowed = matches!(configuration.selection, Selection::Borrowed(_));
    if let Selection::Borrowed(selected) = &configuration.selection {
        let authority = format!(
            "{}:{}",
            original.host_str().ok_or("missing origin")?,
            original.port_or_known_default().ok_or("missing port")?
        );
        if !authority.eq_ignore_ascii_case(&selected.authority) {
            return Err("browser origin does not match the explicit exit");
        }
    }
    let temporary = tempfile::Builder::new()
        .prefix("browser-")
        .tempdir_in(&configuration.cache)
        .map_err(|_| "private browser cache unavailable")?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(temporary.path(), std::fs::Permissions::from_mode(0o700))
        .map_err(|_| "private browser cache permissions unavailable")?;
    let mount = temporary
        .path()
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("invalid mount")?
        .to_owned();
    let mut active = lease(configuration, done).await?;
    let exit = selected_exit(configuration)?;
    let mut surface = BrowserSurface::open(mount.clone(), configuration.url.clone(), exit)
        .ok_or("invalid page")?;
    let mut sequence = 1u64;
    let mut ticket = format!("{mount}.{sequence}");
    let mut native_current = true;
    let mut retry_until: Option<tokio::time::Instant> = None;
    let executable = renderer::executable(&configuration.helper, temporary.path())?;
    #[cfg(feature = "qa")]
    let native_executable = executable.clone();
    let mut child = tokio::process::Command::new(executable)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "native renderer unavailable")?;
    #[cfg(feature = "qa")]
    state.send_modify(|s| {
        s.qa_native_process = child.id().map(|pid| (pid, native_executable));
    });
    let mut input = child.stdin.take().ok_or("missing renderer input")?;
    let mut output = Records::new(BufReader::new(
        child.stdout.take().ok_or("missing renderer output")?,
    ));
    let proxy = active
        .as_ref()
        .map(|l| serde_json::to_value(l.credentials()).map_err(|_| "invalid private proxy"))
        .transpose()?;
    let exit_label = match &configuration.selection {
        Selection::Local => "这台设备".to_owned(),
        Selection::Borrowed(selected) => format!(
            "{} · {}",
            selected.exit.resource,
            selected.exit.node.chars().take(8).collect::<String>()
        ),
    };
    #[cfg(all(feature = "qa", target_os = "macos"))]
    let mut proof: Option<native_proof::Pending> = None;
    let outcome = async {
        send(
            &mut input,
            &json!({
                "action": "mount", "mode": if borrowed {"borrowed"} else {"local"},
                "url": surface.page().url(), "ticket": ticket, "proxy": proxy,
                "scope": active.as_ref().map(BrowserLease::scope), "rulesDirectory": temporary.path(), "exitLabel":exit_label
            }),
            done,
        ).await?;
        enum Wake {
            Command(Option<Command>),
            Native(Result<Value>),
            Transport(std::result::Result<ProxyState, ()>),
            Closed,
            RetryDeadline,
            #[cfg(all(feature = "qa", target_os = "macos"))]
            ProofDeadline,
            IncompleteNotice,
        }
        loop {
            let wake = {
                let transport = async {
                    match active.as_mut() {
                        Some(active) => active.changed().await.map_err(|_| ()),
                        None => std::future::pending().await,
                    }
                };
                let retry_timeout = async {
                    match retry_until {
                        Some(until) => tokio::time::sleep_until(until).await,
                        None => std::future::pending().await,
                    }
                };
                let incomplete_notice = async {
                    match loading_until {
                        Some(until) => tokio::time::sleep_until(until).await,
                        None => std::future::pending().await,
                    }
                };
                #[cfg(all(feature = "qa", target_os = "macos"))]
                {
                    let proof_timeout = async {match proof.as_ref(){Some(p)=>tokio::time::sleep_until(p.deadline).await,None=>std::future::pending().await}};
                    tokio::select! {
                        biased;
                        _ = &mut *done => Wake::Closed,
                        _ = proof_timeout => Wake::ProofDeadline,
                        _ = retry_timeout => Wake::RetryDeadline,
                        command = commands.recv() => Wake::Command(command),
                        status = transport => Wake::Transport(status),
                        event = output.next() => Wake::Native(event),
                        _ = incomplete_notice => Wake::IncompleteNotice,
                    }
                }
                #[cfg(not(all(feature = "qa", target_os = "macos")))]
                {
                    tokio::select! {
                        biased;
                        _ = &mut *done => Wake::Closed,
                        _ = retry_timeout => Wake::RetryDeadline,
                        command = commands.recv() => Wake::Command(command),
                        status = transport => Wake::Transport(status),
                        event = output.next() => Wake::Native(event),
                        _ = incomplete_notice => Wake::IncompleteNotice,
                    }
                }
            };
            let wake = match wake {
                Wake::Native(Ok(event))
                    if native_current
                    && event.get("ticket").and_then(Value::as_str) == Some(&ticket)
                    && event.get("event").and_then(Value::as_str) == Some("navigation_requested") => {
                    let url = event.get("url").and_then(Value::as_str).ok_or("invalid navigation")?;
                    Wake::Command(Some(Command::Navigate(url.into())))
                }
                wake => wake,
            };
            match wake {
                #[cfg(all(feature = "qa", target_os = "macos"))]
                Wake::ProofDeadline => {if let Some(pending)=proof.take(){let _=pending.reply.send(Err("proof callback expired"));}},
                Wake::Closed | Wake::Command(None) => break,
                Wake::IncompleteNotice => {
                    loading_until = None;
                    if incomplete_notice_allowed(native_current, surface.page().content(), retry_until.is_some()) {
                        loading_warned = true;
                        observe(surface.page(), state, Some(Problem::LoadingUnconfirmed));
                    }
                }
                Wake::RetryDeadline => {
                    let _timing = BrowserTiming::new(BrowserStage::Deadline);
                    retry_until = None;
                    native_current = false;
                    active = None;
                    surface.observe_network(Network::Unavailable);
                    observe(surface.page(), state, Some(Problem::ExitUnconfirmed));
                    send(&mut input, &json!({"action":"transport_lost","ticket":ticket}), done).await?;
                }
                Wake::Transport(Ok(status)) => {
                    state.send_modify(|s| s.transport = Some(status));
                    if matches!(status.last, ProxyEvent::AccessBlocked | ProxyEvent::Unconfirmed | ProxyEvent::TimedOut) {
                        retry_until = None;
                        native_current = false;
                        active = None;
                        surface.observe_network(Network::Unavailable);
                        observe(surface.page(), state, Some(Problem::ExitUnconfirmed));
                        send(&mut input, &json!({"action":"transport_lost","ticket":ticket}), done).await?;
                    }
                }
                Wake::Transport(Err(_)) => {
                    retry_until = None;
                    native_current = false;
                    active = None;
                    surface.observe_network(Network::Unavailable);
                    observe(surface.page(), state, Some(Problem::ExitUnconfirmed));
                    send(&mut input, &json!({"action":"transport_lost","ticket":ticket}), done).await?;
                }
                Wake::Native(Err("renderer closed")) => {
                    match tokio::time::timeout(WAIT, child.wait()).await {
                        Ok(Ok(status)) if status.success() => break,
                        _ => return Err("renderer unavailable"),
                    }
                }
                Wake::Native(Err(_)) => return Err("renderer protocol failed"),
                #[cfg(all(feature = "qa", target_os = "macos"))]
                Wake::Native(Ok(event)) if event["event"]=="qa_native_proof" => {
                    if let Some(pending)=proof.take(){
                        let current=event["ticket"]==pending.ticket && pending.ticket==ticket && pending.capability.permits(configuration,surface.page().url()) && tokio::time::Instant::now()<pending.deadline;
                        let allowed=current && (pending.slot==native_proof::Slot::Revoked || (native_current && surface.page().content()==Content::Ready && state.borrow().problem.is_none()));
                        let result=if allowed {pending.capability.publish(pending.slot,temporary.path(),&event)}else{Err("proof display changed or revoked")};
                        let _=pending.reply.send(result);
                    }
                }
                Wake::Native(Ok(event)) => {
                    if event.get("ticket").and_then(Value::as_str) != Some(&ticket) { continue; }
                    // Closing the current window remains valid after transport
                    // loss. Every other queued observation/intent is retired.
                    if event.get("event").and_then(Value::as_str) == Some("closed") { break; }
                    if !native_current { continue; }
                    match event.get("event").and_then(Value::as_str) {
                        Some("response_started") => { let _timing = BrowserTiming::new(BrowserStage::ResponseStarted); retry_until = None; }
                        Some("loaded") | Some("empty_document") => {
                            loading_until = None;
                            retry_until = None;
                            surface.observe_network(Network::Available);
                            let content = if event["event"] == "loaded" {Content::Ready} else {Content::Blank};
                            surface.observe_content(content);
                            observe(surface.page(), state, None);
                        }
                        Some("site_error") => {
                            loading_until = None;
                            retry_until = None;
                            let code = event.get("code").and_then(Value::as_u64)
                                .and_then(|n| u16::try_from(n).ok()).filter(|c| (400..=599).contains(c))
                                .ok_or("invalid site response")?;
                            surface.observe_content(Content::SiteError(code));
                            observe(surface.page(), state, None);
                        }
                        Some("navigation_error") => {
                            loading_until = None;
                            observe(surface.page(), state, Some(Problem::SiteUnavailable));
                        },
                        Some("exit_unconfirmed") => {
                            retry_until = None;
                            native_current = false;
                            active = None;
                            surface.observe_network(Network::Unavailable);
                            observe(surface.page(), state, Some(Problem::ExitUnconfirmed));
                        }
                        Some("location") => {
                            let url = event.get("url").and_then(Value::as_str).ok_or("invalid location")?;
                            if same_origin(url, &original, borrowed).is_err() { return Err("invalid native origin"); }
                            surface.observe_location(url.into());
                            let problem = (loading_warned && incomplete_notice_allowed(native_current, surface.page().content(), retry_until.is_some()))
                                .then_some(Problem::LoadingUnconfirmed);
                            observe(surface.page(), state, problem);
                        }
                        _ => {}
                    }
                }
                Wake::Command(command) => {
                    let command = command.ok_or("closed")?;
                    let retrying = borrowed && matches!(&command, Command::Retry);
                    let url = match command {
                        #[cfg(feature="qa")]
                        Command::Barrier(reply)=>{let _=reply.send(state.borrow().clone());continue;},
                        #[cfg(all(feature="qa",target_os="macos"))]
                        Command::NativeProof(capability, slot, reply) => {
                            let eligible=proof.is_none() && capability.permits(configuration,surface.page().url()) && (slot==native_proof::Slot::Revoked || (native_current && surface.page().content()==Content::Ready && state.borrow().problem.is_none()));
                            if !eligible {let _=reply.send(Err("proof unavailable"));continue;}
                            let prepared=capability.claim(slot).and_then(|_|capability.prepare(temporary.path()));
                            if let Err(error)=prepared {let _=reply.send(Err(error));continue;}
                            send(&mut input,&capability.command(slot,&ticket),done).await?;
                            proof=Some(native_proof::Pending{capability,slot,ticket:ticket.clone(),reply,deadline:tokio::time::Instant::now()+Duration::from_secs(2)});
                            continue;
                        },
                        Command::Focus => {
                            send(&mut input,&json!({"action":"focus","ticket":ticket}),done).await?;
                            continue;
                        }
                        Command::Navigate(_) if !native_current => continue,
                        Command::Navigate(url) => url,
                        Command::Retry => surface.page().url().into(),
                    };
                    if same_origin(&url, &original, borrowed).is_err() { continue; }
                    loading_until = Some(tokio::time::Instant::now() + WAIT);
                    loading_warned = false;
                    if retrying {
                        let _timing = BrowserTiming::new(BrowserStage::Retry);
                        // Explicit intent cancels a silently stalled CONNECT too.
                        // A recent Connected observation is not a reachability proof.
                        retry_until = Some(tokio::time::Instant::now() + WAIT);
                        active = None;
                        if native_current {
                            native_current = false;
                            send(&mut input, &json!({"action":"transport_lost","ticket":ticket}), done).await?;
                        }
                    }
                    let remount = borrowed && active.is_none();
                    if remount {
                        let reconnecting = lease(configuration, done);
                        let result = match retry_until {
                            Some(until) => tokio::time::timeout_at(until, reconnecting).await.unwrap_or(Err("original browser exit unconfirmed")),
                            None => reconnecting.await,
                        };
                        match result {
                            Ok(reconnected) => active = reconnected,
                            Err("closed") => break,
                            Err(_) => {
                                retry_until = None;
                                surface.observe_network(Network::Unavailable);
                                observe(surface.page(), state, Some(Problem::ExitUnconfirmed));
                                continue;
                            }
                        }
                    }
                    if retry_until.is_some_and(|until| tokio::time::Instant::now() >= until) {
                        retry_until = None;
                        active = None;
                        native_current = false;
                        surface.observe_network(Network::Unavailable);
                        observe(surface.page(), state, Some(Problem::ExitUnconfirmed));
                        continue;
                    }
                    let exit = if remount {
                        selected_exit(configuration)?
                    } else {
                        surface.exit().clone()
                    };
                    let rebound = if remount {
                        // A route refresh is a new navigation generation even
                        // when the committed URL is unchanged.  This retires
                        // every renderer event carrying the old ticket and
                        // binds the page to the newly authorized scope.
                        surface.reconnect(exit)
                    } else {
                        surface.navigate(url, exit)
                    };
                    if !rebound {
                        return Err("invalid navigation");
                    }
                    sequence = sequence.checked_add(1).ok_or("navigation capacity")?;
                    ticket = format!("{mount}.{sequence}");
                    native_current = true;
                    if remount { state.send_modify(|s| s.transport = None); }
                    observe(surface.page(), state, None);
                    let command = if remount {
                        json!({"action":"reconnect","mode":"borrowed","url":surface.page().url(),"ticket":ticket,
                            "proxy":active.as_ref().map(|l|l.credentials()),"scope":active.as_ref().map(BrowserLease::scope),
                            "rulesDirectory":temporary.path(),"exitLabel":exit_label})
                    } else {
                        json!({"action":"navigate","ticket":ticket,"url":surface.page().url()})
                    };
                    let mut timing = BrowserTiming::new(BrowserStage::RendererSend);
                    let sending = send(&mut input, &command, done);
                    if let Some(until) = retry_until {
                        tokio::time::timeout_at(until, sending)
                            .await
                            .map_err(|_| "original browser exit unconfirmed")??;
                    } else {
                        sending.await?;
                    }
                    timing.complete();
                }
            }
        }
        Ok(())
    }.await;
    surface.close();
    drop(active);
    drop(input);
    if !matches!(tokio::time::timeout(WAIT, child.wait()).await, Ok(Ok(_))) {
        let _ = child.kill().await;
    }
    #[cfg(feature = "qa")]
    state.send_modify(|s| s.qa_native_process = None);
    outcome
}
