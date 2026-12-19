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
