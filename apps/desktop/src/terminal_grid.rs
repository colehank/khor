//! One selected terminal engine; compatibility code is isolated from macOS release.
pub use khor_terminal::{CellFlags, GridCell, GridSnapshot, TerminalColor, TerminalEngine};

#[cfg(any(test, not(target_os = "macos"), feature = "alacritty-compat"))]
mod alacritty;
#[cfg(any(test, not(target_os = "macos"), feature = "alacritty-compat"))]
pub use alacritty::Grid;

// Both the actual constructor and QA name come from this same selected module.
// Explicit Ghostty takes precedence, including --all-features.
#[cfg(any(
    feature = "ghostty-vt",
    all(target_os = "macos", not(feature = "alacritty-compat"))
))]
mod selected {
    use super::TerminalEngine;
    pub const NAME: &str = "libghostty-vt";
    pub use khor_terminal::ghostty_vt::terminfo_dir;
    pub fn new_engine(columns: usize, lines: usize) -> Option<Box<dyn TerminalEngine>> {
        khor_terminal::ghostty_vt::GhosttyEngine::new(columns, lines)
            .map(|engine| Box::new(engine) as Box<dyn TerminalEngine>)
    }
}
#[cfg(not(any(
    feature = "ghostty-vt",
    all(target_os = "macos", not(feature = "alacritty-compat"))
)))]
mod selected {
    use super::{Grid, TerminalEngine};
    pub const NAME: &str = "alacritty";
    pub fn terminfo_dir() -> Option<String> {
        None
    }
    pub fn new_engine(columns: usize, lines: usize) -> Option<Box<dyn TerminalEngine>> {
        Grid::new(columns, lines).map(|grid| Box::new(grid) as Box<dyn TerminalEngine>)
    }
}
pub use selected::new_engine;
pub use selected::terminfo_dir;

pub const fn engine_name() -> &'static str {
    selected::NAME
}

#[cfg(all(test, any(unix, feature = "ghostty-vt")))]
mod engine_qa;

#[cfg(test)]
mod selection_tests {
    use super::*;

    #[test]
    fn selected_factory_has_valid_grid_and_shared_name() {
        let engine = new_engine(80, 24).expect("valid geometry");
        assert_eq!(engine.dimensions(), (80, 24));
        assert_eq!(engine.snapshot().columns, 80);
        assert_eq!(engine.snapshot().rows.len(), 24);
        let expected = if cfg!(any(
            feature = "ghostty-vt",
            all(target_os = "macos", not(feature = "alacritty-compat"))
        )) {
            "libghostty-vt"
        } else {
            "alacritty"
        };
        assert_eq!(engine_name(), expected);
    }
}
