//! A pinned choice is intent, never an authorization or an address hint.
use khor_resource_graph::Scope;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub scope: Scope,
    pub generation: String,
}
impl Target {
    pub fn new(node: String, resource: String, capability: String, generation: String) -> Self {
        Self {
            scope: Scope {
                node,
                resource,
                capability,
            },
            generation,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub actor: String,
    pub execution: Target,
    pub exit: Option<Target>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    Local,
    Remote,
}

impl Selection {
    /// `actor` comes from the local authenticated identity, not a remote request.
    pub fn new(actor: String, execution: Target, exit: Option<Target>) -> Option<Self> {
        if actor.is_empty()
            || [&execution].into_iter().chain(exit.as_ref()).any(|target| {
                target.scope.node.is_empty()
                    || target.scope.resource.is_empty()
                    || target.scope.capability.is_empty()
                    || target.generation.is_empty()
            })
        {
            return None;
        }
        Some(Self {
            actor,
            execution,
            exit,
        })
    }

    pub fn location(&self) -> Location {
        if self.actor == self.execution.scope.node {
            Location::Local
        } else {
            Location::Remote
        }
    }

    /// A recovered transport may only continue the original choice.
    pub fn matches(&self, actor: &str, execution: &Target, exit: Option<&Target>) -> bool {
        self.actor == actor && self.execution == *execution && self.exit.as_ref() == exit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn target(node: &str, generation: &str) -> Target {
        Target {
            scope: Scope {
                node: node.into(),
                resource: "file".into(),
                capability: "read".into(),
            },
            generation: generation.into(),
        }
    }
    #[test]
    fn recovery_cannot_change_actor_executor_generation_or_exit() {
        let original = target("b", "one");
        let exit = target("c", "exit-one");
        let selection = Selection::new("a".into(), original.clone(), Some(exit.clone())).unwrap();
        assert_eq!(selection.location(), Location::Remote);
        assert!(selection.matches("a", &original, Some(&exit)));
        assert!(!selection.matches("other", &original, Some(&exit)));
        assert!(!selection.matches("a", &target("a", "one"), Some(&exit)));
        assert!(!selection.matches("a", &target("b", "two"), Some(&exit)));
        assert!(!selection.matches("a", &original, None));
        assert!(!selection.matches("a", &original, Some(&target("d", "exit-one"))));
    }

    #[test]
    fn selection_rejects_incomplete_intent_before_any_network_use() {
        let complete = target("node", "generation");
        assert!(Selection::new(String::new(), complete.clone(), None).is_none());
        assert!(
            Selection::new(
                "actor".into(),
                Target::new(
                    String::new(),
                    "resource".into(),
                    "read".into(),
                    "generation".into()
                ),
                None,
            )
            .is_none()
        );
        assert!(
            Selection::new(
                "actor".into(),
                Target::new(
                    "node".into(),
                    String::new(),
                    "read".into(),
                    "generation".into()
                ),
                None,
            )
            .is_none()
        );
        assert!(
            Selection::new(
                "actor".into(),
                Target::new(
                    "node".into(),
                    "resource".into(),
                    String::new(),
                    "generation".into()
                ),
                None,
            )
            .is_none()
        );
        assert!(
            Selection::new(
                "actor".into(),
                Target::new(
                    "node".into(),
                    "resource".into(),
                    "read".into(),
                    String::new()
                ),
                None,
            )
            .is_none()
        );
        assert!(Selection::new("actor".into(), complete, None).is_some());
    }

    #[test]
    fn selection_location_is_derived_only_from_actor_and_executor() {
        let remote = Selection::new("reader".into(), target("executor", "one"), None).unwrap();
        assert_eq!(remote.location(), Location::Remote);
        let local = Selection::new("executor".into(), target("executor", "one"), None).unwrap();
        assert_eq!(local.location(), Location::Local);
    }
}
