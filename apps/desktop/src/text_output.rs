//! Linear text projection only; vte owns escape/UTF-8 parsing. This is not a TUI grid.
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
#[derive(Default)]
struct Text(String);
impl vte::Perform for Text {
    fn print(&mut self, c: char) {
        self.0.push(c);
    }
    fn execute(&mut self, byte: u8) {
        match byte {
            b'\n' => self.0.push('\n'),
            b'\t' => self.0.push_str("    "),
            8 => {
                if let Some((index, _)) = self.0.grapheme_indices(true).next_back() {
                    self.0.truncate(index);
                }
            }
            _ => {}
        }
    }
}
pub fn project(bytes: &[u8]) -> String {
    let mut parser = vte::Parser::new();
    let mut text = Text::default();
    parser.advance(&mut text, bytes);
    text.0
}
pub fn rows(text: &str, cells: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for line in text.split('\n') {
        let mut row = String::new();
        let mut width = 0;
        for grapheme in line.graphemes(true) {
            let next = grapheme.width();
            if width + next > cells.max(1) && !row.is_empty() {
                rows.push(std::mem::take(&mut row));
                width = 0;
            }
            row.push_str(grapheme);
            width += next;
        }
        rows.push(row);
    }
    rows
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escape_sequences_and_titles_are_not_displayed() {
        assert_eq!(
            project(b"\x1b[?1034h\x1b]0;private title\x07\x1b[31mhello\x1b[0m\r\n"),
            "hello\n"
        );
    }
    #[test]
    fn narrow_rows_retain_unicode_without_splitting_graphemes() {
        let text = "中e\u{301}文abcdef";
        let rows = rows(text, 2);
        assert_eq!(rows.concat(), text);
        assert!(rows.iter().all(|row| row.width() <= 2));
        assert!(rows.iter().any(|row| row.contains("e\u{301}")));
    }

    #[test]
    fn kitty_payloads_are_not_projected_into_plain_text() {
        assert_eq!(
            project(b"before\x1b_Ga=T,f=100,i=8,m=1;iVBORw0K\x1b\\\x1b_Gm=0;Ggo=\x1b\\after"),
            "beforeafter"
        );
    }
}
