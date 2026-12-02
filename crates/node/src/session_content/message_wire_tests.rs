//! Actual MessagePack shapes exchanged with a pre-index owner/client.
use crate::{
    adaptor::transcript_page::{self, Cursor, PreparedRead},
    proto::{decode, encode},
    session_content::{
        ContentReference, ReadBinding,
        remote::{Action, Reply},
    },
};
use khor_core::{DeviceId, ObservationNamespace, SessionId};
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Write};

// These are the Window variants from the unextended protocol. Serde's
// MessagePack representation uses the variant name and positional fields.
#[derive(Serialize, Deserialize)]
enum LegacyAction {
    Window {
        binding: ReadBinding,
        request: String,
        cursor: Option<Cursor>,
        newer: bool,
    },
}
#[derive(Serialize, Deserialize)]
enum LegacyReply {
    Window { source: String, read: PreparedRead },
}

fn binding(namespace: ObservationNamespace) -> ReadBinding {
    ReadBinding::new(
        SessionId("tui/session".into()),
        ContentReference {
            home: DeviceId([3; 32]),
            namespace,
            agent: "codex".into(),
            native_id: "session".into(),
        },
    )
    .unwrap()
}
fn request(binding: &ReadBinding, messages: bool) -> Action {
    Action::Window {
        binding: binding.clone(),
        request: "a".repeat(32),
        cursor: None,
        newer: false,
        messages,
    }
}

#[test]
fn legacy_window_requests_and_replies_round_trip_with_raw_and_message_clients() {
    let binding = binding(ObservationNamespace::Acp);
    let source = binding.source_id();
    let mut file = tempfile::tempfile().unwrap();
    writeln!(
        file,
        "{}",
        serde_json::json!({"kind":"prompt","turn":"one","text":"hello","files":[],"images":[]})
    )
    .unwrap();
    let read = transcript_page::prepare_read(&mut file, &source, None, false, &|| false).unwrap();
    let old = LegacyAction::Window {
        binding: binding.clone(),
        request: "a".repeat(32),
        cursor: None,
        newer: false,
    };
    let action: Action = decode(&encode(&old).unwrap()).unwrap();
    assert!(matches!(
        &action,
        Action::Window {
            messages: false,
            newer: false,
            cursor: None,
            ..
        }
    ));
    action.validate().unwrap();
    let current_reply = Reply::Window {
        source: source.clone(),
        read: read.clone(),
    };
    current_reply.validate_for(&action).unwrap();
    let LegacyReply::Window {
        source: decoded,
        read: legacy_read,
    } = decode(&encode(&current_reply).unwrap()).unwrap();
    assert_eq!(decoded, source);
    legacy_read.validate_request(None, false).unwrap();

    for messages in [true, false] {
        let requested = request(&binding, messages);
        let bytes = encode(&requested).unwrap();
        let upgraded: Action = decode(&bytes).unwrap();
        assert!(matches!(upgraded, Action::Window {messages: enabled, ..} if enabled == messages));
        let old_action: LegacyAction = decode(&bytes).unwrap();
        let LegacyAction::Window {
            binding: old_binding,
            request: token,
            cursor,
            newer,
        } = old_action;
        assert_eq!(old_binding.source_id(), source);
        assert_eq!(token, "a".repeat(32));
        assert!(cursor.is_none() && !newer);
        let old_reply = LegacyReply::Window {
            source: source.clone(),
            read: read.clone(),
        };
        let reply: Reply = decode(&encode(&old_reply).unwrap()).unwrap();
        reply.validate_for(&requested).unwrap();
    }
}

#[test]
fn indexed_replies_require_an_opted_in_acp_request_for_the_same_source() {
    let acp = binding(ObservationNamespace::Acp);
    let native = binding(ObservationNamespace::Native);
    let root = tempfile::tempdir().unwrap();
    let mut file = File::create_new(root.path().join("journal")).unwrap();
    writeln!(
        file,
        "{}",
        serde_json::json!({"kind":"prompt","turn":"one","text":"hello","files":[],"images":[]})
    )
    .unwrap();
    let read = transcript_page::messages::prepare(
        root.path(),
        &mut File::open(root.path().join("journal")).unwrap(),
        &acp.source_id(),
        None,
        false,
        &|| false,
    )
    .unwrap()
    .unwrap();
    let reply = Reply::Messages {
        source: acp.source_id(),
        read: read.clone(),
    };
    let bytes = encode(&reply).unwrap();
    let reply: Reply = decode(&bytes).unwrap();
    reply.validate_for(&request(&acp, true)).unwrap();
    assert!(reply.validate_for(&request(&acp, false)).is_err());
    assert!(reply.validate_for(&request(&native, true)).is_err());
    let wrong_namespace = Reply::Messages {
        source: native.source_id(),
        read,
    };
    assert!(
        wrong_namespace
            .validate_for(&request(&native, true))
            .is_err()
    );
}
