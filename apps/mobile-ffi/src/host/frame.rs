//! Pointer-free, sparse visible frames. Each page is scoped to one capture and authority.
//! Wire layout lives in include/khor_mobile_ffi.h and is shared by both native hosts.

use super::*;
use khor_mobile::{
    Appearance, CellFlags, Color, Density, GridSnapshot, Material, Palette, TerminalColor, Theme,
    TouchAction,
};

const PAGE_BYTES: usize = 1024;
const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

pub(super) struct CachedFrame {
    generation: u64,
    bytes: Vec<u8>,
}

#[repr(C)]
#[derive(Default)]
pub struct KhorMobileFrame {
    pub code: i32,
    pub columns: u32,
    pub lines: u32,
    pub flags: u32,
    pub generation: u64,
    pub byte_count: u32,
    pub reserved: u32,
}

#[repr(C)]
pub struct KhorMobilePage {
    pub code: i32,
    pub count: u32,
    pub bytes: [u8; PAGE_BYTES],
}

#[repr(C)]
pub struct KhorMobileTheme {
    pub canvas: u32,
    pub ink: u32,
    pub muted: u32,
    pub accent: u32,
    pub fill: u32,
    pub gap: u16,
    pub body: u16,
    pub caption: u16,
    pub pane_head: u16,
}

