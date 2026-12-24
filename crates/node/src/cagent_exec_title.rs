//! Bounded labels for historical Codex `exec` envelopes. Read literal call
//! arguments only; never execute code or infer shell operations from words.
use agent_client_protocol::schema::v1::ToolKind;

pub(crate) struct Summary {
    pub title: String,
    pub kind: ToolKind,
}

const MAX_CODE: usize = 64 * 1024;
fn space(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}
fn ident(bytes: &[u8], at: usize) -> usize {
    let mut end = at;
    while bytes
        .get(end)
        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'))
    {
        end += 1;
    }
    end
}
fn quoted(code: &str, at: usize) -> Option<(usize, Option<String>)> {
    let bytes = code.as_bytes();
    let quote = *bytes.get(at)?;
    if !matches!(quote, b'\'' | b'"' | b'`') {
        return None;
    }
    let mut end = at + 1;
    while end < bytes.len() {
        if bytes[end] == b'\\' {
            end += 2;
            continue;
        }
        if bytes[end] == quote {
            let value = if quote == b'"' {
                serde_json::from_str(&code[at..=end]).ok()
            } else if quote == b'\'' {
                let mut json = String::from("\"");
                let mut chars = code[at + 1..end].chars();
                while let Some(ch) = chars.next() {
                    match ch {
                        '\\' => match chars.next() {
                            Some('\'') => json.push('\''),
                            Some(next) => {
                                json.push('\\');
                                json.push(next);
                            }
                            None => return None,
                        },
                        '"' => json.push_str("\\\""),
                        _ => json.push(ch),
                    }
                }
                json.push('"');
                serde_json::from_str(&json).ok()
            } else {
                None
            };
            return Some((end + 1, value));
        }
        end += 1;
    }
    None
}
fn first_property(code: &str, at: usize) -> Option<(String, usize)> {
    let bytes = code.as_bytes();
    let mut at = space(bytes, at);
    if bytes.get(at) != Some(&b'{') {
        return None;
    }
    at = space(bytes, at + 1);
    let (end, key) = if matches!(bytes.get(at), Some(b'\'' | b'"')) {
        let (end, value) = quoted(code, at)?;
        (end, value?)
    } else {
        let end = ident(bytes, at);
        (end, code.get(at..end)?.to_owned())
    };
    at = space(bytes, end);
    if bytes.get(at) != Some(&b':') {
        return None;
    }
    Some((key, space(bytes, at + 1)))
}

fn first_argument(code: &str, at: usize) -> Option<String> {
    let (key, value) = first_property(code, at)?;
    matches!(key.as_str(), "cmd" | "command" | "description" | "title")
        .then(|| quoted(code, value).and_then(|(_, text)| text))
        .flatten()
}

