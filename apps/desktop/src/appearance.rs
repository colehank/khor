//! Small native mapping of the existing Khor tokens, not a component framework.
//! Source: 609cf5c1c apps/gui/src/styles/tokens.css (pointer scale = 1).
use gpui::{Rgba, WindowAppearance, rgb};
pub const GAP_IN: f32 = 8.;
pub const GAP_ROW: f32 = 12.;
pub const PANE_HEAD: f32 = 52.;
pub const LIST_WIDTH: f32 = 340.;
pub const LIST_MIN: f32 = 180.;
pub const BODY: f32 = 13.;
// Existing long-reading role; terminal/UI body geometry stays unchanged.
pub const READ: f32 = 16.;
pub const CAPTION: f32 = 11.;
pub const CONTROL: f32 = 28.;
pub const RADIUS_SM: f32 = 6.;
pub const HAIRLINE: f32 = 1.;
// Existing Khor MIT presets, 609cf5c1c:apps/gui/src/lib/term-palettes.json.
// Only viewer-owned ANSI 0..15 change with appearance; RGB/256 colors stay exact.
const TERMINAL_DARK_ANSI: [u32; 16] = [
    0x535f65, 0xe38b81, 0xa7c48b, 0xd9c58e, 0x96b6d3, 0xc2a0bd, 0x8dbdb5, 0xd9ded8, 0x9da8a3,
    0xe38b81, 0xa7c48b, 0xd9c58e, 0x96b6d3, 0xc2a0bd, 0x8dbdb5, 0xd9ded8,
];
const TERMINAL_LIGHT_ANSI: [u32; 16] = [
    0x3c3a30, 0xad493d, 0x536b2f, 0x87631b, 0x41628c, 0x86567e, 0x397475, 0xb9b0a0, 0x7a7565,
    0xad493d, 0x536b2f, 0x87631b, 0x41628c, 0x86567e, 0x397475, 0xb9b0a0,
];
#[derive(Clone, Copy)]
pub struct Palette {
    pub terminal_ansi: &'static [u32; 16],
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
        if matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ) {
            Self {
                terminal_ansi: &TERMINAL_DARK_ANSI,
                canvas: rgb(0x000000),
                ink: rgb(0xeeeee7).alpha(0.96),
                muted: rgb(0xeeeee7).alpha(0.62),
                hairline: rgb(0xeeeee7).alpha(0.14),
                fill: rgb(0xf4f4ef).alpha(0.08),
                selected: rgb(0xf4f4ef).alpha(0.15),
                accent: rgb(0x99bb36),
            }
        } else {
            Self {
                terminal_ansi: &TERMINAL_LIGHT_ANSI,
                canvas: rgb(0xf4f4ef),
                ink: rgb(0x1a1a14).alpha(0.94),
                muted: rgb(0x1a1a14).alpha(0.70),
                hairline: rgb(0x1a1a14).alpha(0.12),
                fill: rgb(0x1a1a14).alpha(0.06),
                selected: rgb(0x1a1a14).alpha(0.10),
                accent: rgb(0x5d7b06),
            }
        }
    }
}
