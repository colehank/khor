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

impl Resource {
    /// Kind participates in the exact Trust target; callers must grant this scope.
    /// Fixed tags and a separator keep arbitrary resource IDs unambiguous.
    pub fn authorization_scope(&self) -> Scope {
        let tag = match self.kind {
            ResourceKind::File => "file",
            ResourceKind::Workspace => "workspace",
            ResourceKind::Session => "session",
            ResourceKind::Agent => "agent",
            ResourceKind::Quota => "quota",
        };
        Scope {
            node: self.scope.node.clone(),
            resource: format!("{tag}:{}", self.scope.resource),
            capability: self.scope.capability.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    File,
    Workspace,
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
    resources
        .into_iter()
        .filter(|resource| grants.allows(subject, &resource.authorization_scope(), now))
        .cloned()
        .collect()
}

/// Read-only matching adapter for an already authenticated provider's live policy.
pub fn catalog_by<'a>(
    resources: impl IntoIterator<Item = &'a Resource>,
    allows: impl Fn(&Resource) -> bool,
) -> Vec<Resource> {
    resources
        .into_iter()
        .filter(|resource| allows(resource))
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
            scope: Scope {
                node: "source".into(),
                resource: "session".into(),
                capability: "view".into(),
            },
            kind: ResourceKind::Session,
            availability: Availability::Unavailable,
            updated_at: now,
        };
        let mut grants = Grants::default();
        grants.grant(
            "alice",
            resource.authorization_scope(),
            now + Duration::from_secs(1),
        );
        assert_eq!(
            catalog([&resource], &grants, "alice", now),
            vec![resource.clone()]
        );
        assert!(catalog([&resource], &grants, "bob", now).is_empty());
        assert!(catalog([&resource], &grants, "alice", now + Duration::from_secs(1)).is_empty());
        let mut other = resource.clone();
        other.kind = ResourceKind::File;
        assert!(catalog([&other], &grants, "alice", now).is_empty());
        other = resource.clone();
        other.scope.node = "different-source".into();
        assert!(catalog([&other], &grants, "alice", now).is_empty());
        grants.revoke("alice", &resource.authorization_scope());
        assert!(catalog([&resource], &grants, "alice", now).is_empty());
    }
}
