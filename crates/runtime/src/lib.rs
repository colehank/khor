//! In-process, trusted plugins. Dropping a registration also drops its instance.
use std::cell::LazyCell;
use std::collections::{BTreeMap, btree_map::Entry};

pub mod catalog;
pub mod helper;
pub mod sandbox;

/// Version of the narrow trusted-plugin contract.
pub const PLUGIN_API_VERSION: u16 = 1;

/// Stable inventory metadata for a trusted plugin registration.
///
/// This is deliberately smaller than a general extension SDK. It identifies
/// the implementation and its capabilities without granting it transport,
/// identity, filesystem or process access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PluginManifest {
    pub id: &'static str,
    pub version: &'static str,
    pub api_version: u16,
    pub capabilities: &'static [&'static str],
}

impl PluginManifest {
    pub const fn compatible(self) -> bool {
        self.api_version == PLUGIN_API_VERSION
    }
}

/// The first small extension point exercises text operations only.
pub trait TextPlugin: Default + 'static {
    const CAPABILITY: &'static str;
    const VERSION: &'static str = "0.1.0";

    fn manifest() -> PluginManifest {
        PluginManifest {
            id: Self::CAPABILITY,
            version: Self::VERSION,
            api_version: PLUGIN_API_VERSION,
            capabilities: &[Self::CAPABILITY],
        }
    }

    fn run(&self, input: &str) -> String;
}

type Handler = Box<dyn Fn(&str) -> String>;

struct Registered {
    manifest: PluginManifest,
    handler: Handler,
}

pub struct Registry<K> {
    handlers: BTreeMap<K, Registered>,
}

impl<K> Default for Registry<K> {
    fn default() -> Self {
        Self {
            handlers: BTreeMap::new(),
        }
    }
}

impl<K: Ord> Registry<K> {
    /// Never overwrite an existing registration or its live state.
    pub fn register<P: TextPlugin>(&mut self, key: K) -> bool {
        let manifest = P::manifest();
        if !manifest.compatible() {
            return false;
        }
        let Entry::Vacant(slot) = self.handlers.entry(key) else {
            return false;
        };
        let instance = LazyCell::new(P::default);
        slot.insert(Registered {
            manifest,
            handler: Box::new(move |input| instance.run(input)),
        });
        true
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.handlers.keys()
    }

    pub fn contains(&self, key: &K) -> bool {
        self.handlers.contains_key(key)
    }

    /// Revoke one registration and drop its live instance immediately.
    ///
    /// Revocation is local to this registry. It removes the capability before
    /// returning, so a later invocation cannot reach the retired handler.
    pub fn revoke(&mut self, key: &K) -> bool {
        self.handlers.remove(key).is_some()
    }

    pub fn manifest(&self, key: &K) -> Option<PluginManifest> {
        self.handlers.get(key).map(|registered| registered.manifest)
    }

    pub fn invoke(&self, key: &K, input: &str) -> Option<String> {
        self.handlers
            .get(key)
            .map(|registered| (registered.handler)(input))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn discovery_is_lazy_and_invocations_share_one_instance() {
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        struct Probe;
        impl Drop for Probe {
            fn drop(&mut self) {
                DROPS.fetch_add(1, Ordering::Relaxed);
            }
        }
        impl Default for Probe {
            fn default() -> Self {
                STARTS.fetch_add(1, Ordering::Relaxed);
                Self
            }
        }
        impl TextPlugin for Probe {
            const CAPABILITY: &'static str = "probe";
            fn run(&self, input: &str) -> String {
                input.to_owned()
            }
        }
        let mut registry = Registry::default();
        assert!(registry.register::<Probe>(1));
        assert!(!registry.register::<Probe>(1));
        assert_eq!(registry.keys().count(), 1);
        assert_eq!(STARTS.load(Ordering::Relaxed), 0);
        for text in ["a", "b"] {
            assert_eq!(registry.invoke(&1, text).as_deref(), Some(text));
        }
        assert_eq!(STARTS.load(Ordering::Relaxed), 1);
        assert_eq!(DROPS.load(Ordering::Relaxed), 0);
        // Disposing the registry also releases the active plugin, without starting idle ones.
        assert!(registry.register::<Probe>(2));
        drop(registry);
        assert_eq!(STARTS.load(Ordering::Relaxed), 1);
        assert_eq!(DROPS.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn incompatible_manifest_is_rejected_before_initialization() {
        #[derive(Default)]
        struct Incompatible;
        impl TextPlugin for Incompatible {
            const CAPABILITY: &'static str = "incompatible";
            fn manifest() -> PluginManifest {
                PluginManifest {
                    id: Self::CAPABILITY,
                    version: "9.0.0",
                    api_version: PLUGIN_API_VERSION + 1,
                    capabilities: &[Self::CAPABILITY],
                }
            }
            fn run(&self, input: &str) -> String {
                input.to_owned()
            }
        }

        let mut registry = Registry::default();
        assert!(!registry.register::<Incompatible>("incompatible"));
        assert!(registry.keys().next().is_none());
    }

    #[test]
    fn manifest_is_available_without_starting_the_plugin() {
        #[derive(Default)]
        struct Described;
        impl TextPlugin for Described {
            const CAPABILITY: &'static str = "described";
            const VERSION: &'static str = "2.3.4";
            fn run(&self, input: &str) -> String {
                input.to_owned()
            }
        }

        let manifest = Described::manifest();
        assert_eq!(manifest.id, "described");
        assert_eq!(manifest.version, "2.3.4");
        assert_eq!(manifest.api_version, PLUGIN_API_VERSION);
        assert!(manifest.compatible());
    }

    #[test]
    fn revocation_removes_capability_and_drops_the_live_instance() {
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        struct Revocable;
        impl Drop for Revocable {
            fn drop(&mut self) {
                DROPS.fetch_add(1, Ordering::Relaxed);
            }
        }
        impl Default for Revocable {
            fn default() -> Self {
                Self
            }
        }
        impl TextPlugin for Revocable {
            const CAPABILITY: &'static str = "revocable";
            fn run(&self, input: &str) -> String {
                input.to_owned()
            }
        }

        DROPS.store(0, Ordering::Relaxed);
        let mut registry = Registry::default();
        assert!(registry.register::<Revocable>("revocable"));
        assert_eq!(
            registry.invoke(&"revocable", "before").as_deref(),
            Some("before")
        );
        assert!(registry.revoke(&"revocable"));
        assert!(!registry.contains(&"revocable"));
        assert!(registry.invoke(&"revocable", "after").is_none());
        assert_eq!(DROPS.load(Ordering::Relaxed), 1);
        assert!(!registry.revoke(&"revocable"));
    }
}
