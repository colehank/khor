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
    anchor: Option<[u8; 32]>,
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
    let anchor = Authority::capture(node)?.ok_or_else(changed)?.anchor;
    let mut entries = services().lock().unwrap_or_else(|e| e.into_inner());
    entries.retain(|_, service| service.node.strong_count() != 0);
    if entries.len() >= LIMIT && !entries.contains_key(&root) {
        return Err("local reader service quota exceeded".into());
    }
    // First publication only makes an initialized reader discoverable. A cold
    // read admitted before it still has the same authority. Replacing an
    // existing service, unlike first publication, retires all prior leases.
    if entries.contains_key(&root) {
        epoch.fetch_add(1, Ordering::SeqCst);
    }
    entries.insert(
        root.clone(),
        Service {
            id,
            node: Arc::downgrade(node),
            anchor,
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
struct Authority {
    root: PathBuf,
    identity: [u8; 32],
    store_object: (u64, u64),
    owner: [u8; 32],
    principal: u64,
    anchor: Option<[u8; 32]>,
}

#[derive(Clone, PartialEq, Eq)]
struct Generation {
    authority: Authority,
    trust: [u8; 32],
    pairing: [u8; 32],
    admission: crate::doc_transfer_state::pairing::ReaderAdmission,
    admitted: bool,
}
pub(crate) fn store_object(root: &Path) -> Result<(u64, u64), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::metadata(root.join(".khor")).map_err(|e| e.to_string())?;
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
            GetFileInformationByHandle,
        };
        let file = std::fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(root.join(".khor"))
            .map_err(|e| e.to_string())?;
        let mut information: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut information) } == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok((
            u64::from(information.dwVolumeSerialNumber),
            (u64::from(information.nFileIndexHigh) << 32) | u64::from(information.nFileIndexLow),
        ))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = root;
        Err("local reader object identity is unsupported".into())
    }
}

impl Authority {
    fn capture(node: &Node) -> Result<Option<Self>, String> {
        let root = node.root().canonicalize().map_err(|e| e.to_string())?;
        let store_object = store_object(&root)?;
        if store_object != node.initialized_store_object {
            return Ok(None);
        }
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
        Ok(Some(Self {
            root,
            identity: *blake3::hash(&key.to_bytes()).as_bytes(),
            store_object,
            owner: *blake3::hash(&owner_bytes).as_bytes(),
            principal,
            anchor: anchor.map(|key| *key.as_bytes()),
        }))
    }
}

impl Generation {
    fn capture(node: &Node) -> Result<Option<Self>, String> {
        let admission =
            crate::doc_transfer_state::pairing::ReaderAdmission::open(node.root(), node.device().0)
                .map_err(String::from)?;
        Self::capture_admitted(node, admission)
    }

    fn capture_admitted(
        node: &Node,
        admission: crate::doc_transfer_state::pairing::ReaderAdmission,
    ) -> Result<Option<Self>, String> {
        read_trace::measure("read_generation", || Self::capture_inner(node, admission))
    }
    fn capture_inner(
        node: &Node,
        admission: crate::doc_transfer_state::pairing::ReaderAdmission,
    ) -> Result<Option<Self>, String> {
        let Some(authority) = Authority::capture(node)? else {
            return Ok(None);
        };
        let root = &authority.root;
        let anchor = authority
            .anchor
            .map(|bytes| iroh::PublicKey::from_bytes(&bytes))
            .transpose()
            .map_err(|error| error.to_string())?;
        let process_epoch = epoch(root)?;
        let epoch_at_capture = process_epoch.load(Ordering::SeqCst);
        let unchanged_authority = || {
            if process_epoch.load(Ordering::SeqCst) == epoch_at_capture
                && Authority::capture(node)?.as_ref() == Some(&authority)
            {
                Ok(true)
            } else {
                Err(changed())
            }
        };
        let Some(pairing) = admission
            .stamp(root, node.device().0, &unchanged_authority)
            .map_err(String::from)?
        else {
            return Ok(None);
        };
        let devices = node.device_reader.read_guarded(
            // Use this Node's lexical path, as devices()/routing do. Authority
            // still uses the canonical root and checks it before publication.
            // Mixing aliases here evicts the same decoded table on every check.
            &khor_sync::devices::devices_dir(node.root()),
            node.writer_peer(),
            || {
                if process_epoch.load(Ordering::SeqCst) == epoch_at_capture
                    && Authority::capture(node)?.as_ref() == Some(&authority)
                    && admission
                        .stamp(root, node.device().0, &unchanged_authority)
                        .map_err(String::from)?
                        == Some(pairing)
                {
                    Ok(true)
                } else {
                    Err(changed())
                }
            },
        )?;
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
            authority,
            trust: *trust.finalize().as_bytes(),
            pairing,
            admission,
            admitted: standing.admitted(),
        }))
    }
}

