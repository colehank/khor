//! Bounded native-session facts on the existing private Runtime endpoint.
//! The ACP transport and its protocol types stay in the execution profile.
use crate::{Start, valid_id};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NativeStart {
    pub start: Start,
    /// An execution-node directory, never transferred credentials.
    pub home: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NativeBinding {
    pub version: u32,
    pub generation: String,
    pub native_id: String,
    pub agent_name: Option<String>,
    pub agent_version: Option<String>,
}
impl NativeBinding {
    pub fn same_target(&self, other: &Self) -> bool {
        self.valid()
            && other.valid()
            && self.version == other.version
            && self.generation == other.generation
            && self.native_id == other.native_id
    }
    pub fn valid(&self) -> bool {
        self.version == 1
            && valid_id(&self.generation)
            && valid_native_id(&self.native_id)
            && self.agent_name.as_ref().is_none_or(|value| label(value))
            && self.agent_version.as_ref().is_none_or(|value| label(value))
    }
}
fn label(value: &str) -> bool {
    value.len() <= 256 && !value.chars().any(char::is_control)
}
pub fn valid_native_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 4096 && !value.chars().any(char::is_control)
}
pub fn valid_native_request(value: &str) -> bool {
    value
        .parse::<u64>()
        .ok()
        .is_some_and(|number| number > 0 && number.to_string() == value)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NativeEvent {
    /// The execution Host has reserved this intent; not an agent acceptance.
    User {
        request: String,
        text: String,
    },
    AgentText {
        text: String,
    },
    Tool {
        id: String,
        title: String,
        status: String,
    },
    TurnEnded {
        request: String,
        reason: Option<NativeStopReason>,
    },
    Notice {
        message: String,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeOutput {
    pub generation: String,
    pub native_id: String,
    pub start: u64,
    pub next: u64,
    /// Host event high water mark, distinct from this page cursor.
    pub end: u64,
    pub events: Vec<NativeEvent>,
    pub exited: bool,
    pub connected: bool,
    pub revoked: bool,
    pub working: bool,
    pub input_ready: bool,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NativeReceiptState {
    /// Reserved by the Host. Stable v1 has no separate prompt acceptance ACK.
    Waiting,
    /// The same ACP request returned its final response.
    Completed,
    /// The agent returned a definitive non-success stop reason.
    Stopped,
    /// An authoritative rejection before publication to the dedicated channel.
    NotAccepted,
    /// Publication or execution cannot be established. Never resend this intent.
    Unknown,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NativeStopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeReceipt {
    pub generation: String,
    pub native_id: String,
    pub request: String,
    pub intent: String,
    pub digest: String,
    pub state: NativeReceiptState,
    /// ACP stop reason, present only after the original prompt returned.
    pub stop_reason: Option<NativeStopReason>,
}
impl NativeReceipt {
    /// Shape validation precedes matching the caller's exact source and intent.
    pub fn valid(&self) -> bool {
        valid_id(&self.generation)
            && valid_native_id(&self.native_id)
            && valid_id(&self.intent)
            && self
                .request
                .parse::<u64>()
                .ok()
                .is_some_and(|value| value > 0 && value.to_string() == self.request)
            && self.digest.len() == 64
            && self
                .digest
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            && match self.state {
                NativeReceiptState::Completed => {
                    self.stop_reason == Some(NativeStopReason::EndTurn)
                }
                NativeReceiptState::Stopped => self
                    .stop_reason
                    .is_some_and(|reason| reason != NativeStopReason::EndTurn),
                NativeReceiptState::Waiting
                | NativeReceiptState::NotAccepted
                | NativeReceiptState::Unknown => self.stop_reason.is_none(),
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_an_end_turn_receipt_is_completed() {
        let mut receipt = NativeReceipt {
            generation: "generation-one".into(),
            native_id: "native-one".into(),
            request: "1".into(),
            intent: "intent-one".into(),
            digest: "a".repeat(64),
            state: NativeReceiptState::Completed,
            stop_reason: Some(NativeStopReason::EndTurn),
        };
        assert!(receipt.valid());
        for reason in [
            NativeStopReason::Cancelled,
            NativeStopReason::Refusal,
            NativeStopReason::MaxTokens,
            NativeStopReason::MaxTurnRequests,
        ] {
            receipt.stop_reason = Some(reason);
            assert!(!receipt.valid());
            receipt.state = NativeReceiptState::Stopped;
            assert!(receipt.valid());
            receipt.state = NativeReceiptState::Completed;
        }
        receipt.stop_reason = None;
        assert!(!receipt.valid());
        receipt.state = NativeReceiptState::Unknown;
        assert!(receipt.valid());
        receipt.request = "01".into();
        assert!(!receipt.valid());
    }
}

#[cfg(test)]
mod target_tests {
    use super::*;
    #[test]
    fn display_metadata_cannot_change_the_authorized_target() {
        let original = NativeBinding {
            version: 1,
            generation: "generation-one".into(),
            native_id: "native-one".into(),
            agent_name: Some("before".into()),
            agent_version: Some("1".into()),
        };
        let mut updated = original.clone();
        updated.agent_name = Some("after".into());
        updated.agent_version = Some("2".into());
        assert!(original.same_target(&updated));
        updated.native_id = "native-two".into();
        assert!(!original.same_target(&updated));
    }
}
