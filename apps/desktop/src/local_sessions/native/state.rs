//! Display state only. SessionHandle performs authority checks before this model.
use crate::local_sessions::ReadFailure;
use khor_protocol::{NativeEvent, NativeOutput};
pub struct NativeStream {
    generation: String,
    native_id: String,
    pub epoch: u64,
    pub retired: bool,
    pub confirmed: bool,
    pub closed: bool,
    pub working: bool,
    pub cursor: u64,
    pub end: u64,
}
pub enum Advance {
    Ignored,
    Withdrawn,
    Unavailable {
        changed: bool,
    },
    Applied {
        changed: bool,
        gap: bool,
        events: Vec<NativeEvent>,
    },
}
impl NativeStream {
    pub fn new(generation: String, native_id: String) -> Self {
        Self {
            generation,
            native_id,
            epoch: 0,
            retired: false,
            confirmed: false,
            closed: false,
            working: false,
            cursor: 0,
            end: 0,
        }
    }
    pub fn revoke(&mut self) {
        if !self.retired {
            self.epoch = self.epoch.saturating_add(1);
        }
        self.retired = true;
        self.confirmed = false;
        self.closed = true;
        self.working = false;
        self.cursor = 0;
        self.end = 0;
    }
    pub fn drained(&self) -> bool {
        self.closed && self.cursor == self.end
    }
    fn unavailable(&mut self) -> Advance {
        let changed = self.confirmed;
        self.confirmed = false;
        Advance::Unavailable { changed }
    }
    pub fn observe(
        &mut self,
        epoch: u64,
        result: Result<Option<Vec<NativeOutput>>, ReadFailure>,
    ) -> Advance {
        if epoch != self.epoch || self.retired {
            return Advance::Ignored;
        }
        let outputs = match result {
            Err(ReadFailure::Revoked) => {
                self.revoke();
                return Advance::Withdrawn;
            }
            Err(_) => return self.unavailable(),
            Ok(None) => {
                let changed = !self.confirmed;
                self.confirmed = true;
                return Advance::Applied {
                    changed,
                    gap: false,
                    events: vec![],
                };
            }
            Ok(Some(outputs)) => outputs,
        };
        if outputs.is_empty()
            || outputs.iter().any(|output| {
                output.generation != self.generation
                    || output.native_id != self.native_id
                    || output.next.checked_sub(output.start) != Some(output.events.len() as u64)
                    || output.next > output.end
                    || output.end < self.end
                    || output.events.is_empty() && output.next < output.end
            })
        {
            return self.unavailable();
        }
        if outputs.iter().any(|output| output.revoked) {
            self.revoke();
            return Advance::Withdrawn;
        }
        let before = (
            self.confirmed,
            self.closed,
            self.working,
            self.cursor,
            self.end,
        );
        let mut events = Vec::new();
        let mut gap = false;
        self.confirmed = true;
        for output in outputs {
            if output.next < self.cursor {
                continue;
            }
            gap |= output.start > self.cursor;
            let skip = self.cursor.saturating_sub(output.start) as usize;
            events.extend(output.events.into_iter().skip(skip));
            self.cursor = output.next;
            self.end = output.end;
            self.closed |= !output.connected;
            self.working = !self.closed && output.working;
        }
        Advance::Applied {
            changed: before
                != (
                    self.confirmed,
                    self.closed,
                    self.working,
                    self.cursor,
                    self.end,
                )
                || !events.is_empty()
                || gap,
            gap,
            events,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn stream() -> NativeStream {
        NativeStream::new("generation-one".into(), "native-one".into())
    }
    fn output(start: u64, texts: &[&str], end: u64, connected: bool) -> NativeOutput {
        NativeOutput {
            generation: "generation-one".into(),
            native_id: "native-one".into(),
            start,
            next: start + texts.len() as u64,
            end,
            events: texts
                .iter()
                .map(|text| NativeEvent::AgentText {
                    text: (*text).into(),
                })
                .collect(),
            connected,
            exited: !connected,
            revoked: false,
            working: connected,
            input_ready: false,
        }
    }
    #[test]
    fn transient_failure_preserves_position_and_recovers_without_retirement() {
        let mut state = stream();
        state.observe(0, Ok(Some(vec![output(0, &["中文"], 1, true)])));
        assert!(matches!(
            state.observe(0, Err(ReadFailure::Unconfirmed)),
            Advance::Unavailable { changed: true }
        ));
        assert_eq!(state.cursor, 1);
        assert!(!state.retired);
        assert!(matches!(
            state.observe(0, Ok(Some(vec![output(1, &[], 1, true)]))),
            Advance::Applied { changed: true, .. }
        ));
        assert!(state.confirmed);
        assert_eq!(state.cursor, 1);
    }
    #[test]
    fn withdrawn_scope_rejects_old_in_flight_results() {
        let mut state = stream();
        state.observe(0, Ok(Some(vec![output(0, &["old"], 1, true)])));
        assert!(matches!(
            state.observe(0, Err(ReadFailure::Revoked)),
            Advance::Withdrawn
        ));
        assert!(state.retired);
        assert_eq!(state.cursor, 0);
        assert!(matches!(
            state.observe(0, Ok(Some(vec![output(0, &["late"], 1, true)]))),
            Advance::Ignored
        ));
        assert!(!state.confirmed);
        assert!(matches!(
            state.observe(
                state.epoch,
                Ok(Some(vec![output(0, &["restored"], 1, true)]))
            ),
            Advance::Ignored
        ));
    }
    #[test]
    fn wrong_conversation_does_not_replace_or_withdraw_the_current_page() {
        let mut state = stream();
        state.observe(0, Ok(Some(vec![output(0, &["current"], 1, true)])));
        let mut wrong = output(1, &["other"], 2, true);
        wrong.native_id = "other-native".into();
        wrong.revoked = true;
        assert!(matches!(
            state.observe(0, Ok(Some(vec![wrong]))),
            Advance::Unavailable { .. }
        ));
        assert!(!state.retired);
        assert_eq!(state.cursor, 1);
    }
    #[test]
    fn closed_page_drains_the_entire_tail_and_never_reopens() {
        let mut state = stream();
        state.observe(0, Ok(Some(vec![output(0, &["first"], 3, false)])));
        assert!(state.closed);
        assert!(!state.drained());
        state.observe(0, Ok(Some(vec![output(1, &["middle", "TAIL"], 3, false)])));
        assert!(state.drained());
        state.observe(0, Ok(Some(vec![output(3, &[], 3, true)])));
        assert!(state.closed);
        assert!(!state.working);
    }
    #[test]
    fn overlap_deduplicates_without_splitting_native_text() {
        let mut state = stream();
        state.observe(0, Ok(Some(vec![output(0, &["A", "界"], 2, true)])));
        let Advance::Applied { events, .. } =
            state.observe(0, Ok(Some(vec![output(1, &["界", "🙂"], 3, true)])))
        else {
            panic!("advance");
        };
        assert_eq!(
            events,
            vec![NativeEvent::AgentText {
                text: "🙂".into()
            }]
        );
        assert_eq!(state.cursor, 3);
    }
    #[test]
    fn impossible_empty_page_cannot_trigger_an_immediate_catchup_loop() {
        let mut state = stream();
        assert!(matches!(
            state.observe(0, Ok(Some(vec![output(0, &[], 10, true)]))),
            Advance::Unavailable { .. }
        ));
        assert_eq!(state.cursor, 0);
        assert_eq!(state.end, 0);
    }
}
