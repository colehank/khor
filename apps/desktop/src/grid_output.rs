//! GPUI cells from the mature terminal grid; no stream parsing or PTY ownership.
use crate::appearance::*;
use alacritty_terminal::{
    term::cell::Flags,
    vte::ansi::{Color, NamedColor},
};
use gpui::{
    Bounds, Pixels, Rgba, ShapedLine, TextRun, canvas, fill, font, point, prelude::*, px, rgb, size,
};
use khor_desktop::terminal_grid::GridSnapshot;

struct PaintedCell {
    bounds: Bounds<Pixels>,
    background: Rgba,
    line: Option<ShapedLine>,
}

pub fn render(snapshot: GridSnapshot, cell: f32, colors: Palette) -> impl IntoElement {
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
                    if value.flags.contains(Flags::INVERSE) {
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
                    let line = if value.flags.contains(Flags::HIDDEN) || text.trim().is_empty() {
                        None
                    } else {
                        let mut face = font("Menlo");
                        if value.flags.contains(Flags::BOLD) {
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
                        line,
                    });
                    column = next;
                }
            }
            painted
        },
        move |_, cells, window, cx| {
            for value in cells {
                window.paint_quad(fill(value.bounds, value.background));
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
        },
    )
    .flex_none()
    .w(px(width))
    .h(px(height))
}
fn color(value: Color, fallback: Rgba, colors: Palette) -> Rgba {
    match value {
        Color::Spec(value) => {
            rgb((u32::from(value.r) << 16) | (u32::from(value.g) << 8) | u32::from(value.b))
        }
        Color::Named(NamedColor::Foreground) => colors.ink,
        Color::Named(NamedColor::Background) => colors.canvas,
        Color::Named(NamedColor::Cursor) => colors.ink,
        Color::Named(value) => indexed(value as usize, colors).unwrap_or(fallback),
        Color::Indexed(value) => indexed(usize::from(value), colors).unwrap_or(fallback),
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
                    Color::Spec(alacritty_terminal::vte::ansi::Rgb {
                        r: 0,
                        g: 255,
                        b: 255
                    }),
                    colors.ink,
                    colors
                ),
                rgb(0x00ffff)
            );
        }
    }
}
