//! Launcher sizes. Colours, fonts and the theme bridge are shared with every
//! Motion app via `motion-ui`.

pub use motion_ui::style::{install_fonts, mix, regular, semibold, Palette};

/// Width of the visible bar.
pub const PANEL_WIDTH: f32 = 720.0;
pub const SEARCH_HEIGHT: f32 = 62.0;
pub const ROW_HEIGHT: f32 = 52.0;
pub const LIST_PADDING: f32 = 6.0;
pub const ICON_SIZE: f32 = 32.0;
/// Transparent space around the bar for its soft shadow (solid mode only;
/// with blur on, Windows draws the shadow).
pub const SHADOW_MARGIN: f32 = 30.0;
