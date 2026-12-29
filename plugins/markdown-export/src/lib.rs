//! A narrow, trusted Markdown export plugin.
//!
//! The plugin receives already-authorized text from its caller and returns a
//! deterministic Markdown document. It has no filesystem, network, process or
//! identity access. Selection and authorization stay with the Workbench/Host.
use khor_runtime::TextPlugin;

#[derive(Default)]
pub struct MarkdownExport;

impl TextPlugin for MarkdownExport {
    const CAPABILITY: &'static str = "markdown.export";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    fn run(&self, input: &str) -> String {
        format!("# Khor export\n\n{}\n", fenced_body(input))
    }
}

fn fenced_body(input: &str) -> String {
    // Use a longer fence than any run in the input so exporting arbitrary text
    // cannot terminate the generated block early. The selected content is
    // preserved byte-for-byte inside the fence.
    let max_run = input.split(|ch| ch != '`').map(str::len).max().unwrap_or(0);
    let fence_len = max_run.max(3) + 1;
    let fence = "`".repeat(fence_len);
    format!("{fence}\n{input}\n{fence}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use khor_runtime::TextPlugin;

    #[test]
    fn exports_unicode_selection_without_losing_content() {
        let input = "标题\n内容 🌐";
        let output = MarkdownExport.run(input);
        assert!(output.starts_with("# Khor export\n\n"));
        assert!(output.contains(input));
        assert!(output.ends_with("\n"));
    }

    #[test]
    fn fence_is_longer_than_backtick_prefixes_in_input() {
        let input = "```\ncode\n````\nmore";
        let output = MarkdownExport.run(input);
        assert!(output.contains("`````\n"));
        assert!(output.contains(input));
        assert!(output.ends_with("`````\n"));
    }

    #[test]
    fn indented_backticks_cannot_escape_the_export() {
        let input = "   `````\n# still selected";
        assert!(MarkdownExport.run(input).ends_with("\n``````\n"));
    }

    #[test]
    fn manifest_is_stable() {
        let manifest = MarkdownExport::manifest();
        assert_eq!(manifest.id, "markdown.export");
        assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
        assert!(manifest.compatible());
    }
}
