//! Time and easing. Rust owns the clock, so hosts only keep asking for frames while the runtime
//! says it is animating. Animations are pure functions of `now - started`.
use std::cell::Cell;
use std::time::Instant;

pub fn clamp01(t: f32) -> f32 {
    t.clamp(0.0, 1.0)
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Progress 0..1 of an animation that began at `start` and lasts `ms`.
pub fn progress(now: u64, start: u64, ms: f32) -> f32 {
    clamp01(now.saturating_sub(start) as f32 / ms.max(1.0))
}

/// Fast start, gentle stop.
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - clamp01(t)).powi(3)
}

/// Overshoots slightly before settling: good for things popping in.
pub fn ease_out_back(t: f32) -> f32 {
    let t = clamp01(t);
    let c1 = 1.70158;
    1.0 + (c1 + 1.0) * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

/// Milliseconds since the app started. Tests pin it with `set`; agents fast-forward with `skip`.
pub struct Clock {
    start: Instant,
    manual: Cell<Option<u64>>,
    offset: Cell<u64>,
}

impl Default for Clock {
    fn default() -> Self {
        Clock {
            start: Instant::now(),
            manual: Cell::new(None),
            offset: Cell::new(0),
        }
    }
}

impl Clock {
    pub fn now(&self) -> u64 {
        self.manual
            .get()
            .unwrap_or_else(|| self.start.elapsed().as_millis() as u64 + self.offset.get())
    }
    pub fn skip(&self, ms: u64) {
        match self.manual.get() {
            Some(t) => self.manual.set(Some(t + ms)),
            None => self.offset.set(self.offset.get() + ms),
        }
    }
    pub fn set(&self, ms: u64) {
        self.manual.set(Some(ms));
    }
    /// Stops real time until `resume`, so that only `skip` moves the clock: scripted input is timed by
    /// its script, not by how fast the machine runs it. A clock already pinned by `set` stays pinned.
    pub(crate) fn pause(&self) -> Option<u64> {
        let now = self.manual.get().is_none().then(|| self.now())?;
        self.manual.set(Some(now));
        Some(now)
    }
    /// Lets real time run again after `pause` (given what it returned), keeping what was skipped.
    pub(crate) fn resume(&self, paused: Option<u64>) {
        if let (Some(at), Some(now)) = (paused, self.manual.get()) {
            self.offset.set(self.offset.get() + now.saturating_sub(at));
            self.manual.set(None);
        }
    }
}
