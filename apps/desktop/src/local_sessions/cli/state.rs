//! Presentation transitions for one immutable CLI record source, not PTY authority.
use super::*;
use khor_protocol::CliTranscriptEvent;
use std::collections::VecDeque;
const BYTES: usize = 256 * 1024;
const RECORDS: usize = 512;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advance {
    Ignored,
    Unchanged,
    Changed,
    Revoked,
}
pub struct CliStream {
    binding: CliObservationBinding,
    pub epoch: u64,
    pub revision: Option<u64>,
    pub cursor: Option<u64>,
    pub end: u64,
    pub retired: bool,
    pub visible: bool,
    pub confirmed: bool,
    pub phase: CliReadState,
    pub gap: bool,
    pub has_snapshot: bool,
    records: VecDeque<(CliTranscriptEvent, usize)>,
    bytes: usize,
}
impl CliStream {
    pub fn new(binding: CliObservationBinding) -> Self {
        Self {
            binding,
            epoch: 0,
            revision: None,
            cursor: None,
            end: 0,
            retired: false,
            visible: false,
            confirmed: false,
            phase: CliReadState::Starting,
            gap: false,
            has_snapshot: false,
            records: VecDeque::new(),
            bytes: 0,
        }
    }
    /// Display binding only; this is not a live authorization check.
    pub fn binding(&self) -> &CliObservationBinding {
        &self.binding
    }
    pub fn records(&self) -> impl Iterator<Item = &CliTranscriptEvent> {
        self.records.iter().map(|entry| &entry.0)
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }
    /// Re-entering a hidden page cannot paint old data before a new causal lease.
    /// An active page recovering a temporary reader loss keeps its legal content.
    pub fn attach(&mut self, continuous: bool) -> u64 {
        self.epoch = self.epoch.saturating_add(1);
        self.confirmed = false;
        if !continuous {
            self.visible = false;
        }
        self.epoch
    }
    pub fn attached(&mut self, epoch: u64) -> Advance {
        if epoch != self.epoch || self.retired {
            return Advance::Ignored;
        }
        // A lease is not a fresh body. The first read also performs the
        // post-response source check before an old hidden cache can be shown.
        Advance::Unchanged
    }
    pub fn revoke(&mut self) -> Advance {
        if self.retired {
            return Advance::Unchanged;
        }
        self.retired = true;
        self.visible = false;
        self.confirmed = false;
        self.epoch = self.epoch.saturating_add(1);
        self.records.clear();
        self.bytes = 0;
        self.cursor = None;
        self.has_snapshot = false;
        self.phase = CliReadState::Revoked;
        Advance::Revoked
    }
    pub fn uncertain(&mut self, epoch: u64) -> Advance {
        if epoch != self.epoch || self.retired {
            return Advance::Ignored;
        }
        let changed = self.confirmed || self.phase != CliReadState::Unconfirmed;
        self.confirmed = false;
        self.phase = CliReadState::Unconfirmed;
        if changed {
            Advance::Changed
        } else {
            Advance::Unchanged
        }
    }
    pub fn apply(&mut self, epoch: u64, reply: Result<CliObservationReadReply>) -> Advance {
        if epoch != self.epoch || self.retired {
            return Advance::Ignored;
        }
        let window = match reply {
            Err(ReadFailure::Revoked) | Ok(CliObservationReadReply::Revoked) => {
                return self.revoke();
            }
            Ok(CliObservationReadReply::Window { window }) => window,
            _ => return self.uncertain(epoch),
        };
        match validate_window(&self.binding, self.revision, self.cursor, &window) {
            Err(ReadFailure::Revoked) => return self.revoke(),
            Err(_) => return self.uncertain(epoch),
            Ok(()) => {}
        }
        let reset = self.revision != Some(window.revision);
        let changed = reset
            || self.cursor != Some(window.next)
            || !self.visible
            || !self.confirmed
            || self.phase != window.state;
        if reset {
            self.records.clear();
            self.bytes = 0;
            self.gap = window.start > 0;
        } else if self.cursor.is_some_and(|cursor| window.start > cursor) {
            self.gap = true;
        }
        for event in window.events {
            let bytes = serde_json::to_vec(&event).map_or(usize::MAX, |value| value.len());
            if bytes > BYTES {
                return self.uncertain(epoch);
            }
            self.bytes += bytes;
            self.records.push_back((event, bytes));
            while self.bytes > BYTES || self.records.len() > RECORDS {
                if let Some((_, bytes)) = self.records.pop_front() {
                    self.bytes -= bytes;
                    self.gap = true;
                }
            }
        }
        self.revision = Some(window.revision);
        self.cursor = Some(window.next);
        self.end = window.end;
        self.visible = true;
        self.confirmed = true;
        self.phase = window.state;
        self.has_snapshot |= window.state == CliReadState::Ready;
        if changed {
            Advance::Changed
        } else {
            Advance::Unchanged
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn binding() -> CliObservationBinding {
        CliObservationBinding {
            version: 1,
            id: "source-one".into(),
            generation: "host-one".into(),
            native_id: "native-one".into(),
        }
    }
    fn page(revision: u64, start: u64, texts: &[&str]) -> Result<CliObservationReadReply> {
        let next = start + texts.len() as u64;
        Ok(CliObservationReadReply::Window {
            window: CliTranscriptWindow {
                binding: binding(),
                revision,
                start,
                next,
                end: next,
                events: texts
                    .iter()
                    .map(|text| CliTranscriptEvent::Message {
                        role: khor_protocol::TranscriptRole::Assistant,
                        text: (*text).into(),
                    })
                    .collect(),
                state: CliReadState::Ready,
                observed_at_millis: Some(1),
            },
        })
    }
    #[test]
    fn hidden_old_content_is_gated_and_late_results_cannot_reopen_it() {
        let mut stream = CliStream::new(binding());
        let old = stream.attach(false);
        assert_eq!(
            stream.apply(old, page(2, 0, &["original"])),
            Advance::Changed
        );
        let next = stream.attach(false);
        assert!(!stream.visible);
        assert_eq!(stream.apply(old, page(2, 1, &["late"])), Advance::Ignored);
        assert!(!stream.visible);
        assert_eq!(stream.records().count(), 1);
        stream.attached(next);
        assert!(!stream.visible);
        stream.apply(next, page(2, 1, &[]));
        assert!(stream.visible);
        assert_eq!(
            stream.apply(next, Err(ReadFailure::Revoked)),
            Advance::Revoked
        );
        assert_eq!(stream.bytes(), 0);
        assert_eq!(
            stream.apply(next, page(2, 1, &["must not revive"])),
            Advance::Ignored
        );
    }
    #[test]
    fn continuous_attach_preserves_confirmed_content_during_authority_reload() {
        let mut stream = CliStream::new(binding());
        let first = stream.attach(false);
        assert_eq!(
            stream.apply(first, page(2, 0, &["before"])),
            Advance::Changed
        );
        let replacement = stream.attach(true);
        assert!(stream.visible);
        assert!(!stream.confirmed);
        assert_eq!(stream.records().count(), 1);
        assert_eq!(stream.apply(first, page(2, 1, &["late"])), Advance::Ignored);
        assert!(stream.records().any(|record| matches!(
            record,
            CliTranscriptEvent::Message { text, .. } if text == "before"
        )));
        assert_eq!(
            stream.apply(replacement, page(3, 0, &["after"])),
            Advance::Changed
        );
        assert!(stream.records().any(|record| matches!(
            record,
            CliTranscriptEvent::Message { text, .. } if text == "after"
        )));
    }
    #[test]
    fn a_confirmed_other_binding_clears_only_this_observers_window() {
        let mut stream = CliStream::new(binding());
        let epoch = stream.attach(false);
        stream.apply(epoch, page(2, 0, &["private record"]));
        let mut other = match page(2, 1, &["different source"]).unwrap() {
            CliObservationReadReply::Window { window } => window,
            _ => unreachable!(),
        };
        other.binding.id = "source-two".into();
        assert_eq!(
            stream.apply(epoch, Ok(CliObservationReadReply::Window { window: other })),
            Advance::Revoked
        );
        assert!(!stream.visible);
        assert_eq!(stream.records().count(), 0);
    }
    #[test]
    fn long_unicode_conversations_keep_a_bounded_recent_window() {
        let mut stream = CliStream::new(binding());
        let epoch = stream.attach(false);
        let text = "界".repeat(2700);
        for page_index in 0..20 {
            assert_eq!(
                stream.apply(epoch, page(2, page_index * 3, &[&text, &text, &text])),
                Advance::Changed
            );
        }
        assert!(stream.bytes() <= BYTES);
        assert!(stream.records().count() < 60);
        assert_eq!(stream.cursor, Some(60));
        assert!(stream.gap);
        assert!(!stream.retired);
    }
    #[test]
    fn ordinary_failures_keep_content_and_a_full_replay_replaces_without_duplicates() {
        let mut stream = CliStream::new(binding());
        let epoch = stream.attach(false);
        stream.apply(epoch, page(2, 0, &["first", "second"]));
        assert_eq!(
            stream.apply(epoch, Err(ReadFailure::Unconfirmed)),
            Advance::Changed
        );
        assert!(stream.visible);
        assert_eq!(stream.records().count(), 2);
        assert_eq!(stream.apply(epoch, page(2, 2, &[])), Advance::Changed);
        assert_eq!(stream.apply(epoch, page(2, 2, &[])), Advance::Unchanged);
        stream.apply(epoch, page(3, 0, &["replacement"]));
        assert_eq!(stream.records().count(), 1);
        assert_eq!(stream.cursor, Some(1));
        assert_eq!(
            stream.apply(epoch, page(2, 2, &["stale"])),
            Advance::Changed
        );
        assert_eq!(stream.records().count(), 1);
        assert_eq!(stream.cursor, Some(1));
    }
}
