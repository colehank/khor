//! Fixed-purpose same-user completion barrier for the already-owned exit service.
//! No new public listener, persistent capability or general management command.
use super::*;
use std::{
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
};
mod address;
mod client;
use address::Address;

const FRAME: usize = 1024;
const VERSION: u32 = 1;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    pub(super) epoch: String,
    pub(super) resource: String,
    pub(super) generation: String,
    pub(super) executor: DeviceId,
    pub(super) actor: DeviceId,
}
impl Selection {
    fn valid(&self) -> bool {
        khor_protocol::valid_id(&self.epoch)
            && khor_protocol::valid_id(&self.resource)
            && khor_protocol::valid_id(&self.generation)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    version: u32,
    epoch: String,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Ready,
    Retired,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    stage: Stage,
    version: u32,
    epoch: String,
    confirmed: bool,
}
impl Reply {
    fn matches(&self, epoch: &str, stage: Stage) -> bool {
        self.version == VERSION && self.epoch == epoch && self.confirmed && self.stage == stage
    }
}
fn socket(path: &Path) -> Result<std::fs::Metadata> {
    let parent = path.parent().ok_or("exit socket parent missing")?;
    khor_protocol::check_private_dir(parent)?;
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.file_type().is_socket()
        || metadata.mode() & 0o077 != 0
        || metadata.uid() != std::fs::symlink_metadata(parent)?.uid()
    {
        return error("invalid private exit socket");
    }
    Ok(metadata)
}
// Match the existing private framing convention, with a smaller fixed operation bound.
async fn receive<T: serde::de::DeserializeOwned>(stream: &mut UnixStream) -> Result<T> {
    let len = stream.read_u32().await? as usize;
    if len == 0 || len > FRAME {
        return error("exit admin frame limit");
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).await?;
    Ok(serde_json::from_slice(&bytes)?)
}
async fn send(stream: &mut UnixStream, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.is_empty() || bytes.len() > FRAME {
        return error("exit admin frame limit");
    }
    stream.write_u32(bytes.len() as u32).await?;
    stream.write_all(&bytes).await?;
    Ok(())
}

pub(in crate::peer) struct Admin {
    path: PathBuf,
    address: Option<Address>,
    uid: u32,
    device: u64,
    inode: u64,
    listener: std::sync::Mutex<Option<std::os::unix::net::UnixListener>>,
    checks: Arc<Semaphore>,
    state: std::sync::atomic::AtomicU8,
}
struct Serving {
    // Fields drop in declaration order after Drop::drop. The bound listener
    // must close before releasing its owner and unlinking its NFS-backed name.
    listener: UnixListener,
    admin: Arc<Admin>,
    registry: Arc<exit_fence::Registry>,
}
impl Serving {
    fn new(listener: UnixListener, admin: Arc<Admin>, registry: Arc<exit_fence::Registry>) -> Self {
        admin.state.store(1, std::sync::atomic::Ordering::Release);
        Self {
            listener,
            admin,
            registry,
        }
    }
}
impl Drop for Serving {
    fn drop(&mut self) {
        let mut wakes = exit_fence::Wakes::default();
        let _ = self.registry.stop(&mut wakes);
        self.admin
            .state
            .store(2, std::sync::atomic::Ordering::Release);
    }
}
impl Admin {
    pub(super) fn prepare(directory: &Path, epoch: &str) -> Self {
        Self::bind(directory, epoch).unwrap_or_else(|_| {
            eprintln!("exit_administration_unavailable: restart matching owner; if both paths are long, use a shorter TMPDIR without moving business data");
            Self {
            path: PathBuf::new(),
            address: None,
            uid: 0,
            device: 0,
            inode: 0,
            listener: std::sync::Mutex::new(None),
            checks: Arc::new(Semaphore::new(1)),
            state: std::sync::atomic::AtomicU8::new(3),
        }})
    }
    pub(super) fn status(&self) -> ExitAdministrationStatus {
        match self.state.load(std::sync::atomic::Ordering::Acquire) {
            0 => ExitAdministrationStatus::Bound,
            1 => ExitAdministrationStatus::Serving,
            2 => ExitAdministrationStatus::Stopped,
            _ => ExitAdministrationStatus::Unavailable,
        }
    }

