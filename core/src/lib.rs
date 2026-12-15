//! The cursor motion blur engine, ported from CursorMotionBlur's `engine.c`.
//!
//! It records the recent pointer path, decides (with some hysteresis) when the blur is drawn, and lays out the fading copies
//! of the cursor picture along that path for each frame. It knows nothing about Hyprland: the C++ shim feeds it pointer
//! positions and draws the copies it returns. All coordinates are monitor-local logical pixels, all times milliseconds.

mod ffi;

use std::collections::VecDeque;

/// ~How many px of travel one copy covers at cursor size 32 (keeps the opacity independent of copy density).
const COVER_PX: f64 = 10.0;
/// The most copies spread along the trail in one frame.
const MAX_COPIES: f64 = 100.0;
/// Room for the copies of one frame: MAX_COPIES, plus one for each of the 511 segments of a full path.
pub const COPY_BUF: usize = 612;
const MAX_SAMPLES: usize = 512;
/// The speed has to stay past the draw line this long before the blur switches on or off.
const CROSS_MS: f64 = 16.0;

/// Settings, as read from the Hyprland config.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    /// 1-100: how solid the blur is right behind the pointer, in %.
    pub opacity: i32,
    /// 0-100: pointer speed below which no blur is drawn, in cm/s on the main monitor (0: any speed).
    pub min_speed_cm: i32,
    /// 10-150: how far back in time the blur reaches.
    pub trail_ms: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: true, opacity: 50, min_speed_cm: 29, trail_ms: 25 }
    }
}

impl Settings {
    fn clamped(self) -> Self {
        Self {
            enabled: self.enabled,
            opacity: self.opacity.clamp(1, 100),
            min_speed_cm: self.min_speed_cm.clamp(0, 100),
            trail_ms: self.trail_ms.clamp(10, 150),
        }
    }
}

/// One copy of the cursor: top-left corner and opacity 0-1.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BlurCopy {
    pub x: f64,
    pub y: f64,
    pub a: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// What the shim tells the engine about the cursor picture and the monitor it is on.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cursor {
    /// hotspot inside the picture, logical px
    pub hotspot_x: f64,
    pub hotspot_y: f64,
    /// picture size, logical px
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    x: f64,
    y: f64,
    t: f64,
}

fn dist(a: Sample, b: Sample) -> f64 {
    (b.x - a.x).hypot(b.y - a.y)
}

