//! A trusted example plugin. It has no access to the graph or transport.
use khor_runtime::TextPlugin;

#[derive(Default)]
pub struct TextStats;

impl TextPlugin for TextStats {
    const CAPABILITY: &'static str = "text.stats";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    fn run(&self, input: &str) -> String {
        format!(
            "lines={} chars={} bytes={}",
            input.lines().count(),
            input.chars().count(),
            input.len()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_unicode_scalars_separately_from_utf8_bytes() {
        assert_eq!(TextStats.run("A\n中"), "lines=2 chars=3 bytes=5");
    }
}
