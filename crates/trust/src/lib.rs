//! Local grants for an already identified principal. Callers supply the execution clock.
use std::collections::BTreeMap;
use std::time::SystemTime;

/// A grant applies to exactly one operation on one resource on one node.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Scope {
    pub node: String,
    pub resource: String,
    pub capability: String,
}

#[derive(Default)]
pub struct Grants {
    subjects: BTreeMap<String, BTreeMap<Scope, SystemTime>>,
}

impl Grants {
    pub fn grant(&mut self, subject: &str, scope: Scope, until: SystemTime) {
        self.subjects
            .entry(subject.to_owned())
            .or_default()
            .insert(scope, until);
    }

    pub fn revoke(&mut self, subject: &str, scope: &Scope) {
        if let Some(scopes) = self.subjects.get_mut(subject) {
            scopes.remove(scope);
            if scopes.is_empty() {
                self.subjects.remove(subject);
            }
        }
    }

    pub fn allows(&self, subject: &str, scope: &Scope, now: SystemTime) -> bool {
        self.subjects
            .get(subject)
            .and_then(|scopes| scopes.get(scope))
            .is_some_and(|until| now < *until)
    }
}

/// Explicit device admission. The caller must obtain the device principal from
/// authenticated transport, never from a user name or an application frame.
#[derive(Default)]
pub struct PairedDevices(std::collections::BTreeSet<String>);
impl PairedDevices {
    pub fn from_ids(ids: std::collections::BTreeSet<String>) -> Self {
        Self(ids)
    }
    pub fn pair(&mut self, verified_id: String) {
        self.0.insert(verified_id);
    }
    pub fn revoke(&mut self, verified_id: &str) {
        self.0.remove(verified_id);
    }
    pub fn allows(&self, verified_id: &str) -> bool {
        self.0.contains(verified_id)
    }
}

/// Exact terminal scope. Device admission alone grants none of these operations.
pub struct SessionAccess<'a> {
    pub subject: &'a str,
    pub session: &'a str,
    pub generation: &'a str,
    pub writable: bool,
}
impl SessionAccess<'_> {
    pub fn allows(&self, subject: &str, session: &str, generation: &str, write: bool) -> bool {
        self.subject == subject
            && self.session == session
            && self.generation == generation
            && (!write || self.writable)
    }
}

/// One non-transferable, time-bounded operation on an execution resource.
pub struct TimedAccess<'a> {
    pub subject: &'a str,
    pub node: &'a str,
    pub resource: &'a str,
    pub generation: &'a str,
    pub operation: &'a str,
    pub issued_ms: u64,
    pub until_ms: u64,
}
impl TimedAccess<'_> {
    pub fn allows(
        &self,
        subject: &str,
        node: &str,
        resource: &str,
        generation: &str,
        operation: &str,
        now_ms: u64,
    ) -> bool {
        self.subject == subject
            && self.node == node
            && self.resource == resource
            && self.generation == generation
            && self.operation == operation
            && self.issued_ms <= now_ms
            && now_ms < self.until_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn only_the_exact_grant_is_valid_before_its_deadline() {
        let mut grants = Grants::default();
        let scope = Scope {
            node: "a".into(),
            resource: "doc".into(),
            capability: "read".into(),
        };
        let until = UNIX_EPOCH + Duration::from_secs(10);
        grants.grant("guest", scope.clone(), until);
        assert!(grants.allows("guest", &scope, UNIX_EPOCH));
        assert!(!grants.allows("guest", &scope, until));
        assert!(!grants.allows("other", &scope, UNIX_EPOCH));
        for other in [
            Scope {
                node: "b".into(),
                ..scope.clone()
            },
            Scope {
                resource: "other".into(),
                ..scope.clone()
            },
            Scope {
                capability: "edit".into(),
                ..scope.clone()
            },
        ] {
            assert!(!grants.allows("guest", &other, UNIX_EPOCH));
        }
    }
}
