//! Reuse initialized local readers, never their query results. The resident
//! registration is weak and revocable; every returned value owes a final check.
use crate::{Node, read_trace};
use std::{
    collections::HashMap,
    io::Read,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, OnceLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

const LIMIT: usize = 64;
static NEXT: AtomicU64 = AtomicU64::new(1);
struct Service {
    id: u64,
    node: Weak<Node>,
}
fn services() -> &'static Mutex<HashMap<PathBuf, Service>> {
    static SERVICES: OnceLock<Mutex<HashMap<PathBuf, Service>>> = OnceLock::new();
    SERVICES.get_or_init(Default::default)
}

fn canonical_root(root: &Path) -> Result<PathBuf, String> {
    let mut parent = root;
    let mut suffix = Vec::new();
    loop {
        match parent.canonicalize() {
            Ok(mut canonical) => {
                for component in suffix.into_iter().rev() {
                    canonical.push(component);
                }
                return Ok(canonical);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                suffix.push(
                    parent
                        .file_name()
                        .ok_or_else(|| error.to_string())?
                        .to_os_string(),
                );
                parent = parent.parent().ok_or_else(|| error.to_string())?;
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}
fn epoch(root: &Path) -> Result<Arc<AtomicU64>, String> {
    static EPOCHS: OnceLock<Mutex<HashMap<PathBuf, Weak<AtomicU64>>>> = OnceLock::new();
    let mut entries = EPOCHS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    entries.retain(|_, value| value.strong_count() != 0);
    if let Some(value) = entries.get(root).and_then(Weak::upgrade) {
        return Ok(value);
    }
    if entries.len() >= LIMIT {
        return Err("local reader generation quota exceeded".into());
    }
    let value = Arc::new(AtomicU64::new(0));
    entries.insert(root.into(), Arc::downgrade(&value));
    Ok(value)
}

/// Owned by the serve future, not the Arc<Node>. Dropping/canceling that future
/// revokes even leases whose readers still keep the old Node alive.
pub(crate) struct Registration {
    root: PathBuf,
    id: u64,
    epoch: Arc<AtomicU64>,
}
impl Drop for Registration {
    fn drop(&mut self) {
        let mut entries = services().lock().unwrap_or_else(|e| e.into_inner());
        if entries
            .get(&self.root)
            .is_some_and(|entry| entry.id == self.id)
        {
            entries.remove(&self.root);
            self.epoch.fetch_add(1, Ordering::SeqCst);
        }
    }
}
pub(crate) fn register(node: &Arc<Node>) -> Result<Registration, String> {
    let root = canonical_root(node.root())?;
    let epoch = epoch(&root)?;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut entries = services().lock().unwrap_or_else(|e| e.into_inner());
    entries.retain(|_, service| service.node.strong_count() != 0);
    if entries.len() >= LIMIT && !entries.contains_key(&root) {
        return Err("local reader service quota exceeded".into());
    }
    epoch.fetch_add(1, Ordering::SeqCst);
    entries.insert(
        root.clone(),
        Service {
            id,
            node: Arc::downgrade(node),
        },
    );
    Ok(Registration { root, id, epoch })
}
pub(crate) fn invalidate(root: &Path) {
    if let Ok(root) = canonical_root(root) {
        if let Ok(epoch) = epoch(&root) {
            epoch.fetch_add(1, Ordering::SeqCst);
        }
        services()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&root);
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Generation {
    root: PathBuf,
    identity: [u8; 32],
    owner: [u8; 32],
    principal: u64,
    anchor: Option<[u8; 32]>,
    trust: [u8; 32],
    pairing: [u8; 32],
    admitted: bool,
}
impl Generation {
    fn capture(node: &Node) -> Result<Option<Self>, String> {
        read_trace::measure("read_generation", || Self::capture_inner(node))
    }
    fn capture_inner(node: &Node) -> Result<Option<Self>, String> {
        let root = node.root().canonicalize().map_err(|e| e.to_string())?;
        let mut owner_bytes = Vec::with_capacity(512);
        std::fs::File::open(root.join(".khor/owner"))
            .map_err(|e| e.to_string())?
            .take(4097)
            .read_to_end(&mut owner_bytes)
            .map_err(|e| e.to_string())?;
        if owner_bytes.len() > 4096 {
            return Err("local reader owner exceeds its byte budget".into());
        }
        let owner = crate::store_owner::Owner::parse(
            std::str::from_utf8(&owner_bytes).map_err(|e| e.to_string())?,
        );
        let here = gethostname::gethostname().to_string_lossy().to_string();
        if !cfg!(target_os = "ios")
            && !owner.is_mine(&here, crate::hardware::fingerprint().as_deref())
        {
            return Ok(None);
        }
        #[cfg(unix)]
        let principal = unsafe { libc::geteuid() } as u64;
        #[cfg(not(unix))]
        let principal = 0;
        let Some(key) = khor_net::identity::load(&root.join(".khor/identity.key"))
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        if key.public().as_bytes() != &node.device().0 {
            return Ok(None);
        }
        let anchor = match std::fs::File::open(root.join(".khor/root.pub")) {
            Ok(file) => {
                let mut bytes = Vec::with_capacity(66);
                file.take(66)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                let raw = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
                let id = khor_net::trust::id_from_hex(raw.trim())
                    .ok_or("invalid local reader trust anchor")?;
                Some(iroh::PublicKey::from_bytes(&id).map_err(|e| e.to_string())?)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.to_string()),
        };
        let Some(pairing) =
            crate::doc_transfer_state::pairing::settled_reader_stamp(&root, node.device().0)
                .map_err(String::from)?
        else {
            return Ok(None);
        };
        let devices = node
            .device_reader
            .read(&khor_sync::devices::devices_dir(&root), node.writer_peer())?;
        let roster = anchor
            .as_ref()
            .and_then(|anchor| crate::trust::newest_in(&devices, anchor));
        let certificate = devices.cert_of(node.device_str());
        let standing = crate::trust::standing(
            roster.as_deref(),
            anchor.as_ref(),
            &node.device().0,
            certificate.as_deref(),
            crate::now_ms(),
        );
        let mut trust = blake3::Hasher::new();
        let mut rosters = devices.rosters();
        rosters.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, bytes) in rosters {
            trust.update(&(name.len() as u64).to_be_bytes());
            trust.update(name.as_bytes());
            trust.update(&(bytes.len() as u64).to_be_bytes());
            trust.update(&bytes);
        }
        if let Some(certificate) = certificate {
            trust.update(&certificate);
        }
        trust.update(standing.key().as_bytes());
        Ok(Some(Self {
            root,
            identity: *blake3::hash(&key.to_bytes()).as_bytes(),
            owner: *blake3::hash(&owner_bytes).as_bytes(),
            principal,
            anchor: anchor.map(|key| *key.as_bytes()),
            trust: *trust.finalize().as_bytes(),
            pairing,
            admitted: standing.admitted(),
        }))
    }
}

/// No mutating operation may use this lease or be retried through it.
#[derive(Clone)]
pub struct Reader {
    epoch: Arc<AtomicU64>,
    epoch_at_open: u64,
    node: Arc<Node>,
    generation: Generation,
    registration: Option<u64>,
}
impl Deref for Reader {
    type Target = Node;
    fn deref(&self) -> &Node {
        &self.node
    }
}
impl Reader {
    pub fn check(&self) -> Result<(), String> {
        read_trace::measure("read_service_finish", || self.check_generation())
    }
    fn check_generation(&self) -> Result<(), String> {
        if self.epoch.load(Ordering::SeqCst) != self.epoch_at_open {
            return Err(khor_catalog::msg::local_read_changed().into());
        }
        if let Some(id) = self.registration {
            let live = services()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&self.generation.root)
                .is_some_and(|entry| entry.id == id);
            if !live {
                return Err(khor_catalog::msg::local_read_changed().into());
            }
        }
        if Generation::capture(&self.node)?.as_ref() != Some(&self.generation)
            || self.epoch.load(Ordering::SeqCst) != self.epoch_at_open
        {
            return Err(khor_catalog::msg::local_read_changed().into());
        }
        Ok(())
    }
    pub async fn check_async(&self) -> Result<(), String> {
        let reader = self.clone();
        tokio::task::spawn_blocking(move || reader.check())
            .await
            .map_err(|error| error.to_string())?
    }
    pub fn finish<T>(&self, value: Result<T, String>) -> Result<T, String> {
        let value = value?;
        self.check()?;
        Ok(value)
    }
}

struct Opening {
    users: std::sync::atomic::AtomicUsize,
    result: Mutex<Option<Result<Arc<Node>, String>>>,
    changed: Condvar,
}
type OpenKey = (PathBuf, PathBuf);
fn openings() -> &'static Mutex<HashMap<OpenKey, Weak<Opening>>> {
    static OPENINGS: OnceLock<Mutex<HashMap<OpenKey, Weak<Opening>>>> = OnceLock::new();
    OPENINGS.get_or_init(Default::default)
}
struct Joining(Arc<Opening>);
impl Drop for Joining {
    fn drop(&mut self) {
        self.0.users.fetch_sub(1, Ordering::Relaxed);
    }
}
fn cold(root: &Path, canonical: &Path) -> Result<Arc<Node>, String> {
    let (opening, owner) = {
        let mut entries = openings().lock().unwrap_or_else(|e| e.into_inner());
        entries.retain(|_, value| value.strong_count() != 0);
        let key = (canonical.to_path_buf(), root.to_path_buf());
        if let Some(opening) = entries.get(&key).and_then(Weak::upgrade) {
            (opening, false)
        } else {
            if entries.len() >= LIMIT {
                return Err("local reader opening quota exceeded".into());
            }
            let opening = Arc::new(Opening {
                users: std::sync::atomic::AtomicUsize::new(1),
                result: Mutex::new(None),
                changed: Condvar::new(),
            });
            entries.insert(key, Arc::downgrade(&opening));
            (opening, true)
        }
    };
    if !owner {
        opening
            .users
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |users| {
                (users < LIMIT).then_some(users + 1)
            })
            .map_err(|_| "local reader waiter quota exceeded".to_owned())?;
    }
    let _joining = Joining(opening.clone());
    read_trace::Span::event(
        if owner {
            "read_service_cold_owner"
        } else {
            "read_service_cold_join"
        },
        0,
    );
    if owner {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Node::open(root.to_path_buf()).map(Arc::new)
        }));
        let result = match &outcome {
            Ok(result) => result.clone(),
            Err(_) => Err("local reader initialization failed".into()),
        };
        *opening.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(result.clone());
        opening.changed.notify_all();
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
        return result;
    }
    let mut result = opening.result.lock().unwrap_or_else(|e| e.into_inner());
    while result.is_none() {
        result = opening
            .changed
            .wait(result)
            .unwrap_or_else(|e| e.into_inner());
    }
    result.as_ref().unwrap().clone()
}