pub struct Engine {
    settings: Settings,
    /// set by the toggle dispatcher; cleared when the config is (re)loaded
    toggled: Option<bool>,
    hist: VecDeque<Sample>,
    monitor: i64,
    /// above the minimum blur speed (switched only after CROSS_MS past the line)
    fast_enough: bool,
    crossed_at: Option<f64>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            settings: Settings::default(),
            toggled: None,
            hist: VecDeque::with_capacity(MAX_SAMPLES),
            monitor: -1,
            fast_enough: false,
            crossed_at: None,
        }
    }

    pub fn enabled(&self) -> bool {
        self.toggled.unwrap_or(self.settings.enabled)
    }

    pub fn set_settings(&mut self, s: Settings) {
        self.settings = s.clamped();
        self.toggled = None;
        if !self.enabled() {
            self.clear();
        }
    }

    /// Flips the blur on or off until the config is next loaded; returns the new state.
    pub fn toggle(&mut self) -> bool {
        let on = !self.enabled();
        self.toggled = Some(on);
        if !on {
            self.clear();
        }
        on
    }

    pub fn clear(&mut self) {
        self.hist.clear();
        self.fast_enough = false;
        self.crossed_at = None;
    }

    /// Whether the blur is currently drawn.
    pub fn drawing(&self) -> bool {
        self.enabled() && self.fast_enough && self.hist.len() > 1
    }

    /// A pointer report. `monitor` identifies the monitor it is on, `mon_w`/`mon_h` its logical size, `px_per_cm` turns the
    /// minimum speed into px/s. Returns whether the blur is drawn.
    #[allow(clippy::too_many_arguments)]
    pub fn on_move(&mut self, monitor: i64, x: f64, y: f64, now: f64, mon_w: f64, mon_h: f64, px_per_cm: f64) -> bool {
        if !self.enabled() {
            self.clear();
            return false;
        }

        // drop the trail so it doesn't smear across the gap between monitors
        if monitor != self.monitor {
            self.clear();
            self.monitor = monitor;
        }

        let s = Sample { x, y, t: now };
        if let Some(&last) = self.hist.back() {
            // Sub-pixel motion: wait until it adds up to a visible step, as integer pointer positions would (else every
            // segment of a slow movement is too short to draw).
            if dist(last, s) < 0.5 {
                self.prune(now);
                self.update_speed(now, px_per_cm);
                return self.drawing();
            }
            let (dx, dy) = ((x - last.x).abs(), (y - last.y).abs());
            // The pointer jumped across a large part of the monitor in one step: a warp, not a hand movement. No hand covers
            // 40% of the screen between two mouse reports.
            if dx * 5.0 > mon_w * 2.0 || dy * 5.0 > mon_h * 2.0 {
                self.clear();
            }
        }

        match self.hist.back_mut() {
            // several reports within a ms (fast mice): keep the newest
            Some(last) if now - last.t < 1.0 => *last = s,
            _ => {
                if self.hist.len() == MAX_SAMPLES {
                    self.hist.pop_front();
                }
                self.hist.push_back(s);
            }
        }

        self.prune(now);
        self.update_speed(now, px_per_cm);
        self.drawing()
    }

    /// Forgets the samples older than the trail (keeps at least the newest).
    fn prune(&mut self, now: f64) {
        let trail = self.settings.trail_ms as f64;
        while self.hist.len() > 1 && now - self.hist[0].t > trail {
            self.hist.pop_front();
        }
    }

    /// Speed over the trail window: the blur is drawn above the minimum speed and stops below half of it, each only once the
    /// speed has stayed past that line for CROSS_MS (mouse reports arrive unevenly, so a single reading can be a third off).
    fn update_speed(&mut self, now: f64, px_per_cm: f64) {
        let n = self.hist.len();
        let min_speed = self.settings.min_speed_cm;
        if n < 2 || min_speed == 0 {
            self.crossed_at = None;
            self.fast_enough = n > 1;
            return;
        }
        let dt = now - self.hist[0].t;
        let path: f64 = self.hist.iter().zip(self.hist.iter().skip(1)).map(|(&a, &b)| dist(a, b)).sum();
        let speed = if dt >= 4.0 { path * 1000.0 / dt } else { 0.0 };
        let draw_at = min_speed as f64 * px_per_cm * if self.fast_enough { 0.5 } else { 1.0 };
        let want = dt >= 4.0 && speed >= draw_at;

        if want == self.fast_enough {
            self.crossed_at = None;
        } else {
            match self.crossed_at {
                None => self.crossed_at = Some(now),
                Some(at) if now - at >= CROSS_MS => {
                    self.crossed_at = None;
                    self.fast_enough = want;
                }
                Some(_) => {}
            }
        }
    }

    /// The area the whole recorded trail can cover, for damage. None when nothing is drawn.
    pub fn trail_bounds(&self, cur: &Cursor) -> Option<Rect> {
        if !self.drawing() {
            return None;
        }
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for s in &self.hist {
            min_x = min_x.min(s.x - cur.hotspot_x);
            min_y = min_y.min(s.y - cur.hotspot_y);
            max_x = max_x.max(s.x - cur.hotspot_x + cur.w);
            max_y = max_y.max(s.y - cur.hotspot_y + cur.h);
        }
        Some(Rect { x: min_x, y: min_y, w: max_x - min_x, h: max_y - min_y })
    }

    /// Lays out the copies for a frame on `monitor` at time `now` into `out`; returns how many, with their bounds in `bounds`.
    pub fn frame(&mut self, monitor: i64, now: f64, px_per_cm: f64, cur: &Cursor, out: &mut [BlurCopy], bounds: &mut Rect) -> usize {
        if !self.enabled() || monitor != self.monitor || cur.w <= 0.0 || cur.h <= 0.0 {
            return 0;
        }
        self.prune(now);
        self.update_speed(now, px_per_cm);
        if !self.drawing() {
            return 0;
        }

        let last = *self.hist.back().unwrap();
        if self.hist.iter().all(|s| s.x == last.x && s.y == last.y) {
            return 0; // stationary: nothing to blur
        }

        let total: f64 = self.hist.iter().zip(self.hist.iter().skip(1)).map(|(&a, &b)| dist(a, b)).sum();
        // dense, faint copies read as a smooth blur, not separate ghosts
        let step = (total / MAX_COPIES).max(1.0);
        let cover = COVER_PX * cur.w / 32.0;
        let peak = self.settings.opacity as f64 / 100.0;
        let trail = self.settings.trail_ms as f64;
        // About cover/step copies overlap at each point; layered on top of each other they add up to the target opacity
        // when each has 1 - (1 - target)^(step/cover).
        let overlap = cover / step;

        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        let mut n = 0;
        'segments: for (&a, &b) in self.hist.iter().zip(self.hist.iter().skip(1)) {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let d = dx.hypot(dy);
            if d < 0.5 {
                continue;
            }
            let k = ((d / step) as usize).max(1);
            for c in 0..k {
                if n == out.len() {
                    break 'segments;
                }
                let t = c as f64 / k as f64;
                let age = (now - (a.t + (b.t - a.t) * t)) / trail; // 0 at the pointer, 1 at the end of the trail
                if !(0.0..1.0).contains(&age) {
                    continue;
                }
                let life = 1.0 - age * age; // nearly full strength behind the pointer, fading out toward the end
                let target = peak * life;
                let alpha = if overlap > 1.0 { 1.0 - (1.0 - target).powf(1.0 / overlap) } else { target };
                if alpha * 255.0 < 0.5 {
                    continue;
                }
                let x = a.x + dx * t - cur.hotspot_x;
                let y = a.y + dy * t - cur.hotspot_y;
                out[n] = BlurCopy { x, y, a: alpha.min(1.0) as f32 };
                n += 1;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + cur.w);
                max_y = max_y.max(y + cur.h);
            }
        }
        if n > 0 {
            *bounds = Rect { x: min_x, y: min_y, w: max_x - min_x, h: max_y - min_y };
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUR: Cursor = Cursor { hotspot_x: 4.0, hotspot_y: 4.0, w: 24.0, h: 24.0 };
    const PPC: f64 = 37.8; // 96 dpi
    const MON: (f64, f64) = (1920.0, 1080.0);

    fn engine(min_speed_cm: i32) -> Engine {
        let mut e = Engine::new();
        e.set_settings(Settings { min_speed_cm, ..Settings::default() });
        e
    }

    /// Moves right at `px_per_ms` from `t0` for `ms`, one report per ms; returns the end time.
    fn sweep(e: &mut Engine, x0: f64, px_per_ms: f64, t0: f64, ms: usize) -> f64 {
        for i in 0..=ms {
            let t = t0 + i as f64;
            e.on_move(0, x0 + px_per_ms * i as f64, 500.0, t, MON.0, MON.1, PPC);
        }
        t0 + ms as f64
    }

    fn copies(e: &mut Engine, now: f64) -> Vec<BlurCopy> {
        let mut out = [BlurCopy::default(); COPY_BUF];
        let mut b = Rect::default();
        let n = e.frame(0, now, PPC, &CUR, &mut out, &mut b);
        out[..n].to_vec()
    }

    #[test]
    fn slow_movement_draws_nothing() {
        let mut e = engine(29); // 29 cm/s ≈ 1.1 px/ms at 96 dpi
        let t = sweep(&mut e, 100.0, 0.3, 0.0, 100);
        assert!(!e.drawing());
        assert!(copies(&mut e, t).is_empty());
    }

    #[test]
    fn fast_movement_draws_after_hysteresis() {
        let mut e = engine(29);
        sweep(&mut e, 100.0, 5.0, 0.0, 10);
        assert!(!e.drawing(), "must stay past the line for {CROSS_MS} ms first");
        let t = sweep(&mut e, 150.0, 5.0, 11.0, 20);
        assert!(e.drawing());
        let c = copies(&mut e, t);
        assert!(!c.is_empty() && c.len() <= COPY_BUF);
        assert!(c.iter().all(|c| c.a > 0.0 && c.a <= 1.0));
    }

    #[test]
    fn zero_min_speed_always_draws() {
        let mut e = engine(0);
        let t = sweep(&mut e, 100.0, 0.2, 0.0, 20);
        assert!(e.drawing());
        assert!(!copies(&mut e, t).is_empty());
    }

    #[test]
    fn trail_fades_after_stop() {
        let mut e = engine(0);
        let t = sweep(&mut e, 100.0, 3.0, 0.0, 30);
        let fresh: f32 = copies(&mut e, t).iter().map(|c| c.a).sum();
        let later: f32 = copies(&mut e, t + 15.0).iter().map(|c| c.a).sum();
        assert!(later < fresh);
        assert!(copies(&mut e, t + 30.0).is_empty(), "gone once older than the trail");
    }

    #[test]
    fn copies_follow_the_path_with_hotspot() {
        let mut e = engine(0);
        let t = sweep(&mut e, 100.0, 3.0, 0.0, 20);
        for c in copies(&mut e, t) {
            assert!((c.y - (500.0 - CUR.hotspot_y)).abs() < 1e-9);
            assert!(c.x >= 100.0 - CUR.hotspot_x - 1e-9 && c.x <= 160.0 - CUR.hotspot_x + 1e-9);
        }
    }

    #[test]
    fn opacity_stays_within_peak() {
        let mut e = engine(0);
        let t = sweep(&mut e, 100.0, 1.0, 0.0, 20);
        // with dense copies, each one is fainter than the peak
        assert!(copies(&mut e, t).iter().all(|c| c.a <= 0.5 + 1e-6));
    }

    #[test]
    fn monitor_change_and_warp_reset_the_trail() {
        let mut e = engine(0);
        let t = sweep(&mut e, 100.0, 3.0, 0.0, 20);
        e.on_move(1, 50.0, 50.0, t + 1.0, MON.0, MON.1, PPC);
        assert!(!e.drawing());
        let mut out = [BlurCopy::default(); 8];
        let mut b = Rect::default();
        assert_eq!(e.frame(0, t + 1.0, PPC, &CUR, &mut out, &mut b), 0, "other monitor draws nothing");

        let t = sweep(&mut e, 100.0, 3.0, t + 2.0, 20);
        e.on_move(1, 1500.0, 500.0, t + 1.0, MON.0, MON.1, PPC); // 1300 px in one report
        assert!(!e.drawing());
    }

    #[test]
    fn toggle_and_settings() {
        let mut e = engine(0);
        assert!(!e.toggle());
        assert!(!e.on_move(0, 1.0, 1.0, 0.0, MON.0, MON.1, PPC));
        assert!(e.toggle());
        e.toggle();
        e.set_settings(Settings::default()); // a config reload undoes the toggle
        assert!(e.enabled());
        e.set_settings(Settings { opacity: 900, trail_ms: 1, ..Settings::default() });
        assert_eq!(e.settings.opacity, 100);
        assert_eq!(e.settings.trail_ms, 10);
    }

    #[test]
    fn output_buffer_is_never_overrun() {
        let mut e = engine(0);
        let t = sweep(&mut e, 0.0, 40.0, 0.0, 25);
        let mut out = [BlurCopy::default(); 5];
        let mut b = Rect::default();
        assert_eq!(e.frame(0, t, PPC, &CUR, &mut out, &mut b), 5);
    }

    #[test]
    fn bounds_cover_all_copies() {
        let mut e = engine(0);
        let t = sweep(&mut e, 100.0, 3.0, 0.0, 20);
        let mut out = [BlurCopy::default(); COPY_BUF];
        let mut b = Rect::default();
        let n = e.frame(0, t, PPC, &CUR, &mut out, &mut b);
        let tb = e.trail_bounds(&CUR).unwrap();
        for c in &out[..n] {
            assert!(c.x >= b.x && c.x + CUR.w <= b.x + b.w + 1e-9);
            assert!(c.x >= tb.x && c.x + CUR.w <= tb.x + tb.w + 1e-9);
        }
    }
}
