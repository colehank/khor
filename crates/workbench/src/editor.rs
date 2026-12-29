//! Backend-neutral document state for an embedded editor.
//!
//! The editor widget (Zed or another native view) owns text input and
//! rendering. Khor owns the selected remote resource, the revision used for a
//! save, and the distinction between a confirmed save, a local draft, a remote
//! conflict, and revoked authority.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentTarget {
    pub node: String,
    pub resource: String,
    pub generation: String,
}

impl DocumentTarget {
    pub fn new(node: String, resource: String, generation: String) -> Option<Self> {
        if [node.as_str(), resource.as_str(), generation.as_str()]
            .into_iter()
            .any(str::is_empty)
        {
            return None;
        }
        Some(Self {
            node,
            resource,
            generation,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferState {
    Clean,
    Dirty,
    Conflict,
    Revoked,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteUpdate {
    Ignored,
    Applied,
    Conflict,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteVersion {
    pub revision: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveRequest {
    pub target: DocumentTarget,
    pub expected_revision: String,
    pub content: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveError {
    NotWritable,
    Closed,
    Revoked,
    Conflict,
    StaleTarget,
    StaleConfirmation,
}

/// One selected document and its last confirmed remote revision.
pub struct EditorBuffer {
    target: DocumentTarget,
    revision: String,
    base: String,
    draft: String,
    writable: bool,
    state: BufferState,
    conflict: Option<RemoteVersion>,
}

impl EditorBuffer {
    pub fn open(
        target: DocumentTarget,
        revision: String,
        content: String,
        writable: bool,
    ) -> Option<Self> {
        if revision.is_empty() {
            return None;
        }
        Some(Self {
            target,
            revision,
            base: content.clone(),
            draft: content,
            writable,
            state: BufferState::Clean,
            conflict: None,
        })
    }

    pub fn target(&self) -> &DocumentTarget {
        &self.target
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn content(&self) -> &str {
        &self.draft
    }

    pub fn state(&self) -> BufferState {
        self.state
    }

    pub fn is_dirty(&self) -> bool {
        matches!(self.state, BufferState::Dirty | BufferState::Conflict)
    }

    pub fn conflict(&self) -> Option<&RemoteVersion> {
        self.conflict.as_ref()
    }

    /// Apply local editor input. This never changes the confirmed revision.
    pub fn edit(&mut self, content: String) -> Result<(), SaveError> {
        match self.state {
            BufferState::Closed => return Err(SaveError::Closed),
            BufferState::Revoked => return Err(SaveError::Revoked),
            BufferState::Conflict => return Err(SaveError::Conflict),
            _ if !self.writable => return Err(SaveError::NotWritable),
            _ => {}
        }
        self.draft = content;
        self.state = if self.draft == self.base {
            BufferState::Clean
        } else {
            BufferState::Dirty
        };
        Ok(())
    }

    /// Incorporate a confirmed remote version for this exact target.
    /// A dirty buffer enters conflict and keeps its local draft.
    pub fn observe_remote(
        &mut self,
        target: &DocumentTarget,
        revision: String,
        content: String,
    ) -> Result<RemoteUpdate, SaveError> {
        match self.state {
            BufferState::Closed => return Err(SaveError::Closed),
            BufferState::Revoked => return Err(SaveError::Revoked),
            _ => {}
        }
        self.ensure_target(target)?;
        if revision.is_empty() {
            return Err(SaveError::StaleTarget);
        }
        if revision == self.revision && content == self.base {
            return Ok(RemoteUpdate::Ignored);
        }
        if self.is_dirty() {
            self.conflict = Some(RemoteVersion { revision, content });
            self.state = BufferState::Conflict;
            return Ok(RemoteUpdate::Conflict);
        }
        self.revision = revision;
        self.base = content.clone();
        self.draft = content;
        self.state = BufferState::Clean;
        Ok(RemoteUpdate::Applied)
    }

    /// Create a save request for the owning device.
    pub fn save_request(&self) -> Result<SaveRequest, SaveError> {
        match self.state {
            BufferState::Closed => Err(SaveError::Closed),
            BufferState::Revoked => Err(SaveError::Revoked),
            BufferState::Conflict => Err(SaveError::Conflict),
            BufferState::Clean => Err(SaveError::NotWritable),
            BufferState::Dirty if !self.writable => Err(SaveError::NotWritable),
            BufferState::Dirty => Ok(SaveRequest {
                target: self.target.clone(),
                expected_revision: self.revision.clone(),
                content: self.draft.clone(),
            }),
        }
    }

    /// Confirm that the owner persisted exactly the requested draft.
    pub fn confirm_save(
        &mut self,
        expected_revision: &str,
        committed_revision: String,
        committed_content: String,
    ) -> Result<(), SaveError> {
        if self.state == BufferState::Closed {
            return Err(SaveError::Closed);
        }
        if self.state == BufferState::Revoked {
            return Err(SaveError::Revoked);
        }
        if !self.writable {
            return Err(SaveError::NotWritable);
        }
        if self.state != BufferState::Dirty {
            return Err(if self.state == BufferState::Conflict {
                SaveError::Conflict
            } else {
                SaveError::NotWritable
            });
        }
        if committed_revision.is_empty() || expected_revision != self.revision {
            return Err(SaveError::StaleTarget);
        }
        if self.draft != committed_content {
            return Err(SaveError::StaleConfirmation);
        }
        self.revision = committed_revision;
        self.base = committed_content;
        self.state = BufferState::Clean;
        self.conflict = None;
        Ok(())
    }

    /// Keep the local draft after inspecting the remote conflict.
    pub fn keep_local(&mut self) -> Result<(), SaveError> {
        if self.state != BufferState::Conflict {
            return Err(SaveError::Conflict);
        }
        // The user reviewed this exact revision. A later save must compare
        // against it and still reject any subsequent edit on the executor.
        let remote = self.conflict.take().ok_or(SaveError::Conflict)?;
        self.revision = remote.revision;
        self.base = remote.content;
        self.state = if self.base == self.draft {
            BufferState::Clean
        } else {
            BufferState::Dirty
        };
        Ok(())
    }

    /// Replace the draft with the remote version selected by the user.
    pub fn accept_remote(&mut self) -> Result<(), SaveError> {
        let remote = self.conflict.take().ok_or(SaveError::Conflict)?;
        self.revision = remote.revision;
        self.base = remote.content.clone();
        self.draft = remote.content;
        self.state = BufferState::Clean;
        Ok(())
    }

    pub fn revoke(&mut self) {
        self.conflict = None;
        self.state = BufferState::Revoked;
    }

    pub fn close(&mut self) {
        self.conflict = None;
        self.state = BufferState::Closed;
    }

    fn ensure_target(&self, target: &DocumentTarget) -> Result<(), SaveError> {
        if &self.target == target {
            Ok(())
        } else {
            Err(SaveError::StaleTarget)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> DocumentTarget {
        DocumentTarget::new("node".into(), "file".into(), "generation".into()).unwrap()
    }

    #[test]
    fn confirmed_save_is_the_only_way_to_clear_a_dirty_buffer() {
        let mut buffer = EditorBuffer::open(target(), "r1".into(), "old".into(), true).unwrap();
        buffer.edit("new".into()).unwrap();
        let request = buffer.save_request().unwrap();
        assert_eq!(request.expected_revision, "r1");
        assert_eq!(request.content, "new");
        assert_eq!(buffer.state(), BufferState::Dirty);
        buffer
            .confirm_save("r1", "r2".into(), "new".into())
            .unwrap();
        assert_eq!(buffer.state(), BufferState::Clean);
        assert_eq!(buffer.revision(), "r2");
    }

    #[test]
    fn remote_change_keeps_local_draft_and_enters_conflict() {
        let selected = target();
        let mut buffer =
            EditorBuffer::open(selected.clone(), "r1".into(), "old".into(), true).unwrap();
        buffer.edit("local".into()).unwrap();
        assert_eq!(
            buffer
                .observe_remote(&selected, "r2".into(), "remote".into())
                .unwrap(),
            RemoteUpdate::Conflict
        );
        assert_eq!(buffer.content(), "local");
        assert_eq!(buffer.base(), "old");
        assert_eq!(buffer.state(), BufferState::Conflict);
        assert_eq!(buffer.save_request(), Err(SaveError::Conflict));
        assert_eq!(buffer.conflict().unwrap().revision, "r2");
        assert_eq!(buffer.conflict().unwrap().content, "remote");
        assert_eq!(
            buffer.confirm_save("r1", "r3".into(), "local".into()),
            Err(SaveError::Conflict)
        );
        buffer.keep_local().unwrap();
        assert_eq!(buffer.state(), BufferState::Dirty);
        buffer.accept_remote().unwrap_err();
    }

    #[test]
    fn accepting_remote_conflict_updates_the_confirmed_revision() {
        let selected = target();
        let mut buffer =
            EditorBuffer::open(selected.clone(), "r1".into(), "old".into(), true).unwrap();
        buffer.edit("local".into()).unwrap();
        buffer
            .observe_remote(&selected, "r2".into(), "remote".into())
            .unwrap();
        // Keep-local is explicit and leaves a writable dirty buffer.
        buffer.keep_local().unwrap();
        assert_eq!(buffer.save_request().unwrap().content, "local");
        assert_eq!(buffer.save_request().unwrap().expected_revision, "r2");
        assert_eq!(buffer.base(), "remote");
        // A fresh conflict can be resolved by accepting the remote version.
        buffer
            .observe_remote(&selected, "r3".into(), "remote-2".into())
            .unwrap();
        buffer.accept_remote().unwrap();
        assert_eq!(buffer.state(), BufferState::Clean);
        assert_eq!(buffer.revision(), "r3");
        assert_eq!(buffer.content(), "remote-2");
    }

    #[test]
    fn stale_confirmation_cannot_mark_newer_input_saved() {
        let mut buffer = EditorBuffer::open(target(), "r1".into(), "old".into(), true).unwrap();
        buffer.edit("first".into()).unwrap();
        let request = buffer.save_request().unwrap();
        buffer.edit("second".into()).unwrap();
        assert_eq!(
            buffer.confirm_save(&request.expected_revision, "r2".into(), "first".into()),
            Err(SaveError::StaleConfirmation)
        );
        assert_eq!(buffer.content(), "second");
        assert_eq!(buffer.state(), BufferState::Dirty);
    }

    #[test]
    fn updates_for_a_different_generation_are_rejected() {
        let selected = target();
        let other = DocumentTarget::new("node".into(), "file".into(), "next".into()).unwrap();
        let mut buffer = EditorBuffer::open(selected, "r1".into(), "old".into(), true).unwrap();
        assert_eq!(
            buffer.observe_remote(&other, "r2".into(), "remote".into()),
            Err(SaveError::StaleTarget)
        );
        assert_eq!(buffer.content(), "old");
        assert_eq!(buffer.state(), BufferState::Clean);
    }

    #[test]
    fn revoked_or_closed_buffers_reject_edits_and_saves() {
        let mut buffer = EditorBuffer::open(target(), "r1".into(), "old".into(), true).unwrap();
        buffer.revoke();
        assert_eq!(buffer.edit("new".into()), Err(SaveError::Revoked));
        assert_eq!(buffer.save_request(), Err(SaveError::Revoked));
        assert_eq!(
            buffer.observe_remote(&target(), "r2".into(), "new".into()),
            Err(SaveError::Revoked)
        );
        assert_eq!(buffer.content(), "old");
        buffer.close();
        assert_eq!(buffer.edit("new".into()), Err(SaveError::Closed));
        assert_eq!(buffer.save_request(), Err(SaveError::Closed));
        assert_eq!(
            buffer.observe_remote(&target(), "r2".into(), "new".into()),
            Err(SaveError::Closed)
        );
        assert_eq!(buffer.content(), "old");
    }
}
