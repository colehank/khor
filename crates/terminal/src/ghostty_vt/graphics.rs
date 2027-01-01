//! Image payloads stay on this client. No filesystem or shared-memory transport.
use std::{collections::HashMap, sync::Arc};

use ghostty_vt::{
    Terminal,
    alloc::{Allocator, Bytes},
    kitty::graphics::{self, DecodePng, DecodedImage, ImageFormat, RustPngDecoder},
    render::{ImageIterator, ImageLayer, Snapshot},
};

use crate::{ImagePlane, Picture, Placement};

const LIMIT: usize = 10_000_000;
const MAX_SIDE: u32 = 4096;
const MAX_PLACEMENTS: usize = 512;

fn pixel_count(w: u32, h: u32) -> Option<usize> {
    if !(1..=MAX_SIDE).contains(&w) || !(1..=MAX_SIDE).contains(&h) {
        return None;
    }
    let pixels = (w * h) as usize;
    (pixels <= LIMIT / 4).then_some(pixels)
}

struct BoundedPng;
impl DecodePng for BoundedPng {
    fn decode_png(&mut self, alloc: &Allocator, data: &[u8]) -> Option<DecodedImage> {
        // Enforce a decoded bound *before* the wrapper allocates its scratch buffer.
        if data.len() > LIMIT || data.get(..16)? != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {
            return None;
        }
        let width = u32::from_be_bytes(data.get(16..20)?.try_into().ok()?);
        let height = u32::from_be_bytes(data.get(20..24)?.try_into().ok()?);
        let n = pixel_count(width, height)?;
        let mut decoded = RustPngDecoder::new().decode_png(alloc, data)?;
        if decoded.width != width || decoded.height != height {
            return None;
        }
        // The pinned png binding expands grayscale to gray + alpha, while
        // libghostty's PNG callback always requires four channels.
        if matches!(data.get(25)?, 0 | 4) && decoded.data.len() == n * 2 {
            let mut rgba = Bytes::new_with_alloc(alloc, n * 4).ok()?;
            for (dst, &[g, a]) in rgba
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(decoded.data.as_chunks::<2>().0)
            {
                *dst = [g, g, g, a];
            }
            decoded.data = rgba;
        }
        (decoded.data.len() == n * 4).then_some(decoded)
    }
}

// The pinned binding keeps the decoder on the terminal thread.
thread_local! {
    static INSTALLED: bool = graphics::set_png_decoder(Some(Box::new(BoundedPng))).is_ok();
}

pub(super) fn install() -> bool {
    INSTALLED.with(|ok| *ok)
}

pub(super) fn configure(terminal: &mut Terminal) -> Option<()> {
    terminal.set_kitty_image_from_file_allowed(false).ok()?;
    terminal.set_kitty_image_temp_file_dir(None).ok()?;
    terminal
        .set_kitty_image_from_shared_mem_allowed(false)
        .ok()?;
    terminal.set_kitty_image_storage_limit(LIMIT as u64).ok()?;
    Some(())
}

fn pixels(image: graphics::Image<'_>) -> Option<Arc<Picture>> {
    let width = image.width().ok()?;
    let height = image.height().ok()?;
    let n = pixel_count(width, height)?;
    let data = image.data().ok()?;
    let rgba = match image.format().ok()? {
        ImageFormat::Rgba if data.len() == n * 4 => data.to_vec(),
        ImageFormat::Rgb if data.len() == n * 3 => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        ImageFormat::GrayAlpha if data.len() == n * 2 => data
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        ImageFormat::Gray if data.len() == n => data.iter().flat_map(|&p| [p, p, p, 255]).collect(),
        _ => return None,
    };
    Some(Arc::new(Picture {
        width,
        height,
        rgba,
        generation: image.generation().ok()?,
    }))
}

#[derive(Default)]
pub(super) struct Images(HashMap<u64, Arc<Picture>>);