    pub(super) async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let permit = self
            .checks
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| "exit administration stopped")?;
        // Cancellation cannot release the actual IO slot before the disk work ends.
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work()
        })
        .await?
    }

    // Called only after acquiring the existing exclusive routing-gateway.lock.
    pub(super) fn bind(directory: &Path, epoch: &str) -> Result<Self> {
        Self::bind_at(directory, epoch, &std::env::temp_dir())
    }
    fn bind_at(directory: &Path, epoch: &str, temporary: &Path) -> Result<Self> {
        let address = Address::allocate(directory, temporary)?;
        let path = address.path.clone();
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {
                socket(&path)?;
                std::fs::remove_file(&path)?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let listener = std::os::unix::net::UnixListener::bind(&path)?;
        let metadata = std::fs::symlink_metadata(&path)?;
        // Own the inode before fallible setup, so failure cannot leave our socket.
        let mut admin = Self {
            path,
            address: Some(address),
            uid: metadata.uid(),
            device: metadata.dev(),
            inode: metadata.ino(),
            listener: std::sync::Mutex::new(Some(listener)),
            checks: Arc::new(Semaphore::new(1)),
            state: std::sync::atomic::AtomicU8::new(0),
        };
        std::fs::set_permissions(&admin.path, std::fs::Permissions::from_mode(0o600))?;
        socket(&admin.path)?;
        admin
            .listener
            .get_mut()
            .map_err(|_| "exit admin poisoned")?
            .as_ref()
            .ok_or("exit listener unavailable")?
            .set_nonblocking(true)?;
        admin
            .address
            .as_mut()
            .ok_or("exit address unavailable")?
            .publish(directory, epoch)?;
        Ok(admin)
    }
}
impl Drop for Admin {
    fn drop(&mut self) {
        // Closing before unlink also avoids an NFS silly-renamed socket keeping
        // the temporary directory nonempty at its one normal removal attempt.
        let listener = match self.listener.get_mut() {
            Ok(listener) => listener,
            Err(poisoned) => poisoned.into_inner(),
        };
        drop(listener.take());
        if self.path.as_os_str().is_empty() {
            return;
        }
        if let Ok(metadata) = std::fs::symlink_metadata(&self.path)
            && metadata.dev() == self.device
            && metadata.ino() == self.inode
        {
            let _ = std::fs::remove_file(&self.path);
        }
        drop(self.address.take());
    }
}
impl PeerHost {
    pub(in crate::peer) fn start_exit_admin(&self, tasks: &mut JoinSet<()>) -> Result<()> {
        let Some(admin) = &self.routing_exit_admin else {
            return Ok(());
        };
        if matches!(
            admin.status(),
            ExitAdministrationStatus::Unavailable | ExitAdministrationStatus::Stopped
        ) {
            return Ok(());
        }
        let listener = admin
            .listener
            .lock()
            .map_err(|_| "exit admin poisoned")?
            .take()
            .ok_or("exit admin already served")?;
        // Construction remains synchronous; register with Tokio only when the
        // actual async owner service starts, not while configuring the owner.
        let listener = match UnixListener::from_std(listener) {
            Ok(listener) => listener,
            Err(_) => {
                admin.state.store(3, std::sync::atomic::Ordering::Release);
                eprintln!(
                    "exit_administration_unavailable: restart the local owner before granting borrowed exits"
                );
                self.routing_exits.stop(&mut exit_fence::Wakes::default())?;
                return Ok(());
            }
        };
        let uid = admin.uid;
        let serving = Serving::new(listener, admin.clone(), self.routing_exits.clone());
        let host = self.clone();
        tasks.spawn(async move {
            accept_requests(host, uid, serving).await;
        });
        Ok(())
    }
    async fn exit_admin_request(&self, stream: &mut UnixStream) -> Result<()> {
        let hello: Hello = receive(stream).await?;
        if hello.version != VERSION || !khor_protocol::valid_id(&hello.epoch) {
            return error("unsupported exit admin protocol");
        }
        let host = self.clone();
        let admin = self
            .routing_exit_admin
            .as_ref()
            .ok_or("exit administration unavailable")?;
        let epoch = admin.blocking(move || host.exit_admin_epoch(true)).await?;
        if epoch != hello.epoch {
            return error("exit admin epoch changed");
        }
        send(
            stream,
            &Reply {
                stage: Stage::Ready,
                version: VERSION,
                epoch: epoch.clone(),
                confirmed: true,
            },
        )
        .await?;
        let selection: Selection = receive(stream).await?;
        if !selection.valid() || selection.epoch != epoch {
            return error("exit admin selection changed");
        }
        let host = self.clone();
        admin
            .blocking(move || host.reconcile_exit(&selection))
            .await?;
        // The file/admin/scope/native locks have all been released before the reply.
        send(
            stream,
            &Reply {
                stage: Stage::Retired,
                version: VERSION,
                epoch,
                confirmed: true,
            },
        )
        .await
    }
}

// The actual listener and its owner share one normal service lifetime.
// Closing the listener precedes publication/socket/directory cleanup.
async fn accept_requests(host: PeerHost, uid: u32, serving: Serving) {
    let capacity = Arc::new(Semaphore::new(4));
    let mut requests = JoinSet::new();
    loop {
        while requests.try_join_next().is_some() {}
        tokio::select! {
            _ = requests.join_next(), if !requests.is_empty() => {},
            next = serving.listener.accept() => {
                let Ok((mut stream, _)) = next else {
                    // One bounded operational label, without OS strings, paths or identities.
                    eprintln!("exit_administration_stopped: borrowed exits disabled");
                    break;
                };
                while requests.try_join_next().is_some() {}
                if requests.len() >= 4 { continue; }
                let Ok(permit) = capacity.clone().try_acquire_owned() else { continue; };
                if stream.peer_cred().map_or(true, |peer| peer.uid() != uid) { continue; }
                let host = host.clone();
                requests.spawn(async move {
                    let _permit = permit;
                    let _ = tokio::time::timeout(REQUEST, host.exit_admin_request(&mut stream)).await;
                });
            }
        }
    }
}

#[cfg(test)]
mod lifecycle_tests;
