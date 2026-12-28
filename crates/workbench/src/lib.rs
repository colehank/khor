//! Headless task execution. A UI, session and network stack are all optional.
use khor_resource_graph::{ResourceGraph, Scope};
pub mod browser;
#[cfg(feature = "durable")]
pub mod durable;
pub mod editor;
pub mod git;
pub mod routing;
pub mod zed;

pub struct Task {
    pub goal: String,
    pub capability: String,
    pub input: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Artifact {
    pub goal: String,
    pub source: Scope,
    pub content: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TaskError {
    NoCandidate,
    ChooseTarget,
    Unavailable,
    AccessDenied,
}

pub trait Executor {
    fn execute(&self, target: &Scope, input: &str) -> Result<String, TaskError>;
}

impl Task {
    /// Send input only to the chosen resource, or to the sole eligible one.
    /// A stale selection never falls through to a different node.
    pub fn run(
        &self,
        graph: &ResourceGraph,
        selected: Option<&Scope>,
        executor: &impl Executor,
    ) -> Result<Artifact, TaskError> {
        let mut candidates = graph
            .candidates(&self.capability)
            .filter(|scope| selected.is_none_or(|chosen| chosen == *scope));
        let source = candidates.next().ok_or(TaskError::NoCandidate)?;
        if candidates.next().is_some() {
            return Err(TaskError::ChooseTarget);
        }
        let content = executor.execute(source, &self.input)?;
        Ok(Artifact {
            goal: self.goal.clone(),
            source: source.clone(),
            content,
        })
    }
}
