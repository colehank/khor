//! Platform-neutral semantic theme tokens shared by desktop and mobile hosts.
//!
//! The crate deliberately has no renderer dependency. Native hosts map these
//! values to GPUI, UIKit, Android Views or another renderer while keeping the
//! same appearance, material and density choices.

const ANSI_DARK: [Color; 16] = [
    Color::rgb(0x535f65),
    Color::rgb(0xe38b81),
    Color::rgb(0xa7c48b),
    Color::rgb(0xd9c58e),
    Color::rgb(0x96b6d3),
    Color::rgb(0xc2a0bd),
    Color::rgb(0x8dbdb5),
    Color::rgb(0xd9ded8),
    Color::rgb(0x9da8a3),
    Color::rgb(0xe38b81),
    Color::rgb(0xa7c48b),
    Color::rgb(0xd9c58e),
    Color::rgb(0x96b6d3),
    Color::rgb(0xc2a0bd),
    Color::rgb(0x8dbdb5),
    Color::rgb(0xd9ded8),
];
const ANSI_LIGHT: [Color; 16] = [
    Color::rgb(0x3c3a30),
    Color::rgb(0xad493d),
    Color::rgb(0x536b2f),
    Color::rgb(0x87631b),
    Color::rgb(0x41628c),
    Color::rgb(0x86567e),
    Color::rgb(0x397475),
    Color::rgb(0xb9b0a0),
    Color::rgb(0x7a7565),
    Color::rgb(0xad493d),
    Color::rgb(0x536b2f),
    Color::rgb(0x87631b),
    Color::rgb(0x41628c),
    Color::rgb(0x86567e),
    Color::rgb(0x397475),
    Color::rgb(0xb9b0a0),
];

/// A renderer-independent sRGB color packed as `0xRRGGBBAA`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(u32);

impl Color {
    pub const fn rgb(hex: u32) -> Self {
        Self((hex << 8) | 0xff)
    }

    pub const fn rgba(hex: u32) -> Self {
        Self(hex)
    }

    pub const fn with_alpha(self, alpha: u8) -> Self {
        Self((self.0 & 0xffffff00) | alpha as u32)
    }

    pub const fn packed(self) -> u32 {
        self.0
    }

    pub const fn alpha(self) -> u8 {
        self.0 as u8
    }
}

/// The system or explicitly selected foreground appearance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Appearance {
    Light,
    Dark,
}

/// Surface treatment. The host decides how to composite glass with its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
    Opaque,
    Glass { strength: u8 },
}

impl Material {
    /// Clamp user-provided glass strength to the stable 0–100 range.
    pub const fn glass(strength: u8) -> Self {
        Self::Glass {
            strength: if strength > 100 { 100 } else { strength },
        }
    }

    pub const fn strength(self) -> u8 {
        match self {
            Self::Opaque => 0,
            Self::Glass { strength } => strength,
        }
    }
}

/// Density is shared by list rows and terminal controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Density {
    Compact,
    Comfortable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub canvas: Color,
    pub ink: Color,
    pub muted: Color,
    pub hairline: Color,
    pub fill: Color,
    pub selected: Color,
    pub accent: Color,
    pub terminal_ansi: [Color; 16],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spacing {
    pub gap_in: u16,
    pub gap_row: u16,
    pub pane_head: u16,
    pub list_width: u16,
    pub list_min: u16,
    pub body: u16,
    pub read: u16,
    pub caption: u16,
    pub control: u16,
    pub radius_sm: u16,
    pub hairline: u16,
}

/// A complete, renderer-neutral theme choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub appearance: Appearance,
    pub material: Material,
    pub density: Density,
    pub palette: Palette,
    pub spacing: Spacing,
}

impl Theme {
    pub const fn resolve(appearance: Appearance, material: Material, density: Density) -> Self {
        let dark = matches!(appearance, Appearance::Dark);
        let palette = if dark {
            Palette {
                terminal_ansi: ANSI_DARK,
                canvas: Color::rgb(0x000000),
                ink: Color::rgb(0xeeeee7).with_alpha(0xf5),
                muted: Color::rgb(0xeeeee7).with_alpha(0x9e),
                hairline: Color::rgb(0xeeeee7).with_alpha(0x24),
                fill: Color::rgb(0xf4f4ef).with_alpha(0x14),
                selected: Color::rgb(0xf4f4ef).with_alpha(0x26),
                accent: Color::rgb(0x99bb36),
            }
        } else {
            Palette {
                terminal_ansi: ANSI_LIGHT,
                canvas: Color::rgb(0xf4f4ef),
                ink: Color::rgb(0x1a1a14).with_alpha(0xf0),
                muted: Color::rgb(0x1a1a14).with_alpha(0xb3),
                hairline: Color::rgb(0x1a1a14).with_alpha(0x1f),
                fill: Color::rgb(0x1a1a14).with_alpha(0x0f),
                selected: Color::rgb(0x1a1a14).with_alpha(0x1a),
                accent: Color::rgb(0x5d7b06),
            }
        };
        let spacing = match density {
            Density::Compact => Spacing {
                gap_in: 6,
                gap_row: 10,
                pane_head: 48,
                list_width: 340,
                list_min: 180,
                body: 13,
                read: 16,
                caption: 11,
                control: 26,
                radius_sm: 6,
                hairline: 1,
            },
            Density::Comfortable => Spacing {
                gap_in: 8,
                gap_row: 12,
                pane_head: 52,
                list_width: 340,
                list_min: 180,
                body: 13,
                read: 16,
                caption: 11,
                control: 28,
                radius_sm: 6,
                hairline: 1,
            },
        };
        Self {
            appearance,
            material,
            density,
            palette,
            spacing,
        }
    }

    pub const fn system(dark: bool) -> Self {
        Self::resolve(
            if dark {
                Appearance::Dark
            } else {
                Appearance::Light
            },
            Material::Opaque,
            Density::Comfortable,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_and_dark_presets_keep_semantic_roles_distinct() {
        let light = Theme::system(false);
        let dark = Theme::system(true);
        assert_eq!(light.palette.canvas, Color::rgb(0xf4f4ef));
        assert_eq!(dark.palette.canvas, Color::rgb(0x000000));
        assert_ne!(light.palette.accent, dark.palette.accent);
        assert_eq!(light.palette.terminal_ansi.len(), 16);
        assert_eq!(dark.palette.terminal_ansi.len(), 16);
    }

    #[test]
    fn glass_strength_is_bounded_without_changing_palette_roles() {
        assert_eq!(Material::glass(40).strength(), 40);
        assert_eq!(Material::glass(255).strength(), 100);
        let glass = Theme::resolve(Appearance::Dark, Material::glass(80), Density::Comfortable);
        let opaque = Theme::system(true);
        assert_eq!(glass.palette, opaque.palette);
        assert_eq!(glass.material, Material::glass(80));
    }

    #[test]
    fn compact_density_only_changes_geometry_tokens() {
        let compact = Theme::resolve(Appearance::Light, Material::Opaque, Density::Compact);
        let comfortable = Theme::system(false);
        assert_eq!(compact.palette, comfortable.palette);
        assert!(compact.spacing.gap_row < comfortable.spacing.gap_row);
        assert!(compact.spacing.control < comfortable.spacing.control);
    }

    #[test]
    fn colors_are_stable_rgba_values() {
        assert_eq!(Color::rgb(0x123456).packed(), 0x123456ff);
        assert_eq!(Color::rgb(0x123456).with_alpha(0x80).packed(), 0x12345680);
        assert_eq!(Color::rgba(0x12345678).alpha(), 0x78);
    }
}
