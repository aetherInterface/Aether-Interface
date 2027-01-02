//! V7 Velocity Engine — Authentic Apple Critically-Damped Spring Physics
//!
//! Sub-stepped second-order spring solver (`dt <= 4 ms`) parameterized either directly
//! (`stiffness`, `damping`) or via Apple's physical `(response, damping_ratio)` model
//! (`ω = 2π / response`, `k = ω²`, `c = 2ζω`). Delivers organic, momentum-preserving,
//! interruptible motion at any refresh rate (30–360 Hz) and respects Reduce Motion globally.

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[derive(Debug, Clone, Copy)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping: f32,
    pub eps_pos: f32,
    pub eps_vel: f32,
}

impl SpringConfig {
    /// Constructs a physically parameterized spring using Apple's `(response, damping_ratio)` model:
    /// - `response`: natural period in seconds (smaller = snappier, e.g. `0.24`..`0.42`).
    /// - `damping_ratio`: `1.0` = critically damped (zero overshoot), `< 1.0` = playful bounce, `> 1.0` = overdamped.
    #[allow(dead_code)]
    pub fn from_apple(response: f32, damping_ratio: f32, eps_pos: f32, eps_vel: f32) -> Self {
        let omega = std::f32::consts::TAU / response.clamp(0.05, 4.0);
        let stiffness = omega * omega;
        let damping = 2.0 * damping_ratio.clamp(0.15, 2.0) * omega;
        Self {
            stiffness,
            damping,
            eps_pos,
            eps_vel,
        }
    }

    /// Crisp Apple sheet/overlay open (gentle momentum, settles smoothly in ~175 ms).
    pub const PANEL_OPEN: Self = Self {
        stiffness: 420.0,
        damping: 34.0,
        eps_pos: 0.08,
        eps_vel: 0.6,
    };

    /// Snappy, clean overlay dismiss (~135 ms smooth dissolve & glide out).
    pub const PANEL_CLOSE: Self = Self {
        stiffness: 520.0,
        damping: 42.0,
        eps_pos: 0.08,
        eps_vel: 0.8,
    };

    /// Silky macOS Menu Bar / Tab / Spotlight highlight capsule glide.
    pub const PILL_GLIDE: Self = Self {
        stiffness: 460.0,
        damping: 36.0,
        eps_pos: 0.25,
        eps_vel: 1.0,
    };

    /// Smooth Launchpad horizontal page-slide & Control Center drawer expand.
    pub const PAGE_SLIDE: Self = Self {
        stiffness: 340.0,
        damping: 32.0,
        eps_pos: 0.35,
        eps_vel: 1.2,
    };

    /// Normalized `0.0..1.0` scalar spring (opacity, scale, toggle progress).
    pub const SCALAR_FAST: Self = Self {
        stiffness: 440.0,
        damping: 36.0,
        eps_pos: 0.002,
        eps_vel: 0.02,
    };

    /// Smooth hide/reveal slide for Dock, Dynamic Island, and Menu Bar (`0.0..1.0`).
    pub const HIDE_SLIDE: Self = Self {
        stiffness: 280.0,
        damping: 31.5,
        eps_pos: 0.002,
        eps_vel: 0.015,
    };

    /// Dynamic Island morphing spring (pixel width/height with gentle Apple organic bounce).
    pub const ISLAND_MORPH: Self = Self {
        stiffness: 310.0,
        damping: 30.5,
        eps_pos: 0.22,
        eps_vel: 0.75,
    };

    /// Magnetic macOS 26 Tahoe Fluid Dock magnification wave (instant follow, silky settle).
    pub const DOCK_MAG: Self = Self {
        stiffness: 520.0,
        damping: 35.0,
        eps_pos: 0.0012,
        eps_vel: 0.015,
    };

    /// Tactile Apple orb / Launchpad tile hover lift & press rebound.
    pub const TACTILE_ORB: Self = Self {
        stiffness: 560.0,
        damping: 33.0,
        eps_pos: 0.0015,
        eps_vel: 0.02,
    };

    /// Snappy micro-interaction (slider track follow, quick snapback, tab indicator).
    #[allow(dead_code)]
    pub const SNAPPY: Self = Self {
        stiffness: 580.0,
        damping: 44.0,
        eps_pos: 0.002,
        eps_vel: 0.02,
    };

    /// Subtle under-damped bounce for gesture snap-back (e.g., Lock Screen swipe return).
    pub const BOUNCY: Self = Self {
        stiffness: 420.0,
        damping: 32.0,
        eps_pos: 0.35,
        eps_vel: 1.8,
    };

