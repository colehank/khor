//! Read-only details for a selected Run. Never an input, grant, terminal
//! attachment, approval request, publication command or source credential.
use super::*;

pub const MAX_ACTIVITY_ROWS: usize = 8;

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityPlan {
    pub goal: String,
    pub criteria: Vec<String>,
    pub exit: Option<String>,
}

// Goal and criteria are private input. Keep them out of diagnostic output.
impl std::fmt::Debug for ActivityPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActivityPlan").finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MyReview {
    Pending,
    Approved,
    Declined,
    Inactive,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handoff {
    pub target: DelegatedTarget,
    pub operation: String,
    pub artifact: ArtifactRef,
    pub current: bool,
    pub review: Option<MyReview>,
    pub phase: Option<DelegationPhase>,
    pub publication: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskActivity {
    pub task: TaskRef,
    pub revision: u64,
    pub phase: TaskPhase,
    pub latest: String,
    pub run: Run,
    pub plan: Option<ActivityPlan>,
    pub sessions: Vec<SessionBinding>,
    pub handoffs: Vec<Handoff>,
    pub display_ms: u64,
}

impl TaskActivity {
    pub fn matches(&self, task: &TaskRef, run: &str) -> bool {
        if self.task != *task
            || !self.run.matches(task, run)
            || !(self.run.task_revision..=MAX_REVISIONS).contains(&self.revision)
            || !valid_id(&self.latest)
            || !(1..=5000).contains(&self.display_ms)
            || self.sessions.len() > MAX_ACTIVITY_ROWS
            || self.handoffs.len() > MAX_ACTIVITY_ROWS
        {
            return false;
        }
        if let Some(plan) = &self.plan {
            if plan.goal.trim().is_empty()
                || plan.goal.len() > 4096
                || !(1..=16).contains(&plan.criteria.len())
                || plan.criteria.iter().any(|c| c.is_empty() || c.len() > 1024)
                || plan.exit.as_ref().is_some_and(|n| !valid_id(n))
            {
                return false;
            }
        } else if !self.sessions.is_empty() {
            return false;
        }
        let mut revisions = std::collections::BTreeSet::new();
        let mut operations = std::collections::BTreeSet::new();
        self.sessions.iter().all(|s| {
            s.task == *task
                && s.node == task.node
                && valid_id(&s.session)
                && valid_id(&s.generation)
                && (1..=self.revision).contains(&s.revision)
                && revisions.insert(s.revision)
        }) && self.handoffs.iter().all(|d| {
            d.target.validate().is_ok()
                && d.target.node != task.node
                && valid_digest(&d.operation)
                && operations.insert(&d.operation)
                && self.run.artifacts.iter().any(|a| a.reference == d.artifact)
                && (self.plan.is_some() || d.review.is_some())
                && (d.phase == Some(DelegationPhase::Complete)) == d.publication.is_some()
                && d.publication.as_deref().is_none_or(valid_digest)
        })
    }
}
