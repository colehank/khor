//! Wire-only bounded standard base64. CLI DTOs and durable journals stay unchanged.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

#[derive(Serialize, Deserialize)]
enum Encoding {
    #[serde(rename = "base64")]
    Base64,
}

mod bytes {
    use super::*;
    pub fn serialize<S: serde::Serializer>(
        bytes: &[u8],
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.len() > (32 * 1024usize).div_ceil(3) * 4 {
            return Err(serde::de::Error::custom("binary wire budget exceeded"));
        }
        let bytes = STANDARD
            .decode(text)
            .map_err(|_| serde::de::Error::custom("invalid standard base64"))?;
        if bytes.len() > 32 * 1024 {
            return Err(serde::de::Error::custom("decoded binary budget exceeded"));
        }
        Ok(bytes)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EncodedResult {
    status: u16,
    #[serde(with = "bytes")]
    bytes: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EncodedOutcome {
    binary_encoding: Encoding,
    actor: String,
    route: RouteInfo,
    request: u64,
    state: String,
    response: Option<EncodedResult>,
}

pub(super) fn encode_outcome(outcome: &Outcome) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&EncodedOutcome {
        binary_encoding: Encoding::Base64,
        actor: outcome.actor.clone(),
        route: outcome.route.clone(),
        request: outcome.request,
        state: outcome.state.clone(),
        response: outcome.response.as_ref().map(|r| EncodedResult {
            status: r.status,
            bytes: r.bytes.clone(),
        }),
    })?)
}
pub(super) fn decode_outcome(data: &[u8]) -> Result<Outcome> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Reply {
        Encoded(EncodedOutcome),
        Legacy(Outcome),
    }
    Ok(match serde_json::from_slice::<Reply>(data)? {
        Reply::Legacy(outcome) => outcome,
        Reply::Encoded(outcome) => Outcome {
            actor: outcome.actor,
            route: outcome.route,
            request: outcome.request,
            state: outcome.state,
            response: outcome.response.map(|r| HttpResult {
                status: r.status,
                bytes: r.bytes,
            }),
        },
    })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EncodedFile {
    binary_encoding: Encoding,
    node: String,
    resource: String,
    generation: String,
    offset: u64,
    length: u64,
    revision: String,
    #[serde(with = "bytes")]
    bytes: Vec<u8>,
    eof: bool,
}
pub(super) fn encode_file(chunk: &catalog::sources::FileChunk) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&EncodedFile {
        binary_encoding: Encoding::Base64,
        node: chunk.node.clone(),
        resource: chunk.resource.clone(),
        generation: chunk.generation.clone(),
        offset: chunk.offset,
        length: chunk.length,
        revision: chunk.revision.clone(),
        bytes: chunk.bytes.clone(),
        eof: chunk.eof,
    })?)
}
pub(super) fn decode_file(data: &[u8]) -> Result<catalog::sources::FileChunk> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Reply {
        Encoded(EncodedFile),
        Legacy(catalog::sources::FileChunk),
    }
    Ok(match serde_json::from_slice::<Reply>(data)? {
        Reply::Legacy(chunk) => chunk,
        Reply::Encoded(chunk) => catalog::sources::FileChunk {
            node: chunk.node,
            resource: chunk.resource,
            generation: chunk.generation,
            offset: chunk.offset,
            length: chunk.length,
            revision: chunk.revision,
            bytes: chunk.bytes,
            eof: chunk.eof,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn largest_wire_is_compact_and_journal_and_cli_stay_legacy() {
        let outcome = Outcome {
            actor: "a".into(),
            route: RouteInfo {
                node: "b".into(),
                resource: "r".into(),
                generation: "g".into(),
                exit: ExitInfo {
                    node: "c".into(),
                    resource: "e".into(),
                    generation: "eg".into(),
                    target: "127.0.0.1:1".parse().unwrap(),
                },
            },
            request: 1,
            state: "complete".into(),
            response: Some(HttpResult {
                status: 200,
                bytes: vec![255; 32 * 1024],
            }),
        };
        let wire = encode_outcome(&outcome).unwrap();
        let legacy = serde_json::to_vec(&outcome).unwrap();
        assert!(wire.len() < 45 * 1024);
        assert!(legacy.len() > 128 * 1024);
        for data in [wire.clone(), legacy.clone()] {
            assert_eq!(
                decode_outcome(&data).unwrap().response.unwrap().bytes,
                vec![255; 32 * 1024]
            );
        }
        assert!(
            serde_json::from_slice::<Outcome>(&legacy)
                .unwrap()
                .response
                .is_some()
        );
        let mut invalid: serde_json::Value = serde_json::from_slice(&wire).unwrap();
        invalid["binary_encoding"] = "unknown".into();
        assert!(decode_outcome(&serde_json::to_vec(&invalid).unwrap()).is_err());
        invalid["binary_encoding"] = "base64".into();
        invalid["response"]["bytes"] = STANDARD.encode(vec![0; 32769]).into();
        assert!(decode_outcome(&serde_json::to_vec(&invalid).unwrap()).is_err());
    }
}
