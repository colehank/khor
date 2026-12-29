//! Private native management over ordinary bounded HTTP, not another public identity endpoint.
use super::*;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use tokio::net::{UnixListener, UnixStream};

fn private_directory(path: &Path) -> Result<()> {
    khor_protocol::check_private_dir(path)?;
    Ok(())
}
fn private_socket(path: &Path) -> Result<std::fs::Metadata> {
    let m = std::fs::symlink_metadata(path)?;
    if !m.file_type().is_socket()
        || m.mode() & 0o077 != 0
        || m.uid()
            != std::fs::symlink_metadata(path.parent().ok_or("missing task directory")?)?.uid()
    {
        return error("invalid private task management socket");
    }
    Ok(m)
}
pub(super) struct Listener {
    path: PathBuf,
    uid: u32,
    device: u64,
    inode: u64,
    listener: std::sync::Mutex<Option<UnixListener>>,
}
impl Listener {
    pub(super) fn bind(directory: &Path) -> Result<Self> {
        private_directory(directory)?;
        let path = directory.join("admin.sock");
        // The caller already holds the sole database writer. A previous crashed owner's
        // socket can be removed only if it is still a private, same-user socket.
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {
                private_socket(&path)?;
                std::fs::remove_file(&path)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let listener = std::os::unix::net::UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let m = private_socket(&path)?;
        Ok(Self {
            path,
            uid: m.uid(),
            device: m.dev(),
            inode: m.ino(),
            listener: std::sync::Mutex::new(Some(UnixListener::from_std(listener)?)),
        })
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        if let Ok(m) = std::fs::symlink_metadata(&self.path)
            && m.dev() == self.device
            && m.ino() == self.inode
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
impl PeerHost {
    pub(in crate::peer) fn start_task_admin(&self, tasks: &mut JoinSet<()>) -> Result<()> {
        let Some(service) = &self.tasks else {
            return Ok(());
        };
        let Some(listener) = service
            .admin
            .listener
            .lock()
            .map_err(|_| "task admin poisoned")?
            .take()
        else {
            return error("task admin already served");
        };
        let owner = service.admin.uid;
        let host = self.clone();
        tasks.spawn(async move {
            let slots=Arc::new(Semaphore::new(4));let mut requests=JoinSet::new();
            loop {
                tokio::select! {
                    _=requests.join_next(),if !requests.is_empty()=>{},
                    next=listener.accept()=> {
                        let Ok((stream,_))=next else {break;};
                        let Ok(permit)=slots.clone().try_acquire_owned() else {continue;};
                        if stream.peer_cred().map_or(true,|cred|cred.uid()!=owner) {continue;}
                        let host=host.clone();
                        requests.spawn(async move {
                            let _permit=permit;
                            let service=service_fn(move|request:Request<Incoming>| {
                                let host=host.clone();async move {
                                    let reply=async {
                                        if request.method()!=hyper::Method::POST||request.uri().path()!="/tasks"||request.uri().query().is_some() {return error("unsupported task admin operation");}
                                        let bytes=Limited::new(request.into_body(),128*1024).collect().await?.to_bytes();
                                        let action:TaskAction=serde_json::from_slice(&bytes)?;
                                        Ok(TaskReply::from_result(action.request(),host.task_action(None,action).await))
                                    }.await.unwrap_or_else(|_|TaskReply::unknown(None));
                                    Ok::<_,Infallible>(response(StatusCode::OK,serde_json::to_vec(&reply).unwrap_or_default()))
                                }
                            });
                            let http=hyper::server::conn::http1::Builder::new().keep_alive(false).max_buf_size(8192).max_headers(16).serve_connection(TokioIo::new(stream),service);
                            let _=tokio::time::timeout(REQUEST,http).await;
                        });
                    }
                }
            }
        });
        Ok(())
    }
}
pub struct TaskAdmin;
impl TaskAdmin {
    pub async fn request(directory: &Path, action: &TaskAction) -> TaskReply {
        if action.requires_review()
            && let Some(reply) = Self::once(directory, &TaskAction::Info)
                .await
                .review_preflight(action)
        {
            return reply;
        }
        Self::once(directory, action).await
    }
    async fn once(directory: &Path, action: &TaskAction) -> TaskReply {
        let tag = action.request();
        let result = tokio::time::timeout(REQUEST, async {
            private_directory(directory)?;
            let path = directory.join("admin.sock");
            private_socket(&path)?;
            let stream = UnixStream::connect(path).await?;
            if stream.peer_cred()?.uid() != std::fs::symlink_metadata(directory)?.uid() {
                return error("task management owner mismatch");
            }
            let (mut sender, driver) =
                hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
            let _driver = ScopedTask(tokio::spawn(driver));
            let request = Request::post("/tasks")
                .header("host", "local")
                .header("connection", "close")
                .body(Full::new(Bytes::from(serde_json::to_vec(action)?)))?;
            let reply = sender.send_request(request).await?;
            if reply.status() != StatusCode::OK {
                return error("task management denied");
            }
            let bytes = Limited::new(reply.into_body(), BODY)
                .collect()
                .await?
                .to_bytes();
            Ok::<TaskReply, Box<dyn std::error::Error + Send + Sync>>(serde_json::from_slice(
                &bytes,
            )?)
        })
        .await;
        match result {
            Ok(Ok(reply)) if reply.request == tag => reply,
            _ => TaskReply::unknown(tag),
        }
    }
}
