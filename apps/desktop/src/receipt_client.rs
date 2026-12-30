//! Receipt viewer and explicit control of existing authorized terminals. No task creation, reconciliation, execution or grants.
mod channel;
mod discovery;
mod local_state;
mod shell;
#[cfg(test)]
mod test_gate;
#[cfg(test)]
mod test_local_state;
mod trace;
pub use shell::Screen;
mod viewer;
use durable::{Artifact, Run, TaskActivity, TaskContext, TaskRef};
use khor_host::peer::{
    Address, DeviceId, DirectEndpoint, NetworkConfig, PeerHost,
    routing::{
        RoutingClient,
        tasks::{TaskAction, TaskAdmission, TaskReply, durable},
    },
};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};
pub use viewer::Viewer;

const BUDGET: Duration = Duration::from_secs(5);
#[derive(Default)]
pub struct Arguments(BTreeMap<String, String>);

#[derive(Clone)]
pub struct Settings {
    #[cfg(test)]
    test_read_gate: Option<Arc<test_gate::ReadGate>>,
    #[cfg(test)]
    test_local_gate: Option<Arc<test_local_state::SyncGate>>,
    #[cfg(test)]
    test_local_slots: Option<Arc<tokio::sync::Semaphore>>,
    identity: PathBuf,
    policy: Option<PathBuf>,
    network: NetworkConfig,
    actor: DeviceId,
    target: DeviceId,
    bind: Address,
    hint: Address,
    admission: Arc<TaskAdmission>,
}

fn network(identity: &Path, policy: Option<&Path>) -> Option<NetworkConfig> {
    let path = identity.join("network.json");
    let explicit = match policy {
        Some(file) => Some(NetworkConfig::load(file).ok()?),
        None => None,
    };
    match path.symlink_metadata() {
        Ok(_) => {
            let pinned = NetworkConfig::load(&path).ok()?;
            explicit
                .is_none_or(|config| config.same_configuration(&pinned))
                .then_some(pinned)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Some(explicit.unwrap_or_default())
        }
        _ => None,
    }
}

