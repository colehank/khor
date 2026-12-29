//! Explicit, device-pinned Task operations for native clients.
//! Only the routing Host decides whether a binding or file grant is visible.
mod creator;
mod detached;
use super::{Open, session::Refused};
use khor_host::peer::{
    Address, DeviceId, DirectEndpoint, NetworkConfig, PeerHost, Result,
    routing::{
        RoutingClient,
        tasks::{TaskAction, TaskAdmission, TaskReply},
    },
    terminal::AuthorityLost,
};
use khor_workbench::durable::{
    Definition, Error, Execution, Progress, RunPhase, SessionBinding, TaskPhase, TaskRef, valid_id,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Intent {
    Info,
    Creator {
        command: Box<creator::Command>,
    },
    Detached {
        command: Box<detached::Command>,
    },
    Submit {
        store: String,
        request: String,
        goal: String,
    },
    Lookup {
        store: String,
        request: String,
    },
    Inspect {
        task: TaskRef,
    },
    Bind {
        task: TaskRef,
        revision: u64,
    },
}

#[derive(Serialize)]
pub(crate) struct Status {
    store: String,
    task: Option<TaskRef>,
    revision: Option<u64>,
    binding: Option<SessionBinding>,
    terminal_denied: bool,
    phase: Option<TaskPhase>,
    latest_run: Option<RunPhase>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detached: Option<detached::Page>,
    #[serde(skip_serializing_if = "Option::is_none")]
    creator: Option<creator::Page>,
}

impl Status {
    pub(crate) fn can_park(&self) -> bool {
        !self.terminal_denied
    }

    fn from_progress(
        progress: Progress,
        binding: Option<SessionBinding>,
        terminal_denied: bool,
    ) -> Self {
        Self {
            store: progress.task.store.clone(),
            task: Some(progress.task),
            revision: Some(progress.revision),
            phase: Some(progress.phase),
            latest_run: progress
                .latest_run
                .filter(|run| run.task_revision == progress.revision)
                .map(|run| run.phase),
            binding,
            terminal_denied,
            detached: None,
            creator: None,
        }
    }
}

/// Check task visibility independently, including after an unavailable
/// binding. Never use a saved revision or a session grant as evidence.
async fn recheck(client: &RoutingClient, expected: &SessionBinding) -> Result<Progress> {
    let reply = client
        .task(&TaskAction::Inspect {
            task: expected.task.clone(),
        })
        .await;
    let progress: Progress = serde_json::from_value(confirmed(reply, false)?)?;
    if progress.task != expected.task || progress.revision != expected.revision {
        return Err(StaleTask.into());
    }
    Ok(progress)
}

#[derive(Debug)]
pub(crate) struct StaleTask;
impl std::fmt::Display for StaleTask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("task binding no longer current")
    }
}
impl std::error::Error for StaleTask {}

fn confirmed(reply: TaskReply, active: bool) -> Result<Value> {
    match reply.state.as_str() {
        "confirmed" => Ok(reply.value.unwrap_or(Value::Null)),
        "denied" if active => Err(AuthorityLost.into()),
        "denied" => Err(Refused.into()),
        "rejected" if matches!(reply.error, Some(Error::Conflict | Error::WrongStore)) => {
            Err(StaleTask.into())
        }
        "rejected" if reply.error != Some(Error::Busy) => Err(Refused.into()),
        _ => Err("task outcome unavailable".into()),
    }
}

fn check_ref(task: &TaskRef, selected: &Open) -> Result<()> {
    task.validate()?;
    if task.node != selected.node {
        return Err(Refused.into());
    }
    Ok(())
}

fn bind(selected: &Open, task: TaskRef, revision: u64) -> Result<SessionBinding> {
    check_ref(&task, selected)?;
    if revision == 0 {
        return Err(StaleTask.into());
    }
    Ok(SessionBinding {
        task,
        revision,
        node: selected.node.clone(),
        session: selected.session.clone(),
        generation: selected.generation.clone(),
    })
}

async fn current(
    client: &RoutingClient,
    task: &TaskRef,
    write: bool,
    active: bool,
) -> Result<Option<SessionBinding>> {
    let reply = client
        .task(&TaskAction::Session {
            task: task.clone(),
            write,
        })
        .await;
    Ok(serde_json::from_value(confirmed(reply, active)?)?)
}

pub(crate) async fn verify(
    client: &RoutingClient,
    binding: &SessionBinding,
    write: bool,
    active: bool,
) -> Result<()> {
    match current(client, &binding.task, write, active).await? {
        Some(now) if &now == binding => Ok(()),
        _ => Err(StaleTask.into()),
    }
}

pub(crate) async fn guard(
    host: &PeerHost,
    endpoint: &DirectEndpoint,
    target: DeviceId,
    hint: Address,
    binding: Option<&SessionBinding>,
    write: bool,
    active: bool,
) -> Result<Option<RoutingClient>> {
    let Some(binding) = binding else {
        return Ok(None);
    };
    let client = host.routing_connect_address(endpoint, target, hint).await?;
    verify(&client, binding, write, active).await?;
    Ok(Some(client))
}

pub(crate) fn validate_selection(selection: &Open) -> Result<()> {
    if let Some(expected) = &selection.task
        && &bind(selection, expected.task.clone(), expected.revision)? != expected
    {
        return Err(StaleTask.into());
    }
    Ok(())
}

/// Only the transport survives between operations. Task metadata, bindings,
/// file grants and authorization checks are never retained here.
pub(crate) struct Route {
    pub(crate) host: PeerHost,
    pub(crate) endpoint: DirectEndpoint,
    pub(crate) client: RoutingClient,
    store: PathBuf,
    selected: Open,
    target: DeviceId,
    pub(crate) admission: TaskAdmission,
    network: NetworkConfig,
}

