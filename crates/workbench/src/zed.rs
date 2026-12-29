//! Zed editor boundary for files owned by an execution device.
//!
//! This module intentionally contains no filesystem or process access. A Zed
//! or GPUI view keeps an [`EditorBuffer`] for input and rendering, while every
//! repository operation is delegated to [`ZedRemoteWorkspace`]. Implementors
//! of that trait are responsible for authenticated RPC on the execution
//! device. The access device therefore never opens a local path as a stand-in
//! for a remote file.

use crate::editor::{
    DocumentTarget, EditorBuffer, RemoteUpdate, RemoteVersion, SaveError, SaveRequest,
};
use std::{future::Future, pin::Pin};

/// Operations that must execute in the selected repository on the remote
/// device. The target includes the node and incarnation, so an implementation
/// can reject a stale or cross-device request before touching a file.
pub trait ZedRemoteWorkspace {
    type Error;

    /// Node that owns this authenticated workspace session.
    fn execution_node(&self) -> &str;

    /// Read a file and its revision from the execution device.
    fn open_file(
        &mut self,
        target: &DocumentTarget,
        writable: bool,
    ) -> Result<RemoteVersion, Self::Error>;

    /// Persist a draft on the execution device after checking its expected
    /// revision there. A stale revision must be returned as an error without
    /// overwriting the file.
    fn save_file(&mut self, request: &SaveRequest) -> Result<RemoteVersion, Self::Error>;

    /// Compute a Git diff on the execution device. The returned patch is
    /// already scoped to the selected target and must not be produced from an
    /// access-device checkout.
    fn diff_file(&mut self, target: &DocumentTarget) -> Result<String, Self::Error>;
}

/// Future type used by the asynchronous remote-workspace boundary.
///
/// The workbench deliberately owns no executor. A host adapter can return a
/// future backed by its authenticated routing client, while GPUI or another
/// caller decides where to poll it. Requests carry owned targets so a view can
/// release its local borrow before waiting on the network.
pub type ZedRemoteFuture<'a, T, E> = Pin<Box<dyn Future<Output = Result<T, E>> + 'a>>;

/// Asynchronous counterpart to [`ZedRemoteWorkspace`] for the real transport.
///
/// This is a narrow, headless contract. Implementors must perform every
/// operation on the selected execution device and must retain the remote lease
/// internally until [`AsyncZedAdapter::close`] calls `release`. The workbench
/// still does not know about a filesystem path, a socket, or an executor.
pub trait AsyncZedRemoteWorkspace {
    type Error;

    /// Node that owns this authenticated workspace session.
    fn execution_node(&self) -> &str;

    /// Read a file and its revision from the execution device.
    fn open_file(
        &mut self,
        target: DocumentTarget,
        writable: bool,
    ) -> ZedRemoteFuture<'_, RemoteVersion, Self::Error>;

    /// Check the existing lease without re-opening, writing, or renewing it.
    fn check_lease(&self) -> ZedRemoteFuture<'_, (), Self::Error>;

    /// Persist a draft after the execution device checks its expected revision.
    fn save_file(
        &mut self,
        request: SaveRequest,
    ) -> ZedRemoteFuture<'_, RemoteVersion, Self::Error>;

    /// Compute a Git diff on the execution device.
    fn diff_file(&mut self, target: DocumentTarget) -> ZedRemoteFuture<'_, String, Self::Error>;

    /// Release the remote document lease. This is explicit because `Drop`
    /// cannot await the authenticated RPC.
    fn release(&mut self, target: DocumentTarget) -> ZedRemoteFuture<'_, (), Self::Error>;
}

/// Errors at the adapter boundary. Backend errors retain their concrete type
/// so the transport can expose its own authenticated RPC diagnostics.
#[derive(Debug)]
pub enum ZedAdapterError<E> {
    Remote(E),
    Editor(SaveError),
    InvalidRemoteVersion,
    ExecutionDeviceMismatch,
}

