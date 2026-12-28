//! jyotishar CLI: print one day's core pañcāṅga, serve JSON-lines, or
//! generate calendar summary TSVs.
//!
//! Usage:
//!   jyotishar daily YYYY-MM-DD --lat 13.09 --lon 80.27 [--tz-offset 5.5]
//!       [--kernel PATH] [--ayanamsha chitra|lahiri|none]
//!   jyotishar serve [--kernel PATH]   (JSON-lines protocol, see serve.rs)
//!   jyotishar generate-summary --city Ujjain --system amaanta
//!       --start 200 --end 1299 --output-dir DIR [--no-fests]
//!       [--rules-dir DIR ...] [--kernel PATH] [--overwrite]
//!   jyotishar generate-detailed --city Chennai --system amaanta
//!       --start 2019 --end 2019 --output-dir DIR
//!       [--rules-dir DIR ...] [--kernel PATH] [--overwrite]
//!       (writes .ics + .details.toml.gz + .tsv per year)
//!   jyotishar validate-rules --rules-dir DIR
//!       [--xatra-later-min N] [--require-xatra-later]

use std::process::ExitCode;

use jyotishar::daily::{DailyPanchaanga, LunarAssigner};
use jyotishar::ephemeris::Ephemeris;
use jyotishar::kernel::PackedKernel;
use jyotishar::time::jd_to_gregorian;
use jyotishar::zodiac::Ayanamsha;

use jyotishar::generation;

fn fmt_local(jd_utc: f64, offset_hours: f64) -> String {
    let (_, _, _, hour) = jd_to_gregorian(jd_utc + offset_hours / 24.0);
    let total_min = (hour * 60.0).floor() as i64;
    format!("{:02}:{:02}", total_min / 60, total_min % 60)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() && args[0] == "validate-rules" {
        return match jyotishar::festival::run_validate_rules(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("validate-rules failed: {e}");
                ExitCode::from(1)
            }
        };
    }
    if !args.is_empty() && args[0] == "generate-detailed" {
        return match generation::run_generate_detailed(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("generate-detailed failed: {e}");
                ExitCode::from(1)
            }
        };
    }
    if !args.is_empty() && args[0] == "generate-summary" {
        return match generation::run_generate_summary(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("generate-summary failed: {e}");
                ExitCode::from(1)
            }
        };
    }
    if !args.is_empty() && args[0] == "serve" {
        let mut kernel_path: Option<String> = None;
        let mut i = 1;
        while i < args.len() {
            if args[i] == "--kernel" {
                kernel_path = args.get(i + 1).cloned();
                i += 2;
            } else {
                eprintln!("unknown flag {}", args[i]);
                return ExitCode::from(2);
            }
        }
        return match jyotishar::serve::run_serve(kernel_path.as_deref().map(std::path::Path::new)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("serve failed: {e}");
                ExitCode::from(1)
            }
        };
    }
    if args.is_empty() || args[0] != "daily" || args.len() < 2 {
        eprintln!("usage: jyotishar daily YYYY-MM-DD --lat <deg> --lon <deg> [--tz-offset <hours>] [--kernel <path>] [--ayanamsha chitra|lahiri|none]");
        return ExitCode::from(2);
    }
    let (mut lat, mut lon, mut tz, mut kernel_path, mut ayanamsha) =
        (13.09f64, 80.27f64, 5.5f64, None::<String>, Ayanamsha::ChitraAt180);
    let mut i = 2;
    while i < args.len() {
        let f = |i: usize| -> String { args.get(i + 1).cloned().unwrap_or_default() };
        match args[i].as_str() {
            "--lat" => lat = f(i).parse().unwrap_or(lat),
            "--lon" => lon = f(i).parse().unwrap_or(lon),
            "--tz-offset" => tz = f(i).parse().unwrap_or(tz),
            "--kernel" => kernel_path = Some(f(i)),
            "--ayanamsha" => {
                ayanamsha = match f(i).as_str() {
                    "lahiri" => Ayanamsha::RashtriyaPanchangaTracking,
                    "none" => Ayanamsha::VernalEquinoxAt0,
                    _ => Ayanamsha::ChitraAt180,
                }
            }
            other => {
                eprintln!("unknown flag {other}");
                return ExitCode::from(2);
            }
        }
        i += 2;
    }
    let date_parts: Vec<i64> = args[1]
        .split('-')
        .map(|s| s.parse::<i64>().unwrap_or(0))
        .collect();
    if date_parts.len() != 3 {
        eprintln!("date must be YYYY-MM-DD");
        return ExitCode::from(2);
    }
    let kernel = match kernel_path {
        Some(p) => PackedKernel::open(std::path::Path::new(&p)),
        None => match jyotishar::kernel::default_kernel_path() {
            Some(p) => PackedKernel::open(&p),
            None => Err("no kernel found: pass --kernel or set JYOTISHAR_KERNEL".to_string()),
        },
    };
    let kernel = match kernel {
        Ok(k) => k,
        Err(e) => {
            eprintln!("kernel: {e}");
            return ExitCode::from(1);
        }
    };
    let eph = Ephemeris::new(kernel);
    let day = match DailyPanchaanga::new(
        &eph,
        lat,
        lon,
        tz,
        (date_parts[0], date_parts[1], date_parts[2]),
        ayanamsha,
        LunarAssigner::AmaantaNewMoon,
        None,
    ) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("computation failed: {e}");
            return ExitCode::from(1);
        }
    };
    println!("date {} lat {} lon {} tz-offset {}", args[1], lat, lon, tz);
    println!("sunrise {}  sunset {}  next sunrise {}", fmt_local(day.jd_sunrise, tz), fmt_local(day.jd_sunset, tz), fmt_local(day.jd_next_sunrise, tz));
    println!(
        "tithi@sunrise {}  nakshatra@sunrise {}  yoga@sunrise {}  karana@sunrise {}",
        day.sunrise_day_angas.tithis.first().map(|s| s.index).unwrap_or(0),
        day.sunrise_day_angas.nakshatras.first().map(|s| s.index).unwrap_or(0),
        day.sunrise_day_angas.yogas.first().map(|s| s.index).unwrap_or(0),
        day.sunrise_day_angas.karanas.first().map(|s| s.index).unwrap_or(0),
    );
    for s in &day.sunrise_day_angas.tithis {
        println!(
            "  tithi {}: {} -> {}",
            s.index,
            s.jd_start.map(|j| fmt_local(j, tz)).unwrap_or_else(|| "-".into()),
            s.jd_end.map(|j| fmt_local(j, tz)).unwrap_or_else(|| "-".into())
        );
    }
    println!(
        "solar date at sunset: month {} day {}",
        day.solar_month_at_sunset, day.solar_day_at_sunset
    );
    ExitCode::SUCCESS
}

