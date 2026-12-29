//! Read-only receipt viewer. No task creation, reconciliation, execution or grants.
mod viewer;
use durable::{Artifact, Run, TaskRef};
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
    time::Duration,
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
    run: String,
}

impl Locator {
    // The phone copies JSON and a run number on separate lines. The native
    // single-line field normalizes pasted newlines to spaces.
    fn parse(input: &str, target: DeviceId) -> Option<Self> {
        if input.len() > 2048 {
            return None;
        }
        let (task, run) = input.trim().rsplit_once(char::is_whitespace)?;
        let task: TaskRef = serde_json::from_str(task).ok()?;
        task.validate().ok()?;
        (task.node == target.to_string() && durable::valid_id(run)).then(|| Self {
            task,
            run: run.into(),
        })
    }
}

#[derive(Clone)]
enum Body {
    Open(Artifact),
    Check(Artifact),
}
impl Body {
    fn version(&self) -> &Artifact {
        match self {
            Self::Open(a) | Self::Check(a) => a,
        }
    }
}

enum Display {
    Opened {
        text: String,
        visible: Option<Duration>,
    },
    Continued(Duration),
}
struct Query {
    locator: Locator,
    body: Option<Body>,
}
struct Readout {
    run: Run,
    display: Option<Result<Display, Failure>>,
}
type Response = Result<Readout, Failure>;
struct Request {
    query: Query,
    response: oneshot::Sender<Response>,
}

struct Channel {
    endpoint: DirectEndpoint,
    client: RoutingClient,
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
    confirmed(&reply)?;
    let info = reply.value.ok_or(Failure::Invalid)?;
    if info["identity"]["node"] != task.node || info["identity"]["generation"] != task.store {
        return Err(Failure::Invalid);
    }
    match info.get("body_check") {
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

    fn check(&self) -> Result<PeerHost, Failure> {
        let host = PeerHost::open(&self.identity).map_err(|_| Failure::Changed)?;
        if host.id() != self.actor
            || host
                .task_admission(self.target)
                .map_err(|_| Failure::Changed)?
                != *self.admission
            || !network(&self.identity, self.policy.as_deref())
                .is_some_and(|n| self.network.same_configuration(&n))
        {
            return Err(Failure::Changed);
        }
        Ok(host.with_network(self.network.clone()))
    }

    async fn read(&self, query: Query, channel: &mut Option<Channel>) -> Response {
        let host = self.check()?;
        if query.locator.task.node != self.target() {
            return Err(Failure::Invalid);
        }
        if let Some(old) = channel.take_if(|c| !c.client.task_channel_open(self.target)) {
            old.close().await;
        }
        if channel.is_none() {
            let endpoint = host
                .bind_address(self.bind)
                .await
                .map_err(|_| Failure::Unavailable)?;
            let client = host
                .routing_connect_address(&endpoint, self.target, self.hint)
                .await
                .map_err(|_| Failure::Unavailable)?;
            *channel = Some(Channel { endpoint, client });
        }
        let client = &channel.as_ref().ok_or(Failure::Unavailable)?.client;
        let locator = query.locator;
        self.check()?;
        let reply = client
            .task(&TaskAction::Run {
                task: locator.task.clone(),
                run: locator.run.clone(),
            })
            .await;
        self.check()?;
        confirmed(&reply)?;
        let run: Run = serde_json::from_value(reply.value.ok_or(Failure::Invalid)?)
            .map_err(|_| Failure::Invalid)?;
        if !run.matches(&locator.task, &locator.run) {
            return Err(Failure::Invalid);
        }
        let display = if let Some(body) = query.body {
            if !run.artifacts.contains(body.version()) {
                return Err(Failure::Invalid);
            }
            let result = self.display(client, body).await;
            self.check()?;
            Some(result)
        } else {
            None
        };
        Ok(Readout { run, display })
    }

    async fn display(&self, client: &RoutingClient, body: Body) -> Result<Display, Failure> {
        let artifact = body.version();
        let reference = artifact.reference.clone();
        let check = || async {
            let reply = client
                .task(&TaskAction::BodyCheck {
                    reference: reference.clone(),
                })
                .await;
            duration(reply, artifact)
        };
        if matches!(body, Body::Check(_)) {
            return Ok(Display::Continued(check().await?));
        }
        // Keep the existing Body wire shape intact. Never send a new
        // operation to an authority without explicit support in Info.
        let current = supports_checks(client.task(&TaskAction::Info).await, &reference.task)?;
        self.check()?;
        let response = client
            .task(&TaskAction::Body {
                reference: reference.clone(),
            })
            .await;
        confirmed(&response)?;
        self.check()?;
        let bytes = response
            .verified_artifact(artifact)
            .ok_or(Failure::Invalid)?;
        let visible = if current { Some(check().await?) } else { None };
        Ok(Display::Opened {
            text: preview_text(&bytes),
            visible,
        })
    }

    async fn serve(self, mut queue: mpsc::Receiver<Request>) {
        let mut channel = None;
        loop {
            let request = if channel.is_some() {
                match timeout(Duration::from_secs(7), queue.recv()).await {
                    Ok(request) => request,
                    Err(_) => {
                        if let Some(route) = channel.take() {
                            Channel::close(route).await;
                        }
                        continue;
                    }
                }
            } else {
                queue.recv().await
            };
            let Some(Request {
                query,
                mut response,
            }) = request
            else {
                break;
            };
            let operation = tokio::select! {
                biased;
                _ = response.closed() => None,
                result = timeout(BUDGET, self.read(query, &mut channel)) =>
                    Some(result.unwrap_or(Err(Failure::Unavailable))),
            };
            let retire = !matches!(
                operation,
                Some(Ok(Readout {
                    display: None | Some(Ok(_)),
                    ..
                }))
            );
            if let Some(result) = operation {
                let _ = response.send(result);
            }
            if retire && let Some(route) = channel.take() {
                route.close().await;
            }
        }
        if let Some(route) = channel {
            route.close().await;
        }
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
