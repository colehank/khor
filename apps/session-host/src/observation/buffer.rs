//! Bounded staged replay. A failed upstream read never mutates the committed log.
use khor_protocol::{CLI_TEXT_CHUNK, CliTranscriptEvent, TranscriptRole};
use std::{collections::VecDeque, sync::Arc};

const BYTES: usize = 2 * 1024 * 1024;
const RECORDS: usize = 4096;
const PAGE_BYTES: usize = 112 * 1024;
#[derive(Clone)]
struct Entry {
    event: Arc<CliTranscriptEvent>,
    bytes: usize,
}
#[derive(Clone, Default)]
pub(super) struct Log {
    pub(super) start: u64,
    pub(super) end: u64,
    bytes: usize,
    entries: VecDeque<Entry>,
}
impl Log {
    pub(super) fn push(&mut self, event: CliTranscriptEvent) -> bool {
        if !event.valid() {
            return false;
        }
        let Ok(encoded) = serde_json::to_vec(&event) else {
            return false;
        };
        let Some(end) = self.end.checked_add(1) else {
            return false;
        };
        if encoded.len() > BYTES {
            return false;
        }
        self.bytes += encoded.len();
        self.end = end;
        self.entries.push_back(Entry {
            event: Arc::new(event),
            bytes: encoded.len(),
        });
        while self.bytes > BYTES || self.entries.len() > RECORDS {
            if let Some(entry) = self.entries.pop_front() {
                self.bytes -= entry.bytes;
                self.start += 1;
            }
        }
        true
    }
    pub(super) fn text(&mut self, role: TranscriptRole, mut text: &str) -> bool {
        if text.is_empty() {
            return true;
        }
        while !text.is_empty() {
            let mut end = text.len().min(CLI_TEXT_CHUNK);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            if !self.push(CliTranscriptEvent::Message {
                role,
                text: text[..end].into(),
            }) {
                return false;
            }
            text = &text[end..];
        }
        true
    }
    pub(super) fn append(&mut self, delta: Self) -> bool {
        if self.end.checked_add(delta.end).is_none() {
            return false;
        }
        // If the staged suffix alone exceeded its budget, all older content
        // is necessarily outside the retained suffix. Preserve the real gap.
        if delta.start > 0 {
            let Some(start) = self.end.checked_add(delta.start) else {
                return false;
            };
            let Some(end) = self.end.checked_add(delta.end) else {
                return false;
            };
            self.entries = delta.entries;
            self.bytes = delta.bytes;
            self.start = start;
            self.end = end;
            return true;
        }
        for entry in delta.entries {
            if !self.push((*entry.event).clone()) {
                return false;
            }
        }
        true
    }
    /// An initial view starts at the retained tail. Explicit cursors page the
    /// bounded window; they do not trigger another upstream full replay.
    pub(super) fn page(&self, cursor: Option<u64>) -> (u64, u64, Vec<Arc<CliTranscriptEvent>>) {
        let start = match cursor {
            Some(cursor) => cursor.clamp(self.start, self.end),
            None => {
                let mut bytes = 0;
                let mut count = 0;
                for entry in self.entries.iter().rev().take(256) {
                    if bytes + entry.bytes > PAGE_BYTES {
                        break;
                    }
                    bytes += entry.bytes;
                    count += 1;
                }
                self.end - count
            }
        };
        let mut events = Vec::new();
        let mut bytes = 0;
        for entry in self
            .entries
            .iter()
            .skip((start - self.start) as usize)
            .take(256)
        {
            if bytes + entry.bytes > PAGE_BYTES {
                break;
            }
            bytes += entry.bytes;
            events.push(entry.event.clone());
        }
        (start, start + events.len() as u64, events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_large_replay_retains_a_real_bounded_tail_and_forward_cursor() {
        let mut log = Log::default();
        for index in 0..10_000 {
            assert!(log.text(
                TranscriptRole::Assistant,
                &format!("{index}:{}", "界".repeat(1024))
            ));
        }
        assert!(log.bytes <= BYTES && log.entries.len() <= RECORDS);
        assert!(log.start > 0 && log.end == 10_000);
        let (_, next, events) = log.page(None);
        assert_eq!(next, log.end);
        assert!(
            matches!(&**events.last().unwrap(), CliTranscriptEvent::Message { text, .. } if text.starts_with("9999:"))
        );
    }
    #[test]
    fn chunking_never_splits_unicode_and_maximum_escaped_records_still_page() {
        let text = "界".repeat(CLI_TEXT_CHUNK);
        let mut log = Log::default();
        assert!(log.text(TranscriptRole::User, &text));
        let (_, _, chunks) = log.page(Some(0));
        let rebuilt = chunks
            .iter()
            .map(|event| match &**event {
                CliTranscriptEvent::Message { text, .. } => text.as_str(),
                _ => unreachable!(),
            })
            .collect::<String>();
        assert_eq!(rebuilt, text);
        let mut escaped = Log::default();
        assert!(escaped.text(TranscriptRole::User, &"\0".repeat(CLI_TEXT_CHUNK)));
        assert_eq!(escaped.page(None).2.len(), 1);
    }
    #[test]
    fn discarded_staging_keeps_committed_data_and_oversize_delta_reports_a_gap() {
        let mut committed = Log::default();
        assert!(committed.text(TranscriptRole::User, "committed"));
        let mut failed_stage = Log::default();
        assert!(failed_stage.text(TranscriptRole::Assistant, "unconfirmed"));
        drop(failed_stage);
        assert_eq!(committed.end, 1);
        let mut delta = Log::default();
        for _ in 0..5000 {
            assert!(delta.text(TranscriptRole::Assistant, "new"));
        }
        let expected_start = committed.end + delta.start;
        let expected_end = committed.end + delta.end;
        assert!(committed.append(delta));
        assert_eq!(committed.start, expected_start);
        assert_eq!(committed.end, expected_end);
    }
}