impl Images {
    pub(super) fn visible(
        &mut self,
        terminal: &Terminal,
        snapshot: &Snapshot<'_>,
        cell: [u32; 2],
    ) -> Vec<Placement> {
        let mut old = std::mem::take(&mut self.0);
        let mut result = Vec::new();
        let Ok(storage) = terminal.kitty_graphics() else {
            return result;
        };
        if storage.generation().unwrap_or(0) == 0 {
            return result;
        }
        let Ok(mut iter) = ImageIterator::new() else {
            return result;
        };
        let Ok(mut visible) = iter.update(snapshot) else {
            return result;
        };
        let mut remaining = LIMIT;
        for _ in 0..MAX_PLACEMENTS {
            let Some(Ok(p)) = visible.next() else { break };
            let key = p.image_generation;
            let picture = if let Some(found) = self.0.get(&key) {
                Arc::clone(found)
            } else {
                let Some(source) = storage.image(p.image_id) else {
                    continue;
                };
                if source.generation().ok() != Some(key) {
                    continue;
                }
                let Some(item) = old.remove(&key).or_else(|| pixels(source)) else {
                    continue;
                };
                let Some(left) = remaining.checked_sub(item.rgba.len()) else {
                    break;
                };
                remaining = left;
                self.0.insert(key, Arc::clone(&item));
                item
            };
            if p.source_width == 0
                || p.source_height == 0
                || p.pixel_width == 0
                || p.pixel_height == 0
                || p.source_x.saturating_add(p.source_width) > picture.width
                || p.source_y.saturating_add(p.source_height) > picture.height
            {
                continue;
            }
            let plane = match p.layer {
                ImageLayer::BelowBackground => ImagePlane::BelowBackground,
                ImageLayer::BelowText => ImagePlane::BelowText,
                ImageLayer::AboveText => ImagePlane::AboveText,
            };
            result.push(Placement {
                picture,
                plane,
                cell,
                origin: [p.viewport_col, p.viewport_row],
                offset: [p.cell_offset_x, p.cell_offset_y],
                size: [p.pixel_width, p.pixel_height],
                source: [p.source_x, p.source_y, p.source_width, p.source_height],
            });
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use crate::{TerminalEngine, ghostty_vt::GhosttyEngine};
    use std::sync::Arc;

    const PNG: &[u8] = b"\x1b_Ga=T,t=d,f=100,c=2,r=1,q=2,i=49408,m=0,C=1;iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGP4z8AAQvUAD3kDfRVnCwAAAAAASUVORK5CYII=\x1b\\";

    #[test]
    fn preview_click_requires_a_live_tracking_grid() {
        let mut t = GhosttyEngine::new(120, 36).unwrap();
        assert!(t.primary_click(7, 8).is_none());
        t.feed_in_epoch(b"\x1b[?1003h\x1b[?1006h", Some(1));
        assert!(t.set_cell_pixels(17, 33));
        assert_eq!(t.primary_click(7, 8).unwrap(), b"\x1b[<0;8;9M\x1b[<0;8;9m");
        assert_eq!(
            t.primary_click(119, 35).unwrap(),
            b"\x1b[<0;120;36M\x1b[<0;120;36m"
        );
        assert!(t.primary_click(120, 35).is_none());
        assert!(t.primary_click(119, 36).is_none());
        t.feed_in_epoch(&[b'\n'; 50], Some(1));
        t.scroll(3);
        assert!(t.primary_click(7, 8).is_none());
        t.scroll_to_bottom();
        t.feed_in_epoch(b"\x1b[?1003l", Some(1));
        assert!(t.primary_click(7, 8).is_none());
    }

    #[test]
    fn codex_png_split_across_reads_scales_and_deletes() {
        let mut t = GhosttyEngine::new(40, 8).unwrap();
        assert!(t.set_cell_pixels(9, 19));
        t.feed_in_epoch(b"\x1b[3;6H", None);
        for byte in PNG.chunks(1) {
            assert!(t.feed_in_epoch(byte, None).is_empty());
        }
        let frame = t.frame();
        assert_eq!(frame.images.len(), 1);
        let p = &frame.images[0];
        assert_eq!(p.origin, [5, 2]);
        assert_eq!(p.size, [18, 19]);
        assert_eq!(p.source, [0, 0, 2, 1]);
        assert_eq!(p.picture.rgba, [255, 0, 0, 255, 0, 0, 255, 127]);
        assert!(t.set_cell_pixels(10, 20));
        let resized = t.frame();
        assert_eq!(resized.images[0].size, [20, 20]);
        assert!(Arc::ptr_eq(&resized.images[0].picture, &p.picture));
        t.feed_in_epoch(b"\x1b_Ga=d,d=I,i=49408,q=2;\x1b\\", Some(1));
        assert!(t.frame().images.is_empty());
    }

    #[test]
    fn scrolling_and_alternate_screen_do_not_leak_pixels() {
        let mut t = GhosttyEngine::new(20, 4).unwrap();
        t.feed_in_epoch(PNG, Some(1));
        assert_eq!(t.frame().images.len(), 1);
        t.feed_in_epoch(b"\x1b[?1049h", Some(1));
        assert!(t.frame().images.is_empty());
        t.feed_in_epoch(b"\x1b[?1049l", Some(1));
        assert_eq!(t.frame().images.len(), 1);
        t.feed_in_epoch(b"\r\n1\r\n2\r\n3\r\n4", Some(1));
        assert!(t.frame().images.is_empty());
        t.scroll(1);
        assert_eq!(t.frame().images.len(), 1);
        t.scroll_to_bottom();
        assert!(t.frame().images.is_empty());
    }

    #[test]
    fn replay_cannot_reply_or_read_local_files() {
        let mut t = GhosttyEngine::new(20, 4).unwrap();
        let query = b"\x1b_Gi=12,a=q,t=d,f=24,s=1,v=1;AAAA\x1b\\";
        assert!(t.feed_in_epoch(query, None).is_empty());
        assert!(
            t.feed_in_epoch(query, Some(1))
                .concat()
                .windows(2)
                .any(|s| s == b"OK")
        );
        let terminal = t.terminal.borrow();
        assert!(!terminal.is_kitty_image_from_file_allowed().unwrap());
        assert!(!terminal.is_kitty_image_from_shared_mem_allowed().unwrap());
        assert!(terminal.kitty_image_temp_file_dir().unwrap().is_none());
        assert!(super::pixel_count(4096, 4096).is_none());
    }

    #[test]
    fn same_id_replacement_invalidates_only_the_new_frame() {
        let mut t = GhosttyEngine::new(40, 8).unwrap();
        t.feed_in_epoch(b"\x1b_Ga=T,t=d,f=24,i=16,s=1,v=1,C=1,q=2;/wAA\x1b\\", None);
        let first = t.frame();
        assert_eq!(first.images[0].picture.rgba, [255, 0, 0, 255]);
        t.feed_in_epoch(b"\x1b_Ga=T,t=d,f=24,i=16,s=1,v=1,C=1,q=2;AAD/\x1b\\", None);
        let second = t.frame();
        assert_eq!(second.images[0].picture.rgba, [0, 0, 255, 255]);
        assert_ne!(
            first.images[0].picture.generation,
            second.images[0].picture.generation
        );
        assert_eq!(first.images[0].picture.rgba, [255, 0, 0, 255]);
    }

    #[test]
    fn grayscale_png_preserves_alpha_after_oversize_and_invalid_payloads() {
        let mut t = GhosttyEngine::new(20, 4).unwrap();
        t.feed_in_epoch(b"\x1b_Ga=T,f=100,i=1,q=2;iVBORw0KGgoAAAANSUhEUgAAEAEAAAABCAQAAAAb6sjJAAAAIklEQVR4nO3CAQkAAAwDoHdZ2cdejoHo5QEAAAAAAACAfQW3wLFCMMtZ1AAAAABJRU5ErkJggg==\x1b\\",None);
        t.feed_in_epoch(b"\x1b_Ga=T,f=100,i=2,q=2;AQID\x1b\\", None);
        assert!(t.frame().images.is_empty());
        t.feed_in_epoch(b"\x1b_Ga=T,f=100,i=3,q=2;iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR4nGNQ7gAAANEArMMjxroAAAAASUVORK5CYII=\x1b\\", None);
        let frame = t.frame();
        assert_eq!(frame.images.len(), 1);
        assert_eq!(frame.images[0].picture.rgba, [35, 35, 35, 136]);
    }
}
