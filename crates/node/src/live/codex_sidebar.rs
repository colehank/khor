//! Display evidence for a directly hosted Codex that does not publish a
//! thread ID. It must never select a PID, persist a leaf or authorize input.
use super::{RegistryRow, now_ms, settle_done};
use crate::adaptor::{Findings, codex::Codex};
use crate::host::{RING_FORM_SNAPSHOT, RING_SAVE_EVERY, RingFile, ring_file_path};
use khor_core::{Millis, Session, State, StateStamp};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

#[derive(Default)]
pub(super) struct Reading {
    last: Option<String>,
    turn: Option<(State, i64)>,
}

/// The host and its own child establish the agent type independently of
/// which conversation is open. A shell running Codex does not qualify.
pub(super) fn direct(host: &RegistryRow, holds: &[u32], found: &Findings) -> bool {
    let Some(child) = host.host_child else {
        return false;
    };
    host.row.category.as_deref() == Some(crate::adaptor::codex::VENDOR)
        && found
            .procs
            .get(child)
            .is_some_and(|p| p.ppid.is_some() && p.ppid == host.pid)
        && holds
            .iter()
            .copied()
            .filter(|pid| {
                !found.procs.suspended(*pid) && crate::codex_terminal::scoped(&found.procs, *pid)
            })
            .eq([child])
}

pub(super) fn apply(row: &mut Session, raw: &mut State, reading: Reading, watermark: i64) {
    // Never reuse a previous leaf or the terminal's last line. Without
    // corroborated speech the direct host still has its own screen state.
    if let Some(doing) = row.doing.as_mut() {
        doing.command = None;
        doing.running = false;
        doing.last_line = None;
        doing.thread_unbound = false;
    }
    if let Some((word, at_ms)) = reading.turn
        && !(word == State::Busy && *raw == State::Blocked)
    {
        let (state, unread) = settle_done(word, at_ms, watermark);
        row.state = Some(StateStamp {
            state,
            at: Millis(at_ms.max(0) as u64),
        });
        row.unread = unread;
        *raw = word;
    }
    row.last = reading.last;
}

// The default native title is "[spinner ]name | project". Both parts
// are clipped by Codex in Unicode characters, including the three dots.
fn clipped(text: &str, width: usize) -> String {
    if text.chars().nth(width).is_some() {
        format!("{}...", text.chars().take(width - 3).collect::<String>())
    } else {
        text.to_owned()
    }
}

pub(super) fn reading(
    host: &RegistryRow,
    found: &Findings,
    names: &HashMap<String, (String, String)>,
) -> Reading {
    let Some(title) = host.row.doing.as_ref().and_then(|d| d.title.as_deref()) else {
        return Reading::default();
    };
    // Both frames of the attention animation mean the same thing. Codex
    // leaves task_started on disk for the entire duration of the prompt.
    let pending = title
        .strip_prefix("[ ! ] Action Required | ")
        .or_else(|| title.strip_prefix("[ . ] Action Required | "));
    let mut display =
        confirmed_turn(host, found, names, pending.unwrap_or(title)).unwrap_or_default();
    if host.word_outranks_disk {
        display.turn = None;
    } else if pending.is_some() {
        display.turn = host
            .row
            .state
            .map(|stamp| (State::Blocked, stamp.at.0 as i64));
    }
    display
}

fn confirmed_turn(
    host: &RegistryRow,
    found: &Findings,
    names: &HashMap<String, (String, String)>,
    title: &str,
) -> Option<Reading> {
    let title = title
        .strip_prefix(['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'])
        .and_then(|rest| rest.strip_prefix(' '))
        .unwrap_or(title);
    let (label, project) = title.rsplit_once(" | ")?;
    let cwd = host.row.place.as_deref()?;
    let dir = Path::new(cwd).file_name()?.to_str()?;
    if clipped(dir, 24) != project {
        return None;
    }
    let mut matches = found.rows.iter().filter(|row| {
        let s = &row.sighting;
        row.category == crate::adaptor::codex::VENDOR
            && s.cwd.as_deref() == Some(cwd)
            && names.get(&s.vendor_session_id).is_some_and(|(path, name)| {
                path == cwd && !name.is_empty() && clipped(name, 48) == label
            })
    });
    let sighting = &matches.next()?.sighting;
    if matches.next().is_some() || !sighting.pids.is_empty() {
        return None;
    }
    let (at_ms, screen) = snapshot(host)?;
    let path = found.codex_rollouts.get(&sighting.vendor_session_id)?;
    let last = Codex::last_said_at(path.clone())?;
    if !shows(&screen, &last) {
        // An active host publishes a frame only every 30 s. Use the
        // preceding message as evidence during that gap, never as the preview.
        let age = now_ms().checked_sub(at_ms)?;
        if !(0..=RING_SAVE_EVERY.as_millis() as i64 + 2_000).contains(&age) {
            return None;
        }
        let previous = Codex::said_at_snapshot(path, at_ms, &last)?;
        if !shows(&screen, &previous) {
            return None;
        }
    }
    Some(Reading {
        last: Some(last),
        turn: (!sighting.state_pending).then_some((sighting.word, sighting.at_ms)),
    })
}

// A title is not unique evidence. Confirm the public preview is actually
// painted as speech in this host's current frame. Never return screen text,
// inspect scrollback or wait for a terminal connection during a list poll.
fn snapshot(host: &RegistryRow) -> Option<(i64, Vec<String>)> {
    const LIMIT: u64 = 256 * 1024;
    let file = std::fs::File::open(ring_file_path(&host.dir)).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LIMIT).read_to_end(&mut bytes).ok()?;
    let frame = rmp_serde::from_slice::<RingFile>(&bytes).ok()?;
    let at_ms = i64::try_from(frame.at_ms).ok()?;
    if frame.form != RING_FORM_SNAPSHOT
        || at_ms < host.started_ms
        || at_ms > now_ms()
        || !(1..=500).contains(&frame.cols)
        || !(1..=200).contains(&frame.rows)
    {
        return None;
    }
    let mut screen = khor_detect::Screen::new(frame.rows, frame.cols);
    screen.feed(&frame.bytes);
    Some((at_ms, screen.output_before_prompt(frame.rows.into())))
}

