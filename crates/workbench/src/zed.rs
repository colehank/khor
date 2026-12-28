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
