//! jyotishar: pañcāṅga computations in Rust.
//!
//! Port of jyotisham/jyotisha (Python).  Currently: ephemeris (packed
//! grahachAra kernels), ayanāṁśa, anga spans (tithi/nakṣatra/yoga/karaṇa/
//! rāśi), rise/set, and the sunrise-day core of the daily pañcāṅga.
//! See README.md for the roadmap (festivals, writers, WASM/mobile).

pub mod daily;
pub mod ephemeris;
pub mod kernel;
pub mod time;
pub mod zodiac;

pub use ephemeris::{Body, Ephemeris};
pub use kernel::PackedKernel;
pub use zodiac::{Ayanamsha, AngaSpan, AngaSpanFinder, AngaType};
