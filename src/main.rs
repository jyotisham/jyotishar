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

use std::process::ExitCode;

use jyotishar::daily::{DailyPanchaanga, LunarAssigner};
use jyotishar::ephemeris::Ephemeris;
use jyotishar::kernel::PackedKernel;
use jyotishar::time::jd_to_gregorian;
use jyotishar::zodiac::Ayanamsha;

fn fmt_local(jd_utc: f64, offset_hours: f64) -> String {
    let (_, _, _, hour) = jd_to_gregorian(jd_utc + offset_hours / 24.0);
    let total_min = (hour * 60.0).floor() as i64;
    format!("{:02}:{:02}", total_min / 60, total_min % 60)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() && args[0] == "generate-summary" {
        return match run_generate_summary(&args[1..]) {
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

// ---------------------------------------------------------------------------
// generate-summary: Rust port of writer/generation_project/summary.py
// (per-year summary TSVs at the canonical output path).
// ---------------------------------------------------------------------------

struct CityInfo {
    name: String,
    lat: f64,
    lon: f64,
    tz_name: String,
}

fn parse_coord(s: &str) -> Option<f64> {
    let s = s.trim();
    if !s.contains(':') {
        return s.parse().ok();
    }
    let mut parts = s.split(':');
    let deg: f64 = parts.next()?.parse().ok()?;
    let sign = if deg < 0.0 { -1.0 } else { 1.0 };
    let min: f64 = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
    let sec: f64 = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
    Some(sign * (deg.abs() + min / 60.0 + sec / 3600.0))
}

fn load_cities() -> Vec<CityInfo> {
    let text = include_str!("../data/places_lat_lon_tz_db.tsv");
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 5 {
            continue;
        }
        let (Some(lat), Some(lon)) = (parse_coord(cols[2]), parse_coord(cols[3])) else {
            continue;
        };
        out.push(CityInfo {
            name: cols[0].to_string(),
            lat,
            lon,
            tz_name: cols[4].trim().to_string(),
        });
    }
    out
}

fn tz_offset_at(tz_name: &str, date: (i64, i64, i64)) -> Result<f64, String> {
    use chrono::TimeZone;
    let tz: chrono_tz::Tz = tz_name
        .parse()
        .map_err(|_| format!("unknown timezone {tz_name:?}"))?;
    let naive = chrono::NaiveDate::from_ymd_opt(date.0 as i32, date.1 as u32, date.2 as u32)
        .ok_or("invalid date")?
        .and_hms_opt(12, 0, 0)
        .unwrap();
    let local = tz
        .from_local_datetime(&naive)
        .single()
        .or_else(|| tz.from_local_datetime(&naive).earliest())
        .ok_or("local time does not exist")?;
    Ok((naive - local.naive_utc()).num_seconds() as f64 / 3600.0)
}

fn system_preset(name: &str, ayanamsha: Ayanamsha) -> Result<(LunarAssigner, String, bool), String> {
    // (assigner, canonical system string, preset forces no_fests)
    let suffix = match ayanamsha {
        Ayanamsha::ChitraAt180 => "CHITRA_AT_180",
        Ayanamsha::RashtriyaPanchangaTracking => "RASHTRIYA_PANCHANGA_NAKSHATRA_TRACKING",
        _ => "CHITRA_AT_180",
    };
    Ok(match name {
        "amaanta" => (
            LunarAssigner::AmaantaNewMoon,
            format!("MULTI_NEW_MOON_SIDEREAL_MONTH_ADHIKA_AMAANTA__{suffix}"),
            false,
        ),
        "purnimanta" => (
            LunarAssigner::PurnimantaNewMoon,
            format!("MULTI_NEW_MOON_SIDEREAL_MONTH_ADHIKA_PURNIMANTA__{suffix}"),
            true,
        ),
        "full_moon" => (
            LunarAssigner::FullMoonSidereal,
            format!("MULTI_FULL_MOON_SIDEREAL_MONTH_ADHIKA__{suffix}"),
            true,
        ),
        "kaundinyayana" => (
            LunarAssigner::SolsticePostDark10,
            format!("SOLSTICE_POST_DARK_10_ADHIKA__{suffix}"),
            false,
        ),
        other => return Err(format!("unknown system {other:?}")),
    })
}

fn canonical_tsv_path(output_dir: &std::path::Path, city: &str, system: &str, year: i64) -> std::path::PathBuf {
    output_dir
        .join(city)
        .join(system)
        .join("gregorian")
        .join(format!("{:02}00s", year.div_euclid(100)))
        .join(format!("{:03}0s", year.div_euclid(10)))
        .join(format!("{year:04}.tsv"))
}

fn run_generate_summary(args: &[String]) -> Result<(), String> {
    use std::collections::{HashMap, HashSet};
    let mut city_name: Option<String> = None;
    let mut lat_override: Option<f64> = None;
    let mut lon_override: Option<f64> = None;
    let mut tz_name_override: Option<String> = None;
    let mut tz_offset_override: Option<f64> = None;
    let mut system_name = "amaanta".to_string();
    let mut ayanamsha = Ayanamsha::ChitraAt180;
    let (mut start_year, mut end_year): (Option<i64>, Option<i64>) = (None, None);
    let mut output_dir: Option<String> = None;
    let mut no_fests = false;
    let mut overwrite = false;
    let mut kernel_path: Option<String> = None;
    let mut rules_dirs: Vec<String> = Vec::new();
    let mut tropical_month_start = "mAdhava_at_equinox".to_string();
    let mut aparaahna_as_second_half = false;
    let mut prefer_eight = false;
    let mut julian_as_gregorian = false;
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let val = |i: usize| -> Result<String, String> {
            args.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag {
            "--city" => { city_name = Some(val(i)?); i += 2; }
            "--lat" => { lat_override = Some(val(i)?.parse().map_err(|_| "bad --lat")?); i += 2; }
            "--lon" => { lon_override = Some(val(i)?.parse().map_err(|_| "bad --lon")?); i += 2; }
            "--tz-name" => { tz_name_override = Some(val(i)?); i += 2; }
            "--tz-offset" => { tz_offset_override = Some(val(i)?.parse().map_err(|_| "bad --tz-offset")?); i += 2; }
            "--system" => { system_name = val(i)?; i += 2; }
            "--ayanamsha" => {
                ayanamsha = match val(i)?.as_str() {
                    "lahiri" | "rashtriya" => Ayanamsha::RashtriyaPanchangaTracking,
                    "chitra" => Ayanamsha::ChitraAt180,
                    other => return Err(format!("unknown ayanamsha {other:?}")),
                };
                i += 2;
            }
            "--start" => { start_year = Some(val(i)?.parse().map_err(|_| "bad --start")?); i += 2; }
            "--end" => { end_year = Some(val(i)?.parse().map_err(|_| "bad --end")?); i += 2; }
            "--output-dir" => { output_dir = Some(val(i)?); i += 2; }
            "--rules-dir" => { rules_dirs.push(val(i)?); i += 2; }
            "--kernel" => { kernel_path = Some(val(i)?); i += 2; }
            "--tropical-month-start" => { tropical_month_start = val(i)?; i += 2; }
            "--julian-handling" => { julian_as_gregorian = val(i)? == "as_gregorian"; i += 2; }
            "--no-fests" => { no_fests = true; i += 1; }
            "--overwrite" => { overwrite = true; i += 1; }
            "--aparaahna-as-second-half" => { aparaahna_as_second_half = true; i += 1; }
            "--prefer-eight-fold-day-division" => { prefer_eight = true; i += 1; }
            other => return Err(format!("unknown flag {other}")),
        }
    }
    let output_dir = output_dir.ok_or("missing --output-dir")?;
    let (start_year, end_year) = (
        start_year.ok_or("missing --start")?,
        end_year.ok_or("missing --end")?,
    );
    let (lunar, system_str, preset_no_fests) = system_preset(&system_name, ayanamsha)?;
    let include_festivals = !no_fests && !preset_no_fests;

    let city: CityInfo = if let Some(name) = &city_name {
        let cities = load_cities();
        let mut found = cities
            .into_iter()
            .find(|c| &c.name == name)
            .ok_or_else(|| format!("city {name:?} not found in places DB"))?;
        if let Some(v) = lat_override { found.lat = v; }
        if let Some(v) = lon_override { found.lon = v; }
        if let Some(v) = tz_name_override { found.tz_name = v; }
        found
    } else {
        CityInfo {
            name: "custom".to_string(),
            lat: lat_override.ok_or("missing --city or --lat")?,
            lon: lon_override.ok_or("missing --lon")?,
            tz_name: tz_name_override.unwrap_or_default(),
        }
    };
    let fixed_tz = tz_offset_override;

    let kernel = match &kernel_path {
        Some(p) => PackedKernel::open(std::path::Path::new(p))?,
        None => match jyotishar::kernel::default_kernel_path() {
            Some(p) => PackedKernel::open(&p)?,
            None => return Err("no kernel found: pass --kernel or set JYOTISHAR_KERNEL".to_string()),
        },
    };
    let eph = Ephemeris::new(kernel);

    // Rules (only needed with festivals).
    let (rules, rules_by_id) = if include_festivals {
        if rules_dirs.is_empty() {
            return Err("--with-festivals requires at least one --rules-dir".to_string());
        }
        let owned = jyotishar::festival::load_rules(&rules_dirs, !julian_as_gregorian)?;
        let mut by_id: HashMap<String, jyotishar::festival::Rule> = HashMap::new();
        for r in &owned {
            by_id.insert(r.id.clone(), r.clone());
        }
        (owned, by_id)
    } else {
        (Vec::new(), HashMap::new())
    };
    let rules_by_id_ref: HashMap<String, &jyotishar::festival::Rule> =
        rules.iter().map(|r| (r.id.clone(), r)).collect();
    let rule_names: HashSet<String> = rules.iter().map(|r| r.id.clone()).collect();
    let opts = jyotishar::festival::RuleLookupOptions {
        aparaahna_as_second_half,
        prefer_eight_fold: prefer_eight,
    };
    let _ = &rules_by_id;

    for year in start_year..=end_year {
        let out_path = canonical_tsv_path(std::path::Path::new(&output_dir), &city.name, &system_str, year);
        if out_path.exists() && !overwrite {
            println!("[{}/{}] year {} exists, skipping", city.name, system_name, year);
            continue;
        }
        let compute_start = jyotishar::festival::date_add_days((year, 1, 1), -2);
        let compute_end = jyotishar::festival::date_add_days((year, 12, 31), 32);
        let n = (jyotishar::festival::date_diff_days(compute_end, compute_start) + 1) as usize;
        let mut dailies: Vec<DailyPanchaanga> = Vec::with_capacity(n);
        let mut dates: Vec<(i64, i64, i64)> = Vec::with_capacity(n);
        for k in 0..n as i64 {
            let date = jyotishar::festival::date_add_days(compute_start, k);
            let tz_off = match fixed_tz {
                Some(v) => v,
                None => tz_offset_at(&city.tz_name, date)?,
            };
            let prev = dailies.last();
            let day = DailyPanchaanga::new(
                &eph, city.lat, city.lon, tz_off, date, ayanamsha, lunar, prev,
            )?;
            dates.push(date);
            dailies.push(day);
        }
        let core_start = 2usize;
        let core_end = core_start + (if is_leap_year(year) { 366 } else { 365 });
        let pancha_jd_start = jyotishar::time::gregorian_to_jd(year, 1, 1, 0.0);
        let pancha_jd_end = jyotishar::time::gregorian_to_jd(year, 12, 31, 0.0);
        let mut collection = jyotishar::festival::FestivalCollection::new();
        if include_festivals {
            jyotishar::festival::assign_rule_lookup(
                &eph, &dailies, &dates, core_start, core_end, &mut collection,
                &rules, ayanamsha, pancha_jd_start, pancha_jd_end, &opts,
            )?;
            jyotishar::festival::assign_ecliptic(
                &eph, &dailies, &dates, core_start, core_end, &mut collection,
                &rule_names, ayanamsha, pancha_jd_start, pancha_jd_end,
                (city.lon, city.lat, fixed_tz.unwrap_or(0.0)), &tropical_month_start,
            )?;
            jyotishar::festival::assign_nirnaya(
                &eph, &dailies, &dates, core_start, core_end, &mut collection,
                &rules, ayanamsha, pancha_jd_start, pancha_jd_end,
                (city.lon, city.lat), &opts,
            )?;
            jyotishar::festival::assign_tithi(
                &eph, &dailies, &dates, core_start, core_end, &mut collection,
                &rule_names, ayanamsha, pancha_jd_start, pancha_jd_end, &opts,
            )?;
            jyotishar::festival::assign_solar(
                &eph, &dailies, &dates, core_start, core_end, &mut collection,
                &rule_names, ayanamsha, pancha_jd_start, pancha_jd_end,
            )?;
            jyotishar::festival::assign_vaara(
                &eph, &dailies[core_start..], &dates[core_start..], &mut collection,
                &rule_names, ayanamsha,
            )?;
            jyotishar::festival::assign_relative_festivals(
                &eph, &dailies, &dates, core_start, core_end, &mut collection,
                &rules, &rule_names, ayanamsha, &opts,
            )?;
            jyotishar::festival::assign_festival_numbers(
                &dailies, &dates, core_end, &mut collection, &rules_by_id_ref, year,
            );
            jyotishar::festival::assign_relative_anadhyayana_days(
                &dailies, &dates, core_end, &mut collection,
            );
            jyotishar::festival::cleanup_anadhyayana_festivals(
                &dailies, &dates, &mut collection, &rule_names,
            );
            jyotishar::festival::cleanup_festivals(
                &dailies, &dates, core_start, core_end, &mut collection,
            );
            jyotishar::festival::assign_ecliptic_post_clear(
                &eph, &dailies, &dates, &mut collection, ayanamsha,
                pancha_jd_start, pancha_jd_end,
                (city.lon, city.lat, fixed_tz.unwrap_or(0.0)),
            )?;
        }
        let ctx = jyotishar::table::TableContext {
            annual_start_year: year,
            city_name: city.name.clone(),
            include_festivals,
        };
        let mut rows: Vec<Vec<(&str, String)>> = Vec::new();
        for idx in core_start..core_end {
            let row = jyotishar::table::day_row(
                dates[idx],
                &dailies[idx],
                &ctx,
                if include_festivals { Some(&collection) } else { None },
                &rules_by_id_ref,
            );
            rows.push(row);
        }
        let tsv = jyotishar::table::rows_to_tsv(&rows);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&out_path, tsv).map_err(|e| e.to_string())?;
        println!("[{}/{}] year {} -> {}", city.name, system_name, year, out_path.display());
    }
    Ok(())
}

fn is_leap_year(y: i64) -> bool {
    y.rem_euclid(4) == 0 && (y.rem_euclid(100) != 0 || y.rem_euclid(400) == 0)
}
