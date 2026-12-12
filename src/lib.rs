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
pub mod ephemeris;
pub mod festival;
pub mod kernel;
pub mod names_dev;
pub mod serve;
pub mod table;
pub mod time;
pub mod translit;
pub mod zodiac;

pub use ephemeris::{Body, Ephemeris};
pub use kernel::PackedKernel;
pub use zodiac::{Ayanamsha, AngaSpan, AngaSpanFinder, AngaType};
