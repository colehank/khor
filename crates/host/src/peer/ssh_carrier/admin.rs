//! Fixed-purpose, same-user Unix handoff into the already-owned Gateway.
//! Uses the same private-dir/lock/peer-credential/inode pattern as BrowserAdmin.
use super::*;
use std::{
    fs::File,
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    sync::Mutex,
};

fn directory() -> Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or("SSH carrier needs the current user's home")?;
    Ok(home.join(".khor/rebuild/ssh-carrier"))
}
pub(super) fn prepare_default_directory() -> Result<PathBuf> {
    let directory = directory()?;
    let rebuild = directory
        .parent()
        .ok_or("SSH application directory unavailable")?;
    let khor = rebuild
        .parent()
        .ok_or("SSH application directory unavailable")?;
    khor_protocol::private_dir(khor)?;
    khor_protocol::private_dir(rebuild)?;
    khor_protocol::private_dir(&directory)?;
    Ok(directory)
}
fn check_default_directory() -> Result<PathBuf> {
    let directory = directory()?;
    let rebuild = directory
        .parent()
        .ok_or("SSH application directory unavailable")?;
    let khor = rebuild
        .parent()
        .ok_or("SSH application directory unavailable")?;
    khor_protocol::check_private_dir(khor)?;
    khor_protocol::check_private_dir(rebuild)?;
    khor_protocol::check_private_dir(&directory)?;
    Ok(directory)
}
fn socket(path: &Path) -> Result<std::fs::Metadata> {
    let parent = path.parent().ok_or("SSH local socket parent unavailable")?;
    khor_protocol::check_private_dir(parent)?;
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.file_type().is_socket()
        || metadata.mode() & 0o077 != 0
        || metadata.uid() != std::fs::symlink_metadata(parent)?.uid()
    {
        return error("invalid private SSH carrier socket");
    }
    Ok(metadata)
}
pub struct Admin {
    host: PeerHost,
    listener: Mutex<Option<UnixListener>>,
    path: PathBuf,
    device: u64,
    inode: u64,
    uid: u32,
    owner: File,
}
impl Admin {
    pub(in crate::peer) fn bind(host: PeerHost, directory: &Path) -> Result<Self> {
        khor_protocol::check_private_dir(directory)?;
        let gateway = host
            .terminal
            .as_ref()
            .ok_or("SSH carrier requires the existing terminal Gateway")?;
        khor_protocol::check_private_dir(&gateway.runtime)?;
        if directory.canonicalize()? == gateway.runtime {
            return error("SSH application IPC directory cannot be its Runtime");
        }
        let owner = khor_protocol::lock(&directory.join("owner.lock"))?;
        let path = directory.join("carrier.sock");
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {
                socket(&path)?;
                std::fs::remove_file(&path)?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let listener = std::os::unix::net::UnixListener::bind(&path)?;
        rustix::net::listen(&listener, 8)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let metadata = socket(&path)?;
        Ok(Self {
            host,
            listener: Mutex::new(Some(UnixListener::from_std(listener)?)),
            path,
            device: metadata.dev(),
            inode: metadata.ino(),
            uid: metadata.uid(),
            owner,
        })
    }
    pub(in crate::peer) async fn start(self: Arc<Self>, tasks: &mut JoinSet<()>) -> Result<()> {
        let listener = self
            .listener
            .lock()
            .await
            .take()
            .ok_or("SSH local service already started")?;
        tasks.spawn(async move {
            let _owner = self.clone();
            let mut requests = JoinSet::new();
            let slots = Arc::new(Semaphore::new(8));
            loop {
                tokio::select! {
                    _=requests.join_next(),if !requests.is_empty()=>{},
                    accepted=listener.accept()=> {
                        let Ok((stream,_))=accepted else {break};
                        if stream.peer_cred().map_or(true,|cred|cred.uid()!=self.uid) {continue;}
                        let Ok(permit)=slots.clone().try_acquire_owned() else {continue};
                        let host=self.host.clone();
                        requests.spawn(async move {
                            let _permit=permit;let (reader,writer)=stream.into_split();
                            let _=host.serve_ssh_stream(reader,writer).await;
                        });
                    }
                }
            }
        });
        Ok(())
    }
    pub(in crate::peer) async fn connect_at(directory: &Path) -> Result<UnixStream> {
        khor_protocol::check_private_dir(directory)?;
        let lock = directory.join("owner.lock");
        if !khor_protocol::private_lock_held(&lock)? {
            return error("SSH local service owner is not active");
        }
        let path = directory.join("carrier.sock");
        let before = socket(&path)?;
        let stream = UnixStream::connect(&path).await?;
        let after = socket(&path)?;
        if stream.peer_cred()?.uid() != before.uid()
            || (before.dev(), before.ino()) != (after.dev(), after.ino())
            || !khor_protocol::private_lock_held(&lock)?
        {
            return error("SSH local service instance changed");
        }
        Ok(stream)
    }
    /// Fixed installed stdio entry: no DATA, RUNTIME, destination or command argument.
    pub async fn stdio<R, W>(mut input: R, mut output: W) -> Result<()>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let stream =
            tokio::time::timeout(REQUEST, Self::connect_at(&check_default_directory()?)).await??;
        let (mut reader, mut writer) = stream.into_split();
        // Bounded Tokio copy buffers, fixed nonrenewing maximum lease. Either
        // half ending cancels this handoff; there is no configurable destination.
        tokio::time::timeout(LIFETIME, async {
            tokio::select! {
                result=pump(&mut input,&mut writer)=>{result?;},
                result=pump(&mut reader,&mut output)=>{result?;},
            }
            Result::Ok(())
        })
        .await?
    }
}
async fn pump(
    reader: &mut (impl AsyncRead + Unpin),
    writer: &mut (impl AsyncWrite + Unpin),
) -> Result<()> {
    let mut bytes = [0; 16 * 1024];
    loop {
        let size = reader.read(&mut bytes).await?;
        if size == 0 {
            return Ok(());
        }
        let mut offset = 0;
        let mut progress_until = tokio::time::Instant::now() + REQUEST;
        while offset < size {
            let written =
                tokio::time::timeout_at(progress_until, writer.write(&bytes[offset..size]))
                    .await??;
            if written == 0 {
                return error("SSH stdio write ended without progress");
            }
            offset += written;
            progress_until = tokio::time::Instant::now() + REQUEST;
        }
        // Flush shares the deadline of the last real successful write; polling
        // the same blocked operation never renews this no-progress allowance.
        tokio::time::timeout_at(progress_until, writer.flush()).await??;
    }
}
impl Drop for Admin {
    fn drop(&mut self) {
        if let Ok(metadata) = std::fs::symlink_metadata(&self.path)
            && (metadata.dev(), metadata.ino()) == (self.device, self.inode)
        {
            let _ = std::fs::remove_file(&self.path);
        }
        let _ = self.owner.unlock();
    }
}

#[cfg(test)]
mod tests;
