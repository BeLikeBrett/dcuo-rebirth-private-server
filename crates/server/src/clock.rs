//! The time and the dice. Everything asks here, so a recorded session can be played again with the same ones.
use std::cell::Cell;
use std::time::{SystemTime, UNIX_EPOCH};

thread_local! {
    static FIXED: Cell<Option<f64>> = const { Cell::new(None) };
    static DICE: Cell<u64> = const { Cell::new(0) };
}

/// Seconds since 1970.
pub fn now() -> f64 {
    FIXED.get().unwrap_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0., |d| d.as_secs_f64()))
}

/// Stops the clock at a moment, and starts the dice from a known place.
pub fn fix(now: f64, dice: u64) {
    FIXED.set(Some(now));
    DICE.set(dice);
}

/// From 0 up to, not including, 1.
pub fn roll() -> f64 {
    let mut state = DICE.get();
    if state == 0 && FIXED.get().is_none() {
        state = (now() * 1e6) as u64;
    }
    state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    DICE.set(state);
    (state >> 11) as f64 / (1u64 << 53) as f64
}

pub fn between(low: f64, high: f64) -> f64 {
    low + (high - low) * roll()
}

/// One of them. `among` must not be empty.
pub fn pick<T>(among: &[T]) -> &T {
    &among[((roll() * among.len() as f64) as usize).min(among.len() - 1)]
}