fn operation(code: &str, at: usize, name: &str) -> (String, ToolKind) {
    match name {
        "exec_command" => (
            first_argument(code, at)
                .filter(|text| !text.trim().is_empty())
                .unwrap_or_else(|| name.into()),
            ToolKind::Execute,
        ),
        "write_stdin" => ("write_stdin".into(), ToolKind::Execute),
        "web__run" | "web_run" => {
            let Some((key, value)) = first_property(code, at) else {
                return ("web.run".into(), ToolKind::Fetch);
            };
            let (label, kind, field) = match key.as_str() {
                "search_query" | "image_query" => ("web.search", ToolKind::Search, "q"),
                "open" | "click" | "find" | "screenshot" => ("web.open", ToolKind::Fetch, "ref_id"),
                _ => return ("web.run".into(), ToolKind::Fetch),
            };
            let bytes = code.as_bytes();
            let nested = (bytes.get(value) == Some(&b'['))
                .then(|| space(bytes, value + 1))
                .and_then(|index| first_property(code, index))
                .filter(|(key, _)| key == field)
                .and_then(|(_, index)| quoted(code, index)?.1);
            (
                nested
                    .filter(|text| !text.trim().is_empty())
                    .map_or_else(|| label.into(), |text| format!("{label} {text}")),
                kind,
            )
        }
        "clock__curr_time" => ("clock".into(), ToolKind::Other),
        "view_image" => (
            first_property(code, at)
                .filter(|(key, _)| key == "path")
                .and_then(|(_, value)| quoted(code, value)?.1)
                .unwrap_or_else(|| name.into()),
            ToolKind::Read,
        ),
        _ => (name.into(), ToolKind::Other),
    }
}
fn short(text: &str, limit: usize) -> String {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(limit)
        .collect()
}
pub(crate) fn summarize(code: &str) -> Option<Summary> {
    let mut end = code.len().min(MAX_CODE);
    while !code.is_char_boundary(end) {
        end -= 1;
    }
    let code = &code[..end];
    let bytes = code.as_bytes();
    let mut at = 0;
    let mut labels = Vec::new();
    let mut calls = 0;
    let mut kind = None;
    while at < bytes.len() && calls < 32 {
        if matches!(bytes[at], b'\'' | b'"' | b'`') {
            let Some((end, _)) = quoted(code, at) else {
                break;
            };
            at = end;
            continue;
        }
        if bytes[at..].starts_with(b"//") {
            at += bytes[at..]
                .iter()
                .position(|b| *b == b'\n')
                .unwrap_or(bytes.len() - at);
            continue;
        }
        if bytes[at..].starts_with(b"/*") {
            let Some(end) = bytes[at + 2..].windows(2).position(|pair| pair == b"*/") else {
                break;
            };
            at += end + 4;
            continue;
        }
        // Division and regex syntax are ambiguous without a complete JS AST.
        // Stop at that boundary rather than recognizing calls inside a regex.
        if bytes[at] == b'/' {
            break;
        }
        let boundary = at == 0
            || !(bytes[at - 1].is_ascii_alphanumeric()
                || matches!(bytes[at - 1], b'_' | b'$' | b'.'));
        if boundary && bytes[at..].starts_with(b"tools.") {
            let start = at + 6;
            let end = ident(bytes, start);
            let open = space(bytes, end);
            if end > start && bytes.get(open) == Some(&b'(') {
                let name = &code[start..end];
                let (label, next) = operation(code, open + 1, name);
                kind = Some(match kind {
                    None => next,
                    Some(prior) if prior == next => prior,
                    Some(_) => ToolKind::Other,
                });
                let label = short(&label, 120);
                calls += 1;
                if labels.len() < 3 && !labels.contains(&label) {
                    labels.push(label);
                }
                at = open + 1;
                continue;
            }
        }
        at += 1;
    }
    if labels.is_empty() {
        return None;
    }
    Some(Summary {
        title: labels.join(" · ").chars().take(240).collect(),
        kind: kind?,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn summarize(code: &str) -> Option<String> {
        super::summarize(code).map(|s| s.title)
    }
    #[test]
    fn literal_commands_are_the_label_not_the_exec_envelope() {
        assert_eq!(summarize(r#"const r=await tools.exec_command({cmd:"git status --short",yield_time_ms:1000});"#).as_deref(),Some("git status --short"));
        assert_eq!(
            summarize("await tools.exec_command({'cmd':'rg --files src'});").as_deref(),
            Some("rg --files src")
        );
        assert_eq!(summarize(r#"await Promise.all([tools.exec_command({cmd:"git status"}),tools.exec_command({cmd:"git diff"})])"#).as_deref(),Some("git status · git diff"));
    }
    #[test]
    fn strings_comments_templates_and_dynamic_values_do_not_invent_operations() {
        assert!(summarize(r#"const text='tools.exec_command({cmd:"fake"})'; // tools.exec_command({cmd:"fake"})"#).is_none());
        assert!(
            summarize("/* tools.exec_command({cmd:'fake'}) */ `tools.exec_command({cmd:'fake'})`")
                .is_none()
        );
        assert_eq!(
            summarize("await tools.exec_command({cmd:dynamic});").as_deref(),
            Some("exec_command")
        );
        assert_eq!(
            summarize("await tools.write_stdin({session_id:123,chars:''});").as_deref(),
            Some("write_stdin")
        );
    }
    #[test]
    fn escaped_unicode_and_large_inputs_stay_bounded() {
        assert_eq!(
            summarize(r#"await tools.exec_command({cmd:'printf \'你好\''});"#).as_deref(),
            Some("printf '你好'")
        );
        assert!(
            summarize(&format!(
                "{}tools.exec_command({{cmd:\"late\"}})",
                " ".repeat(MAX_CODE + 10)
            ))
            .is_none()
        );
        assert!(
            summarize(&format!(
                "tools.exec_command({{cmd:{}}})",
                serde_json::to_string(&"x".repeat(1000)).unwrap()
            ))
            .unwrap()
            .chars()
            .count()
                <= 240
        );
    }
    #[test]
    fn wrapper_kinds_follow_literal_operations() {
        let web =
            super::summarize(r#"await tools.web__run({search_query:[{q:"Rust bindings"}]});"#)
                .unwrap();
        assert_eq!(web.title, "web.search Rust bindings");
        assert_eq!(web.kind, ToolKind::Search);
        assert_eq!(
            super::summarize(r#"await tools.web__run({open:[{ref_id:"https://example.com"}]})"#)
                .unwrap()
                .kind,
            ToolKind::Fetch
        );
        assert_eq!(
            super::summarize("await tools.clock__curr_time({})")
                .unwrap()
                .kind,
            ToolKind::Other
        );
        assert_eq!(
            super::summarize("tools.exec_command({cmd:'id'}); tools.web__run({open:[]})")
                .unwrap()
                .kind,
            ToolKind::Other
        );
        assert!(super::summarize("await eval(load('run'))(tasks)").is_none());
    }
}
