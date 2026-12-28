//! Small native mapping of the shared Khor theme contract, not a component framework.
//! The renderer owns conversion to GPUI colors while mobile can consume the same
//! semantic values without pulling a desktop dependency.
use gpui::{Rgba, WindowAppearance, rgba};
use khor_theme::Theme;
pub const GAP_IN: f32 = Theme::system(false).spacing.gap_in as f32;
pub const GAP_ROW: f32 = Theme::system(false).spacing.gap_row as f32;
pub const PANE_HEAD: f32 = Theme::system(false).spacing.pane_head as f32;
pub const LIST_WIDTH: f32 = Theme::system(false).spacing.list_width as f32;
pub const LIST_MIN: f32 = Theme::system(false).spacing.list_min as f32;
pub const BODY: f32 = Theme::system(false).spacing.body as f32;
// Existing long-reading role; terminal/UI body geometry stays unchanged.
pub const READ: f32 = Theme::system(false).spacing.read as f32;
pub const CAPTION: f32 = Theme::system(false).spacing.caption as f32;
pub const CONTROL: f32 = Theme::system(false).spacing.control as f32;
pub const RADIUS_SM: f32 = Theme::system(false).spacing.radius_sm as f32;
pub const HAIRLINE: f32 = Theme::system(false).spacing.hairline as f32;

fn gpui_color(color: khor_theme::Color) -> Rgba {
    rgba(color.packed())
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub terminal_ansi: [u32; 16],
    pub canvas: Rgba,
    pub ink: Rgba,
    pub muted: Rgba,
    pub hairline: Rgba,
    pub fill: Rgba,
    pub selected: Rgba,
    pub accent: Rgba,
}
impl Palette {
    pub fn system(appearance: WindowAppearance) -> Self {
        let theme = Theme::system(matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ));
        Self {
            terminal_ansi: theme.palette.terminal_ansi.map(|color| color.packed() >> 8),
            canvas: gpui_color(theme.palette.canvas),
            ink: gpui_color(theme.palette.ink),
            muted: gpui_color(theme.palette.muted),
            hairline: gpui_color(theme.palette.hairline),
            fill: gpui_color(theme.palette.fill),
            selected: gpui_color(theme.palette.selected),
            accent: gpui_color(theme.palette.accent),
        }
    }
}