// Only ordinary publication races return this exact Busy marker. Revalidate
// the same generation with a finite pause; permission and identity failures
// leave immediately. No query or action is replayed.
fn revalidate_publication<T>(mut check: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    for attempt in 0..=2 {
        match check() {
            Err(why) if why == crate::doc_transfer_state::BUSY_MESSAGE && attempt < 2 => {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            result => return result,
        }
    }
    unreachable!()
}

fn changed() -> String {
    format!(
        "read-generation-changed: {}",
        khor_catalog::msg::local_read_changed()
    )
}

/// Callers use this lease for reads only. Actions enter through
/// `with_admitted_node`, which validates admission and never retries them.
#[derive(Clone)]
pub struct Reader {
    valid: Arc<std::sync::atomic::AtomicBool>,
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
    /// Compare an already canonicalized query domain without touching the
    /// filesystem or treating this comparison as an authorization check.
    pub fn is_root(&self, canonical: &Path) -> bool {
        self.generation.authority.root == canonical
    }

    /// Memory-only query admission. A completed result must never be retained
    /// just because two readers still share the same authorization generation.
    pub fn shares_generation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.epoch, &other.epoch)
            && self.epoch_at_open == other.epoch_at_open
            && self.node.root() == other.node.root()
            && self.generation == other.generation
            && self.valid.load(Ordering::SeqCst)
            && other.valid.load(Ordering::SeqCst)
    }
    pub fn check(&self) -> Result<(), String> {
        if !self.valid.load(Ordering::SeqCst) {
            return Err(changed());
        }
        let result = read_trace::measure("read_service_finish", || self.check_generation());
        if result
            .as_ref()
            .is_err_and(|why| why != crate::doc_transfer_state::BUSY_MESSAGE)
        {
            self.valid.store(false, Ordering::SeqCst);
        }
        result
    }
    fn check_generation(&self) -> Result<(), String> {
        if self.epoch.load(Ordering::SeqCst) != self.epoch_at_open {
            return Err(changed());
        }
        if let Some(id) = self.registration {
            let live = services()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&self.generation.authority.root)
                .is_some_and(|entry| entry.id == id);
            if !live {
                return Err(changed());
            }
        }
        if Generation::capture_admitted(&self.node, self.generation.admission)?.as_ref()
            != Some(&self.generation)
            || self.epoch.load(Ordering::SeqCst) != self.epoch_at_open
        {
            return Err(changed());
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
        revalidate_publication(|| self.check())?;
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
#[cfg(test)]
struct ColdTestHook {
    entered: std::sync::Barrier,
    release: std::sync::Barrier,
    joined: Option<std::sync::Barrier>,
}
#[cfg(test)]
fn cold_test_hooks() -> &'static Mutex<HashMap<PathBuf, Arc<ColdTestHook>>> {
    static HOOKS: OnceLock<Mutex<HashMap<PathBuf, Arc<ColdTestHook>>>> = OnceLock::new();
    HOOKS.get_or_init(Default::default)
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
    #[cfg(test)]
    if !owner {
        let hook = cold_test_hooks().lock().unwrap().get(canonical).cloned();
        if let Some(hook) = hook
            && let Some(joined) = &hook.joined
        {
            joined.wait();
        }
    }
    if owner {
        #[cfg(test)]
        {
            let hook = cold_test_hooks().lock().unwrap().get(canonical).cloned();
            if let Some(hook) = hook {
                hook.entered.wait();
                hook.release.wait();
            }
        }
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match Node::open_existing_reader(root.to_path_buf())? {
                Some(node) => Ok(Arc::new(node)),
                None => Node::open(root.to_path_buf()).map(Arc::new),
            }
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
        let mut epoch_at_open = epoch.load(Ordering::SeqCst);
        let mut candidate = services()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&canonical)
            .and_then(|entry| {
                entry
                    .node
                    .upgrade()
                    .map(|node| (entry.id, entry.anchor, node))
            });
        if let Some((id, _, node)) = &candidate
            && store_object(&canonical)? != node.initialized_store_object
        {
            // A replaced directory is a new store, not a failed authority
            // proof on this store. Retire the old registration and validate
            // the replacement entirely through the cold path.
            let mut entries = services().lock().unwrap_or_else(|e| e.into_inner());
            candidate = if entries.get(&canonical).is_some_and(|entry| entry.id == *id) {
                entries.remove(&canonical);
                epoch.fetch_add(1, Ordering::SeqCst);
                None
            } else {
                // A new resident may already own the replacement. Validate
                // that registration rather than stepping around it via cold.
                entries.get(&canonical).and_then(|entry| {
                    entry
                        .node
                        .upgrade()
                        .map(|node| (entry.id, entry.anchor, node))
                })
            };
            drop(entries);
            epoch_at_open = epoch.load(Ordering::SeqCst);
        }
        if let Some((id, registered_anchor, node)) = candidate {
            // Preserve ClientRead's existing lexical source-domain boundary.
            if node.root().as_path() == root {
                let generation = match revalidate_publication(|| Generation::capture(&node)) {
                    // Reconstructing a Node while this valid service's ordinary
                    // publication is moving only adds owner-lock contention.
                    Err(why) if why == crate::doc_transfer_state::BUSY_MESSAGE => return Err(why),
                    result => result,
                };
                if let Some(generation) = generation? {
                    if generation.authority.root == canonical
                        && (registered_anchor.is_none() || generation.authority.anchor.is_some())
                    {
                        // A settled, validated adoption may replace the root
                        // without replacing the Node. Once any root is known,
                        // its removal must never fall back to Legacy admission.
                        if let Some(anchor) = generation.authority.anchor {
                            let mut entries = services().lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(entry) =
                                entries.get_mut(&canonical).filter(|entry| entry.id == id)
                            {
                                entry.anchor = Some(anchor);
                            }
                        }
                        read_trace::Span::event("read_service_hit", id);
                        let reader = Reader {
                            valid: Arc::new(std::sync::atomic::AtomicBool::new(true)),
                            epoch,
                            epoch_at_open,
                            node,
                            generation,
                            registration: Some(id),
                        };
                        if reader.epoch.load(Ordering::SeqCst) != epoch_at_open {
                            return Err(changed());
                        }
                        return Ok(reader);
                    }
                }
                // A rejected resident is an authority failure, never an
                // invitation to reconstruct and bypass its admission proof.
                return Err(changed());
            }
        }
        read_trace::Span::event("read_service_cold", 0);
        let node = cold(root, &canonical)?;
        let generation = Generation::capture(&node)?.ok_or_else(|| changed())?;
        if generation.authority.root != canonical {
            return Err(changed());
        }
        let reader = Reader {
            valid: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            epoch,
            epoch_at_open,
            node,
            generation,
            registration: None,
        };
        if reader.epoch.load(Ordering::SeqCst) != epoch_at_open {
            return Err(changed());
        }
        Ok(reader)
    })
}