impl Route {
    pub(crate) fn matches(&self, store: &Path, network: &NetworkConfig, selected: &Open) -> bool {
        let mut target = selected.clone();
        target.task = None;
        self.store == store
            && self.network.same_configuration(network)
            && self.selected == target
            && self.check().is_ok()
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.host.task_admission(self.target)? != self.admission
            || !self.client.task_channel_open(self.target)
        {
            return Err("task channel retired".into());
        }
        Ok(())
    }

    pub(crate) async fn dial(
        store: &Path,
        network: NetworkConfig,
        selected: &Open,
    ) -> Result<Self> {
        let host = PeerHost::open(store)?.with_network(network.clone());
        if selected.actor != host.id().to_string() || selected.task.is_some() {
            return Err(Refused.into());
        }
        let target = selected.node.parse::<DeviceId>()?;
        if target.to_string() != selected.node {
            return Err(Refused.into());
        }
        let admission = host.task_admission(target)?;
        let hint = selected.hint.parse()?;
        let endpoint = host.bind_address(selected.bind.parse()?).await?;
        let client = match host.routing_connect_address(&endpoint, target, hint).await {
            Ok(client) => client,
            Err(e) => {
                endpoint.close().await;
                return Err(e);
            }
        };
        Ok(Self {
            host,
            endpoint,
            client,
            store: store.into(),
            selected: selected.clone(),
            target,
            admission,
            network,
        })
    }

    pub(crate) async fn execute(&self, action: Intent, epoch: Option<u64>) -> Result<Status> {
        self.check()?;
        let status = run_connected(self, action, epoch).await?;
        if self.host.task_admission(self.target)? != self.admission {
            return Err(Refused.into());
        }
        Ok(status)
    }

    pub(crate) async fn close(self) {
        self.client.close();
        self.endpoint.close().await;
    }
}

async fn run_connected(route: &Route, action: Intent, epoch: Option<u64>) -> Result<Status> {
    let (client, selected) = (&route.client, &route.selected);
    let (store, expected, operation) = match action {
        Intent::Detached { command } => return route.detached(*command, epoch).await,
        Intent::Creator { command } => return route.creator(*command, epoch).await,
        Intent::Info => {
            let info = confirmed(client.task(&TaskAction::Info).await, false)?;
            let identity = &info["identity"];
            let store = identity["generation"]
                .as_str()
                .filter(|s| valid_id(s))
                .ok_or(Refused)?;
            if identity["node"] != selected.node {
                return Err(Refused.into());
            }
            return Ok(Status {
                store: store.into(),
                task: None,
                revision: None,
                binding: None,
                terminal_denied: false,
                phase: None,
                latest_run: None,
                detached: None,
                creator: None,
            });
        }
        Intent::Submit {
            store,
            request,
            goal,
        } => {
            if goal.trim().is_empty()
                || goal.len() > 4096
                || !valid_id(&store)
                || !valid_id(&request)
            {
                return Err(Refused.into());
            }
            let definition = Definition {
                goal,
                execution: Some(Execution {
                    node: selected.node.clone(),
                    capability: "terminal".into(),
                }),
                ..Default::default()
            };
            (
                store.clone(),
                None,
                TaskAction::Submit {
                    store,
                    request,
                    definition,
                },
            )
        }
        Intent::Lookup { store, request } => {
            if !valid_id(&store) || !valid_id(&request) {
                return Err(Refused.into());
            }
            (store, None, TaskAction::Lookup { request })
        }
        Intent::Inspect { task } => {
            check_ref(&task, selected)?;
            (
                task.store.clone(),
                Some(task.clone()),
                TaskAction::Inspect { task },
            )
        }
        Intent::Bind { task, revision } => {
            if !selected.write {
                return Err(Refused.into());
            }
            let binding = bind(selected, task.clone(), revision)?;
            let reply = client
                .task(&TaskAction::BindSession {
                    binding: binding.clone(),
                })
                .await;
            let returned: SessionBinding = serde_json::from_value(confirmed(reply, false)?)?;
            if returned != binding {
                return Err(StaleTask.into());
            }
            let progress = recheck(client, &binding).await?;
            verify(client, &binding, true, false).await?;
            return Ok(Status::from_progress(progress, Some(binding), false));
        }
    };
    let value = confirmed(client.task(&operation).await, false)?;
    let progress: Progress =
        serde_json::from_value(if matches!(operation, TaskAction::Submit { .. }) {
            value
                .get("progress")
                .cloned()
                .ok_or("missing task progress")?
        } else {
            value
        })?;
    check_ref(&progress.task, selected)?;
    if progress.task.store != store || expected.as_ref().is_some_and(|t| t != &progress.task) {
        return Err(StaleTask.into());
    }
    let expected = bind(selected, progress.task.clone(), progress.revision)?;
    let reply = client
        .task(&TaskAction::Session {
            task: progress.task.clone(),
            write: selected.write,
        })
        .await;
    if reply.state == "denied" {
        // The caller may retain Task progress but lose the independently
        // granted Shell. A second live Inspect must still authorize this
        // exact Task revision. No binding or grant details leave this path.
        return Ok(Status::from_progress(
            recheck(client, &expected).await?,
            None,
            true,
        ));
    }
    let binding: Option<SessionBinding> = serde_json::from_value(confirmed(reply, false)?)?;
    if binding.as_ref().is_some_and(|b| b != &expected) {
        return Err(StaleTask.into());
    }
    Ok(Status::from_progress(progress, binding, false))
}
