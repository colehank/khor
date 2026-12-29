//! Deterministic in-process transport for the first headless slice.
//! Local labels are supplied by the harness; optional p2p transport uses authenticated device IDs.
use std::collections::BTreeMap;

pub trait Endpoint {
    fn id(&self) -> &str;
}

pub struct InProcess<E> {
    peers: BTreeMap<String, E>,
}

impl<E> Default for InProcess<E> {
    fn default() -> Self {
        Self {
            peers: BTreeMap::new(),
        }
    }
}

impl<E: Endpoint> InProcess<E> {
    /// Return the incoming endpoint on collision, preserving the original binding.
    pub fn attach(&mut self, endpoint: E) -> Result<(), E> {
        let id = endpoint.id();
        if self.peers.contains_key(id) {
            return Err(endpoint);
        }
        self.peers.insert(id.to_owned(), endpoint);
        Ok(())
    }

    pub fn detach(&mut self, id: &str) -> Option<E> {
        self.peers.remove(id)
    }

    pub fn peers(&self) -> impl Iterator<Item = &E> {
        self.peers.values()
    }

    pub fn request<T>(&self, id: &str, deliver: impl FnOnce(&E) -> T) -> Option<T> {
        self.peers.get(id).map(deliver)
    }
}

#[cfg(all(feature = "p2p", any(unix, windows)))]
pub mod p2p;
