//! Local-owner, read-only projection of an existing CLI conversation.
//! These handles manage a reader's lifetime; they never confer terminal input.
use crate::{valid_id, valid_native_id};
use serde::{Deserialize, Serialize};

pub const CLI_TEXT_CHUNK: usize = 16 * 1024;
pub const CLI_VIEW_FRAME: usize = 128 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CliObservationSpec {
    pub native_id: String,
    pub program: String,
    pub args: Vec<String>,
    pub home: String,
}
impl CliObservationSpec {
    pub fn valid(&self) -> bool {
        let absolute = |value: &str| {
            value.len() <= 4096
                && !value.contains('\0')
                && std::path::Path::new(value).is_absolute()
        };
        valid_native_id(&self.native_id)
            && absolute(&self.program)
            && absolute(&self.home)
            && self.args.len() <= 64
            && self.args.iter().all(|arg| !arg.contains('\0'))
            && self.args.iter().map(String::len).sum::<usize>() <= 16 * 1024
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CliObservationBinding {
    pub version: u32,
    pub id: String,
    pub generation: String,
    pub native_id: String,
}
impl CliObservationBinding {
    pub fn valid(&self) -> bool {
        self.version == 1
            && valid_id(&self.id)
            && valid_id(&self.generation)
            && valid_native_id(&self.native_id)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CliObservationTarget {
    pub session: String,
    pub generation: String,
    pub observation: String,
    pub native_id: String,
}
impl CliObservationTarget {
    pub fn valid(&self) -> bool {
        valid_id(&self.session)
            && valid_id(&self.generation)
            && valid_id(&self.observation)
            && valid_native_id(&self.native_id)
    }
    pub fn matches(&self, session: &str, binding: &CliObservationBinding) -> bool {
        self.valid()
            && binding.valid()
            && self.session == session
            && self.generation == binding.generation
            && self.observation == binding.id
            && self.native_id == binding.native_id
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CliReaderLease {
    pub reader: String,
    pub token: String,
}
impl CliReaderLease {
    pub fn valid(&self) -> bool {
        valid_id(&self.reader) && valid_id(&self.token)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CliConfigurationState {
    Pending,
    Configured,
    Refused,
    Unknown,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliConfigurationReceipt {
    pub generation: String,
    pub request: String,
    pub state: CliConfigurationState,
    pub binding: Option<CliObservationBinding>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CliReadState {
    Starting,
    Ready,
    Unconfirmed,
    Unsupported,
    Revoked,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliObservationInfo {
    pub generation: String,
    pub binding: Option<CliObservationBinding>,
    pub state: CliReadState,
    pub agent_name: Option<String>,
    pub agent_version: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliObservationOpenReply {
    pub state: CliReadState,
    pub lease: Option<CliReaderLease>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptRole {
    User,
    Assistant,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptToolState {
    Pending,
    InProgress,
    Completed,
    Failed,
    Unknown,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CliTranscriptEvent {
    Message {
        role: TranscriptRole,
        text: String,
    },
    Tool {
        id: String,
        title: String,
        state: TranscriptToolState,
    },
    Notice {
        message: String,
    },
}
impl CliTranscriptEvent {
    pub fn valid(&self) -> bool {
        match self {
            Self::Message { text, .. } => text.len() <= CLI_TEXT_CHUNK,
            Self::Tool { id, title, .. } => {
                !id.is_empty() && id.len() <= 1024 && title.len() <= 2048
            }
            Self::Notice { message } => message.len() <= CLI_TEXT_CHUNK,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliTranscriptWindow {
    pub binding: CliObservationBinding,
    /// Changes only when a successfully read full replay replaces the window.
    pub revision: u64,
    pub start: u64,
    pub next: u64,
    pub end: u64,
    pub events: Vec<CliTranscriptEvent>,
    pub state: CliReadState,
    /// Display metadata only, never an authorization or freshness clock.
    pub observed_at_millis: Option<u64>,
}
impl CliTranscriptWindow {
    pub fn valid(&self) -> bool {
        self.binding.valid()
            && self.state != CliReadState::Revoked
            && self.revision > 0
            && self.start <= self.next
            && self.next <= self.end
            && self.next - self.start == self.events.len() as u64
            && self.events.len() <= 256
            && self.events.iter().all(CliTranscriptEvent::valid)
            && serde_json::to_vec(self).is_ok_and(|bytes| bytes.len() <= CLI_VIEW_FRAME)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CliObservationReadReply {
    Window {
        window: CliTranscriptWindow,
    },
    /// No new content is returned when the source's authority is uncertain.
    AuthorityUnconfirmed,
    Revoked,
    ReaderClosed,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_native_id_alone_cannot_retarget_a_reader() {
        let binding = CliObservationBinding {
            version: 1,
            id: "observation-one".into(),
            generation: "host-one".into(),
            native_id: "native-one".into(),
        };
        let target = CliObservationTarget {
            session: "session-one".into(),
            generation: binding.generation.clone(),
            observation: binding.id.clone(),
            native_id: binding.native_id.clone(),
        };
        assert!(target.matches("session-one", &binding));
        assert!(!target.matches("session-two", &binding));
        for changed in [
            CliObservationBinding {
                id: "observation-two".into(),
                ..binding.clone()
            },
            CliObservationBinding {
                generation: "host-two".into(),
                ..binding.clone()
            },
            CliObservationBinding {
                native_id: "native-two".into(),
                ..binding.clone()
            },
        ] {
            assert!(!target.matches("session-one", &changed));
        }
    }
    #[test]
    fn serialized_frame_size_includes_escaping_and_source_identity() {
        let mut window = CliTranscriptWindow {
            binding: CliObservationBinding {
                version: 1,
                id: "observation-one".into(),
                generation: "host-one".into(),
                native_id: "\\\"".repeat(2048),
            },
            revision: 1,
            start: 0,
            next: 1,
            end: 1,
            events: vec![CliTranscriptEvent::Message {
                role: TranscriptRole::Assistant,
                text: "\0".repeat(CLI_TEXT_CHUNK),
            }],
            state: CliReadState::Ready,
            observed_at_millis: None,
        };
        assert!(window.valid());
        window.events.push(window.events[0].clone());
        window.next = 2;
        window.end = 2;
        assert!(!window.valid());
    }
}