/// Run one action using the current admitted resident node. This is not a
/// retryable read lease: the callback runs exactly once, after trust/epoch
/// validation, and retains all of the action's own ownership checks.
/// A failed final check drops the returned resource before it can be published.
pub fn with_admitted_node<T>(
    root: &Path,
    action: impl FnOnce(&Node) -> Result<T, String>,
) -> Result<T, String> {
    let reader = open(root)?;
    if !reader.generation.admitted {
        return Err(changed());
    }
    revalidate_publication(|| reader.check())?;
    let value = action(&reader.node)?;
    revalidate_publication(|| reader.check())?;
    Ok(value)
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
    fn cold_existing_readers_do_not_enter_constructor_admission_or_register_devices() {
        let (directory, node) = fixture();
        let devices = khor_sync::devices::devices_dir(directory.path());
        let fingerprint = || {
            let mut files: Vec<_> = std::fs::read_dir(&devices)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "loro"))
                .map(|path| {
                    let meta = std::fs::metadata(&path).unwrap();
                    (path, meta.len(), meta.modified().unwrap())
                })
                .collect();
            files.sort();
            files
        };
        let before = fingerprint();
        let _held = crate::doc_transfer_state::RootPermit::acquire(directory.path()).unwrap();
        let readers = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        let reader = open(directory.path()).unwrap();
                        reader.finish(Ok(())).unwrap();
                        reader
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|w| w.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert!(
            readers
                .iter()
                .all(|reader| reader.device() == node.device())
        );
        assert_eq!(fingerprint(), before, "readers rewrote device registration");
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
    fn an_action_reuses_the_resident_and_revocation_drops_its_result() {
        let (directory, node) = fixture();
        let registration = register(&node).unwrap();
        let _held = crate::doc_transfer_state::RootPermit::acquire(directory.path()).unwrap();
        let count = std::sync::atomic::AtomicUsize::new(0);
        assert_eq!(
            with_admitted_node(directory.path(), |current| {
                assert!(std::ptr::eq(current, node.as_ref()));
                count.fetch_add(1, Ordering::SeqCst);
                Ok(42)
            })
            .unwrap(),
            42
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let result = with_admitted_node(directory.path(), |_| {
            count.fetch_add(1, Ordering::SeqCst);
            drop(registration);
            Ok(42)
        });
        assert!(result.is_err());
        assert_eq!(count.load(Ordering::SeqCst), 2, "actions must never retry");
    }

    #[test]
    fn switching_local_shells_reuses_the_resident_while_constructor_admission_is_locked() {
        let directory = tempfile::tempdir().unwrap();
        let node = Arc::new(
            Node::open_hosting(directory.path().to_path_buf(), "local-switch", true).unwrap(),
        );
        let ids = [
            crate::SessionId("shell/switch-one".into()),
            crate::SessionId("shell/switch-two".into()),
        ];
        for (index, id) in ids.iter().enumerate() {
            node.live
                .register(
                    id,
                    khor_core::kind::SHELL,
                    "local switch fixture",
                    Some(std::process::id()),
                    None,
                )
                .unwrap();
            let host = crate::host::HostFile {
                port: 20000 + index as u16,
                cookie: format!("local-cookie-{index}"),
                host_pid: std::process::id(),
                child_pid: std::process::id(),
            };
            let path = crate::host::host_file_path(&node.live.dir_of(id).unwrap());
            std::fs::write(path, serde_json::to_vec(&host).unwrap()).unwrap();
        }
        let _registration = register(&node).unwrap();
        // Node::open needs this permit. A regression to constructor admission
        // fails behaviorally; no elapsed-time assertion or network is needed.
        let _held = crate::doc_transfer_state::RootPermit::acquire(directory.path()).unwrap();
        let mut calls = 0;
        for _ in 0..4 {
            for (index, id) in ids.iter().enumerate() {
                let host = with_admitted_node(directory.path(), |current| {
                    calls += 1;
                    assert!(std::ptr::eq(current, node.as_ref()));
                    assert_eq!(current.interactive_route(id)?.0, None);
                    current.terminal_address(id)
                })
                .unwrap();
                assert_eq!(host.port, 20000 + index as u16);
                assert_eq!(host.cookie, format!("local-cookie-{index}"));
                assert_eq!(host.host_pid, std::process::id());
            }
        }
        assert_eq!(calls, 8, "each switch executes its action once");
    }

    #[test]
    fn publication_revalidation_is_bounded_and_never_retries_authorization_errors() {
        let mut calls = 0;
        let answer = revalidate_publication(|| {
            calls += 1;
            if calls < 3 {
                Err(crate::doc_transfer_state::BUSY_MESSAGE.into())
            } else {
                Ok(42)
            }
        });
        assert_eq!(answer.unwrap(), 42);
        assert_eq!(calls, 3);
        calls = 0;
        let result = revalidate_publication::<()>(|| {
            calls += 1;
            Err(crate::doc_transfer_state::BUSY_MESSAGE.into())
        });
        assert!(result.is_err());
        assert_eq!(calls, 3);
        calls = 0;
        assert!(
            revalidate_publication::<()>(|| {
                calls += 1;
                Err(changed())
            })
            .is_err()
        );
        assert_eq!(calls, 1);
    }

    #[test]
    fn first_registration_preserves_inflight_cold_admission_until_shutdown() {
        let (directory, node) = fixture();
        let root = directory.path().to_path_buf();
        let hook = Arc::new(ColdTestHook {
            entered: std::sync::Barrier::new(2),
            release: std::sync::Barrier::new(2),
            joined: None,
        });
        cold_test_hooks()
            .lock()
            .unwrap()
            .insert(canonical_root(&root).unwrap(), hook.clone());
        let worker_root = root.clone();
        let worker = std::thread::spawn(move || open(&worker_root));
        hook.entered.wait();
        let registration = register(&node).unwrap();
        cold_test_hooks()
            .lock()
            .unwrap()
            .remove(&canonical_root(&root).unwrap());
        hook.release.wait();
        let cold = worker.join().unwrap().unwrap();
        assert_eq!(cold.finish(Ok(42)).unwrap(), 42);
        let warm = open(&root).unwrap();
        assert!(Arc::ptr_eq(&warm.node, &node));
        drop(registration);
        assert!(
            cold.check().is_err(),
            "shutdown still retires a prior cold read"
        );
        assert!(warm.check().is_err(), "shutdown still retires a warm read");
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
    fn legacy_cold_reads_work_but_a_trusted_resident_cannot_lose_its_anchor() {
        let (directory, node) = fixture();
        let registration = register(&node).unwrap();
        std::fs::remove_file(directory.path().join(".khor/root.pub")).unwrap();
        assert!(open(directory.path()).is_err());
        assert!(with_admitted_node(directory.path(), |_| Ok(())).is_err());
        drop(registration);
        let legacy = open(directory.path()).unwrap();
        legacy.finish(Ok(())).unwrap();
        assert!(legacy.generation.authority.anchor.is_none());
        assert!(legacy.generation.admitted);
    }

    #[test]
    fn settled_root_adoption_reuses_resident_and_retires_previous_results() {
        let (directory, node) = fixture();
        let _registration = register(&node).unwrap();
        let old = open(directory.path()).unwrap();
        let key = iroh::SecretKey::generate();
        let bytes = khor_net::trust::genesis(
            &key,
            crate::now_ms(),
            &[khor_net::trust::Member::device(node.device().0)],
        );
        let roster = khor_net::trust::verify_roster(&bytes, &key.public()).unwrap();
        let loaded = node.devices_loaded().unwrap();
        loaded.doc.put_roster("reader-adoption", &bytes).unwrap();
        loaded
            .doc
            .set_cert(
                node.device_str(),
                roster.signed_cert(&node.device().0).unwrap(),
            )
            .unwrap();
        let mut store = loaded.store;
        store.flush(&loaded.doc).unwrap();
        crate::doc_transfer_state::publish_anchor(
            directory.path(),
            format!("{}\n", key.public()).as_bytes(),
        )
        .unwrap();
        assert!(old.check().is_err());
        let adopted = open(directory.path()).unwrap();
        assert!(Arc::ptr_eq(&adopted.node, &node));
        assert!(adopted.generation.admitted);
        adopted.check().unwrap();
        with_admitted_node(directory.path(), |_| Ok(())).unwrap();
        std::fs::remove_file(directory.path().join(".khor/root.pub")).unwrap();
        assert!(open(directory.path()).is_err());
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
        assert!(
            reader.check().is_err(),
            "observed identity mismatch must retire the old lease permanently"
        );
        let reader = open(directory.path()).unwrap();
        let anchor = directory.path().join(".khor/root.pub");
        let original = std::fs::read(&anchor).unwrap();
        std::fs::write(
            &anchor,
            format!("{}\n", iroh::SecretKey::generate().public()),
        )
        .unwrap();
        assert!(reader.check().is_err());
        std::fs::write(&anchor, original).unwrap();
        assert!(reader.check().is_err());
        let reader = open(directory.path()).unwrap();
        std::fs::write(
            directory.path().join(".khor/owner"),
            "machine foreign\nname foreign\n",
        )
        .unwrap();
        assert!(reader.check().is_err());
        assert!(
            open(directory.path()).is_err(),
            "foreign owner was bypassed by reopening"
        );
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
    fn replacing_the_store_directory_cannot_revive_a_retired_reader() {
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir(to).unwrap();
            std::fs::set_permissions(to, std::fs::metadata(from).unwrap().permissions()).unwrap();
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let target = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    copy(&entry.path(), &target);
                } else {
                    std::fs::copy(entry.path(), target).unwrap();
                }
            }
        }
        let (directory, node) = fixture();
        let _registration = register(&node).unwrap();
        let reader = open(directory.path()).unwrap();
        let cloned = reader.clone();
        let store = directory.path().join(".khor");
        let original = directory.path().join(".khor-original");
        std::fs::rename(&store, &original).unwrap();
        copy(&original, &store);
        let replacement = open(directory.path()).unwrap();
        assert!(
            !Arc::ptr_eq(&replacement.node, &node),
            "a replacement body requires fresh Node initialization"
        );
        assert!(
            reader.check().is_err(),
            "equal key/roster content does not identify a directory object"
        );
        std::fs::rename(&store, directory.path().join(".khor-replacement")).unwrap();
        std::fs::rename(&original, &store).unwrap();
        assert!(reader.check().is_err());
        assert!(cloned.check().is_err());
        assert!(replacement.check().is_err());
        open(directory.path()).unwrap().check().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn root_alias_authority_checks_and_device_queries_share_one_snapshot() {
        let (directory, _original) = fixture();
        let links = tempfile::tempdir().unwrap();
        let alias = links.path().join("home");
        std::os::unix::fs::symlink(directory.path(), &alias).unwrap();
        let node = Node::open_existing_reader(alias).unwrap().unwrap();
        assert_ne!(node.root(), &node.root().canonicalize().unwrap());
        let devices = khor_sync::devices::devices_dir(node.root());
        let snapshot = node
            .device_reader
            .read(&devices, node.writer_peer())
            .unwrap();
        for _ in 0..8 {
            let generation = Generation::capture(&node).unwrap().unwrap();
            assert_eq!(
                generation.authority.root,
                directory.path().canonicalize().unwrap()
            );
            assert!(
                node.devices()
                    .unwrap()
                    .iter()
                    .any(|device| device.id == node.device_str())
            );
            assert!(
                Arc::ptr_eq(
                    &snapshot,
                    &node
                        .device_reader
                        .read(&devices, node.writer_peer())
                        .unwrap()
                ),
                "authority and device reads evicted each other's snapshot"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_root_symlink_pivot_during_cold_admission_cannot_publish_another_domain() {
        let (first_directory, _first) = fixture();
        let (second_directory, _second) = fixture();
        let links = tempfile::tempdir().unwrap();
        let link = links.path().join("home");
        std::os::unix::fs::symlink(first_directory.path(), &link).unwrap();
        let canonical = canonical_root(first_directory.path()).unwrap();
        let hook = Arc::new(ColdTestHook {
            entered: std::sync::Barrier::new(2),
            release: std::sync::Barrier::new(2),
            joined: None,
        });
        cold_test_hooks()
            .lock()
            .unwrap()
            .insert(canonical.clone(), hook.clone());
        let root = link.clone();
        let worker = std::thread::spawn(move || open(&root));
        hook.entered.wait();
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(second_directory.path(), &link).unwrap();
        cold_test_hooks().lock().unwrap().remove(&canonical);
        hook.release.wait();
        let result = worker.join().unwrap();
        assert!(
            result
                .err()
                .is_some_and(|error| error.starts_with("read-generation-changed: "))
        );
    }

    #[test]
    fn cold_concurrent_readers_join_one_initialization_then_check_independently() {
        let (directory, _node) = fixture();
        let canonical = canonical_root(directory.path()).unwrap();
        let hook = Arc::new(ColdTestHook {
            entered: std::sync::Barrier::new(2),
            release: std::sync::Barrier::new(2),
            joined: Some(std::sync::Barrier::new(2)),
        });
        cold_test_hooks()
            .lock()
            .unwrap()
            .insert(canonical.clone(), hook.clone());
        let mut workers = Vec::new();
        let root = directory.path().to_path_buf();
        workers.push(std::thread::spawn(move || open(&root)));
        hook.entered.wait();
        let root = directory.path().to_path_buf();
        workers.push(std::thread::spawn(move || open(&root)));
        hook.joined.as_ref().unwrap().wait();
        cold_test_hooks().lock().unwrap().remove(&canonical);
        hook.release.wait();
        let first = workers.remove(0).join().unwrap().unwrap();
        let second = workers.remove(0).join().unwrap().unwrap();
        assert!(Arc::ptr_eq(&first.node, &second.node));
        first.check().unwrap();
        second.check().unwrap();
    }
}
