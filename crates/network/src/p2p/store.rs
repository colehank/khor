//! Owner-only records. Secrets have no diagnostic or serialization implementation.
use super::{DeviceId, Result, error};
use iroh::SecretKey;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
#[cfg(unix)]
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
};
use zeroize::Zeroizing;

const MAX_RECORD: u64 = 16 * 1024;
const ADMIN_LOCK_RETRY: Duration = Duration::from_secs(5);
const ADMIN_LOCK_BACKOFF: Duration = Duration::from_millis(20);

fn lock_contended(error: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    matches!(
        error.downcast_ref::<std::fs::TryLockError>(),
        Some(std::fs::TryLockError::WouldBlock)
    ) || error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|error| error.kind() == std::io::ErrorKind::WouldBlock)
}

/// Exclusive owner of one private-store lock. Moving the guard transfers
/// ownership; sharing it requires retaining the whole guard (for example Arc).
/// The underlying descriptor is deliberately not exposed or clonable.
pub struct RecordLock {
    _owner: File,
}

#[cfg(unix)]
impl Drop for RecordLock {
    fn drop(&mut self) {
        // CLOEXEC does not close a fork child's descriptor until exec. End the
        // logical ownership now, even if that child still holds the description.
        let _ = self._owner.unlock();
    }
}

#[derive(Clone)]
pub struct PrivateStore {
    root: PathBuf,
    #[cfg(windows)]
    _pins: std::sync::Arc<Vec<File>>,
}

impl PrivateStore {
    /// This directory is separate from installed Khor and P1 Runtime data.
    pub fn open(path: &Path) -> Result<Self> {
        #[cfg(windows)]
        return Ok(Self {
            root: path.into(),
            _pins: std::sync::Arc::new(super::windows_io::pin(path)?),
        });
        #[cfg(unix)]
        {
            let m = fs::symlink_metadata(path)?;
            if !m.is_dir()
                || m.uid() != rustix::process::geteuid().as_raw()
                || m.mode() & 0o077 != 0
            {
                return error("peer data directory must be owned by this user and private (0700)");
            }
            Ok(Self { root: path.into() })
        }
    }

    pub fn initialize(path: &Path) -> Result<Self> {
        #[cfg(unix)]
        match fs::DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        let store = Self::open(path)?;
        let _lock = store.lock()?;
        if store.read_bytes("identity.key")?.is_none() {
            if store.read_bytes("identity.id")?.is_some()
                || store.read_bytes("peers.json")?.is_some()
                || store.read_bytes("sharing.json")?.is_some()
                || store.read_bytes("catalog.json")?.is_some()
            {
                return error(
                    "identity key missing from initialized data; restore it instead of rotating",
                );
            }
            let mut bytes = Zeroizing::new([0u8; 32]);
            getrandom::fill(bytes.as_mut()).map_err(std::io::Error::other)?;
            store.write_bytes("identity.key", bytes.as_ref())?;
        }
        let key = store.key()?;
        let id = key.id().to_string();
        match store.read_bytes("identity.id")? {
            Some(record) if record.as_slice() != id.as_bytes() => {
                return error("identity record mismatch");
            }
            Some(_) => {}
            None => store.write_bytes("identity.id", id.as_bytes())?,
        }
        Ok(store)
    }

    pub fn identity(&self) -> Result<Identity> {
        let identity = self.key()?;
        let id = self
            .read_bytes("identity.id")?
            .ok_or("identity marker missing; run init")?;
        if id.as_slice() != identity.id().to_string().as_bytes() {
            return error("identity record mismatch");
        }
        Ok(identity)
    }