/// A single Zed document view backed by one execution-device workspace.
///
/// `EditorBuffer` is an ephemeral view model for the editor widget. It is not
/// a local checkout. Open, save, refresh and diff all cross the injected
/// [`ZedRemoteWorkspace`] boundary.
pub struct ZedAdapter<W> {
    workspace: W,
    buffer: EditorBuffer,
    writable: bool,
}

/// Async transport-backed document view for Zed or GPUI.
///
/// `AsyncZedAdapter` mirrors [`ZedAdapter`] without blocking an executor
/// thread. It owns the same ephemeral draft state and enforces the same node
/// checks. Call [`Self::close`] when the view is closed or its grant is
/// revoked. A successful close is idempotent and releases the remote lease
/// exactly once.
pub struct AsyncZedAdapter<W> {
    workspace: W,
    buffer: EditorBuffer,
    writable: bool,
    closed: bool,
}

impl<W: AsyncZedRemoteWorkspace> AsyncZedAdapter<W> {
    /// Open one remote file through the asynchronous transport.
    pub async fn open(
        mut workspace: W,
        target: DocumentTarget,
        writable: bool,
    ) -> Result<Self, ZedAdapterError<W::Error>> {
        Self::check_node(&workspace, &target)?;
        let remote = workspace
            .open_file(target.clone(), writable)
            .await
            .map_err(ZedAdapterError::Remote)?;
        let buffer = EditorBuffer::open(target, remote.revision, remote.content, writable)
            .ok_or(ZedAdapterError::InvalidRemoteVersion)?;
        Ok(Self {
            workspace,
            buffer,
            writable,
            closed: false,
        })
    }

    /// The backend-neutral buffer consumed by a future Zed/GPUI view.
    pub fn buffer(&self) -> &EditorBuffer {
        &self.buffer
    }

    /// Apply editor input without touching an access-device file.
    pub fn edit(&mut self, content: String) -> Result<(), SaveError> {
        self.buffer.edit(content)
    }

    /// Re-read the selected file while preserving a dirty draft as a conflict.
    pub async fn refresh(&mut self) -> Result<RemoteUpdate, ZedAdapterError<W::Error>> {
        self.ensure_open()?;
        let target = self.buffer.target().clone();
        Self::check_node(&self.workspace, &target)?;
        let remote = self
            .workspace
            .open_file(target.clone(), self.writable)
            .await
            .map_err(ZedAdapterError::Remote)?;
        self.buffer
            .observe_remote(&target, remote.revision, remote.content)
            .map_err(ZedAdapterError::Editor)
    }

    /// Check the current lease without affecting pending edits.
    pub async fn check_lease(&self) -> Result<(), ZedAdapterError<W::Error>> {
        self.ensure_open()?;
        self.workspace
            .check_lease()
            .await
            .map_err(ZedAdapterError::Remote)
    }

    /// Resolve the reviewed conflict locally. Persisting a retained draft
    /// still requires a separate explicit save with the reviewed revision.
    pub fn keep_local(&mut self) -> Result<(), SaveError> {
        self.buffer.keep_local()
    }

    pub fn accept_remote(&mut self) -> Result<(), SaveError> {
        self.buffer.accept_remote()
    }

    /// Save the current draft through the execution-device transport.
    pub async fn save(&mut self) -> Result<RemoteVersion, ZedAdapterError<W::Error>> {
        let request = self
            .buffer
            .save_request()
            .map_err(ZedAdapterError::Editor)?;
        Self::check_node(&self.workspace, &request.target)?;
        let remote = self
            .workspace
            .save_file(request.clone())
            .await
            .map_err(ZedAdapterError::Remote)?;
        self.buffer
            .confirm_save(
                &request.expected_revision,
                remote.revision.clone(),
                remote.content.clone(),
            )
            .map_err(ZedAdapterError::Editor)?;
        Ok(remote)
    }

    /// Compute a Git diff on the execution device.
    pub async fn diff(&mut self) -> Result<String, ZedAdapterError<W::Error>> {
        self.ensure_open()?;
        let target = self.buffer.target().clone();
        Self::check_node(&self.workspace, &target)?;
        self.workspace
            .diff_file(target)
            .await
            .map_err(ZedAdapterError::Remote)
    }

