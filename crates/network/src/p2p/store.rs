//! Owner-only records. Secrets have no diagnostic or serialization implementation.
use super::{DeviceId, Result, error};
use iroh::SecretKey;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const MAX_RECORD: u64 = 16 * 1024;

#[derive(Clone)]
pub struct PrivateStore {
    root: PathBuf,
}

impl PrivateStore {
    /// This directory is separate from installed Khor and P1 Runtime data.
    pub fn open(path: &Path) -> Result<Self> {
        let m = fs::symlink_metadata(path)?;
        if !m.is_dir() || m.uid() != rustix::process::geteuid().as_raw() || m.mode() & 0o077 != 0 {
            return error("peer data directory must be owned by this user and private (0700)");
        }
        Ok(Self { root: path.into() })
    }

    pub fn initialize(path: &Path) -> Result<Self> {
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

    fn options() -> OpenOptions {
        let mut options = OpenOptions::new();
        options.custom_flags(
            (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32,
        );
        options
    }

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

    fn lock(&self) -> Result<File> {
        self.record_lock("admin.lock")
    }

    fn record_lock(&self, name: &str) -> Result<File> {
        let file = Self::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(self.path(name)?)?;
        Self::checked(&file)?;
        file.try_lock()?;
        Ok(file)
    }

    /// One sharing gateway per peer data directory, independent of Runtime path.
    pub fn sharing_gateway_lock(&self) -> Result<File> {
        self.record_lock("sharing-gateway.lock")
    }

    pub fn peer_relay_gateway_lock(&self) -> Result<File> {
        self.record_lock("peer-relay-gateway.lock")
    }

    /// Eight fixed per-device slots shared by sessions and processes using this
    /// data directory. No remote identifier becomes a lock filename.
    pub fn peer_relay_slot(&self) -> Result<File> {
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
    pub fn session_lock(&self, session: &str) -> Result<File> {
        if session.is_empty()
            || session.len() > 128
            || !session
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return error("invalid session ID");
        }
        let file = Self::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(self.path(&format!("terminal-{session}.lock"))?)?;
        Self::checked(&file)?;
        file.try_lock()?;
        Ok(file)
    }

    fn read_bytes(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        Self::open(&self.root)?;
        let mut file = match Self::options().read(true).open(self.path(name)?) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        Self::checked(&file)?;
        let mut bytes = Zeroizing::new(Vec::new());
        Read::take(&mut file, MAX_RECORD + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_RECORD {
            return error("oversized peer record");
        }
        Ok(Some(bytes))
    }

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
