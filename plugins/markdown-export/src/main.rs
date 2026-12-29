//! Standalone package program. Its one input is the authorized selection.
use khor_markdown_export::MarkdownExport;
use khor_runtime::{
    TextPlugin,
    helper::{HELPER_PROTOCOL_VERSION, HelperRequest, HelperResponse},
};
use std::io::Read;

const MAX_WIRE: u64 = 128 * 1024;

fn convert(input: &[u8]) -> Option<String> {
    let envelope: HelperRequest = serde_json::from_slice(input).ok()?;
    if envelope.protocol_version != HELPER_PROTOCOL_VERSION
        || envelope.package_id != MarkdownExport::CAPABILITY
    {
        return None;
    }
    let selection = envelope.request.as_str()?;
    if selection.is_empty() || selection.len() > 16 * 1024 {
        return None;
    }
    Some(MarkdownExport.run(selection))
}

fn main() -> std::io::Result<()> {
    let mut input = Vec::new();
    std::io::stdin()
        .take(MAX_WIRE + 1)
        .read_to_end(&mut input)?;
    let document = (input.len() <= MAX_WIRE as usize)
        .then(|| convert(&input))
        .flatten();
    let response = HelperResponse {
        protocol_version: HELPER_PROTOCOL_VERSION,
        ok: document.is_some(),
        error: document.is_none().then(|| "invalid selection".to_owned()),
        output: document.map(Into::into),
    };
    serde_json::to_writer(std::io::stdout(), &response)?;
    println!();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_context_and_unknown_input() {
        let mut request = serde_json::json!({"protocol_version":1, "package_id":"markdown.export", "request":"ok"});
        assert_eq!(
            convert(request.to_string().as_bytes()),
            Some(MarkdownExport.run("ok"))
        );
        for invalid in [
            serde_json::Value::Null,
            serde_json::json!(""),
            serde_json::json!("x".repeat(16 * 1024 + 1)),
            serde_json::json!({"text":"ok","path":"other"}),
        ] {
            request["request"] = invalid;
            assert!(convert(request.to_string().as_bytes()).is_none());
        }
        request["request"] = "ok".into();
        request["package_id"] = "other".into();
        assert!(convert(request.to_string().as_bytes()).is_none());
    }
}
