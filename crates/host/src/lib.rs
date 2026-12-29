//! Composition root for trusted in-process nodes and optional authenticated device status.
use std::time::SystemTime;

use khor_network::{Endpoint, InProcess};
use khor_resource_graph::ResourceGraph;
use khor_runtime::{PluginManifest, Registry, TextPlugin};
use khor_trust::Grants;
use khor_workbench::{Executor, TaskError};

pub use khor_resource_graph::Scope;

#[cfg(feature = "markdown-export")]
pub mod markdown;

/// Local package administration exposed through the composition root.
///
/// Keeping the catalog behind this facade prevents application crates from
/// depending on the runtime implementation layer directly. It also gives
/// future hosts a stable place to add policy or audit hooks around package
/// lifecycle operations.
pub mod package {
    pub use khor_runtime::catalog::Catalog;
    pub use khor_runtime::helper::{HelperOutput, HelperPolicy};
    pub use khor_runtime::sandbox::SandboxRequirement;
}

/// Local administration of an execution node. Only a Client is given to the Workbench.
pub struct Node {
    id: String,
    plugins: Registry<Scope>,
    grants: Grants,
}

impl Endpoint for Node {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Node {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            plugins: Registry::default(),
            grants: Grants::default(),
        }
    }

    pub fn register<P: TextPlugin>(&mut self, resource: &str) -> Option<Scope> {
        let scope = Scope {
            node: self.id.clone(),
            resource: resource.to_owned(),
            capability: P::CAPABILITY.to_owned(),
        };
        self.plugins.register::<P>(scope.clone()).then_some(scope)
    }

    /// Grant only a capability currently published by this node.
    #[must_use]
    pub fn grant(&mut self, subject: &str, scope: &Scope, until: SystemTime) -> bool {
        if !self.plugins.contains(scope) || until <= SystemTime::now() {
            return false;
        }
        self.grants.grant(subject, scope.clone(), until);
        true
    }

    /// Return inventory metadata without initializing the registered plugin.
    pub fn manifest(&self, scope: &Scope) -> Option<PluginManifest> {
        self.plugins.manifest(scope)
    }

    pub fn revoke(&mut self, subject: &str, scope: &Scope) {
        self.grants.revoke(subject, scope);
    }

    fn execute(&self, subject: &str, scope: &Scope, input: &str) -> Result<String, TaskError> {
        if !self.grants.allows(subject, scope, SystemTime::now()) {
            return Err(TaskError::AccessDenied);
        }
        self.plugins
            .invoke(scope, input)
            .ok_or(TaskError::Unavailable)
    }
}

#[derive(Default)]
pub struct Host {
    network: InProcess<Node>,
}

impl Host {
    pub fn attach(&mut self, node: Node) -> Result<(), Node> {
        self.network.attach(node)
    }

    pub fn detach(&mut self, id: &str) -> Option<Node> {
        self.network.detach(id)
    }

    /// Only for trusted local callers. Future remote callers must use their verified identity.
    pub fn client<'a>(&'a self, subject: &'a str) -> Client<'a> {
        Client {
            network: &self.network,
            subject,
        }
    }
}

pub struct Client<'a> {
    network: &'a InProcess<Node>,
    subject: &'a str,
}

impl Client<'_> {
    pub fn discover(&self) -> ResourceGraph {
        let mut graph = ResourceGraph::default();
        let now = SystemTime::now();
        for node in self.network.peers() {
            graph.include(node.plugins.keys(), &node.grants, self.subject, now);
        }
        graph
    }
}

impl Executor for Client<'_> {
    fn execute(&self, target: &Scope, input: &str) -> Result<String, TaskError> {
        self.network
            .request(&target.node, |node| {
                node.execute(self.subject, target, input)
            })
            .ok_or(TaskError::Unavailable)?
    }
}

#[cfg(all(feature = "p2p", any(unix, windows)))]
pub mod peer;
