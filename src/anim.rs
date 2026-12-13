//! Short animations that follow what you do: a band of colour across a row you changed,
//! progress bars that glide to their new value, sparkles when something is finished.
//!
//! None of them blocks a key or lasts longer than a second, and they use only the
//! terminal's own colours. The app draws quickly only while one is running (see `main.rs`).
//! They are off in tests, and with `--no-animations` or `KIT_ANIMATIONS=0`.

use std::cell::Cell;
use std::time::{Duration, Instant};

use ratatui::style::Color;

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static FIXED_CLOCK: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Turns animations on or off (on this thread).
pub fn set_enabled(on: bool) {
    ENABLED.with(|e| e.set(on));
}

pub fn enabled() -> bool {
    ENABLED.with(|e| e.get())
}

/// The animation clock: now, or the instant fixed by [`fix_clock`].
pub fn clock() -> Instant {
    FIXED_CLOCK.with(|f| f.get()).unwrap_or_else(Instant::now)
}

/// Stops the animation clock at `t` (for tests).
#[cfg(test)]
pub fn fix_clock(t: Instant) {
    FIXED_CLOCK.with(|f| f.set(Some(t)));
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// A band of colour running across an item's row.
    Sweep {
        project: String,
        item: u64,
        color: Color,
    },
    /// Sparkles in the blank cells of an item's row, or of the project's header (`None`).
    Sparkle { project: String, item: Option<u64> },
    /// A progress bar (the project's, or an item's sub-items') moving between two values.
    Progress {
        project: String,
        item: Option<u64>,
        from: f64,
        to: f64,
    },
    /// The tree's rows coming in from the top.
    Cascade { project: String },
    /// The bottom bar's message typing itself out.
    Typewriter,
    /// The start screen's banner drawn from left to right.
    Banner,
}

impl Effect {
    /// Two effects with the same key cannot run at once: the newer replaces the older.
    fn same_slot(&self, other: &Effect) -> bool {
        use Effect::*;
        match (self, other) {
            (
                Sweep {
                    project: a,
                    item: x,
                    ..
                },
                Sweep {
                    project: b,
                    item: y,
                    ..
                },
            ) => a == b && x == y,
            (
                Sparkle {
                    project: a,
                    item: x,
                },
                Sparkle {
                    project: b,
                    item: y,
                },
            ) => a == b && x == y,
            (
                Progress {
                    project: a,
                    item: x,
                    ..
                },
                Progress {
                    project: b,
                    item: y,
                    ..
                },
            ) => a == b && x == y,
            (Cascade { project: a }, Cascade { project: b }) => a == b,
            (Typewriter, Typewriter) | (Banner, Banner) => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
struct Anim {
    effect: Effect,
    start: Instant,
    dur: Duration,
}

impl Anim {
    fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.start)
    }

    /// How far along it is, from 0 to 1.
    fn t(&self, now: Instant) -> f64 {
        (self.elapsed(now).as_secs_f64() / self.dur.as_secs_f64()).min(1.0)
    }
}

/// A running effect, as the renderer sees it.
pub struct Frame<'a> {
    pub effect: &'a Effect,
    /// From 0 to 1.
    pub t: f64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Default)]
pub struct Anims {
    list: Vec<Anim>,
}

impl Anims {
    /// Starts an effect lasting `ms`, unless animations are off.
    pub fn push(&mut self, effect: Effect, ms: u64) {
        if !enabled() {
            return;
        }
        let now = clock();
        let mut effect = effect;
        // A bar already moving starts again from where it is now, so it never jumps.
        let moving = self
            .list
            .iter()
            .find(|a| a.effect.same_slot(&effect))
            .and_then(|old| match old.effect {
                Effect::Progress { from, to, .. } => {
                    Some(from + (to - from) * ease_out(old.t(now)))
                }
                _ => None,
            });
        if let (Effect::Progress { from, .. }, Some(at)) = (&mut effect, moving) {
            *from = at;
        }
        self.list.retain(|a| !a.effect.same_slot(&effect));
        self.list.push(Anim {
            effect,
            start: now,
            dur: Duration::from_millis(ms),
        });
    }

    /// A progress bar's move from `from` to `to`, if there is one.
    pub fn progress(&mut self, project: &str, item: Option<u64>, from: f64, to: f64) {
        if (from - to).abs() > f64::EPSILON {
            let project = project.to_string();
            self.push(
                Effect::Progress {
                    project,
                    item,
                    from,
                    to,
                },
                450,
            );
        }
    }

    /// Whether any effect is still running: the app then draws at full speed.
    pub fn active(&self) -> bool {
        let now = clock();
        self.list.iter().any(|a| a.t(now) < 1.0)
    }

    /// Forgets finished effects.
    pub fn prune(&mut self) {
        let now = clock();
        self.list.retain(|a| a.t(now) < 1.0);
    }

    /// The running effects that `pick` accepts.
    pub fn frames(&self, pick: impl Fn(&Effect) -> bool) -> Vec<Frame<'_>> {
        let now = clock();
        self.list
            .iter()
            .filter(|a| a.t(now) < 1.0 && pick(&a.effect))
            .map(|a| Frame {
                effect: &a.effect,
                t: a.t(now),
                elapsed_ms: a.elapsed(now).as_millis() as u64,
            })
            .collect()
    }

    /// How far along the first running effect `pick` accepts is, if there is one.
    pub fn t(&self, pick: impl Fn(&Effect) -> bool) -> Option<f64> {
        self.frames(pick).first().map(|f| f.t)
    }

    /// The value a progress bar shows now: its real value, or on its way there.
    pub fn bar_value(&self, project: &str, item: Option<u64>, actual: f64) -> f64 {
        let frames = self.frames(|e| {
            matches!(e, Effect::Progress { project: p, item: i, .. } if p == project && *i == item)
        });
        match frames.first() {
            Some(Frame {
                effect: Effect::Progress { from, .. },
                t,
                ..
            }) => from + (actual - from) * ease_out(*t),
            _ => actual,
        }
    }
}

/// Fast at first, then settling: 1 - (1 - t)^3.
pub fn ease_out(t: f64) -> f64 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// A small, stable hash, so sparkles look random but every frame is reproducible.
pub fn hash(a: u64, b: u64, c: u64) -> u64 {
    let mut h = a
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F))
        .wrapping_add(c.wrapping_mul(0x1656_67B1_9E37_79F9));
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^ (h >> 29)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_and_ends() {
        set_enabled(true);
        let t0 = Instant::now();
        fix_clock(t0);
        let mut a = Anims::default();
        a.progress("p", None, 0.0, 1.0);
        assert!(a.active());
        fix_clock(t0 + Duration::from_millis(225));
        let mid = a.bar_value("p", None, 1.0);
        assert!(mid > 0.5 && mid < 1.0, "{mid}");
        // A second change mid-way starts from where the bar is, not from the old start.
        a.progress("p", None, 1.0, 0.5);
        assert!((a.bar_value("p", None, 0.5) - mid).abs() < 1e-9);
        fix_clock(t0 + Duration::from_secs(2));
        assert!(!a.active());
        a.prune();
        assert_eq!(a.bar_value("p", None, 0.5), 0.5);
    }

    #[test]
    fn off_means_nothing_runs() {
        set_enabled(false);
        let mut a = Anims::default();
        a.push(Effect::Banner, 500);
        assert!(!a.active());
    }
}
