//! QA-only comparison for two public desktop engines. Uses synthetic strings.
use super::{CellFlags, Grid, GridSnapshot, TerminalEngine};
fn visible(snapshot: &GridSnapshot) -> Vec<String> {
    snapshot
        .rows
        .iter()
        .map(|row| {
            let mut line = String::new();
            for cell in row {
                let val = if cell.text.is_empty() {
                    " "
                } else {
                    &cell.text
                };
                line.push_str(val);
            }
            line.trim_end_matches(' ').to_owned()
        })
        .collect()
}
fn cursors(s: &GridSnapshot) -> Vec<(usize, usize)> {
    let mut result = Vec::new();
    for (i, row) in s.rows.iter().enumerate() {
        let mut col = 0;
        for cell in row {
            if cell.cursor {
                result.push((i, col));
            }
            col += cell.width;
        }
    }
    result
}
fn styles(s: &GridSnapshot) -> Vec<(usize, bool, bool, bool)> {
    s.rows
        .iter()
        .flatten()
        .filter(|c| !c.text.trim().is_empty())
        .map(|c| {
            (
                c.width,
                c.flags.contains(CellFlags::BOLD),
                c.flags.contains(CellFlags::INVERSE),
                c.flags.contains(CellFlags::HIDDEN),
            )
        })
        .collect()
}
fn compare(label: &str, a: &dyn TerminalEngine, b: &dyn TerminalEngine) -> usize {
    let l = a.snapshot();
    let r = b.snapshot();
    let mut mismatches = 0;
    macro_rules! same {
        ($key:expr,$l:expr,$r:expr) => {{
            let x = $l;
            let y = $r;
            if x != y {
                mismatches += 1;
                println!("{label} {} alacritty={x:?} ghostty={y:?}", $key);
            }
        }};
    }
    same!("columns", l.columns, r.columns);
    same!("text", visible(&l), visible(&r));
    same!("width+style", styles(&l), styles(&r));
    same!("cursor", cursors(&l), cursors(&r));
    same!("history", l.display_offset, r.display_offset);
    same!("alternate", l.alternate_screen, r.alternate_screen);
    same!("application", l.application_cursor, r.application_cursor);
    same!("paste", l.bracketed_paste, r.bracketed_paste);
    println!("sample={label} mismatches={mismatches}");
    mismatches
}
fn make() -> (Grid, Box<dyn TerminalEngine>) {
    (
        Grid::new(24, 4).unwrap(),
        Box::new(khor_terminal::ghostty_vt::GhosttyEngine::new(24, 4).unwrap()),
    )
}
#[test]
fn cells_mode_and_responses() {
    let (mut a, mut b) = make();
    let mut mismatch = 0;
    for (tag, text, auth) in [
        ("ascii", "hello\r\n", Some(1)),
        ("wide", "中文e\u{301}", Some(1)),
        ("styles", "\x1b[1mBold\x1b[0;7mR\x1b[27;8mH\x1b[0m", Some(1)),
        ("paste-app", "\x1b[?2004h\x1b[?1h\x1b[6n", Some(1)),
        ("alt", "\x1b[?1049h\x1b[2J\x1b[Htest\x1b[6n", Some(1)),
        ("hidden", "\x1b[?25l", Some(1)),
        (
            "return",
            "\x1b[?25h\x1b[?1049l\x1b[?2004l\x1b[?1l\x1b[6n",
            Some(1),
        ),
        ("replay", "\x1b[6n", None),
        ("partial", "\x1b[6", Some(1)),
        ("new-owner", "n", Some(2)),
        ("retained", "\x1b[6n", Some(2)),
    ] {
        let mut left = Vec::new();
        let mut right = Vec::new();
        for x in text.as_bytes() {
            left.extend(a.feed_in_epoch(&[*x], auth).concat());
            right.extend(b.feed_in_epoch(&[*x], auth).concat());
        }
        if tag == "replay" || tag == "new-owner" {
            assert!(left.is_empty() && right.is_empty());
        }
        if tag == "retained" {
            assert!(!left.is_empty() && !right.is_empty());
        }
        if left != right {
            println!("{tag} CPR mismatches {left:?} {right:?}");
            mismatch += 1;
        }
        mismatch += compare(tag, &a, &*b);
    }
    assert_eq!(mismatch, 0);
}
#[test]
fn scroll_and_recover() {
    let (mut a, mut b) = make();
    let mut n = 0;
    for i in 0..12 {
        let line = format!("row-{i}\r\n");
        a.feed_in_epoch(line.as_bytes(), Some(1));
        b.feed_in_epoch(line.as_bytes(), Some(1));
    }
    n += compare("bottom", &a, &*b);
    a.scroll(3);
    b.scroll(3);
    n += compare("older", &a, &*b);
    a.scroll(-1);
    b.scroll(-1);
    n += compare("newer", &a, &*b);
    a.scroll_to_bottom();
    b.scroll_to_bottom();
    n += compare("last", &a, &*b);
    assert!(a.resize(12, 5) && b.resize(12, 5));
    n += compare("resize", &a, &*b);
    assert_eq!(n, 0);
}