/// All filesystem work is synchronous; async callers put this on their existing
/// blocking worker. Registry mutexes are released before any I/O or waiting.
pub fn open(root: &Path) -> Result<Reader, String> {
    read_trace::measure("read_service_open", || {
        let canonical = canonical_root(root)?;
        let epoch = epoch(&canonical)?;
        let epoch_at_open = epoch.load(Ordering::SeqCst);
        let candidate = services()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&canonical)
            .and_then(|entry| entry.node.upgrade().map(|node| (entry.id, node)));
        if let Some((id, node)) = candidate {
            // Preserve ClientRead's existing lexical source-domain boundary.
            if node.root().as_path() == root {
                if let Ok(Some(generation)) = Generation::capture(&node) {
                    if generation.anchor.is_some() && generation.admitted {
                        read_trace::Span::event("read_service_hit", id);
                        let reader = Reader {
                            epoch,
                            epoch_at_open,
                            node,
                            generation,
                            registration: Some(id),
                        };
                        if reader.epoch.load(Ordering::SeqCst) != epoch_at_open {
                            return Err(khor_catalog::msg::local_read_changed().into());
                        }
                        return Ok(reader);
                    }
                }
            }
        }
        read_trace::Span::event("read_service_cold", 0);
        let node = cold(root, &canonical)?;
        let generation = Generation::capture(&node)?
            .ok_or_else(|| khor_catalog::msg::local_read_changed().to_owned())?;
        let reader = Reader {
            epoch,
            epoch_at_open,
            node,
            generation,
            registration: None,
        };
        if reader.epoch.load(Ordering::SeqCst) != epoch_at_open {
            return Err(khor_catalog::msg::local_read_changed().into());
        }
        Ok(reader)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Arc<Node>) {
        let directory = tempfile::tempdir().unwrap();
        let node = Arc::new(
            Node::open_hosting(directory.path().to_path_buf(), "read-fixture", false).unwrap(),
        );
        (directory, node)
    }

    #[test]
    fn registered_reader_avoids_constructor_lock_and_shutdown_retires_old_results() {
        let (directory, node) = fixture();
        let registration = register(&node).unwrap();
        let held = crate::doc_transfer_state::RootPermit::acquire(directory.path()).unwrap();
        let reader = open(directory.path()).unwrap();
        assert!(Arc::ptr_eq(&reader.node, &node));
        assert_eq!(reader.finish(Ok(42)).unwrap(), 42);
        drop(registration);
        assert!(
            reader.finish(Ok(42)).is_err(),
            "an Arc retained by a reader must not retain service authority"
        );
        drop(held);
        let next = open(directory.path()).unwrap();
        assert!(!Arc::ptr_eq(&next.node, &node));
    }

    #[test]
    fn replacement_registration_cannot_be_retired_by_old_owner() {
        let (directory, node) = fixture();
        let first = register(&node).unwrap();
        let old = open(directory.path()).unwrap();
        let second = register(&node).unwrap();
        let current = open(directory.path()).unwrap();
        drop(first);
        assert!(old.check().is_err());
        current.check().unwrap();
        drop(second);
        assert!(current.check().is_err());
    }

    #[test]
    fn identity_anchor_owner_and_root_domains_are_not_reused() {
        let (directory, node) = fixture();
        let _registration = register(&node).unwrap();
        let reader = open(directory.path()).unwrap();
        let (other_directory, other) = fixture();
        let _other_registration = register(&other).unwrap();
        assert!(!Arc::ptr_eq(
            &open(other_directory.path()).unwrap().node,
            &node
        ));
        let identity = directory.path().join(".khor/identity.key");
        let original = std::fs::read(&identity).unwrap();
        std::fs::write(&identity, iroh::SecretKey::generate().to_bytes()).unwrap();
        assert!(reader.check().is_err());
        std::fs::write(&identity, original).unwrap();
        reader.check().unwrap();
        let anchor = directory.path().join(".khor/root.pub");
        let original = std::fs::read(&anchor).unwrap();
        std::fs::write(
            &anchor,
            format!("{}\n", iroh::SecretKey::generate().public()),
        )
        .unwrap();
        assert!(reader.check().is_err());
        std::fs::write(&anchor, original).unwrap();
        reader.check().unwrap();
        std::fs::write(
            directory.path().join(".khor/owner"),
            "machine foreign\nname foreign\n",
        )
        .unwrap();
        assert!(reader.check().is_err());
    }

    #[test]
    fn signed_roster_change_invalidates_old_read_without_caching_rows() {
        let (directory, node) = fixture();
        let _registration = register(&node).unwrap();
        let reader = open(directory.path()).unwrap();
        let remote = iroh::SecretKey::generate().public().to_string();
        let loaded = node.devices_loaded().unwrap();
        loaded.doc.upsert(&remote, "fixture-remote", &[]).unwrap();
        let mut store = loaded.store;
        store.flush(&loaded.doc).unwrap();
        node.revoke_here(&remote).unwrap();
        assert!(reader.check().is_err());
        let fresh = open(directory.path()).unwrap();
        assert!(Arc::ptr_eq(&fresh.node, &node));
        assert_ne!(fresh.generation.trust, reader.generation.trust);
        fresh.check().unwrap();
    }

    #[test]
    fn explicit_invalidation_covers_unregistered_cold_readers() {
        let (directory, _node) = fixture();
        let reader = open(directory.path()).unwrap();
        invalidate(directory.path());
        assert!(reader.check().is_err());
    }

    #[test]
    fn cold_concurrent_readers_join_one_initialization_then_check_independently() {
        let (directory, _node) = fixture();
        let held = crate::doc_transfer_state::RootPermit::acquire(directory.path()).unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(3));
        let mut workers = Vec::new();
        for _ in 0..2 {
            let (root, barrier) = (directory.path().to_path_buf(), barrier.clone());
            workers.push(std::thread::spawn(move || {
                barrier.wait();
                open(&root)
            }));
        }
        barrier.wait();
        let key = (
            canonical_root(directory.path()).unwrap(),
            directory.path().to_path_buf(),
        );
        let until = std::time::Instant::now() + std::time::Duration::from_millis(750);
        let mut joined = false;
        while std::time::Instant::now() < until {
            joined = openings()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&key)
                .and_then(Weak::upgrade)
                .is_some_and(|opening| opening.users.load(Ordering::Relaxed) == 2);
            if joined {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        drop(held);
        let first = workers.remove(0).join().unwrap().unwrap();
        let second = workers.remove(0).join().unwrap().unwrap();
        assert!(joined);
        assert!(Arc::ptr_eq(&first.node, &second.node));
        first.check().unwrap();
        second.check().unwrap();
    }
}
