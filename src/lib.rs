//! Native CVRP search engine and its independent solution checker.
pub mod checker;
pub mod darp;
pub mod dispatch;
pub mod engine;
pub mod improvement;
pub mod instance;
pub mod moves;
pub mod parallel;
pub mod rich;
pub mod selectors;
pub mod solution;
pub mod vrpddp;

pub use parallel::solve_dispatch_parallel;

#[doc(hidden)]
pub mod repair_flags;
#[cfg(feature = "repair-profile")]
pub mod repair_profile;
mod repair_profile_macros;