    /// Release the remote lease. A failed release leaves the adapter open so a
    /// caller can retry, while a successful release is idempotent.
    pub async fn close(&mut self) -> Result<(), ZedAdapterError<W::Error>> {
        if self.closed {
            return Ok(());
        }
        let target = self.buffer.target().clone();
        Self::check_node(&self.workspace, &target)?;
        self.workspace
            .release(target)
            .await
            .map_err(ZedAdapterError::Remote)?;
        self.buffer.close();
        self.closed = true;
        Ok(())
    }

    /// Mark the local view revoked after the host reports an authorization
    /// change. The caller can still invoke [`Self::close`] to release its
    /// remote lease, but no edit or save can be accepted locally.
    pub fn revoke(&mut self) {
        self.buffer.revoke();
    }

    fn check_node(workspace: &W, target: &DocumentTarget) -> Result<(), ZedAdapterError<W::Error>> {
        if workspace.execution_node() == target.node {
            Ok(())
        } else {
            Err(ZedAdapterError::ExecutionDeviceMismatch)
        }
    }

    fn ensure_open(&self) -> Result<(), ZedAdapterError<W::Error>> {
        if self.closed || self.buffer.state() == crate::editor::BufferState::Closed {
            return Err(ZedAdapterError::Editor(SaveError::Closed));
        }
        if self.buffer.state() == crate::editor::BufferState::Revoked {
            return Err(ZedAdapterError::Editor(SaveError::Revoked));
        }
        Ok(())
    }
}

impl<W: ZedRemoteWorkspace> ZedAdapter<W> {
    /// Open one remote file. No access-device path is accepted or resolved.
    pub fn open(
        mut workspace: W,
        target: DocumentTarget,
        writable: bool,
    ) -> Result<Self, ZedAdapterError<W::Error>> {
        Self::check_node(&workspace, &target)?;
        let remote = workspace
            .open_file(&target, writable)
            .map_err(ZedAdapterError::Remote)?;
        let buffer = EditorBuffer::open(target, remote.revision, remote.content, writable)
            .ok_or(ZedAdapterError::InvalidRemoteVersion)?;
        Ok(Self {
            workspace,
            buffer,
            writable,
        })
    }

    /// The backend-neutral buffer consumed by a future Zed/GPUI view.
    pub fn buffer(&self) -> &EditorBuffer {
        &self.buffer
    }

    /// Apply editor input to the view model. This never writes an access-device
    /// file. Persistence remains an explicit [`Self::save`] call.
    pub fn edit(&mut self, content: String) -> Result<(), SaveError> {
        self.buffer.edit(content)
    }

    /// Re-read the selected file from the execution device. Dirty local input
    /// is retained by `EditorBuffer` as a conflict instead of being replaced.
    pub fn refresh(&mut self) -> Result<RemoteUpdate, ZedAdapterError<W::Error>> {
        let target = self.buffer.target().clone();
        Self::check_node(&self.workspace, &target)?;
        let remote = self
            .workspace
            .open_file(&target, self.writable)
            .map_err(ZedAdapterError::Remote)?;
        self.buffer
            .observe_remote(&target, remote.revision, remote.content)
            .map_err(ZedAdapterError::Editor)
    }

    /// Save the current draft on the execution device and confirm the exact
    /// committed content. A remote stale-revision error leaves the draft dirty.
    pub fn save(&mut self) -> Result<RemoteVersion, ZedAdapterError<W::Error>> {
        let request = self
            .buffer
            .save_request()
            .map_err(ZedAdapterError::Editor)?;
        Self::check_node(&self.workspace, &request.target)?;
        let remote = self
            .workspace
            .save_file(&request)
            .map_err(ZedAdapterError::Remote)?;
        self.buffer
            .confirm_save(
                &request.expected_revision,
                remote.revision.clone(),
                remote.content.clone(),
            )
            .map_err(ZedAdapterError::Editor)?;
        Ok(remote)
    }

