//! GPUI cells from the mature terminal grid; no stream parsing or PTY ownership.
use crate::appearance::*;
use alacritty_terminal::{
    term::cell::Flags,
    vte::ansi::{Color, NamedColor},
};
use gpui::{Rgba, div, prelude::*, px, rgb};
use khor_desktop::terminal_grid::GridSnapshot;

pub fn render(snapshot: GridSnapshot, cell: f32, colors: Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(snapshot.columns as f32 * cell))
        .children(snapshot.rows.into_iter().map(move |row| {
            div()
                .flex()
                .flex_none()
                .h(px(BODY * 1.4))
                .line_height(px(BODY * 1.4))
                .children(row.into_iter().map(move |cell_value| {
                    let mut foreground = color(cell_value.foreground, colors.ink, colors);
                    let mut background = color(cell_value.background, colors.canvas, colors);
                    if cell_value.flags.contains(Flags::INVERSE) {
                        std::mem::swap(&mut foreground, &mut background);
                    }
                    if cell_value.cursor {
                        std::mem::swap(&mut foreground, &mut background);
                    }
                    let text = if cell_value.flags.contains(Flags::HIDDEN) {
                        " ".repeat(cell_value.width)
                    } else {
                        cell_value.text
                    };
                    div()
                        .flex_none()
                        .w(px(cell_value.width as f32 * cell))
                        .h(px(BODY * 1.4))
                        .overflow_hidden()
                        .font_family("Menlo")
                        .text_size(px(BODY))
                        .bg(background)
                        .text_color(foreground)
                        .when(cell_value.flags.contains(Flags::BOLD), |view| {
                            view.font_weight(gpui::FontWeight::BOLD)
                        })
                        .child(text)
                }))
        }))
}
fn color(value: Color, fallback: Rgba, colors: Palette) -> Rgba {
    match value {
        Color::Spec(value) => {
            rgb((u32::from(value.r) << 16) | (u32::from(value.g) << 8) | u32::from(value.b))
        }
        Color::Named(NamedColor::Foreground) => colors.ink,
        Color::Named(NamedColor::Background) => colors.canvas,
        Color::Named(NamedColor::Cursor) => colors.ink,
        Color::Named(value) => indexed(value as usize).unwrap_or(fallback),
        Color::Indexed(value) => indexed(usize::from(value)).unwrap_or(fallback),
    }
}
fn indexed(value: usize) -> Option<Rgba> {
    const ANSI: [u32; 16] = [
        0x000000, 0xcd0000, 0x00cd00, 0xcdcd00, 0x0000ee, 0xcd00cd, 0x00cdcd, 0xe5e5e5, 0x7f7f7f,
        0xff0000, 0x00ff00, 0xffff00, 0x5c5cff, 0xff00ff, 0x00ffff, 0xffffff,
    ];
    let packed = match value {
        0..=15 => ANSI[value],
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
