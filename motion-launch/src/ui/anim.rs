//! Animation timings for the launcher bar. The easing curves and `Follow`
//! are shared with every Motion app via `motion-ui`.

pub use motion_ui::anim::{ease_in_cubic, ease_out_back, ease_out_cubic, Follow};

/// Open: fade + grow from 94% + drop in from slightly above.
pub const OPEN_SECS: f64 = 0.24;
/// Close: quicker fade + shrink.
pub const CLOSE_SECS: f64 = 0.15;
/// Wave / Ripple open: long enough to see the wave roll across, short
/// enough not to get in the way (you can type while it plays).
pub const REVEAL_SECS: f64 = 0.42;
/// Closing after launching something: the bloom spreads, then the bar fades.
pub const BLOOM_SECS: f64 = 0.34;