    fn key(&self) -> Result<Identity> {
        let bytes = self
            .read_bytes("identity.key")?
            .ok_or("identity missing; run init explicitly")?;
        let seed: &[u8; 32] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| "invalid identity record")?;
        Ok(Identity(SecretKey::from_bytes(seed)))
    }

    fn path(&self, name: &str) -> Result<PathBuf> {
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
            || name == "."
            || name == ".."
        {
            return error("invalid record name");
        }
        Ok(self.root.join(name))
    }

    #[cfg(unix)]
    fn options() -> OpenOptions {
        let mut options = OpenOptions::new();
        options.custom_flags(
            (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32,
        );
        options
    }

    #[cfg(unix)]
    fn checked(file: &File) -> Result<()> {
        let m = file.metadata()?;
        if !m.is_file()
            || m.uid() != rustix::process::geteuid().as_raw()
            || m.mode() & 0o077 != 0
            || m.nlink() != 1
            || m.len() > MAX_RECORD
        {
            return error("unsafe or oversized peer record");
        }
        Ok(())
    }

    fn lock(&self) -> Result<RecordLock> {
        self.record_lock("admin.lock")
    }

    #[cfg(unix)]
    fn record_lock(&self, name: &str) -> Result<RecordLock> {
        let file = Self::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(self.path(name)?)?;
        Self::checked(&file)?;
        file.try_lock()?;
        Ok(RecordLock { _owner: file })
    }

    /// One sharing gateway per peer data directory, independent of Runtime path.
    pub fn sharing_gateway_lock(&self) -> Result<RecordLock> {
        self.record_lock("sharing-gateway.lock")
    }

    pub fn peer_relay_gateway_lock(&self) -> Result<RecordLock> {
        self.record_lock("peer-relay-gateway.lock")
    }

    /// Separate from the gateway lock so administration can distinguish
    /// a running legacy service from one that checks clock continuity.
    pub fn peer_relay_clock_lock(&self) -> Result<RecordLock> {
        self.record_lock("peer-relay-clock.lock")
    }

    /// Clock evidence belongs to this private peer store, outside peers.json.
    pub fn read_relay_clock<T: DeserializeOwned>(&self) -> Result<Option<T>> {
        self.read_bytes("peer-relay-clock.json")?
            .map(|bytes| Ok(serde_json::from_slice(&bytes)?))
            .transpose()
    }

    /// Change epoch under the same admin lock as grants. Retire previous grants
    /// in the legacy-readable record *first*. A crash before the second rename
    /// leaves a new, empty epoch with no matching evidence.
    pub fn update_relay_epoch<T: Serialize + DeserializeOwned + Default, C: Serialize>(
        &self,
        edit: impl FnOnce(&mut T) -> Result<Option<C>>,
    ) -> Result<()> {
        let _lock = self.lock()?;
        let mut record = self.read_record()?.unwrap_or_default();
        let Some(evidence) = edit(&mut record)? else {
            return Ok(());
        };
        self.write_bytes("peers.json", &serde_json::to_vec(&record)?)?;
        self.write_bytes("peer-relay-clock.json", &serde_json::to_vec(&evidence)?)
    }

    /// Eight fixed per-device slots shared by sessions and processes using this
    /// data directory. No remote identifier becomes a lock filename.
    pub fn peer_relay_slot(&self) -> Result<RecordLock> {
        for slot in 0..8 {
            match self.record_lock(&format!("peer-relay-slot-{slot}.lock")) {
                Ok(file) => return Ok(file),
                Err(error)
                    if error
                        .downcast_ref::<std::fs::TryLockError>()
                        .is_some_and(|e| matches!(e, std::fs::TryLockError::WouldBlock)) => {}
                Err(error) => return Err(error),
            }
        }
        error("device peer relay capacity exhausted")
    }

    /// A fixed session-lock namespace, never an arbitrary record filename.
    pub fn session_lock(&self, session: &str) -> Result<RecordLock> {
        if session.is_empty()
            || session.len() > 128
            || !session
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return error("invalid session ID");
        }
        self.record_lock(&format!("terminal-{session}.lock"))
    }

    #[cfg(windows)]
    fn record_lock(&self, name: &str) -> Result<RecordLock> {
        super::windows_io::lock(&self.path(name)?, MAX_RECORD)
            .map(|file| RecordLock { _owner: file })
    }

    #[cfg(windows)]
    fn write_bytes(&self, name: &str, bytes: &[u8]) -> Result<()> {
        super::windows_io::replace(&self.path(name)?, bytes, MAX_RECORD)
    }

    fn read_bytes(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        Self::open(&self.root)?;
        #[cfg(windows)]
        let mut file = match super::windows_io::open(&self.path(name)?, MAX_RECORD) {
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                return Ok(None);
            }
            result => result?,
        };
        #[cfg(unix)]
        let mut file = match Self::options().read(true).open(self.path(name)?) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        #[cfg(unix)]
        Self::checked(&file)?;
        let mut bytes = Zeroizing::new(Vec::new());
        Read::take(&mut file, MAX_RECORD + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_RECORD {
            return error("oversized peer record");
        }
        Ok(Some(bytes))
    }

    #[cfg(unix)]
    fn write_bytes(&self, name: &str, bytes: &[u8]) -> Result<()> {
        if bytes.len() as u64 > MAX_RECORD {
            return error("oversized peer record");
        }
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce).map_err(std::io::Error::other)?;
        let suffix: String = nonce.iter().map(|b| format!("{b:02x}")).collect();
        let temporary = self.path(&format!("{name}.{suffix}.new"))?;
        let result = (|| -> Result<()> {
            let mut file = Self::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&temporary)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            fs::rename(&temporary, self.path(name)?)?;
            File::open(&self.root)?.sync_all()?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }

    pub fn read_record<T: DeserializeOwned>(&self) -> Result<Option<T>> {
        self.read_bytes("peers.json")?
            .map(|bytes| serde_json::from_slice(&bytes).map_err(Into::into))
            .transpose()
    }

    /// Independent fixed namespace. Callers cannot select internal credential names.
    pub fn read_sharing<T: DeserializeOwned>(&self) -> Result<Option<T>> {
        self.read_bytes("sharing.json")?
            .map(|bytes| serde_json::from_slice(&bytes).map_err(Into::into))
            .transpose()
    }
    pub fn update_sharing<T: Serialize + DeserializeOwned + Default>(
        &self,
        edit: impl FnOnce(&mut T) -> Result<()>,
    ) -> Result<()> {
        let _lock = self.record_lock("sharing.lock")?;
        let mut record = self.read_sharing()?.unwrap_or_default();
        edit(&mut record)?;
        self.write_bytes("sharing.json", &serde_json::to_vec(&record)?)
    }

    /// Check an existing record under the same cross-process lock as an update.
    /// The callback has no write access. Missing state cannot be synthesized.
    pub fn check_record_locked<T: DeserializeOwned>(
        &self,
        check: impl FnOnce(&T) -> Result<()>,
    ) -> Result<()> {
        let _lock = self.lock()?;
        let record = self.read_record()?.ok_or("missing pairing record")?;
        check(&record)
    }

    /// Serializes local administrator updates across processes. Reads see an atomic snapshot.
    pub fn update_record<T: Serialize + DeserializeOwned + Default>(
        &self,
        edit: impl FnOnce(&mut T) -> Result<()>,
    ) -> Result<()> {
        let _lock = self.lock()?;
        let mut record = self.read_record()?.unwrap_or_default();
        edit(&mut record)?;
        self.write_bytes("peers.json", &serde_json::to_vec(&record)?)
    }

    /// Retry only transient administrator-lock contention for a bounded period.
    /// High-frequency internal updates continue to use the fail-fast
    /// [`Self::update_record`] path. This is for low-frequency local policy
    /// transitions, such as pairing changes, that should not lose a user action
    /// because a routing flow briefly owns the same record lock.
    pub fn update_record_retry<T: Serialize + DeserializeOwned + Default>(
        &self,
        mut edit: impl FnMut(&mut T) -> Result<()>,
    ) -> Result<()> {
        let deadline = Instant::now() + ADMIN_LOCK_RETRY;
        loop {
            match self.update_record(|record| edit(record)) {
                Ok(()) => return Ok(()),
                Err(error) if lock_contended(error.as_ref()) && Instant::now() < deadline => {
                    std::thread::sleep(ADMIN_LOCK_BACKOFF);
                }
                Err(error) => return Err(error),
            }
        }
    }
}