    /// Calm, unhurried transition for ambient UI shifts.
    #[allow(dead_code)]
    pub const GENTLE: Self = Self {
        stiffness: 220.0,
        damping: 29.0,
        eps_pos: 0.003,
        eps_vel: 0.02,
    };
}

#[derive(Debug, Clone, Copy)]
pub struct Spring1D {
    pub pos: f32,
    pub vel: f32,
    pub target: f32,
}

impl Spring1D {
    pub const fn new(initial: f32) -> Self {
        Self {
            pos: initial,
            vel: 0.0,
            target: initial,
        }
    }

    pub fn snap(&mut self, value: f32) {
        self.pos = value;
        self.vel = 0.0;
        self.target = value;
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn is_moving(&self, cfg: SpringConfig) -> bool {
        if crate::motion::reduce_motion() {
            return (self.target - self.pos).abs() > cfg.eps_pos;
        }
        (self.target - self.pos).abs() > cfg.eps_pos || self.vel.abs() > cfg.eps_vel
    }

    /// Advances the spring by `dt` seconds using unconditionally stable sub-steps (`<= 4 ms`).
    /// Honors global Reduce Motion (snaps cleanly without nausea-inducing motion).
    /// Returns `true` if `pos` changed and needs presentation/redraw.
    pub fn step(&mut self, dt: f32, cfg: SpringConfig) -> bool {
        if crate::motion::reduce_motion() {
            let changed = (self.pos - self.target).abs() > 0.0;
            self.pos = self.target;
            self.vel = 0.0;
            return changed;
        }
        if !self.is_moving(cfg) {
            let changed = (self.pos - self.target).abs() > 0.0;
            self.pos = self.target;
            self.vel = 0.0;
            return changed;
        }
        let clamped_dt = dt.clamp(0.00025, 0.050);
        let sub_steps = ((clamped_dt / 0.004).ceil() as u32).clamp(1, 14);
        let h = clamped_dt / sub_steps as f32;

        for _ in 0..sub_steps {
            let disp = self.target - self.pos;
            let acc = cfg.stiffness * disp - cfg.damping * self.vel;
            self.vel += acc * h;
            self.pos += self.vel * h;
        }

        if !self.is_moving(cfg) {
            self.pos = self.target;
            self.vel = 0.0;
        }
        true
    }

    /// Convenience helper using the current synchronized VSync `motion::frame_dt()`.
    #[allow(dead_code)]
    pub fn step_frame(&mut self, cfg: SpringConfig) -> bool {
        self.step(crate::motion::frame_dt(), cfg)
    }
}

/// Coupled 2D spring for gliding highlights, cursor tooltips, and Mission Control tile flight.
#[derive(Debug, Clone, Copy)]
pub struct Spring2D {
    pub x: Spring1D,
    pub y: Spring1D,
}

impl Spring2D {
    pub const fn new(x: f32, y: f32) -> Self {
        Self {
            x: Spring1D::new(x),
            y: Spring1D::new(y),
        }
    }

    pub fn snap(&mut self, x: f32, y: f32) {
        self.x.snap(x);
        self.y.snap(y);
    }

    pub fn set_target(&mut self, x: f32, y: f32) {
        self.x.set_target(x);
        self.y.set_target(y);
    }

    pub fn is_moving(&self, cfg: SpringConfig) -> bool {
        self.x.is_moving(cfg) || self.y.is_moving(cfg)
    }

    pub fn step(&mut self, dt: f32, cfg: SpringConfig) -> bool {
        let mx = self.x.step(dt, cfg);
        let my = self.y.step(dt, cfg);
        mx || my
    }
}

/// 4-channel RGBA spring for smooth accent / glass tint transitions.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct SpringColor {
    pub r: Spring1D,
    pub g: Spring1D,
    pub b: Spring1D,
    pub a: Spring1D,
}

#[allow(dead_code)]
impl SpringColor {
    pub const fn new(c: D2D1_COLOR_F) -> Self {
        Self {
            r: Spring1D::new(c.r),
            g: Spring1D::new(c.g),
            b: Spring1D::new(c.b),
            a: Spring1D::new(c.a),
        }
    }

    pub fn set_target(&mut self, c: D2D1_COLOR_F) {
        self.r.set_target(c.r);
        self.g.set_target(c.g);
        self.b.set_target(c.b);
        self.a.set_target(c.a);
    }

