//! Persistent domain identities. Neither a Task ID nor a source declaration grants access.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
mod activity;
pub use activity::*;
mod context;
pub use context::*;
mod coordination;
pub use coordination::*;
mod delegation;
pub use delegation::*;

pub const MAX_INPUT: usize = 16 * 1024;
pub const MAX_BODY: usize = 32 * 1024;
pub const MAX_REVISIONS: u64 = 128;
pub const MAX_RUNS: u64 = 128;
pub const MAX_ARTIFACTS: usize = 8;

pub fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
}
pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn fingerprint(value: &impl Serialize) -> Result<String, Error> {
    Ok(digest(
        &serde_json::to_vec(value).map_err(|_| Error::Invalid)?,
    ))
}
pub fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Principal {
    pub device: String,
    pub admission: String,
}
impl Principal {
    pub fn validate(&self) -> Result<(), Error> {
        if valid_id(&self.device) && valid_id(&self.admission) {
            Ok(())
        } else {
            Err(Error::Invalid)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskRef {
    pub node: String,
    pub store: String,
    pub task: String,
}
impl TaskRef {
    pub fn validate(&self) -> Result<(), Error> {
        if [&self.node, &self.store, &self.task]
            .iter()
            .all(|s| valid_id(s))
        {
            Ok(())
        } else {
            Err(Error::Invalid)
        }
    }
}

/// A durable locator for one Task revision. This identity conveys no session permission.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionBinding {
    pub task: TaskRef,
    pub revision: u64,
    pub node: String,
    pub session: String,
    pub generation: String,
}

/// Always a caller declaration, never proof that a provider checked a Git tree.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclaredSource {
    pub device: String,
    pub revision: String,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub bytes: Vec<u8>,
    pub source: Option<DeclaredSource>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Execution {
    pub node: String,
    pub capability: String,
}

/// Goal, criteria and input are private detail, excluded from progress DTOs and Debug.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub criteria: Vec<String>,
    pub input: Option<Input>,
    pub execution: Option<Execution>,
}
impl Definition {
    pub fn validate(&self) -> Result<(), Error> {
        if self.goal.len() > 4096
            || self.criteria.len() > 16
            || self.criteria.iter().any(|c| c.is_empty() || c.len() > 1024)
            || self.input.as_ref().is_some_and(|i| {
                i.bytes.len() > MAX_INPUT
                    || i.source.as_ref().is_some_and(|s| {
                        !valid_id(&s.device) || s.revision.is_empty() || s.revision.len() > 256
                    })
            })
            || self.execution.as_ref().is_some_and(|e| {
                !valid_id(&e.node)
                    || e.capability.is_empty()
                    || e.capability.len() > 128
                    || !e
                        .capability
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            })
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    pub fn ready(&self) -> bool {
        !self.goal.trim().is_empty()
            && !self.criteria.is_empty()
            && self.input.is_some()
            && self.execution.is_some()
    }
    pub fn input_version(&self) -> Result<Option<String>, Error> {
        self.validate()?;
        self.input
            .as_ref()
            .map(|input| fingerprint(&("task-input-v1", input, &self.execution)))
            .transpose()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunPhase {
    Pending,
    Working,
    NeedsReconciliation,
    Completed,
    Denied,
    Failed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskPhase {
    Draft,
    Ready,
    Running,
    NeedsReconciliation,
    ResultsAvailable,
    Blocked,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    HttpResponse,
    TextReport,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactRef {
    pub task: TaskRef,
    pub artifact: String,
    pub version: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub reference: ArtifactRef,
    pub run: String,
    pub task_revision: u64,
    pub input_version: String,
    pub byte_len: u64,
    pub kind: ArtifactKind,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub id: String,
    pub task_revision: u64,
    pub input_version: String,
    pub executor: String,
    pub operation: String,
    pub phase: RunPhase,
    pub artifacts: Vec<Artifact>,
}
impl Run {
    /// Validate a summary against the original read, regardless of whether
    /// it came from the durable log or a remote authenticated reply.
    pub fn matches(&self, task: &TaskRef, run: &str) -> bool {
        if task.validate().is_err()
            || !valid_id(run)
            || self.id != run
            || self.task_revision == 0
            || self.executor != task.node
            || !valid_id(&self.operation)
            || !valid_digest(&self.input_version)
            || self.artifacts.len() > MAX_ARTIFACTS
            || (self.phase == RunPhase::Completed) == self.artifacts.is_empty()
        {
            return false;
        }
        let mut seen = std::collections::BTreeSet::new();
        self.artifacts.iter().all(|artifact| {
            artifact.reference.task == *task
                && valid_id(&artifact.reference.artifact)
                && valid_digest(&artifact.reference.version)
                && seen.insert(&artifact.reference.artifact)
                && artifact.run == run
                && artifact.task_revision == self.task_revision
                && artifact.input_version == self.input_version
                && artifact.byte_len <= MAX_BODY as u64
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub task: TaskRef,
    pub revision: u64,
    pub input_version: Option<String>,
    pub phase: TaskPhase,
    pub latest_run: Option<Run>,
}

/// Error replies contain no private input, path, source revision or backend error text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    Invalid,
    Conflict,
    NotVisible,
    Capacity,
    Busy,
    WrongStore,
    Unsupported,
    Corrupt,
    Storage,
    NotReady,
    AlreadyClaimed,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_task_is_not_executable_and_versions_pin_actual_bytes_and_source() {
        let mut definition = Definition::default();
        assert!(!definition.ready());
        assert_eq!(definition.input_version().unwrap(), None);
        definition.goal = "private goal".into();
        definition.criteria.push("evidence".into());
        definition.input = Some(Input {
            bytes: b"input-one".to_vec(),
            source: Some(DeclaredSource {
                device: "provider".into(),
                revision: "declared-version".into(),
            }),
        });
        definition.execution = Some(Execution {
            node: "provider".into(),
            capability: "http-get".into(),
        });
        assert!(definition.ready());
        let original = definition.input_version().unwrap();
        let mut changed = definition.clone();
        changed.input.as_mut().unwrap().bytes.push(0);
        assert_ne!(changed.input_version().unwrap(), original);
        changed = definition.clone();
        changed
            .input
            .as_mut()
            .unwrap()
            .source
            .as_mut()
            .unwrap()
            .revision = "another".into();
        assert_ne!(changed.input_version().unwrap(), original);
        changed = definition.clone();
        changed.goal = "new goal requires a new task revision".into();
        assert_eq!(changed.input_version().unwrap(), original);
        changed.input.as_mut().unwrap().bytes = vec![0; MAX_INPUT + 1];
        assert_eq!(changed.validate(), Err(Error::Invalid));
    }
}
