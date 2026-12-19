//! A requester's view of the capabilities advertised by reachable nodes.
use std::collections::BTreeSet;
use std::time::SystemTime;

use khor_trust::Grants;
pub use khor_trust::Scope;

/// Discovery is a snapshot. Execution must revalidate against live grants.
#[derive(Default)]
pub struct ResourceGraph {
    visible: BTreeSet<Scope>,
}

impl ResourceGraph {
    pub fn include<'a>(
        &mut self,
        scopes: impl Iterator<Item = &'a Scope>,
        grants: &Grants,
        subject: &str,
        now: SystemTime,
    ) {
        self.visible
            .extend(scopes.filter(|s| grants.allows(subject, s, now)).cloned());
    }

    pub fn candidates(&self, capability: &str) -> impl Iterator<Item = &Scope> {
        self.visible
            .iter()
            .filter(move |s| s.capability == capability)
    }
}

/// Metadata only: resource contents and credentials never belong in discovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub scope: Scope,
    pub kind: ResourceKind,
    pub availability: Availability,
    pub updated_at: SystemTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    File,
    Session,
    Agent,
    Quota,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable,
    Unknown,
}

/// A fresh authorized metadata view. Never grants execution authority.
/// The caller supplies the authenticated subject and must revalidate before use.
pub fn catalog<'a>(
    resources: impl IntoIterator<Item = &'a Resource>,
    grants: &Grants,
    subject: &str,
    now: SystemTime,
) -> Vec<Resource> {
    resources.into_iter()
        .filter(|resource| grants.allows(subject, &resource.scope, now))
        .cloned()
        .collect()
}

#[cfg(test)]
mod catalog_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn fresh_views_respect_subject_revocation_and_expiry() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
        let resource = Resource {
            scope: Scope { node: "source".into(), resource: "session".into(), capability: "view".into() },
            kind: ResourceKind::Session,
            availability: Availability::Unavailable,
            updated_at: now,
        };
        let mut grants = Grants::default();
        grants.grant("alice", resource.scope.clone(), now + Duration::from_secs(1));
        assert_eq!(catalog([&resource], &grants, "alice", now), vec![resource.clone()]);
        assert!(catalog([&resource], &grants, "bob", now).is_empty());
        assert!(catalog([&resource], &grants, "alice", now + Duration::from_secs(1)).is_empty());
        grants.revoke("alice", &resource.scope);
        assert!(catalog([&resource], &grants, "alice", now).is_empty());
    }
}
