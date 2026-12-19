//! In-process, trusted plugins. Dropping a registration also drops its instance.
use std::cell::LazyCell;
use std::collections::{BTreeMap, btree_map::Entry};

/// The first small extension point exercises text operations only.
pub trait TextPlugin: Default + 'static {
    const CAPABILITY: &'static str;
    fn run(&self, input: &str) -> String;
}

type Handler = Box<dyn Fn(&str) -> String>;

pub struct Registry<K> {
    handlers: BTreeMap<K, Handler>,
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
        let Entry::Vacant(slot) = self.handlers.entry(key) else {
            return false;
        };
        let instance = LazyCell::new(P::default);
        slot.insert(Box::new(move |input| instance.run(input)));
        true
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.handlers.keys()
    }

    pub fn contains(&self, key: &K) -> bool {
        self.handlers.contains_key(key)
    }

    pub fn invoke(&self, key: &K, input: &str) -> Option<String> {
        self.handlers.get(key).map(|run| run(input))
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
}