    /// Compute a Git diff on the execution device for the selected file.
    pub fn diff(&mut self) -> Result<String, ZedAdapterError<W::Error>> {
        let target = self.buffer.target().clone();
        Self::check_node(&self.workspace, &target)?;
        self.workspace
            .diff_file(&target)
            .map_err(ZedAdapterError::Remote)
    }

    fn check_node(workspace: &W, target: &DocumentTarget) -> Result<(), ZedAdapterError<W::Error>> {
        if workspace.execution_node() == target.node {
            Ok(())
        } else {
            Err(ZedAdapterError::ExecutionDeviceMismatch)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Call {
        Open {
            target: DocumentTarget,
            writable: bool,
        },
        Save(SaveRequest),
        Diff(DocumentTarget),
        Release(DocumentTarget),
    }

    #[derive(Clone)]
    struct FakeRemote {
        node: String,
        state: Arc<Mutex<RemoteState>>,
        calls: Arc<Mutex<Vec<Call>>>,
    }

    #[derive(Clone)]
    struct RemoteState {
        revision: String,
        content: String,
    }

    impl FakeRemote {
        fn new() -> Self {
            Self {
                node: "node".into(),
                state: Arc::new(Mutex::new(RemoteState {
                    revision: "r1".into(),
                    content: "base\n".into(),
                })),
                calls: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn set_remote(&self, revision: &str, content: &str) {
            let mut state = self.state.lock().unwrap();
            state.revision = revision.into();
            state.content = content.into();
        }

        fn target() -> DocumentTarget {
            DocumentTarget::new("node".into(), "repo/README.md".into(), "generation".into())
                .unwrap()
        }
    }

    impl ZedRemoteWorkspace for FakeRemote {
        type Error = &'static str;

        fn execution_node(&self) -> &str {
            &self.node
        }

        fn open_file(
            &mut self,
            target: &DocumentTarget,
            writable: bool,
        ) -> Result<RemoteVersion, Self::Error> {
            self.calls.lock().unwrap().push(Call::Open {
                target: target.clone(),
                writable,
            });
            let state = self.state.lock().unwrap();
            Ok(RemoteVersion {
                revision: state.revision.clone(),
                content: state.content.clone(),
            })
        }

        fn save_file(&mut self, request: &SaveRequest) -> Result<RemoteVersion, Self::Error> {
            self.calls.lock().unwrap().push(Call::Save(request.clone()));
            let mut state = self.state.lock().unwrap();
            if request.expected_revision != state.revision {
                return Err("stale remote revision");
            }
            state.content = request.content.clone();
            state.revision = format!("{}+saved", request.expected_revision);
            Ok(RemoteVersion {
                revision: state.revision.clone(),
                content: state.content.clone(),
            })
        }

        fn diff_file(&mut self, target: &DocumentTarget) -> Result<String, Self::Error> {
            self.calls.lock().unwrap().push(Call::Diff(target.clone()));
            Ok("diff --git a/repo/README.md b/repo/README.md\n+remote\n".into())
        }
    }

    impl AsyncZedRemoteWorkspace for FakeRemote {
        type Error = &'static str;

        fn execution_node(&self) -> &str {
            &self.node
        }

        fn open_file(
            &mut self,
            target: DocumentTarget,
            writable: bool,
        ) -> ZedRemoteFuture<'_, RemoteVersion, Self::Error> {
            self.calls
                .lock()
                .unwrap()
                .push(Call::Open { target, writable });
            let state = self.state.lock().unwrap().clone();
            Box::pin(std::future::ready(Ok(RemoteVersion {
                revision: state.revision,
                content: state.content,
            })))
        }

        fn check_lease(&self) -> ZedRemoteFuture<'_, (), Self::Error> {
            Box::pin(std::future::ready(Ok(())))
        }

        fn save_file(
            &mut self,
            request: SaveRequest,
        ) -> ZedRemoteFuture<'_, RemoteVersion, Self::Error> {
            self.calls.lock().unwrap().push(Call::Save(request.clone()));
            let mut state = self.state.lock().unwrap();
            if request.expected_revision != state.revision {
                return Box::pin(std::future::ready(Err("stale remote revision")));
            }
            state.content = request.content;
            state.revision = format!("{}+saved", request.expected_revision);
            Box::pin(std::future::ready(Ok(RemoteVersion {
                revision: state.revision.clone(),
                content: state.content.clone(),
            })))
        }

        fn diff_file(
            &mut self,
            target: DocumentTarget,
        ) -> ZedRemoteFuture<'_, String, Self::Error> {
            self.calls.lock().unwrap().push(Call::Diff(target));
            Box::pin(std::future::ready(Ok(
                "diff --git a/repo/README.md b/repo/README.md\n+remote\n".into(),
            )))
        }

        fn release(&mut self, target: DocumentTarget) -> ZedRemoteFuture<'_, (), Self::Error> {
            self.calls.lock().unwrap().push(Call::Release(target));
            Box::pin(std::future::ready(Ok(())))
        }
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        use std::task::{Context, Poll, Waker};
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        let mut future = std::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(output) => return output,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }

    #[test]
    fn remote_open_edit_save_and_diff_stay_on_execution_workspace() {
        let remote = FakeRemote::new();
        let calls = remote.calls.clone();
        let target = FakeRemote::target();
        let mut adapter = ZedAdapter::open(remote, target.clone(), true).unwrap();
        adapter.edit("remote\n".into()).unwrap();
        let saved = adapter.save().unwrap();
        assert_eq!(saved.content, "remote\n");
        assert_eq!(
            adapter.diff().unwrap(),
            "diff --git a/repo/README.md b/repo/README.md\n+remote\n"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                Call::Open {
                    target,
                    writable: true,
                },
                Call::Save(SaveRequest {
                    target: FakeRemote::target(),
                    expected_revision: "r1".into(),
                    content: "remote\n".into(),
                }),
                Call::Diff(FakeRemote::target()),
            ]
        );
    }

    #[test]
    fn stale_remote_save_keeps_the_draft_dirty() {
        let remote = FakeRemote::new();
        let mut adapter = ZedAdapter::open(remote.clone(), FakeRemote::target(), true).unwrap();
        adapter.edit("local\n".into()).unwrap();
        remote.set_remote("r2", "outside\n");
        assert!(matches!(
            adapter.save(),
            Err(ZedAdapterError::Remote("stale remote revision"))
        ));
        assert_eq!(adapter.buffer().content(), "local\n");
        assert_eq!(adapter.buffer().state(), crate::editor::BufferState::Dirty);
    }

    #[test]
    fn remote_refresh_enters_conflict_without_losing_local_draft() {
        let remote = FakeRemote::new();
        let mut adapter = ZedAdapter::open(remote.clone(), FakeRemote::target(), true).unwrap();
        adapter.edit("local\n".into()).unwrap();
        remote.set_remote("r2", "remote\n");
        assert_eq!(adapter.refresh().unwrap(), RemoteUpdate::Conflict);
        assert_eq!(
            adapter.buffer().state(),
            crate::editor::BufferState::Conflict
        );
        assert_eq!(adapter.buffer().content(), "local\n");
        assert_eq!(adapter.buffer().conflict().unwrap().revision, "r2");
    }

    #[test]
    fn async_transport_round_trip_releases_remote_lease_once() {
        let remote = FakeRemote::new();
        let calls = remote.calls.clone();
        let target = FakeRemote::target();
        let mut adapter = block_on(AsyncZedAdapter::open(remote, target.clone(), true)).unwrap();
        adapter.edit("async\n".into()).unwrap();
        assert_eq!(block_on(adapter.save()).unwrap().content, "async\n");
        assert!(block_on(adapter.diff()).unwrap().contains("+remote"));
        block_on(adapter.close()).unwrap();
        block_on(adapter.close()).unwrap();
        assert!(matches!(
            block_on(adapter.diff()),
            Err(ZedAdapterError::Editor(SaveError::Closed))
        ));
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                Call::Open {
                    target: target.clone(),
                    writable: true,
                },
                Call::Save(SaveRequest {
                    target: target.clone(),
                    expected_revision: "r1".into(),
                    content: "async\n".into(),
                }),
                Call::Diff(target.clone()),
                Call::Release(target),
            ]
        );
    }

    #[test]
    fn conflict_choices_never_dispatch_and_another_remote_edit_still_wins() {
        let remote = FakeRemote::new();
        let mut adapter = block_on(AsyncZedAdapter::open(
            remote.clone(),
            FakeRemote::target(),
            true,
        ))
        .unwrap();
        adapter.edit("local".into()).unwrap();
        remote.set_remote("r2", "outside");
        assert_eq!(block_on(adapter.refresh()).unwrap(), RemoteUpdate::Conflict);
        adapter.keep_local().unwrap();
        assert_eq!(adapter.buffer().content(), "local");
        assert_eq!(adapter.buffer().revision(), "r2");
        assert_eq!(remote.calls.lock().unwrap().len(), 2);
        remote.set_remote("r3", "later");
        assert!(matches!(
            block_on(adapter.save()),
            Err(ZedAdapterError::Remote(_))
        ));
        assert_eq!(block_on(adapter.refresh()).unwrap(), RemoteUpdate::Conflict);
        adapter.keep_local().unwrap();
        assert_eq!(block_on(adapter.save()).unwrap().revision, "r3+saved");
        adapter.edit("second".into()).unwrap();
        remote.set_remote("r4", "remote");
        assert_eq!(block_on(adapter.refresh()).unwrap(), RemoteUpdate::Conflict);
        adapter.accept_remote().unwrap();
        assert_eq!(adapter.buffer().content(), "remote");
        assert_eq!(adapter.buffer().state(), crate::editor::BufferState::Clean);
        assert_eq!(remote.calls.lock().unwrap().len(), 6);
    }

    #[test]
    fn a_read_only_view_rejects_edits_and_saves_before_dispatch() {
        let remote = FakeRemote::new();
        let mut adapter = block_on(AsyncZedAdapter::open(
            remote.clone(),
            FakeRemote::target(),
            false,
        ))
        .unwrap();
        assert_eq!(adapter.edit("changed".into()), Err(SaveError::NotWritable));
        assert!(matches!(
            block_on(adapter.save()),
            Err(ZedAdapterError::Editor(SaveError::NotWritable))
        ));
        assert_eq!(adapter.buffer().content(), "base\n");
        assert_eq!(remote.calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn async_transport_rejects_wrong_node_before_rpc() {
        let remote = FakeRemote::new();
        let calls = remote.calls.clone();
        let target =
            DocumentTarget::new("other".into(), "repo/README.md".into(), "generation".into())
                .unwrap();
        assert!(matches!(
            block_on(AsyncZedAdapter::open(remote, target, true)),
            Err(ZedAdapterError::ExecutionDeviceMismatch)
        ));
        assert!(calls.lock().unwrap().is_empty());
    }

    #[test]
    fn async_transport_revocation_blocks_refresh_but_still_releases() {
        let remote = FakeRemote::new();
        let calls = remote.calls.clone();
        let target = FakeRemote::target();
        let mut adapter = block_on(AsyncZedAdapter::open(remote, target, true)).unwrap();
        adapter.revoke();
        assert!(matches!(
            block_on(adapter.refresh()),
            Err(ZedAdapterError::Editor(SaveError::Revoked))
        ));
        assert!(matches!(
            adapter.edit("blocked\n".into()),
            Err(SaveError::Revoked)
        ));
        block_on(adapter.close()).unwrap();
        assert!(matches!(
            calls.lock().unwrap().last(),
            Some(Call::Release(_))
        ));
    }

    #[test]
    fn a_different_execution_node_is_rejected_before_remote_io() {
        let remote = FakeRemote::new();
        let calls = remote.calls.clone();
        let target =
            DocumentTarget::new("other-node".into(), "README.md".into(), "generation".into())
                .unwrap();
        assert!(matches!(
            ZedAdapter::open(remote, target, true),
            Err(ZedAdapterError::ExecutionDeviceMismatch)
        ));
        assert!(calls.lock().unwrap().is_empty());
    }
}
