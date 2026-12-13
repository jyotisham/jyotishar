#![recursion_limit = "256"]

//! jyotishar: pañcāṅga computations in Rust.
//!
//! Port of jyotisham/jyotisha (Python).  Currently: ephemeris (packed
//! grahachAra kernels), ayanāṁśa, anga spans (tithi/nakṣatra/yoga/karaṇa/
//! rāśi), rise/set, the daily pañcāṅga core (lunar month, lagna/hora,
//! day-length periods), the Vaara festival assigner, and a JSON-lines
//! `serve` protocol Python delegates to.  See README.md for the roadmap
//! (remaining festival assigners, writers, WASM/mobile).

pub mod daily;
pub mod day_details;
pub mod desc;
pub mod festival;
pub mod generation;
pub mod ics;
pub mod names_dev;
pub mod serve;
pub mod table;
pub mod translit;
pub mod tz;
pub mod zodiac;

/// Ephemeris (packed grahachAra kernels), astronomical time reckoning
/// live in the standalone `grahachara` crate
/// (github.com/jyotisham/grahachAra); re-exported here so existing
/// `crate::{ephemeris,kernel,time}` paths keep working.
pub use grahachara::ephemeris;
pub use grahachara::kernel;
pub use grahachara::time;

pub use ephemeris::{Body, Ephemeris};
pub use kernel::PackedKernel;
pub use zodiac::{Ayanamsha, AngaSpan, AngaSpanFinder, AngaType};