fn shows(screen: &[String], message: &str) -> bool {
    let mut lines = screen.iter();
    'message: while let Some(line) = lines.next() {
        let Some(text) = line
            .strip_prefix(['•', '›'])
            .and_then(|s| s.strip_prefix(char::is_whitespace))
        else {
            continue;
        };
        // Paragraphs share a two-column indent. Another top-level marker
        // starts a new message, and deeper indentation belongs to activity.
        let continuation = lines
            .clone()
            .filter(|line| !line.trim().is_empty())
            .map_while(|line| {
                let text = line.strip_prefix("  ")?;
                (!text.starts_with(char::is_whitespace)).then_some(text)
            });
        let mut painted = String::new();
        for part in std::iter::once(text).chain(continuation) {
            let Some(rest) = message.strip_prefix(&painted) else {
                continue 'message;
            };
            // A soft wrap can split a word. Restore only the space that
            // belongs there, and undo Codex's rendering of Markdown bullets.
            if rest.starts_with(' ') || rest.is_empty() {
                painted.push(' ');
            }
            // A literal marker can be part of the text, including when
            // the preview ends before the visible line does.
            let rest = rest.trim_start();
            let normalized = part.split_whitespace().collect::<Vec<_>>().join(" ");
            let part = normalized.as_str();
            let digits = part.chars().take_while(char::is_ascii_digit).count();
            let content = if rest.starts_with(part) || part.starts_with(rest) {
                part
            } else if digits > 0 {
                part[digits..].strip_prefix(". ").unwrap_or(part)
            } else {
                part.strip_prefix("• ").unwrap_or(part)
            };
            painted.push_str(content);
            if painted.len() > message.len() {
                break;
            }
        }
        // Apply exactly the same clipping and trailing-space rules as the row.
        if khor_core::preview(&painted) == message {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn corroboration_follows_a_reply_across_paragraphs_and_rendered_lists() {
        let output = [
            "• Checked all the numbers.",
            "",
            "  The final version is ready for review.",
            "",
            "› Next question",
        ]
        .map(String::from);
        assert!(super::shows(
            &output,
            "Checked all the numbers. The final version is ready for review."
        ));
        assert!(!super::shows(&output, "Checked all the numbers."));
        assert!(!super::shows(
            &output,
            "Checked all the numbers. The final version is ready for review. Next question"
        ));
        let bullet_list = [
            "• 结果已核实。",
            "",
            "  • 核对文件",
            "  • 整理表格",
            "",
            "  可以打开 report.md 查看。",
        ]
        .map(String::from);
        let markdown = "**结果已核实。**\n\n- 核对文件\n- 整理表格\n\n可以打开 `report.md` 查看。";
        let preview = khor_core::preview(&khor_core::plain(markdown));
        assert!(super::shows(&bullet_list, &preview));
        let numbered = [
            "• 核对结果如下。",
            "",
            "  1. 核对信息",
            "  2. 完成表格",
            "",
            "  已完成。",
        ]
        .map(String::from);
        assert!(super::shows(
            &numbered,
            "核对结果如下。 核对信息 完成表格 已完成。"
        ));
        assert!(!super::shows(
            &numbered,
            "核对结果如下。 错误信息 完成表格 已完成。"
        ));
    }

    #[test]
    fn literal_list_markers_survive_clipping_in_the_middle_of_a_wrapped_line() {
        let start = "x".repeat(150);
        for part in ["• literal bullet in prose", "1. literal number in prose"] {
            let screen = [format!("• {start}"), format!("  {part}")];
            let preview = khor_core::preview(&format!("{start} {part}"));
            assert!(super::shows(&screen, &preview));
            assert!(!super::shows(&screen, &format!("{start} unrelated")));
        }
    }

    #[test]
    fn a_trailing_space_trimmed_at_the_preview_limit_is_still_a_word_boundary() {
        let start = "x".repeat(159);
        let message = format!("{start} final words");
        let preview = khor_core::preview(&message);
        assert_eq!(preview, start);
        assert!(super::shows(&[format!("• {message}")], &preview));
        assert!(!super::shows(
            &[format!("• {start}y final words")],
            &preview
        ));
    }

    #[test]
    fn corroboration_follows_wrapped_speech_and_stops_before_the_next_message() {
        let shows = |s: &str, message: &str| {
            super::shows(&s.lines().map(String::from).collect::<Vec<_>>(), message)
        };
        let screen = "› Check the\n  results\n\n• 已核实所有\n  结果，见附件。";
        assert!(shows(screen, "Check the results"));
        assert!(shows(screen, "已核实所有结果，见附件。"));
        assert!(shows(
            "• Checking the results\n    └ 4 tasks running",
            "Checking the results"
        ));
        assert!(!shows(
            "• Checking the results\n    └ 4 tasks running",
            "Checking the results └ 4 tasks running"
        ));
        assert!(!shows(screen, "Check the"));
        assert!(!shows(screen, "Check the results 已核实所有结果，见附件。"));
        assert!(!shows("logs: • finished", "finished"));
        assert!(!shows("•finished", "finished"));
        assert!(!shows("• a b", "ab"));
        let long = "进展".repeat(100);
        assert!(shows(&format!("• {long}"), &khor_core::preview(&long)));
    }
}
