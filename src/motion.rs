//! V7 Unified Motion Engine
//!
//! Single source of truth for animation timing across every Aether surface:
//! - **Frame clock** (`begin_frame` / `frame_dt`): one `dt` per frame, aligned to the real DWM
//!   composition refresh rate (60–360 Hz). The very first frame after the app was idle uses exactly
//!   one refresh period instead of a clamped 33 ms jump, removing the classic "start stutter" where
//!   animations skipped ~8 frames at 240 Hz on their first tick.
//! - **Frame statistics** (`record_present` / `perf_report`): p50/p95/p99 frame intervals, UI-thread
//!   work time and dropped-frame counts for animated frames, exposed via `--perf-report`.
//! - **Helpers** (`approach`) for frame-rate independent exponential easing.
//! - **Reduce Motion** switch honoured by `Spring1D::step` (instant, calm transitions).

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};

const DEFAULT_PERIOD: f32 = 1.0 / 60.0;
const MIN_DT: f32 = 0.000_25;
const MAX_DT: f32 = 0.050;
const STATS_CAPACITY: usize = 720;

static FRAME_DT_BITS: AtomicU32 = AtomicU32::new(0x3C88_8889); // 1/60 s
static PERIOD_BITS: AtomicU32 = AtomicU32::new(0x3C88_8889); // 1/60 s
static HOT_LOOP: AtomicBool = AtomicBool::new(false);
static REDUCE_MOTION: AtomicBool = AtomicBool::new(false);

struct ClockState {
    last_begin: Option<Instant>,
    prev_hot: bool,
    last_period_query: Option<Instant>,
    last_present: Option<Instant>,
    prev_present_animated: bool,
    intervals_ms: Vec<f32>,
    work_ms: Vec<f32>,
    cursor: usize,
    total_frames: u64,
    total_dropped: u64,
}

impl ClockState {
    const fn new() -> Self {
        Self {
            last_begin: None,
            prev_hot: false,
            last_period_query: None,
            last_present: None,
            prev_present_animated: false,
            intervals_ms: Vec::new(),
            work_ms: Vec::new(),
            cursor: 0,
            total_frames: 0,
            total_dropped: 0,
        }
    }
}

thread_local! {
    static CLOCK: RefCell<ClockState> = const { RefCell::new(ClockState::new()) };
}

/// Pure frame-delta policy (unit tested):
/// - consecutive hot frames -> real elapsed time (clamped to a sane range),
/// - first hot frame after idle (or an idle timer tick) -> exactly one refresh period.
pub fn compute_frame_dt(elapsed: f32, period: f32, hot: bool, prev_hot: bool) -> f32 {
    let p = period.clamp(1.0 / 500.0, 1.0 / 24.0);
    if hot && prev_hot {
        elapsed.clamp(MIN_DT, MAX_DT)
    } else {
        p
    }
}

/// Marks whether the main loop is currently in its high-rate (VSync) animation mode.
pub fn set_hot_loop(hot: bool) {
    HOT_LOOP.store(hot, Ordering::Relaxed);
}

/// Enables or disables Reduce Motion (springs snap instantly to their targets).
pub fn set_reduce_motion(on: bool) {
    REDUCE_MOTION.store(on, Ordering::Relaxed);
}

pub fn reduce_motion() -> bool {
    REDUCE_MOTION.load(Ordering::Relaxed)
}

fn query_refresh_period() -> Option<f32> {
    unsafe {
        let mut info = DWM_TIMING_INFO {
            cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
            ..Default::default()
        };
        if DwmGetCompositionTimingInfo(HWND::default(), &mut info).is_ok() {
            let num = info.rateRefresh.uiNumerator as f32;
            let den = info.rateRefresh.uiDenominator.max(1) as f32;
            let hz = num / den;
            if (23.0..=500.0).contains(&hz) {
                return Some(1.0 / hz);
            }
        }
    }
    None
}

/// Starts a new animation frame. Call exactly once at the top of every `tick_frame`.
pub fn begin_frame() -> f32 {
    let now = Instant::now();
    let hot = HOT_LOOP.load(Ordering::Relaxed);
    CLOCK.with(|c| {
        let mut st = c.borrow_mut();
        let need_query = st
            .last_period_query
            .map(|t| now.duration_since(t).as_secs_f32() >= 2.0)
            .unwrap_or(true);
        if need_query {
            st.last_period_query = Some(now);
            if let Some(p) = query_refresh_period() {
                PERIOD_BITS.store(p.to_bits(), Ordering::Relaxed);
            }
        }
        let period = refresh_period();
        let elapsed = st
            .last_begin
            .map(|t| now.duration_since(t).as_secs_f32())
            .unwrap_or(period);
        let dt = compute_frame_dt(elapsed, period, hot, st.prev_hot);
        st.last_begin = Some(now);
        st.prev_hot = hot;
        FRAME_DT_BITS.store(dt.to_bits(), Ordering::Relaxed);
        dt
    })
}