    pub fn step(&mut self, dt: f32, cfg: SpringConfig) -> bool {
        let mr = self.r.step(dt, cfg);
        let mg = self.g.step(dt, cfg);
        let mb = self.b.step(dt, cfg);
        let ma = self.a.step(dt, cfg);
        mr || mg || mb || ma
    }

    pub fn color(&self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r.pos.clamp(0.0, 1.0),
            g: self.g.pos.clamp(0.0, 1.0),
            b: self.b.pos.clamp(0.0, 1.0),
            a: self.a.pos.clamp(0.0, 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring1d_converges_cleanly_at_30hz_60hz_144hz_240hz_and_360hz() {
        crate::motion::set_reduce_motion(false);
        for dt in [1.0f32 / 360.0, 1.0 / 240.0, 1.0 / 144.0, 1.0 / 60.0, 1.0 / 30.0] {
            let mut s = Spring1D::new(0.0);
            s.set_target(100.0);
            let steps = (0.65f32 / dt).ceil() as usize;
            for _ in 0..steps {
                s.step(dt, SpringConfig::PANEL_OPEN);
            }
            assert!(
                (s.pos - 100.0).abs() < 0.2,
                "Expected convergence at dt={dt}, got pos={}",
                s.pos
            );
            assert!(!s.is_moving(SpringConfig::PANEL_OPEN));
        }
    }

    #[test]
    fn spring1d_reverses_mid_flight_smoothly_without_jump() {
        crate::motion::set_reduce_motion(false);
        let mut s = Spring1D::new(0.0);
        s.set_target(1.0);
        for _ in 0..10 {
            s.step(1.0 / 120.0, SpringConfig::SCALAR_FAST);
        }
        let mid_pos = s.pos;
        assert!(mid_pos > 0.2 && mid_pos < 0.99);
        // Reverse target mid-flight (interruptible Apple motion!)
        s.set_target(0.0);
        s.step(1.0 / 120.0, SpringConfig::SCALAR_FAST);
        assert!((s.pos - mid_pos).abs() < 0.15, "No discontinuous jump on reverse");
        for _ in 0..80 {
            s.step(1.0 / 120.0, SpringConfig::SCALAR_FAST);
        }
        assert!(s.pos.abs() < 0.005);
    }

    #[test]
    fn from_apple_produces_physically_accurate_critically_damped_spring() {
        crate::motion::set_reduce_motion(false);
        let cfg = SpringConfig::from_apple(0.30, 1.0, 0.05, 0.5);
        let mut s = Spring1D::new(0.0);
        s.set_target(100.0);
        let mut peak = 0.0f32;
        for _ in 0..180 {
            s.step(1.0 / 240.0, cfg);
            peak = peak.max(s.pos);
        }
        // Critically damped (zeta = 1.0) must not noticeably overshoot target!
        assert!(peak <= 100.5, "Unexpected overshoot peak={peak}");
        assert!((s.pos - 100.0).abs() < 0.2, "Expected settle near 100, got {}", s.pos);
    }

    #[test]
    fn spring2d_and_color_converge_smoothly() {
        crate::motion::set_reduce_motion(false);
        let mut p = Spring2D::new(0.0, 0.0);
        p.set_target(200.0, 80.0);
        let mut col = SpringColor::new(D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 });
        col.set_target(D2D1_COLOR_F { r: 0.2, g: 0.6, b: 1.0, a: 0.9 });
        for _ in 0..160 {
            p.step(1.0 / 240.0, SpringConfig::PILL_GLIDE);
            col.step(1.0 / 240.0, SpringConfig::SCALAR_FAST);
        }
        assert!((p.x.pos - 200.0).abs() < 0.5 && (p.y.pos - 80.0).abs() < 0.5);
        let out = col.color();
        assert!((out.r - 0.2).abs() < 0.01 && (out.b - 1.0).abs() < 0.01 && (out.a - 0.9).abs() < 0.01);
    }

    #[test]
    fn reduce_motion_snaps_springs_cleanly() {
        crate::motion::set_reduce_motion(true);
        let mut s = Spring1D::new(0.0);
        s.set_target(100.0);
        assert!(s.step(1.0 / 240.0, SpringConfig::PANEL_OPEN));
        assert_eq!(s.pos, 100.0);
        assert_eq!(s.vel, 0.0);
        assert!(!s.step(1.0 / 240.0, SpringConfig::PANEL_OPEN));
        crate::motion::set_reduce_motion(false);
    }
}
