//! Repair experiment switches. A normal build contains only the frozen settings.
//! The research build reads REPAIR_MASK once per worker, before entering repair.
use std::cell::Cell;

// Native screening uses each research switch independently. The candidate
// build fixes the selected portfolio at compile time, with no environment reads.
#[cfg(feature = "repair-candidate")]
pub const CANDIDATE_MASK: u32 = 524690;
#[cfg(feature = "repair-candidate")]
const DEFAULT_MASK: u32 = CANDIDATE_MASK;
#[cfg(not(feature = "repair-candidate"))]
const DEFAULT_MASK: u32 = 0;
thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    #[cfg(feature = "repair-experiments")]
    static MASK: Cell<u32> = Cell::new(std::env::var("REPAIR_MASK")
        .map(|m| m.parse::<u32>().expect("REPAIR_MASK must be an unsigned decimal mask"))
        .unwrap_or(DEFAULT_MASK));
}
#[inline(always)]
pub fn enabled(experiment: u32) -> bool {
    #[cfg(feature = "repair-experiments")]
    let mask = MASK.with(Cell::get);
    #[cfg(not(feature = "repair-experiments"))]
    let mask = DEFAULT_MASK;
    mask & (1 << (experiment - 1)) != 0
}

#[cfg(feature = "repair-experiments")]
pub fn set_mask(mask: u32) {
    MASK.with(|m| m.set(mask));
}

pub(crate) struct Scope(bool);
impl Scope {
    // An external stop callback may itself invoke the solver or run local moves.
    pub(crate) fn pause() -> Self {
        Self(ACTIVE.with(|a| a.replace(false)))
    }
    pub(crate) fn enter() -> Self {
        Self(ACTIVE.with(|a| a.replace(true)))
    }
}
impl Drop for Scope {
    fn drop(&mut self) {
        ACTIVE.with(|a| a.set(self.0));
    }
}

#[inline(always)]
pub fn in_repair() -> bool {
    ACTIVE.with(Cell::get)
}