/// The animation delta (seconds) for the current frame, shared by every surface.
pub fn frame_dt() -> f32 {
    let v = f32::from_bits(FRAME_DT_BITS.load(Ordering::Relaxed));
    if v.is_finite() && v > 0.0 {
        v
    } else {
        DEFAULT_PERIOD
    }
}

/// The current DWM composition refresh period in seconds (e.g. `1/240`).
pub fn refresh_period() -> f32 {
    let v = f32::from_bits(PERIOD_BITS.load(Ordering::Relaxed));
    if v.is_finite() && v > 0.0 {
        v
    } else {
        DEFAULT_PERIOD
    }
}

/// The current DWM composition refresh rate in Hz (e.g. `240.0`, `144.0`, `60.0`).
pub fn refresh_hz() -> f32 {
    1.0 / refresh_period().max(1.0 / 500.0)
}

/// Returns up to `max_samples` most recent animated frame intervals in milliseconds (oldest -> newest)
/// for the live Perf HUD sparkline.
pub fn recent_intervals_ms(max_samples: usize) -> Vec<f32> {
    if max_samples == 0 {
        return Vec::new();
    }
    CLOCK.with(|c| {
        let st = c.borrow();
        let len = st.intervals_ms.len();
        if len == 0 {
            return Vec::new();
        }
        let take = len.min(max_samples);
        let mut out = Vec::with_capacity(take);
        if len < STATS_CAPACITY {
            out.extend_from_slice(&st.intervals_ms[len - take..]);
        } else {
            let start = (st.cursor + STATS_CAPACITY - take) % STATS_CAPACITY;
            for i in 0..take {
                out.push(st.intervals_ms[(start + i) % STATS_CAPACITY]);
            }
        }
        out
    })
}

/// Computes a capped stagger delay (seconds) for item `index` in an animated list or grid.
/// Returns `0.0` immediately when Reduce Motion is enabled.
#[allow(dead_code)]
pub fn stagger_delay(index: usize, step_secs: f32, max_secs: f32) -> f32 {
    if reduce_motion() {
        return 0.0;
    }
    (index as f32 * step_secs.max(0.0)).min(max_secs.max(0.0))
}

/// Computes normalized `0.0..=1.0` eased progress for staggered item `index` at `elapsed_secs`.
#[allow(dead_code)]
pub fn staggered_progress(
    elapsed_secs: f32,
    index: usize,
    step_secs: f32,
    max_delay_secs: f32,
    duration_secs: f32,
) -> f32 {
    if reduce_motion() {
        return 1.0;
    }
    let delay = stagger_delay(index, step_secs, max_delay_secs);
    let dur = duration_secs.max(0.01);
    let t = ((elapsed_secs - delay) / dur).clamp(0.0, 1.0);
    // Smooth Apple ease-out cubic
    let inv = 1.0 - t;
    1.0 - inv * inv * inv
}

/// Frame-rate independent exponential approach of `current` toward `target`.
/// `rate` is the per-second convergence speed (e.g. `24.0`).
pub fn approach(current: f32, target: f32, rate: f32, dt: f32) -> f32 {
    if reduce_motion() {
        return target;
    }
    current + (target - current) * (1.0 - (-rate * dt).exp())
}