pub struct Identity(SecretKey);
impl Identity {
    pub fn id(&self) -> DeviceId {
        self.0.public()
    }
    pub(super) fn key(&self) -> SecretKey {
        self.0.clone()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn private_fixture() -> tempfile::TempDir {
        use std::os::unix::fs::PermissionsExt;
        // TempDir's default mode follows umask. Request private permissions at
        // mkdir time, rather than creating a public directory then chmodding it.
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        assert_eq!(
            root.path().metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
        root
    }

    #[derive(Default, Serialize, serde::Deserialize)]
    struct Record {
        value: u32,
    }

    #[test]
    fn logical_owner_release_does_not_wait_for_an_inherited_description() {
        let root = private_fixture();
        let store = PrivateStore::initialize(root.path()).unwrap();
        // try_clone shares the same open file description as a descriptor
        // inherited by fork, without needing timing or an actual child process.
        let owner = std::sync::Arc::new(store.lock().unwrap());
        let retained = owner.clone();
        let inherited = owner._owner.try_clone().unwrap();
        let error = store.lock().err().expect("second owner admitted");
        assert!(lock_contended(error.as_ref()));
        drop(owner);
        let error = store.lock().err().expect("Arc clone released live owner");
        assert!(lock_contended(error.as_ref()));
        drop(retained);
        let successor = store.lock().unwrap_or_else(|error| {
            panic!("inherited descriptor retained the released owner lock: {error}")
        });
        drop(inherited);
        let error = store
            .lock()
            .err()
            .expect("old descriptor released successor");
        assert!(lock_contended(error.as_ref()));
        drop(successor);
        assert!(store.lock().is_ok());
    }

    #[test]
    fn store_owner_guards_release_inherited_descriptions() {
        let root = private_fixture();
        let store = PrivateStore::initialize(root.path()).unwrap();
        for (name, owner) in [
            (
                "sharing-gateway.lock",
                store.sharing_gateway_lock().unwrap(),
            ),
            (
                "peer-relay-gateway.lock",
                store.peer_relay_gateway_lock().unwrap(),
            ),
            (
                "peer-relay-clock.lock",
                store.peer_relay_clock_lock().unwrap(),
            ),
            ("peer-relay-slot-0.lock", store.peer_relay_slot().unwrap()),
            (
                "terminal-fixture.lock",
                store.session_lock("fixture").unwrap(),
            ),
        ] {
            let inherited = owner._owner.try_clone().unwrap();
            assert!(store.record_lock(name).is_err());
            drop(owner);
            let successor = store.record_lock(name).unwrap();
            drop(inherited);
            assert!(store.record_lock(name).is_err());
            drop(successor);
            assert!(store.record_lock(name).is_ok());
        }
    }

    #[test]
    fn update_record_retry_waits_for_transient_admin_lock_contention() {
        let root = private_fixture();
        let store = PrivateStore::initialize(root.path()).unwrap();
        let held = store.lock().unwrap();
        let writer = store.clone();
        let thread = std::thread::spawn(move || {
            writer.update_record_retry::<Record>(|record| {
                record.value = 1;
                Ok(())
            })
        });

        std::thread::sleep(Duration::from_millis(40));
        drop(held);
        thread.join().unwrap().unwrap();

        assert_eq!(store.read_record::<Record>().unwrap().unwrap().value, 1);
    }
}
