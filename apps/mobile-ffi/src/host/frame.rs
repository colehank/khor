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
    images: Vec<khor_mobile::Placement>,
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
        let images = snapshot.images;
        let flags = u32::from(snapshot.grid.application_cursor)
            | (u32::from(snapshot.grid.bracketed_paste) << 1)
            | (u32::from(snapshot.grid.alternate_screen) << 2)
            | ((images.len() as u32) << 8);
        let bytes = encode(snapshot.grid, theme(dark, 0).palette)?;
        let byte_count = bytes.len() as u32;
        let generation = next_id(&NEXT_GENERATION).ok_or(KHOR_MOBILE_INTERNAL_ERROR)?;
        session.frame = Some(CachedFrame {
            generation,
            bytes,
            images,
        });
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

#[repr(C)]
#[derive(Default)]
pub struct KhorMobileImage {
    pub code: i32,
    pub plane: u32,
    pub pixels_id: u64,
    pub width: u32,
    pub height: u32,
    pub sx: u32,
    pub sy: u32,
    pub sw: u32,
    pub sh: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

fn with_placement<R>(
    handle: u64,
    authority: u64,
    generation: u64,
    index: u32,
    read: impl FnOnce(&khor_mobile::Placement) -> Result<R, i32>,
) -> Result<R, i32> {
    with_session(handle, |session| {
        check_visible(session, authority)?;
        let frame = session
            .frame
            .as_ref()
            .filter(|f| f.generation == generation)
            .ok_or(KHOR_MOBILE_STALE_AUTHORITY)?;
        read(
            frame
                .images
                .get(index as usize)
                .ok_or(KHOR_MOBILE_NOT_FOUND)?,
        )
    })
    .flatten()
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_mobile_image(
    handle: u64,
    authority: u64,
    generation: u64,
    index: u32,
) -> KhorMobileImage {
    use khor_mobile::ImagePlane;
    with_placement(handle, authority, generation, index, |p| {
        let [sx, sy, sw, sh] = p.source;
        Ok(KhorMobileImage {
            code: KHOR_MOBILE_OK,
            plane: match p.plane {
                ImagePlane::BelowBackground => 0,
                ImagePlane::BelowText => 1,
                ImagePlane::AboveText => 2,
            },
            pixels_id: p.picture.generation,
            width: p.picture.width,
            height: p.picture.height,
            sx,
            sy,
            sw,
            sh,
            x: p.origin[0] as f32 + p.offset[0] as f32 / p.cell[0] as f32,
            y: p.origin[1] as f32 + p.offset[1] as f32 / p.cell[1] as f32,
            w: p.size[0] as f32 / p.cell[0] as f32,
            h: p.size[1] as f32 / p.cell[1] as f32,
        })
    })
    .unwrap_or_else(|code| KhorMobileImage {
        code,
        ..Default::default()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_mobile_image_page(
    handle: u64,
    authority: u64,
    generation: u64,
    index: u32,
    page: u32,
) -> KhorMobilePage {
    let mut out = KhorMobilePage {
        code: KHOR_MOBILE_OK,
        count: 0,
        bytes: [0; PAGE_BYTES],
    };
    if let Err(code) = with_placement(handle, authority, generation, index, |p| {
        let bytes = p
            .picture
            .rgba
            .chunks(PAGE_BYTES)
            .nth(page as usize)
            .ok_or(KHOR_MOBILE_NOT_FOUND)?;
        out.bytes[..bytes.len()].copy_from_slice(bytes);
        out.count = bytes.len() as u32;
        Ok(())
    }) {
        out.code = code;
    }
    out
}

/// Encode a tap against a visible, writable capture. No transport side effects.
#[unsafe(no_mangle)]
pub extern "C" fn khor_mobile_primary_click(
    handle: u64,
    authority: u64,
    generation: u64,
    column: u32,
    row: u32,
) -> KhorMobilePage {
    let mut page = KhorMobilePage {
        code: KHOR_MOBILE_OK,
        count: 0,
        bytes: [0; PAGE_BYTES],
    };
    if let Err(code) = with_session(handle, |session| {
        check_visible(session, authority)?;
        if session.adapter.access() != MobileAccess::Control
            || session
                .frame
                .as_ref()
                .is_none_or(|f| f.generation != generation)
        {
            return Err(KHOR_MOBILE_REJECTED);
        }
        if let Some(bytes) = session.adapter.primary_click(column as usize, row as usize) {
            let output = page
                .bytes
                .get_mut(..bytes.len())
                .ok_or(KHOR_MOBILE_REJECTED)?;
            output.copy_from_slice(&bytes);
            page.count = bytes.len() as u32;
        }
        Ok(())
    })
    .flatten()
    {
        page.code = code;
    }
    page
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_mobile_cell_pixels(
    handle: u64,
    authority: u64,
    width: u32,
    height: u32,
) -> i32 {
    with_session(handle, |session| {
        check_visible(session, authority)?;
        if !session.adapter.set_cell_pixels(width, height) {
            return Err(KHOR_MOBILE_INVALID_ARGUMENT);
        }
        session.frame = None;
        Ok(KHOR_MOBILE_OK)
    })
    .flatten()
    .unwrap_or_else(|code| code)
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
    fn tap_is_encoded_only_for_the_current_controller_frame() {
        let h = khor_mobile_create(40, 8);
        assert_eq!(khor_mobile_attach(h, 17), KHOR_MOBILE_OK);
        feed(h, b"\x1b[?1003h\x1b[?1006h");
        let capture = || khor_mobile_frame(h, 17, 1).generation;
        let click = |generation| khor_mobile_primary_click(h, 17, generation, 7, 3);
        assert_ne!(click(capture()).code, KHOR_MOBILE_OK);
        assert_eq!(
            khor_mobile_set_access_for(h, 17, KHOR_MOBILE_CONTROL),
            KHOR_MOBILE_OK
        );
        let generation = capture();
        let result = click(generation);
        assert_eq!(result.code, KHOR_MOBILE_OK);
        assert_eq!(
            &result.bytes[..result.count as usize],
            b"\x1b[<0;8;4M\x1b[<0;8;4m"
        );
        feed(h, b"\x1b[?1003l");
        assert_ne!(click(generation).code, KHOR_MOBILE_OK);
        assert_eq!(click(capture()).count, 0);
        khor_mobile_destroy(h);
    }

    #[test]
    fn pixels_are_scoped_to_one_visible_capture() {
        let h = khor_mobile_create(40, 8);
        assert_eq!(khor_mobile_attach(h, 17), KHOR_MOBILE_OK);
        assert_eq!(khor_mobile_cell_pixels(h, 17, 10, 20), KHOR_MOBILE_OK);
        feed(h, b"\x1b_Ga=T,f=24,s=1,v=1,c=2,r=1,i=9,q=2;/wAA\x1b\\");
        let frame = khor_mobile_frame(h, 17, 1);
        assert_eq!(frame.flags >> 8, 1);
        let image = khor_mobile_image(h, 17, frame.generation, 0);
        assert_eq!(image.code, KHOR_MOBILE_OK);
        assert_eq!(
            (image.width, image.height, image.w, image.h),
            (1, 1, 2., 1.)
        );
        let page = khor_mobile_image_page(h, 17, frame.generation, 0, 0);
        assert_eq!(page.count, 4);
        assert_eq!(&page.bytes[..4], &[255, 0, 0, 255]);
        assert_ne!(
            khor_mobile_image_page(h, 18, frame.generation, 0, 0).code,
            KHOR_MOBILE_OK
        );
        assert_ne!(
            khor_mobile_image_page(h, 17, frame.generation, 0, 1).code,
            KHOR_MOBILE_OK
        );
        feed(h, b"!");
        assert_ne!(
            khor_mobile_image(h, 17, frame.generation, 0).code,
            KHOR_MOBILE_OK
        );
        let next = khor_mobile_frame(h, 17, 1);
        assert_eq!(
            khor_mobile_image(h, 17, next.generation, 0).pixels_id,
            image.pixels_id
        );
        assert_eq!(khor_mobile_set_lifecycle(h, 1), KHOR_MOBILE_OK);
        assert_ne!(
            khor_mobile_image_page(h, 17, next.generation, 0, 0).code,
            KHOR_MOBILE_OK
        );
        khor_mobile_destroy(h);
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