/// Records one presented frame from the main loop for the live perf statistics.
pub fn record_present(animated: bool, work_ms: f32) {
    let now = Instant::now();
    let period_ms = refresh_period() * 1000.0;
    CLOCK.with(|c| {
        let mut st = c.borrow_mut();
        if animated && st.prev_present_animated {
            if let Some(prev) = st.last_present {
                let interval = now.duration_since(prev).as_secs_f32() * 1000.0;
                if st.intervals_ms.len() < STATS_CAPACITY {
                    st.intervals_ms.push(interval);
                    st.work_ms.push(work_ms);
                } else {
                    let i = st.cursor;
                    st.intervals_ms[i] = interval;
                    st.work_ms[i] = work_ms;
                }
                st.cursor = (st.cursor + 1) % STATS_CAPACITY;
                st.total_frames += 1;
                if interval > period_ms * 1.5 {
                    st.total_dropped += 1;
                }
            }
        }
        st.last_present = Some(now);
        st.prev_present_animated = animated;
    });
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f32 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// Summary of the live animation frame statistics as `(p50, p95, p99, work_p99, dropped_pct, hz)`.
pub fn perf_summary() -> (f32, f32, f32, f32, f32, f32) {
    let period_ms = refresh_period() * 1000.0;
    CLOCK.with(|c| {
        let st = c.borrow();
        let mut iv = st.intervals_ms.clone();
        let mut wk = st.work_ms.clone();
        iv.sort_by(|a, b| a.total_cmp(b));
        wk.sort_by(|a, b| a.total_cmp(b));
        let dropped = iv.iter().filter(|v| **v > period_ms * 1.5).count();
        let dropped_pct = if iv.is_empty() {
            0.0
        } else {
            dropped as f32 * 100.0 / iv.len() as f32
        };
        (
            percentile(&iv, 0.50),
            percentile(&iv, 0.95),
            percentile(&iv, 0.99),
            percentile(&wk, 0.99),
            dropped_pct,
            1000.0 / period_ms.max(0.1),
        )
    })
}

/// Human-readable perf report (written by `--perf-report` and included in diagnostics).
pub fn perf_report() -> String {
    let (p50, p95, p99, work99, dropped_pct, hz) = perf_summary();
    let (frames, total_dropped, samples) = CLOCK.with(|c| {
        let st = c.borrow();
        (st.total_frames, st.total_dropped, st.intervals_ms.len())
    });
    format!(
        "PERF refresh_hz={:.1} samples={} frame_p50_ms={:.2} frame_p95_ms={:.2} frame_p99_ms={:.2} work_p99_ms={:.2} dropped_pct={:.2} total_frames={} total_dropped={}",
        hz, samples, p50, p95, p99, work99, dropped_pct, frames, total_dropped
    )
}

/// Clears the collected statistics (used before a measured interaction).
pub fn reset_perf_stats() {
    CLOCK.with(|c| {
        let mut st = c.borrow_mut();
        st.intervals_ms.clear();
        st.work_ms.clear();
        st.cursor = 0;
        st.total_frames = 0;
        st.total_dropped = 0;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_frame_after_idle_uses_one_refresh_period_not_a_jump() {
        let p = 1.0 / 240.0;
        // Idle for 50 ms, then an animation starts: must advance by exactly one frame.
        assert!((compute_frame_dt(0.050, p, true, false) - p).abs() < 1e-6);
        // Idle timer ticks never advance animations by wall-clock gaps either.
        assert!((compute_frame_dt(0.050, p, false, false) - p).abs() < 1e-6);
        // Consecutive hot frames use the real elapsed time (time-accurate, drop-tolerant).
        assert!((compute_frame_dt(0.0042, p, true, true) - 0.0042).abs() < 1e-6);
        assert!((compute_frame_dt(0.0085, p, true, true) - 0.0085).abs() < 1e-6);
        // Huge hitches are clamped.
        assert!((compute_frame_dt(0.300, p, true, true) - MAX_DT).abs() < 1e-6);
    }

    #[test]
    fn approach_is_frame_rate_independent() {
        let mut a = 0.0f32;
        for _ in 0..240 {
            a = approach(a, 1.0, 20.0, 1.0 / 240.0);
        }
        let mut b = 0.0f32;
        for _ in 0..60 {
            b = approach(b, 1.0, 20.0, 1.0 / 60.0);
        }
        assert!((a - b).abs() < 1e-3, "240 Hz {a} vs 60 Hz {b}");
    }

    #[test]
    fn percentile_handles_empty_and_sorted_input() {
        assert_eq!(percentile(&[], 0.5), 0.0);
        let v = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(percentile(&v, 0.0), 1.0);
        assert_eq!(percentile(&v, 0.5), 3.0);
        assert_eq!(percentile(&v, 1.0), 5.0);
    }

    #[test]
    fn stagger_delay_and_progress_are_monotonic_and_capped() {
        set_reduce_motion(false);
        assert!((stagger_delay(0, 0.018, 0.16) - 0.0).abs() < 1e-6);
        assert!((stagger_delay(3, 0.018, 0.16) - 0.054).abs() < 1e-6);
        assert!((stagger_delay(20, 0.018, 0.16) - 0.16).abs() < 1e-6);
        let p0 = staggered_progress(0.05, 0, 0.02, 0.2, 0.2);
        let p2 = staggered_progress(0.05, 2, 0.02, 0.2, 0.2);
        assert!(p0 > p2 && p2 > 0.0 && p0 < 1.0);
        assert!((staggered_progress(1.0, 5, 0.02, 0.2, 0.2) - 1.0).abs() < 1e-6);
    }
}
