//! One explicit transition from the phone's original bound terminal draft
//! to a fixed GET revision. No recorded binding authorizes the new Run.
use super::*;
use khor_host::peer::routing::{Fetch, RouteInfo, tasks::HttpInput};
use khor_workbench::durable::{Input, Run};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Command {
    Choices {
        draft: Draft,
        offset: usize,
    },
    Start {
        draft: Draft,
        attempt: Attempt,
        goal: String,
        route: Box<RouteInfo>,
        path: String,
    },
    Receipt {
        task: TaskRef,
        attempt: Attempt,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Draft {
    task: TaskRef,
    revision: u64,
    origin: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Attempt {
    revision: u64,
    request: String,
    operation: u64,
}

#[derive(Serialize, Default)]
pub(super) struct Page {
    choices: Vec<RouteInfo>,
    next: Option<usize>,
    receipt: Option<Receipt>,
}

#[derive(Serialize)]
struct Receipt {
    id: String,
    revision: u64,
    operation: String,
    phase: RunPhase,
    artifacts: usize,
}

impl Attempt {
    pub(super) fn validate(&self) -> Result<()> {
        if self.revision != 2
            || self.operation == 0
            || !valid_id(&self.request)
            || !valid_id(&self.edit_id())
        {
            return Err(Refused.into());
        }
        Ok(())
    }

    pub(super) fn pins(&self) -> (u64, &str, u64) {
        (self.revision, &self.request, self.operation)
    }
    pub(super) fn original_run(&self, task: &TaskRef, run: &Run) -> Result<()> {
        self.receipt(task, run.clone()).map(|_| ())
    }

    fn edit_id(&self) -> String {
        format!("{}-edit", self.request)
    }

    fn receipt(&self, task: &TaskRef, run: Run) -> Result<Receipt> {
        if !valid_id(&run.id)
            || run.task_revision != self.revision
            || run.operation != self.operation.to_string()
            || run.executor != task.node
            || run.artifacts.iter().any(|item| {
                item.reference.task != *task
                    || item.run != run.id
                    || item.task_revision != self.revision
                    || item.input_version != run.input_version
            })
        {
            return Err(StaleTask.into());
        }
        Ok(Receipt {
            id: run.id,
            revision: run.task_revision,
            operation: run.operation,
            phase: run.phase,
            artifacts: run.artifacts.len(),
        })
    }
}

fn definition(goal: String, fetch: Fetch, node: &str) -> Result<Definition> {
    fetch.validate().map_err(|_| Refused)?;
    if goal.trim().is_empty() || goal.len() > 512 || fetch.route.node != node {
        return Err(Refused.into());
    }
    let input = HttpInput {
        route: fetch.route,
        path: fetch.path,
    };
    let definition = Definition {
        goal,
        criteria: vec!["Retain the HTTP response and status report".into()],
        input: Some(Input {
            bytes: serde_json::to_vec(&input)?,
            source: None,
        }),
        execution: Some(Execution {
            node: node.to_owned(),
            capability: "http-get".into(),
        }),
    };
    definition.validate()?;
    Ok(definition)
}

impl Route {
    pub(super) fn fence(&self, epoch: Option<u64>) -> Result<()> {
        if epoch.is_none_or(|e| e == 0 || e != crate::ffi::khor_transport_task_epoch()) {
            return Err(StaleTask.into());
        }
        self.check()
    }

    async fn draft(&self, draft: &Draft) -> Result<Status> {
        if !self.selected.write || draft.revision != 1 || !valid_id(&draft.origin) {
            return Err(Refused.into());
        }
        let binding = bind(&self.selected, draft.task.clone(), draft.revision)?;
        // A shared progress reader (even one with a separate shell grant)
        // cannot lookup the creation request under the creator's admission.
        let reply = self
            .client
            .task(&TaskAction::Lookup {
                request: draft.origin.clone(),
            })
            .await;
        let progress =
            serde_json::from_value::<Option<Progress>>(confirmed(reply, false)?)?.ok_or(Refused)?;
        if progress.task != draft.task
            || progress.revision != draft.revision
            || progress.phase != TaskPhase::Draft
            || progress.latest_run.is_some()
        {
            return Err(StaleTask.into());
        }
        verify(&self.client, &binding, true, false).await?;
        Ok(Status::from_progress(progress, Some(binding), false))
    }

    pub(super) async fn detached(&self, command: Command, epoch: Option<u64>) -> Result<Status> {
        self.fence(epoch)?;
        let (task, attempt, run) = match command {
            Command::Choices { draft, offset } => {
                let mut status = self.draft(&draft).await?;
                let routes = self.client.routes().await?;
                // Four bounded entries fit the 4096-byte ABI page. The
                // follow-up operation rechecks the entire pinned route.
                let end = (offset.saturating_add(4)).min(routes.len());
                let choices = routes.get(offset..end).ok_or(StaleTask)?.to_vec();
                self.fence(epoch)?;
                status.detached = Some(Page {
                    choices,
                    next: (end < routes.len()).then_some(end),
                    receipt: None,
                });
                return Ok(status);
            }
            Command::Start {
                draft,
                attempt,
                goal,
                route,
                path,
            } => {
                attempt.validate()?;
                if draft.origin == attempt.request || draft.origin == attempt.edit_id() {
                    return Err(Refused.into());
                }
                let fetch = Fetch {
                    route: *route,
                    path,
                    request: attempt.operation,
                };
                if !self.client.routes().await?.contains(&fetch.route) {
                    return Err(Refused.into());
                }
                let definition = definition(goal, fetch, &self.selected.node)?;
                let version = definition.input_version()?.ok_or(Refused)?;
                self.draft(&draft).await?;
                self.fence(epoch)?;
                let edit = TaskAction::Revise {
                    task: draft.task.clone(),
                    revision: draft.revision,
                    request: attempt.edit_id(),
                    definition,
                };
                let result = confirmed(self.client.task(&edit).await, false)?;
                let progress: Progress = serde_json::from_value(result["progress"].clone())?;
                // A lookup/repeated edit must never create a new Start.
                if result["applied"] != true
                    || progress.task != draft.task
                    || progress.revision != attempt.revision
                    || progress.phase != TaskPhase::Ready
                    || progress.input_version.as_ref() != Some(&version)
                    || progress.latest_run.is_some()
                {
                    return Err(StaleTask.into());
                }
                // The old shell has no authority on the new revision.
                // The Host revalidates the entire route, actor and exit.
                self.fence(epoch)?;
                let start = TaskAction::Start {
                    task: draft.task.clone(),
                    revision: attempt.revision,
                    request: attempt.request.clone(),
                    operation: attempt.operation,
                };
                let result = confirmed(self.client.task(&start).await, false)?;
                let task: TaskRef = serde_json::from_value(result["task"].clone())?;
                let run: Run = serde_json::from_value(result["run"].clone())?;
                if task != draft.task || run.input_version != version {
                    return Err(StaleTask.into());
                }
                (task, attempt, Some(run))
            }
            Command::Receipt { task, attempt } => {
                check_ref(&task, &self.selected)?;
                attempt.validate()?;
                let action = TaskAction::RunLookup {
                    task: task.clone(),
                    request: attempt.request.clone(),
                };
                let result = confirmed(self.client.task(&action).await, false)?;
                (
                    task,
                    attempt,
                    serde_json::from_value::<Option<Run>>(result)?,
                )
            }
        };
        let reply = self
            .client
            .task(&TaskAction::Inspect { task: task.clone() })
            .await;
        let progress: Progress = serde_json::from_value(confirmed(reply, false)?)?;
        if progress.task != task {
            return Err(StaleTask.into());
        }
        // Never substitute an unrelated 'latest' run for a missing receipt.
        // A newer sample of the same run can supersede the acceptance phase.
        let receipt = run
            .map(|original| {
                let checked = attempt.receipt(&task, original)?;
                if let Some(newer) = &progress.latest_run
                    && newer.id == checked.id
                {
                    return attempt.receipt(&task, newer.clone());
                }
                Ok(checked)
            })
            .transpose()?;
        self.fence(epoch)?;
        let mut status = Status::from_progress(progress, None, false);
        status.detached = Some(Page {
            receipt,
            ..Default::default()
        });
        Ok(status)
    }
}
