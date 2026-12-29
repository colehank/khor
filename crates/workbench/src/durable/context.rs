//! A locator and display hint for an independently authorized terminal.
//! No grant, attachment or executable input crosses this boundary.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisibleSession {
    pub binding: SessionBinding,
    pub writable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskContext {
    pub progress: Progress,
    pub plan: Option<ActivityPlan>,
    pub sessions: Vec<VisibleSession>,
}

impl TaskContext {
    pub fn matches(&self, task: &TaskRef) -> bool {
        let p = &self.progress;
        if p.task != *task
            || task.validate().is_err()
            || !(1..=MAX_REVISIONS).contains(&p.revision)
            || p.input_version.as_deref().is_some_and(|v| !valid_digest(v))
            || p.latest_run.as_ref().is_some_and(|r| {
                !r.matches(task, &r.id)
                    || r.task_revision > p.revision
                    || (r.task_revision == p.revision
                        && Some(&r.input_version) != p.input_version.as_ref())
            })
            || self.sessions.len() > MAX_ACTIVITY_ROWS
        {
            return false;
        }
        if let Some(plan) = &self.plan
            && (plan.goal.len() > 4096
                || plan.criteria.len() > 16
                || plan.criteria.iter().any(|c| c.is_empty() || c.len() > 1024)
                || plan.exit.is_some())
        {
            return false;
        }
        let mut revisions = std::collections::BTreeSet::new();
        self.sessions.iter().all(|row| {
            let b = &row.binding;
            b.task == *task
                && b.node == task.node
                && (1..=p.revision).contains(&b.revision)
                && valid_id(&b.session)
                && valid_id(&b.generation)
                && revisions.insert(b.revision)
                && (!row.writable || b.revision == p.revision)
        })
    }
    pub fn current(&self) -> Option<&VisibleSession> {
        self.sessions
            .iter()
            .find(|s| s.binding.revision == self.progress.revision)
    }
}
