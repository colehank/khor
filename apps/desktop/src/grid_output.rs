//! GPUI cells from the mature terminal grid; no stream parsing or PTY ownership.
use crate::appearance::*;
use gpui::{
    Bounds, Pixels, Rgba, ShapedLine, TextRun, canvas, fill, font, point, prelude::*, px, rgb, size,
};
use khor_desktop::terminal_grid::{CellFlags, TerminalColor};

use khor_terminal::{ImagePlane, Picture, Placement};
use std::{collections::HashMap, sync::Arc};

fn texture(picture: &Picture) -> Arc<gpui::RenderImage> {
    let mut bgra = picture.rgba.clone();
    for pixel in bgra.as_chunks_mut::<4>().0.iter_mut() {
        pixel.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(picture.width, picture.height, bgra)
        .expect("validated terminal RGBA");
    Arc::new(gpui::RenderImage::new([image::Frame::new(buffer)]))
}

struct Sprite {
    placement: Placement,
    data: Arc<gpui::RenderImage>,
}

fn sprites(images: Vec<Placement>, window: &mut gpui::Window, cx: &mut gpui::App) -> Vec<Sprite> {
    let mut frames = HashMap::new();
    images
        .into_iter()
        .map(|placement| {
            let generation = placement.picture.generation;
            let data = frames.entry(generation).or_insert_with(|| {
                // Pixel generations are unique across screens. Drop the atlas entry
                // when its last consecutive frame leaves this view.
                let state = window.use_keyed_state(("terminal-image", generation), cx, |_, cx| {
                    cx.on_release(|image: &mut Arc<gpui::RenderImage>, app| {
                        app.drop_image(image.clone(), None);
                    })
                    .detach();
                    texture(&placement.picture)
                });
                state.read(cx).clone()
            });
            Sprite {
                placement,
                data: data.clone(),
            }
        })
        .collect()
}

fn paint_plane(
    sprites: &[Sprite],
    plane: ImagePlane,
    grid: Bounds<Pixels>,
    cell: f32,
    line: f32,
    window: &mut gpui::Window,
) {
    for sprite in sprites.iter().filter(|s| s.placement.plane == plane) {
        let p = &sprite.placement;
        let sx = cell / p.cell[0] as f32;
        let sy = line / p.cell[1] as f32;
        let x = grid.left() + px(p.origin[0] as f32 * cell + p.offset[0] as f32 * sx);
        let y = grid.top() + px(p.origin[1] as f32 * line + p.offset[1] as f32 * sy);
        let w = p.size[0] as f32 * sx;
        let h = p.size[1] as f32 * sy;
        let target = Bounds::new(point(x, y), size(px(w), px(h))).intersect(&grid);
        let dx = w / p.source[2] as f32;
        let dy = h / p.source[3] as f32;
        let image = Bounds::new(
            point(
                x - px(p.source[0] as f32 * dx),
                y - px(p.source[1] as f32 * dy),
            ),
            size(
                px(p.picture.width as f32 * dx),
                px(p.picture.height as f32 * dy),
            ),
        );
        let _ = window.paint_image(
            target,
            image,
            gpui::Corners::default(),
            sprite.data.clone(),
            0,
            false,
        );
    }
}

struct PaintedCell {
    bounds: Bounds<Pixels>,
    background: Rgba,
    opaque: bool,
    line: Option<ShapedLine>,
}

pub fn render(
    frame: khor_terminal::TerminalFrame,
    cell: f32,
    colors: Palette,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> impl IntoElement {
    let images = sprites(frame.images, window, cx);
    let snapshot = frame.grid;
    let width = snapshot.columns as f32 * cell;
    let line_height = BODY * 1.4;
    let height = snapshot.rows.len() as f32 * line_height;
    canvas(
        move |bounds, window, _| {
            // Use GPUI's actual ancestor clip, including both scroll axes. The
            // terminal model stays complete; only visible cells are shaped.
            let clip = window.content_mask().bounds;
            let top = clip.top().max(bounds.top());
            let bottom = clip.bottom().min(bounds.bottom());
            let left = clip.left().max(bounds.left());
            let right = clip.right().min(bounds.right());
            if top >= bottom || left >= right {
                return Vec::new();
            }
            let first_row = (f32::from(top - bounds.top()) / line_height)
                .floor()
                .max(0.) as usize;
            let last_row = ((f32::from(bottom - bounds.top()) / line_height).ceil() as usize)
                .min(snapshot.rows.len());
            let first_column = (f32::from(left - bounds.left()) / cell).floor().max(0.) as usize;
            let last_column = (f32::from(right - bounds.left()) / cell).ceil() as usize;
            let mut painted = Vec::new();
            for (row, cells) in snapshot
                .rows
                .iter()
                .enumerate()
                .take(last_row)
                .skip(first_row)
            {
                let mut column = 0;
                for value in cells {
                    let next = column + value.width;
                    if next <= first_column {
                        column = next;
                        continue;
                    }
                    if column >= last_column {
                        break;
                    }
                    let mut foreground = color(value.foreground, colors.ink, colors);
                    let mut background = color(value.background, colors.canvas, colors);
                    if value.flags.contains(CellFlags::INVERSE) {
                        std::mem::swap(&mut foreground, &mut background);
                    }
                    if value.cursor {
                        std::mem::swap(&mut foreground, &mut background);
                    }
                    let origin = point(
                        bounds.left() + px(column as f32 * cell),
                        bounds.top() + px(row as f32 * line_height),
                    );
                    let text = &value.text;
                    let line = if value.flags.contains(CellFlags::HIDDEN) || text.trim().is_empty()
                    {
                        None
                    } else {
                        let mut face = font("Menlo");
                        if value.flags.contains(CellFlags::BOLD) {
                            face.weight = gpui::FontWeight::BOLD;
                        }
                        let run = TextRun {
                            len: text.len(),
                            font: face,
                            color: foreground.into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        Some(window.text_system().shape_line(
                            text.clone().into(),
                            px(BODY),
                            &[run],
                            None,
                        ))
                    };
                    painted.push(PaintedCell {
                        bounds: Bounds::new(
                            origin,
                            size(px(value.width as f32 * cell), px(line_height)),
                        ),
                        background,
                        opaque: value.background != TerminalColor::Background
                            || value.cursor
                            || value.flags.contains(CellFlags::INVERSE),
                        line,
                    });
                    column = next;
                }
            }
            painted
        },
        move |bounds, cells, window, cx| {
            if !images.is_empty() {
                window.paint_quad(fill(bounds, colors.canvas));
                paint_plane(
                    &images,
                    ImagePlane::BelowBackground,
                    bounds,
                    cell,
                    line_height,
                    window,
                );
            }
            for value in &cells {
                if value.opaque || images.is_empty() {
                    window.paint_quad(fill(value.bounds, value.background));
                }
            }
            paint_plane(
                &images,
                ImagePlane::BelowText,
                bounds,
                cell,
                line_height,
                window,
            );
            for value in cells {
                if let Some(line) = value.line {
                    let _ = line.paint(
                        value.bounds.origin,
                        px(line_height),
                        gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
            paint_plane(
                &images,
                ImagePlane::AboveText,
                bounds,
                cell,
                line_height,
                window,
            );
        },
    )
    .flex_none()
    .w(px(width))
    .h(px(height))
}
fn color(value: TerminalColor, fallback: Rgba, colors: Palette) -> Rgba {
    match value {
        TerminalColor::Spec { r, g, b } => {
            rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b))
        }
        TerminalColor::Foreground | TerminalColor::Cursor => colors.ink,
        TerminalColor::Background => colors.canvas,
        TerminalColor::Named(value) => indexed(usize::from(value), colors).unwrap_or(fallback),
        TerminalColor::Indexed(value) => indexed(usize::from(value), colors).unwrap_or(fallback),
    }
}
fn indexed(value: usize, colors: Palette) -> Option<Rgba> {
    let packed = match value {
        0..=15 => colors.terminal_ansi[value],
        16..=231 => {
            let value = value - 16;
            let component = |value: usize| {
                if value == 0 {
                    0
                } else {
                    55 + value as u32 * 40
                }
            };
            (component(value / 36) << 16) | (component(value / 6 % 6) << 8) | component(value % 6)
        }
        232..=255 => {
            let shade = 8 + (value as u32 - 232) * 10;
            (shade << 16) | (shade << 8) | shade
        }
        _ => return None,
    };
    Some(rgb(packed))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_texture_swaps_red_and_blue_without_changing_source_or_alpha() {
        let picture = Picture {
            width: 2,
            height: 1,
            generation: 1,
            rgba: vec![31, 127, 251, 226, 255, 0, 0, 255],
        };
        let image = texture(&picture);
        assert_eq!(
            image.as_bytes(0).unwrap(),
            &[251, 127, 31, 226, 0, 0, 255, 255]
        );
        assert_eq!(picture.rgba[0], 31);
    }

    fn luminance(value: Rgba) -> f64 {
        let component = |value: f32| {
            let value = f64::from(value);
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * component(value.r) + 0.7152 * component(value.g) + 0.0722 * component(value.b)
    }
    #[test]
    fn existing_native_palettes_keep_default_cyan_readable_without_rewriting_program_rgb() {
        for appearance in [gpui::WindowAppearance::Light, gpui::WindowAppearance::Dark] {
            let colors = Palette::system(appearance);
            let ground = luminance(colors.canvas);
            let ink = luminance(indexed(14, colors).unwrap());
            assert!((ground.max(ink) + 0.05) / (ground.min(ink) + 0.05) >= 4.5);
            assert_eq!(indexed(16, colors), Some(rgb(0)));
            assert_eq!(indexed(231, colors), Some(rgb(0xffffff)));
            assert_eq!(
                color(
                    TerminalColor::Spec {
                        r: 0,
                        g: 255,
                        b: 255
                    },
                    colors.ink,
                    colors
                ),
                rgb(0x00ffff)
            );
        }
    }
}