impl Arguments {
    pub fn set(&mut self, flag: &str, value: OsString) -> Result<(), &'static str> {
        let flag = flag
            .strip_prefix("--receipt-")
            .ok_or("无效的任务查看选项")?;
        let value = value.into_string().map_err(|_| "任务选项需要 UTF-8")?;
        if value.is_empty() || self.0.insert(flag.to_owned(), value).is_some() {
            return Err("任务选项重复或为空");
        }
        Ok(())
    }

    /// Pin an existing identity and admission before showing the window.
    /// Passing a task reference never supplies an address or permission.
    pub fn finish(self) -> Result<Option<Settings>, &'static str> {
        let Self(mut args) = self;
        if args.is_empty() {
            return Ok(None);
        }
        let identity = PathBuf::from(args.remove("identity").ok_or("请选择本机身份")?);
        let node = args.remove("node").ok_or("请选择执行设备")?;
        let target: DeviceId = node.parse().map_err(|_| "无效的执行设备")?;
        let bind = args
            .remove("bind")
            .ok_or("缺少本机连接地址")?
            .parse()
            .map_err(|_| "无效的本机连接地址")?;
        let hint = args
            .remove("hint")
            .ok_or("缺少目标连接地址")?
            .parse()
            .map_err(|_| "无效的目标连接地址")?;
        let policy = args.remove("network").map(PathBuf::from);
        if !args.is_empty() || node != target.to_string() {
            return Err("无效的任务查看选项");
        }
        let network = network(&identity, policy.as_deref()).ok_or("请核对本机网络策略")?;
        let host = PeerHost::open(&identity).map_err(|_| "无法打开本机身份")?;
        let admission = Arc::new(
            host.task_admission(target)
                .map_err(|_| "请先配对执行设备")?,
        );
        Ok(Some(Settings {
            #[cfg(test)]
            test_read_gate: None,
            #[cfg(test)]
            test_local_gate: None,
            #[cfg(test)]
            test_local_slots: None,
            identity,
            policy,
            network,
            target,
            bind,
            hint,
            admission,
            actor: host.id(),
        }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    Unavailable,
    Denied,
    Changed,
    Invalid,
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Locator {
    task: TaskRef,
    run: Option<String>,
}

impl Locator {
    // The phone copies JSON and a run number on separate lines. The native
    // single-line field normalizes pasted newlines to spaces.
    fn parse(input: &str, target: DeviceId) -> Option<Self> {
        if input.len() > 2048 {
            return None;
        }
        if let Ok(task) = serde_json::from_str::<TaskRef>(input.trim()) {
            task.validate().ok()?;
            return (task.node == target.to_string()).then_some(Self { task, run: None });
        }
        let (task, run) = input.trim().rsplit_once(char::is_whitespace)?;
        let task: TaskRef = serde_json::from_str(task).ok()?;
        task.validate().ok()?;
        (task.node == target.to_string() && durable::valid_id(run)).then(|| Self {
            task,
            run: Some(run.into()),
        })
    }
}

#[derive(Clone)]
enum Body {
    Open(Artifact),
    Check(Artifact),
}
enum Display {
    Opened {
        text: String,
        visible_until: Option<Instant>,
    },
    Continued(Instant),
}
struct Query {
    locator: Locator,
    body: Option<Body>,
    activity: bool,
}
#[derive(PartialEq, Eq)]
enum Status {
    Run(Run),
    Task(Box<OpenTask>),
}
impl Status {
    fn run(&self) -> Option<&Run> {
        if let Self::Run(run) = self {
            Some(run)
        } else {
            None
        }
    }
}
#[derive(PartialEq, Eq)]
pub struct OpenTask {
    pub context: TaskContext,
    pub supported: bool,
}

struct Readout {
    status: Status,
    progress_until: Instant,
    activity: Option<(TaskActivity, Instant)>,
    display: Option<Result<Display, Failure>>,
}
type Response = Result<Readout, Failure>;
struct Request {
    query: Query,
    deadline: Instant,
    response: oneshot::Sender<Response>,
}

struct Channel {
    endpoint: DirectEndpoint,
    client: RoutingClient,
    // Capability negotiation only. Every display requires fresh authorization.
    activity: Option<(String, bool)>,
    context: Option<(String, bool)>,
}
impl Channel {
    async fn close(self) {
        self.client.close();
        let _ = timeout(Duration::from_secs(1), self.endpoint.close()).await;
    }
}

fn confirmed(reply: &TaskReply) -> Result<(), Failure> {
    match reply.state.as_str() {
        "confirmed"
            if reply.request.is_none() && reply.error.is_none() && reply.value.is_some() =>
        {
            Ok(())
        }
        "denied" => Err(Failure::Denied),
        "unknown" => Err(Failure::Unavailable),
        "rejected" if reply.error == Some(durable::Error::Busy) => Err(Failure::Unavailable),
        _ => Err(Failure::Invalid),
    }
}

fn supports_checks(reply: TaskReply, task: &TaskRef) -> Result<bool, Failure> {
    supports(reply, task, "body_check")
}

fn supports(reply: TaskReply, task: &TaskRef, feature: &str) -> Result<bool, Failure> {
    confirmed(&reply)?;
    let info = reply.value.ok_or(Failure::Invalid)?;
    if info["identity"]["node"] != task.node || info["identity"]["generation"] != task.store {
        return Err(Failure::Invalid);
    }
    match info.get(feature) {
        None => Ok(false),
        Some(version) if version.as_u64() == Some(1) => Ok(true),
        _ => Err(Failure::Invalid),
    }
}

fn duration(reply: TaskReply, artifact: &Artifact) -> Result<Duration, Failure> {
    confirmed(&reply)?;
    let value = reply.value.ok_or(Failure::Invalid)?;
    let reference: durable::ArtifactRef =
        serde_json::from_value(value["reference"].clone()).map_err(|_| Failure::Invalid)?;
    if reference != artifact.reference || !value.as_object().is_some_and(|fields| fields.len() == 2)
    {
        return Err(Failure::Invalid);
    }
    match value["display_ms"].as_u64() {
        Some(ms @ 1..=5000) => Ok(Duration::from_millis(ms)),
        _ => Err(Failure::Invalid),
    }
}

impl Settings {
    pub fn target(&self) -> String {
        self.target.to_string()
    }

    #[cfg(test)]
    fn check(&self) -> Result<PeerHost, Failure> {
        let mut evidence = trace::Span::start("local-state");
        let result = self.check_current();
        evidence.finish(&result);
        result
    }

    #[cfg(test)]
    fn check_current(&self) -> Result<PeerHost, Failure> {
        self.check_current_control(|| Ok(()))
    }

    fn check_current_control(
        &self,
        current: impl Fn() -> Result<(), Failure>,
    ) -> Result<PeerHost, Failure> {
        current()?;
        #[cfg(test)]
        if let Some(gate) = &self.test_local_gate {
            gate.block();
        }
        current()?;
        let host = PeerHost::open(&self.identity).map_err(|_| Failure::Changed)?;
        current()?;
        if host.id() != self.actor {
            return Err(Failure::Changed);
        }
        let admission = host
            .task_admission(self.target)
            .map_err(|_| Failure::Changed)?;
        current()?;
        if admission != *self.admission {
            return Err(Failure::Changed);
        }
        let configured = network(&self.identity, self.policy.as_deref());
        current()?;
        if !configured.is_some_and(|network| self.network.same_configuration(&network)) {
            return Err(Failure::Changed);
        }
        Ok(host.with_network(self.network.clone()))
    }
}

// Display plain text only. Never pass a response body to a web view,
// Markdown renderer, terminal, clipboard or document cache.
fn preview_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok("") => "空正文".into(),
        Ok(text)
            if text
                .chars()
                .all(|c| matches!(c, '\r' | '\n' | '\t') || !c.is_control()) =>
        {
            text.chars()
                .filter(|c| !matches!(c,'\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
                .collect()
        }
        _ => "已核验二进制内容，不显示正文".into(),
    }
}

// A missing capability always uses the pre-existing strict Progress shape.
// A malformed or refused Context is never retried as a weaker request.
fn context_action(task: &TaskRef, supported: bool) -> TaskAction {
    let task = task.clone();
    if supported {
        TaskAction::Context { task }
    } else {
        TaskAction::Inspect { task }
    }
}
fn read_context(reply: TaskReply, task: &TaskRef, supported: bool) -> Result<OpenTask, Failure> {
    confirmed(&reply)?;
    let value = reply.value.ok_or(Failure::Invalid)?;
    let context: TaskContext = if supported {
        serde_json::from_value(value).map_err(|_| Failure::Invalid)?
    } else {
        TaskContext {
            progress: serde_json::from_value(value).map_err(|_| Failure::Invalid)?,
            plan: None,
            sessions: vec![],
        }
    };
    if !context.matches(task) {
        return Err(Failure::Invalid);
    }
    Ok(OpenTask { context, supported })
}