fn theme(dark: u8, compact: u8) -> Theme {
    let appearance = if dark == 0 {
        Appearance::Light
    } else {
        Appearance::Dark
    };
    let density = if compact == 0 {
        Density::Comfortable
    } else {
        Density::Compact
    };
    Theme::resolve(appearance, Material::Opaque, density)
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_mobile_theme(dark: u8, compact: u8) -> KhorMobileTheme {
    let Theme {
        palette, spacing, ..
    } = theme(dark, compact);
    KhorMobileTheme {
        canvas: palette.canvas.packed(),
        ink: palette.ink.packed(),
        muted: palette.muted.packed(),
        accent: palette.accent.packed(),
        fill: palette.fill.packed(),
        gap: spacing.gap_in,
        body: spacing.body,
        caption: spacing.caption,
        pane_head: spacing.pane_head,
    }
}

fn color(value: TerminalColor, palette: &Palette) -> Color {
    match value {
        TerminalColor::Spec { r, g, b } => Color::rgba(u32::from_be_bytes([r, g, b, 255])),
        TerminalColor::Foreground => palette.ink,
        TerminalColor::Background => palette.canvas,
        TerminalColor::Cursor => palette.accent,
        TerminalColor::Indexed(index) | TerminalColor::Named(index) => palette
            .terminal_ansi
            .get(usize::from(index))
            .copied()
            .unwrap_or(palette.ink),
    }
}

fn encode(grid: GridSnapshot, palette: Palette) -> Result<Vec<u8>, i32> {
    let mut bytes = Vec::new();
    for (row, cells) in grid.rows.into_iter().enumerate() {
        let mut column = 0_usize;
        for cell in cells {
            let x = column;
            column += cell.width;
            let mut fg = color(cell.foreground, &palette);
            let mut bg = color(cell.background, &palette);
            if cell.flags.contains(CellFlags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let text = if cell.flags.contains(CellFlags::HIDDEN) {
                ""
            } else {
                &cell.text
            };
            if !cell.cursor && bg == palette.canvas && matches!(text, "" | " ") {
                continue;
            }
            let len = u16::try_from(text.len()).map_err(|_| KHOR_MOBILE_REJECTED)?;
            if bytes.len() + 16 + text.len() > MAX_FRAME_BYTES {
                return Err(KHOR_MOBILE_REJECTED);
            }
            let style =
                u8::from(cell.flags.contains(CellFlags::BOLD)) | (u8::from(cell.cursor) << 1);
            bytes.extend_from_slice(&(row as u16).to_le_bytes());
            bytes.extend_from_slice(&(x as u16).to_le_bytes());
            bytes.push(cell.width as u8);
            bytes.push(style);
            bytes.extend_from_slice(&fg.packed().to_le_bytes());
            bytes.extend_from_slice(&bg.packed().to_le_bytes());
            bytes.extend_from_slice(&len.to_le_bytes());
            bytes.extend_from_slice(text.as_bytes());
        }
    }
    Ok(bytes)
}

fn check_visible(session: &FfiSession, authority: u64) -> Result<(), i32> {
    check_authority(session, authority)?;
    if session.adapter.lifecycle() != Lifecycle::Foreground
        || session.adapter.connection_state() != MobileConnectionState::Ready
    {
        return Err(KHOR_MOBILE_REJECTED);
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_mobile_frame(handle: u64, authority: u64, dark: u8) -> KhorMobileFrame {
    with_session(handle, |session| {
        check_visible(session, authority)?;
        session.frame = None;
        let snapshot = session.adapter.snapshot();
        let flags = u32::from(snapshot.grid.application_cursor)
            | (u32::from(snapshot.grid.bracketed_paste) << 1)
            | (u32::from(snapshot.grid.alternate_screen) << 2);
        let bytes = encode(snapshot.grid, theme(dark, 0).palette)?;
        let byte_count = bytes.len() as u32;
        let generation = next_id(&NEXT_GENERATION).ok_or(KHOR_MOBILE_INTERNAL_ERROR)?;
        session.frame = Some(CachedFrame { generation, bytes });
        Ok(KhorMobileFrame {
            code: KHOR_MOBILE_OK,
            columns: snapshot.columns as u32,
            lines: snapshot.lines as u32,
            flags,
            generation,
            byte_count,
            reserved: 0,
        })
    })
    .flatten()
    .unwrap_or_else(|code| KhorMobileFrame {
        code,
        ..Default::default()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_mobile_frame_page(
    handle: u64,
    authority: u64,
    generation: u64,
    index: u32,
) -> KhorMobilePage {
    let mut page = KhorMobilePage {
        code: KHOR_MOBILE_OK,
        count: 0,
        bytes: [0; PAGE_BYTES],
    };
    let result = with_session(handle, |session| {
        check_visible(session, authority)?;
        let frame = session
            .frame
            .as_ref()
            .filter(|frame| frame.generation == generation)
            .ok_or(KHOR_MOBILE_STALE_AUTHORITY)?;
        let chunk = frame
            .bytes
            .chunks(PAGE_BYTES)
            .nth(index as usize)
            .ok_or(KHOR_MOBILE_NOT_FOUND)?;
        page.bytes[..chunk.len()].copy_from_slice(chunk);
        page.count = chunk.len() as u32;
        Ok(())
    })
    .flatten();
    if let Err(code) = result {
        page.code = code;
    }
    page
}

fn scroll(handle: u64, authority: u64, action: TouchAction) -> i32 {
    with_session(handle, |session| {
        check_visible(session, authority)?;
        session.frame = None;
        session
            .adapter
            .apply_touch(action)
            .map(result_for_bool)
            .map_err(|_| KHOR_MOBILE_REJECTED)
    })
    .flatten()
    .unwrap_or_else(|code| code)
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_mobile_scroll(handle: u64, authority: u64, lines: i32) -> i32 {
    if !(-65535..=65535).contains(&lines) {
        return KHOR_MOBILE_INVALID_ARGUMENT;
    }
    scroll(handle, authority, TouchAction::ScrollLines(lines))
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_mobile_scroll_to_bottom(handle: u64, authority: u64) -> i32 {
    scroll(handle, authority, TouchAction::ScrollToBottom)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(handle: u64, bytes: &[u8]) {
        for bytes in bytes.chunks(8) {
            let mut packed = [0; 8];
            packed[..bytes.len()].copy_from_slice(bytes);
            assert_eq!(
                khor_mobile_feed_chunk(handle, 17, u64::from_le_bytes(packed), bytes.len() as u8),
                KHOR_MOBILE_OK
            );
        }
    }

    #[test]
    fn pages_are_bounded_sparse_utf8_and_omit_hidden_text() {
        let h = khor_mobile_create(100, 8);
        assert_eq!(khor_mobile_attach(h, 17), KHOR_MOBILE_OK);
        feed(h, "中a\x1b[8mSECRET\x1b[0m".as_bytes());
        feed(h, &[b'x'; 130]);
        let frame = khor_mobile_frame(h, 17, 1);
        assert_eq!(frame.code, KHOR_MOBILE_OK);
        assert!(frame.byte_count > 2 * PAGE_BYTES as u32);
        let mut bytes = Vec::new();
        for index in 0..frame.byte_count.div_ceil(PAGE_BYTES as u32) {
            let page = khor_mobile_frame_page(h, 17, frame.generation, index);
            assert_eq!(page.code, KHOR_MOBILE_OK);
            bytes.extend_from_slice(&page.bytes[..page.count as usize]);
        }
        assert_eq!(bytes.len(), frame.byte_count as usize);
        assert_eq!(bytes[4], 2);
        assert_eq!(&bytes[16..19], "中".as_bytes());
        assert_eq!(bytes[19 + 2], 2);
        let mut offset = 0;
        let mut text = String::new();
        while offset < bytes.len() {
            let len = u16::from_le_bytes([bytes[offset + 14], bytes[offset + 15]]) as usize;
            offset += 16;
            text.push_str(std::str::from_utf8(&bytes[offset..offset + len]).unwrap());
            offset += len;
        }
        assert_eq!(text, format!("中a{}", "x".repeat(130)));
        let page = khor_mobile_frame_page(h, 17, frame.generation, u32::MAX);
        assert_eq!(page.code, KHOR_MOBILE_NOT_FOUND);
        assert_eq!(page.count, 0);
        assert!(page.bytes.iter().all(|b| *b == 0));
        khor_mobile_destroy(h);
    }

    #[test]
    fn captures_are_scoped_to_handle_and_mutations_and_cannot_replay() {
        let h = khor_mobile_create(8, 2);
        let other = khor_mobile_create(8, 2);
        for handle in [h, other] {
            assert_eq!(khor_mobile_attach(handle, 17), KHOR_MOBILE_OK);
            feed(handle, b"123\r\n456\r\n789");
        }
        let generation = || khor_mobile_frame(h, 17, 1).generation;
        let stale = |id| {
            let page = khor_mobile_frame_page(h, 17, id, 0);
            assert_eq!(page.code, KHOR_MOBILE_STALE_AUTHORITY);
            assert_eq!(page.count, 0);
        };
        let capture = generation();
        stale(khor_mobile_frame(other, 17, 1).generation);
        assert_ne!(capture, generation());
        stale(capture);
        let capture = generation();
        assert_eq!(khor_mobile_scroll(h, 17, -1), KHOR_MOBILE_OK);
        stale(capture);
        let capture = generation();
        assert_eq!(khor_mobile_scroll_to_bottom(h, 17), KHOR_MOBILE_OK);
        stale(capture);
        let capture = generation();
        feed(h, b"a");
        stale(capture);
        let capture = generation();
        assert_eq!(khor_mobile_resize(h, 17, 10, 2), KHOR_MOBILE_OK);
        stale(capture);
        assert_eq!(
            khor_mobile_scroll(h, 17, i32::MIN),
            KHOR_MOBILE_INVALID_ARGUMENT
        );
        let capture = generation();
        assert_eq!(khor_mobile_begin_reconnect_for(h, 17), KHOR_MOBILE_OK);
        assert_eq!(khor_mobile_frame(h, 17, 1).code, KHOR_MOBILE_REJECTED);
        assert_eq!(khor_mobile_attach(h, 17), KHOR_MOBILE_REJECTED);
        assert_eq!(khor_mobile_finish_reconnect(h, 17), KHOR_MOBILE_OK);
        stale(capture);
        let capture = generation();
        assert_eq!(khor_mobile_set_lifecycle(h, 1), KHOR_MOBILE_OK);
        assert_eq!(
            khor_mobile_frame_page(h, 17, capture, 0).code,
            KHOR_MOBILE_REJECTED
        );
        assert_eq!(khor_mobile_set_lifecycle(h, 0), KHOR_MOBILE_OK);
        assert_eq!(khor_mobile_finish_reconnect(h, 17), KHOR_MOBILE_OK);
        stale(capture);
        khor_mobile_destroy(h);
        assert_eq!(khor_mobile_frame(h, 17, 1).code, KHOR_MOBILE_INVALID_HANDLE);
        khor_mobile_destroy(other);
    }

    #[test]
    fn revoke_purges_input_and_replacement_discards_screen_and_scrollback() {
        let h = khor_mobile_create(40, 3);
        assert_eq!(khor_mobile_attach(h, 17), KHOR_MOBILE_OK);
        assert_eq!(khor_mobile_send_input(h, 17, 1, 1), KHOR_MOBILE_REJECTED);
        assert_eq!(
            khor_mobile_set_access_for(h, 17, KHOR_MOBILE_CONTROL),
            KHOR_MOBILE_OK
        );
        feed(h, b"private\r\nprivate\r\nprivate\r\nprivate\x1b[6n");
        assert_eq!(khor_mobile_send_input(h, 17, 1, 1), KHOR_MOBILE_OK);
        let captured = khor_mobile_frame(h, 17, 0);
        assert_eq!(
            khor_mobile_set_access_for(h, 17, KHOR_MOBILE_OBSERVE),
            KHOR_MOBILE_OK
        );
        let status = khor_mobile_status(h);
        assert_eq!((status.pending_input, status.pending_response), (0, 0));
        assert_eq!(
            khor_mobile_frame_page(h, 17, captured.generation, 0).count,
            0
        );
        let old = khor_mobile_frame(h, 17, 0);
        assert!(old.byte_count > 16);
        assert_eq!(khor_mobile_attach(h, 20), KHOR_MOBILE_OK);
        assert_eq!(khor_mobile_frame_page(h, 17, old.generation, 0).count, 0);
        assert_eq!(khor_mobile_scroll(h, 20, -20), KHOR_MOBILE_OK);
        let blank = khor_mobile_frame(h, 20, 0);
        assert_eq!(blank.code, KHOR_MOBILE_OK);
        assert!(blank.byte_count <= 16);
        assert_eq!(khor_mobile_detach_for(h, 20), KHOR_MOBILE_OK);
        assert_eq!(
            khor_mobile_frame(h, 20, 0).code,
            KHOR_MOBILE_STALE_AUTHORITY
        );
        assert_eq!(khor_mobile_attach(h, 20), KHOR_MOBILE_OK);
        assert_eq!(khor_mobile_frame_page(h, 20, blank.generation, 0).count, 0);
        khor_mobile_destroy(h);
    }
}
