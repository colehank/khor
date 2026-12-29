//! Narrow explicit preparation of one original mobile-created Run artifact.
//! No grants, arbitrary coordination, approval, dispatch, body or Session writes.
use super::*;
use khor_host::peer::routing::tasks::CoordinationAction;
use khor_workbench::durable::{
    Artifact, ArtifactRef, DelegatedTarget, Manifest, ManifestStatus, ManifestSubmission,
    PrepareManifest, Run, valid_digest,
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Original {
    task: TaskRef,
    origin: String,
    run: String,
    attempt: detached::Attempt,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    original: Original,
    artifact: ArtifactRef,
    input_version: String,
    target: DelegatedTarget,
    request: String,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Command {
    Choices {
        original: Original,
        offset: usize,
    },
    Prepare {
        selection: Box<Selection>,
        confirmed: bool,
    },
    Lookup {
        selection: Box<Selection>,
    },
}
#[derive(Serialize, Default)]
pub(super) struct Page {
    run: String,
    artifacts: Vec<Artifact>,
    next: Option<usize>,
    manifest: Option<ManifestStatus>,
    applied: Option<bool>,
}
impl Original {
    fn validate(&self, selected: &Open) -> Result<()> {
        check_ref(&self.task, selected)?;
        self.attempt.validate()?;
        if !valid_id(&self.origin) || !valid_id(&self.run) {
            return Err(Refused.into());
        }
        Ok(())
    }
    fn matches(&self, progress: &Progress, run: &Run) -> Result<()> {
        self.attempt.original_run(&self.task, run)?;
        let (revision, _, operation) = self.attempt.pins();
        if progress.task != self.task
            || progress.revision != revision
            || !run.matches(&self.task, &self.run)
            || run.phase != RunPhase::Completed
            || run.operation != operation.to_string()
            || run.task_revision != revision
            || progress.input_version.as_ref() != Some(&run.input_version)
            || progress.latest_run.as_ref() != Some(run)
        {
            return Err(StaleTask.into());
        }
        Ok(())
    }
}
impl Selection {
    fn validate(&self, selected: &Open) -> Result<()> {
        self.original.validate(selected)?;
        self.target.validate().map_err(|_| Refused)?;
        self.target.node.parse::<DeviceId>().map_err(|_| Refused)?;
        if self.artifact.task != self.original.task
            || !valid_id(&self.artifact.artifact)
            || !valid_digest(&self.artifact.version)
            || !valid_digest(&self.input_version)
            || !valid_id(&self.request)
        {
            return Err(Refused.into());
        }
        Ok(())
    }
    fn artifact<'a>(&self, run: &'a Run) -> Result<&'a Artifact> {
        if self.input_version != run.input_version {
            return Err(StaleTask.into());
        }
        run.artifacts
            .iter()
            .find(|item| item.reference == self.artifact)
            .ok_or_else(|| Refused.into())
    }
    fn manifest(&self, manifest: &Manifest, actor: &str, artifact: &Artifact) -> Result<()> {
        manifest.validate()?;
        let binding = &manifest.binding;
        if binding.task != self.original.task
            || binding.revision != self.original.attempt.pins().0
            || binding.artifact != self.artifact
            || binding.input_version != self.input_version
            || binding.target != self.target
            || binding.initiator.device != actor
            || binding.byte_len != artifact.byte_len
        {
            return Err(StaleTask.into());
        }
        Ok(())
    }
}
impl Route {
    async fn creator_original(
        &self,
        original: &Original,
        epoch: Option<u64>,
    ) -> Result<(Progress, Run)> {
        self.fence(epoch)?;
        original.validate(&self.selected)?;
        // The original Submit lookup is creator-scoped. Reader/owner rights
        // never become creator authority merely by knowing a TaskRef.
        let progress: Option<Progress> = serde_json::from_value(confirmed(
            self.client
                .task(&TaskAction::Lookup {
                    request: original.origin.clone(),
                })
                .await,
            false,
        )?)?;
        let progress = progress.ok_or(Refused)?;
        let run: Option<Run> = serde_json::from_value(confirmed(
            self.client
                .task(&TaskAction::RunLookup {
                    task: original.task.clone(),
                    request: original.attempt.pins().1.into(),
                })
                .await,
            false,
        )?)?;
        let run = run.ok_or(Refused)?;
        original.matches(&progress, &run)?;
        self.fence(epoch)?;
        Ok((progress, run))
    }
    pub(super) async fn creator(&self, command: Command, epoch: Option<u64>) -> Result<Status> {
        self.fence(epoch)?;
        let (original, selection) = match &command {
            Command::Choices { original, .. } => (original, None),
            Command::Prepare {
                selection,
                confirmed: true,
            }
            | Command::Lookup { selection } => (&selection.original, Some(selection.as_ref())),
            Command::Prepare {
                confirmed: false, ..
            } => return Err(Refused.into()),
        };
        let (progress, run) = self.creator_original(original, epoch).await?;
        let mut page = Page {
            run: run.id.clone(),
            ..Default::default()
        };
        if let Some(selection) = selection {
            selection.validate(&self.selected)?;
            let artifact = selection.artifact(&run)?;
            let action = match &command {
                Command::Prepare { .. } => {
                    let proof = confirmed(
                        self.client
                            .task(&TaskAction::BodyCheck {
                                reference: selection.artifact.clone(),
                            })
                            .await,
                        false,
                    )?;
                    if proof["reference"] != serde_json::to_value(&selection.artifact)?
                        || !proof["display_ms"]
                            .as_u64()
                            .is_some_and(|ms| ms > 0 && ms <= 5000)
                    {
                        return Err(Refused.into());
                    }
                    CoordinationAction::Prepare {
                        request: Box::new(PrepareManifest {
                            task: original.task.clone(),
                            revision: original.attempt.pins().0,
                            artifact: selection.artifact.clone(),
                            target: selection.target.clone(),
                            request: selection.request.clone(),
                        }),
                    }
                }
                Command::Lookup { .. } => CoordinationAction::ManifestLookup {
                    request: selection.request.clone(),
                },
                _ => return Err(Refused.into()),
            };
            self.fence(epoch)?;
            let value = confirmed(
                self.client.task(&TaskAction::Coordination { action }).await,
                false,
            )?;
            page.manifest = if matches!(command, Command::Prepare { .. }) {
                let accepted: ManifestSubmission = serde_json::from_value(value)?;
                selection.manifest(&accepted.manifest, &self.selected.actor, artifact)?;
                page.applied = Some(accepted.applied);
                let current: Option<ManifestStatus> = serde_json::from_value(confirmed(
                    self.client
                        .task(&TaskAction::Coordination {
                            action: CoordinationAction::ManifestLookup {
                                request: selection.request.clone(),
                            },
                        })
                        .await,
                    false,
                )?)?;
                let current = current.ok_or(Refused)?;
                if current.manifest != accepted.manifest || !current.applicable {
                    return Err(StaleTask.into());
                }
                Some(current)
            } else {
                let status: Option<ManifestStatus> = serde_json::from_value(value)?;
                if let Some(status) = &status {
                    selection.manifest(&status.manifest, &self.selected.actor, artifact)?;
                }
                status
            };
        } else if let Command::Choices { offset, .. } = command {
            if offset > run.artifacts.len() {
                return Err(Refused.into());
            }
            // One bounded metadata row; no body bytes or arbitrary labels.
            page.artifacts = run.artifacts.iter().skip(offset).take(1).cloned().collect();
            page.next = (offset + page.artifacts.len() < run.artifacts.len())
                .then_some(offset + page.artifacts.len());
        }
        self.fence(epoch)?;
        let mut status = Status::from_progress(progress, None, false);
        status.creator = Some(page);
        Ok(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn original() -> Original {
        serde_json::from_value(json!({"task":{"node":"node","store":"store","task":"task"},"origin":"original-submit","run":"original-run",
            "attempt":{"revision":2,"request":"original-start","operation":42}})).unwrap()
    }
    fn run(original: &Original) -> Run {
        Run {
            id: original.run.clone(),
            task_revision: 2,
            input_version: "b".repeat(64),
            executor: "node".into(),
            operation: "42".into(),
            phase: RunPhase::Completed,
            artifacts: vec![Artifact {
                reference: ArtifactRef {
                    task: original.task.clone(),
                    artifact: "artifact".into(),
                    version: "a".repeat(64),
                },
                run: original.run.clone(),
                task_revision: 2,
                input_version: "b".repeat(64),
                byte_len: 3,
                kind: khor_workbench::durable::ArtifactKind::HttpResponse,
            }],
        }
    }
    #[test]
    fn creator_original_pins_completed_run_revision_operation_and_artifacts() {
        let original = original();
        let run = run(&original);
        let progress = Progress {
            task: original.task.clone(),
            revision: 2,
            input_version: Some(run.input_version.clone()),
            phase: TaskPhase::ResultsAvailable,
            latest_run: Some(run.clone()),
        };
        assert!(original.matches(&progress, &run).is_ok());
        let mut stale = progress.clone();
        stale.revision = 3;
        assert!(original.matches(&stale, &run).is_err());
        for change in 0..4 {
            let mut changed = run.clone();
            match change {
                0 => changed.id = "new-run".into(),
                1 => changed.phase = RunPhase::Working,
                2 => changed.operation = "43".into(),
                _ => changed.artifacts[0].input_version = "c".repeat(64),
            }
            assert!(original.matches(&progress, &changed).is_err());
        }
    }
    #[test]
    fn creator_schema_does_not_accept_admin_approval_or_implicit_confirmation() {
        let original = serde_json::to_value(original()).unwrap();
        assert!(
            serde_json::from_value::<Command>(
                json!({"kind":"choices","original":original,"offset":0})
            )
            .is_ok()
        );
        for kind in [
            "grant",
            "approve",
            "resolve_review",
            "dispatch",
            "initialize",
            "coordination",
        ] {
            assert!(
                serde_json::from_value::<Command>(json!({"kind":kind,"original":original}))
                    .is_err()
            );
        }
        assert!(
            serde_json::from_value::<Command>(json!({"kind":"prepare","selection":{}})).is_err()
        );
        assert!(
            serde_json::from_value::<Command>(
                json!({"kind":"choices","original":original,"offset":0,"authority":"forged"})
            )
            .is_err()
        );
    }
}
