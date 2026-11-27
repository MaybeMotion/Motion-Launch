//! Small animation helpers. Every animation goes through here so the
//! reduced-motion setting can switch them all off in one place.

/// Open: fade + grow from 94% + drop in from slightly above.
pub const OPEN_SECS: f64 = 0.24;
/// Close: quicker fade + shrink.
pub const CLOSE_SECS: f64 = 0.15;
/// Wave / Ripple open: long enough to see the wave roll across, short
/// enough not to get in the way (you can type while it plays).
pub const REVEAL_SECS: f64 = 0.42;
/// Closing after launching something: the bloom spreads, then the bar fades.
pub const BLOOM_SECS: f64 = 0.34;
/// How quickly smoothed values (selection highlight, panel height) catch up.
/// Higher is snappier; 18 settles in roughly 0.2 s.
pub const FOLLOW_SPEED: f32 = 18.0;

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_in_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

/// Back-out easing: overshoots a touch, then settles. Gives the open animation a soft "pop".
pub fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c1 = 1.20158;
    let c3 = c1 + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

/// A value that glides smoothly towards a target.
#[derive(Default)]
pub struct Follow {
    pub value: f32,
    initialised: bool,
}

impl Follow {
    /// Jump straight to `target` (no animation).
    pub fn snap(&mut self, target: f32) {
        self.value = target;
        self.initialised = true;
    }

    /// Moves towards `target`. Returns true while still moving (keep repainting).
    pub fn update(&mut self, target: f32, dt: f32, reduced: bool) -> bool {
        if !self.initialised || reduced {
            self.snap(target);
            return false;
        }
        let k = 1.0 - (-FOLLOW_SPEED * dt).exp();
        self.value += (target - self.value) * k;
        if (target - self.value).abs() < 0.3 {
            self.value = target;
            false
        } else {
            true
        }
    }
}
