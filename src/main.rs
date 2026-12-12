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
    if !args.is_empty() && args[0] == "generate-detailed" {
        return match run_generate_detailed(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("generate-detailed failed: {e}");
                ExitCode::from(1)
            }
        };
    }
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

struct GenArgs {
    city_name: Option<String>,
    lat_override: Option<f64>,
    lon_override: Option<f64>,
    tz_name_override: Option<String>,
    tz_offset_override: Option<f64>,
    system_name: String,
    ayanamsha: Ayanamsha,
    start_year: i64,
    end_year: i64,
    output_dir: String,
    no_fests: bool,
    overwrite: bool,
    kernel_path: Option<String>,
    rules_dirs: Vec<String>,
    tropical_month_start: String,
    aparaahna_as_second_half: bool,
    prefer_eight: bool,
    julian_as_gregorian: bool,
}

fn parse_gen_args(args: &[String]) -> Result<GenArgs, String> {
    let mut a = GenArgs {
        city_name: None,
        lat_override: None,
        lon_override: None,
        tz_name_override: None,
        tz_offset_override: None,
        system_name: "amaanta".to_string(),
        ayanamsha: Ayanamsha::ChitraAt180,
        start_year: 0,
        end_year: 0,
        output_dir: String::new(),
        no_fests: false,
        overwrite: false,
        kernel_path: None,
        rules_dirs: Vec::new(),
        tropical_month_start: "mAdhava_at_equinox".to_string(),
        aparaahna_as_second_half: false,
        prefer_eight: false,
        julian_as_gregorian: false,
    };
    let (mut start_year, mut end_year): (Option<i64>, Option<i64>) = (None, None);
    let mut output_dir: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let val = |i: usize| -> Result<String, String> {
            args.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag {
            "--city" => { a.city_name = Some(val(i)?); i += 2; }
            "--lat" => { a.lat_override = Some(val(i)?.parse().map_err(|_| "bad --lat")?); i += 2; }
            "--lon" => { a.lon_override = Some(val(i)?.parse().map_err(|_| "bad --lon")?); i += 2; }
            "--tz-name" => { a.tz_name_override = Some(val(i)?); i += 2; }
            "--tz-offset" => { a.tz_offset_override = Some(val(i)?.parse().map_err(|_| "bad --tz-offset")?); i += 2; }
            "--system" => { a.system_name = val(i)?; i += 2; }
            "--ayanamsha" => {
                a.ayanamsha = match val(i)?.as_str() {
                    "lahiri" | "rashtriya" => Ayanamsha::RashtriyaPanchangaTracking,
                    "chitra" => Ayanamsha::ChitraAt180,
                    other => return Err(format!("unknown ayanamsha {other:?}")),
                };
                i += 2;
            }
            "--start" => { start_year = Some(val(i)?.parse().map_err(|_| "bad --start")?); i += 2; }
            "--end" => { end_year = Some(val(i)?.parse().map_err(|_| "bad --end")?); i += 2; }
            "--output-dir" => { output_dir = Some(val(i)?); i += 2; }
            "--rules-dir" => { a.rules_dirs.push(val(i)?); i += 2; }
            "--kernel" => { a.kernel_path = Some(val(i)?); i += 2; }
            "--tropical-month-start" => { a.tropical_month_start = val(i)?; i += 2; }
            "--julian-handling" => { a.julian_as_gregorian = val(i)? == "as_gregorian"; i += 2; }
            "--no-fests" => { a.no_fests = true; i += 1; }
            "--overwrite" => { a.overwrite = true; i += 1; }
            "--aparaahna-as-second-half" => { a.aparaahna_as_second_half = true; i += 1; }
            "--prefer-eight-fold-day-division" => { a.prefer_eight = true; i += 1; }
            other => return Err(format!("unknown flag {other}")),
        }
    }
    a.output_dir = output_dir.ok_or("missing --output-dir")?;
    a.start_year = start_year.ok_or("missing --start")?;
    a.end_year = end_year.ok_or("missing --end")?;
    Ok(a)
}

struct GenSetup {
    city: CityInfo,
    fixed_tz: Option<f64>,
    eph: Ephemeris,
    rules: Vec<jyotishar::festival::Rule>,
    rules_by_id_ref: std::collections::HashMap<String, jyotishar::festival::Rule>,
    rule_names: std::collections::HashSet<String>,
    opts: jyotishar::festival::RuleLookupOptions,
    lunar: LunarAssigner,
    system_str: String,
    include_festivals: bool,
}

fn setup_gen(a: &GenArgs) -> Result<GenSetup, String> {
    use std::collections::{HashMap, HashSet};
    let (lunar, system_str, preset_no_fests) = system_preset(&a.system_name, a.ayanamsha)?;
    let include_festivals = !a.no_fests && !preset_no_fests;
    let city: CityInfo = if let Some(name) = &a.city_name {
        let cities = load_cities();
        let mut found = cities
            .into_iter()
            .find(|c| &c.name == name)
            .ok_or_else(|| format!("city {name:?} not found in places DB"))?;
        if let Some(v) = a.lat_override { found.lat = v; }
        if let Some(v) = a.lon_override { found.lon = v; }
        if let Some(v) = &a.tz_name_override { found.tz_name = v.clone(); }
        found
    } else {
        CityInfo {
            name: "custom".to_string(),
            lat: a.lat_override.ok_or("missing --city or --lat")?,
            lon: a.lon_override.ok_or("missing --lon")?,
            tz_name: a.tz_name_override.clone().unwrap_or_default(),
        }
    };
    let kernel = match &a.kernel_path {
        Some(p) => PackedKernel::open(std::path::Path::new(p))?,
        None => match jyotishar::kernel::default_kernel_path() {
            Some(p) => PackedKernel::open(&p)?,
            None => return Err("no kernel found: pass --kernel or set JYOTISHAR_KERNEL".to_string()),
        },
    };
    let eph = Ephemeris::new(kernel);
    let (rules, rules_by_id) = if include_festivals {
        if a.rules_dirs.is_empty() {
            return Err("--with-festivals requires at least one --rules-dir".to_string());
        }
        // FestivalOptions repo exclusion by tropical_month_start:
        // default ("mAdhava_at_equinox") drops viSuvAdi repos, else
        // drops ayanAdi repos (duplicate rule ids across the pair) --
        // filtered at load time, before id dedup.
        let excluded = if a.tropical_month_start == "mAdhava_at_equinox" {
            "tropical-viSuvAdi/"
        } else {
            "tropical-ayanAdi/"
        };
        let owned = jyotishar::festival::load_rules_filtered(
            &a.rules_dirs,
            !a.julian_as_gregorian,
            Some(excluded),
        )?;
        let mut by_id: HashMap<String, jyotishar::festival::Rule> = HashMap::new();
        for r in &owned {
            by_id.insert(r.id.clone(), r.clone());
        }
        (owned, by_id)
    } else {
        (Vec::new(), HashMap::new())
    };
    let rule_names: HashSet<String> = rules.iter().map(|r| r.id.clone()).collect();
    let opts = jyotishar::festival::RuleLookupOptions {
        aparaahna_as_second_half: a.aparaahna_as_second_half,
        prefer_eight_fold: a.prefer_eight,
    };
    Ok(GenSetup {
        city,
        fixed_tz: a.tz_offset_override,
        eph,
        rules,
        rules_by_id_ref: rules_by_id,
        rule_names,
        opts,
        lunar,
        system_str,
        include_festivals,
    })
}

struct YearCompute {
    dailies: Vec<DailyPanchaanga>,
    dates: Vec<(i64, i64, i64)>,
    collection: jyotishar::festival::FestivalCollection,
    core_start: usize,
    core_end: usize,
}

fn compute_year(setup: &GenSetup, a: &GenArgs, year: i64) -> Result<YearCompute, String> {
    let city = &setup.city;
    let compute_start = jyotishar::festival::date_add_days((year, 1, 1), -2);
    let compute_end = jyotishar::festival::date_add_days((year, 12, 31), 32);
    let n = (jyotishar::festival::date_diff_days(compute_end, compute_start) + 1) as usize;
    let mut dailies: Vec<DailyPanchaanga> = Vec::with_capacity(n);
    let mut dates: Vec<(i64, i64, i64)> = Vec::with_capacity(n);
    for k in 0..n as i64 {
        let date = jyotishar::festival::date_add_days(compute_start, k);
        let tz_off = match setup.fixed_tz {
            Some(v) => v,
            None => tz_offset_at(&city.tz_name, date)?,
        };
        let prev = dailies.last();
        let day = DailyPanchaanga::new(
            &setup.eph, city.lat, city.lon, tz_off, date, a.ayanamsha, setup.lunar, prev,
        )?;
        dates.push(date);
        dailies.push(day);
    }
    let core_start = 2usize;
    let core_end = core_start + (if is_leap_year(year) { 366 } else { 365 });
    let pancha_jd_start = jyotishar::time::gregorian_to_jd(year, 1, 1, 0.0);
    let pancha_jd_end = jyotishar::time::gregorian_to_jd(year, 12, 31, 0.0);
    let mut collection = jyotishar::festival::FestivalCollection::new();
    if setup.include_festivals {
        let rules_by_id_ref: std::collections::HashMap<String, &jyotishar::festival::Rule> =
            setup.rules.iter().map(|r| (r.id.clone(), r)).collect();
        jyotishar::festival::assign_rule_lookup(
            &setup.eph, &dailies, &dates, core_start, core_end, &mut collection,
            &setup.rules, a.ayanamsha, pancha_jd_start, pancha_jd_end, &setup.opts,
        )?;
        jyotishar::festival::assign_ecliptic(
            &setup.eph, &dailies, &dates, core_start, core_end, &mut collection,
            &setup.rule_names, a.ayanamsha, pancha_jd_start, pancha_jd_end,
            (city.lon, city.lat, setup.fixed_tz.unwrap_or(0.0)), &a.tropical_month_start,
        )?;
        jyotishar::festival::assign_nirnaya(
            &setup.eph, &dailies, &dates, core_start, core_end, &mut collection,
            &setup.rules, a.ayanamsha, pancha_jd_start, pancha_jd_end,
            (city.lon, city.lat), &setup.opts,
        )?;
        jyotishar::festival::assign_tithi(
            &setup.eph, &dailies, &dates, core_start, core_end, &mut collection,
            &setup.rule_names, a.ayanamsha, pancha_jd_start, pancha_jd_end, &setup.opts,
        )?;
        jyotishar::festival::assign_solar(
            &setup.eph, &dailies, &dates, core_start, core_end, &mut collection,
            &setup.rule_names, a.ayanamsha, pancha_jd_start, pancha_jd_end,
        )?;
        jyotishar::festival::assign_vaara(
            &setup.eph, &dailies[core_start..], &dates[core_start..], &mut collection,
            &setup.rule_names, a.ayanamsha,
        )?;
        jyotishar::festival::assign_relative_festivals(
            &setup.eph, &dailies, &dates, core_start, core_end, &mut collection,
            &setup.rules, &setup.rule_names, a.ayanamsha, &setup.opts,
        )?;
        jyotishar::festival::assign_festival_numbers(
            &dailies, &dates, core_end, &mut collection, &rules_by_id_ref, year,
        );
        jyotishar::festival::assign_relative_anadhyayana_days(
            &dailies, &dates, core_end, &mut collection,
        );
        jyotishar::festival::cleanup_anadhyayana_festivals(
            &dailies, &dates, &mut collection, &setup.rule_names,
        );
        jyotishar::festival::cleanup_festivals(
            &dailies, &dates, core_start, core_end, &mut collection,
        );
        jyotishar::festival::assign_ecliptic_post_clear(
            &setup.eph, &dailies, &dates, &mut collection, a.ayanamsha,
            pancha_jd_start, pancha_jd_end,
            (city.lon, city.lat, setup.fixed_tz.unwrap_or(0.0)),
        )?;
    }
    Ok(YearCompute {
        dailies,
        dates,
        collection,
        core_start,
        core_end,
    })
}

fn write_tsv_for_year(
    setup: &GenSetup,
    a: &GenArgs,
    year: i64,
    yc: &YearCompute,
    out_path: &std::path::Path,
) -> Result<(), String> {
    let rules_by_id_ref: std::collections::HashMap<String, &jyotishar::festival::Rule> =
        setup.rules.iter().map(|r| (r.id.clone(), r)).collect();
    let ctx = jyotishar::table::TableContext {
        annual_start_year: year,
        city_name: setup.city.name.clone(),
        include_festivals: setup.include_festivals,
    };
    let mut rows: Vec<Vec<(&str, String)>> = Vec::new();
    for idx in yc.core_start..yc.core_end {
        let row = jyotishar::table::day_row(
            yc.dates[idx],
            &yc.dailies[idx],
            &ctx,
            if setup.include_festivals {
                Some(&yc.collection)
            } else {
                None
            },
            &rules_by_id_ref,
        );
        rows.push(row);
    }
    let tsv = jyotishar::table::rows_to_tsv(&rows);
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(out_path, tsv).map_err(|e| e.to_string())?;
    let _ = a;
    Ok(())
}

fn run_generate_summary(args: &[String]) -> Result<(), String> {
    let a = parse_gen_args(args)?;
    let setup = setup_gen(&a)?;
    for year in a.start_year..=a.end_year {
        let out_path = canonical_tsv_path(
            std::path::Path::new(&a.output_dir),
            &setup.city.name,
            &setup.system_str,
            year,
        );
        if out_path.exists() && !a.overwrite {
            println!("[{}/{}] year {} exists, skipping", setup.city.name, a.system_name, year);
            continue;
        }
        let yc = compute_year(&setup, &a, year)?;
        write_tsv_for_year(&setup, &a, year, &yc, &out_path)?;
        println!("[{}/{}] year {} -> {}", setup.city.name, a.system_name, year, out_path.display());
    }
    Ok(())
}

fn run_generate_detailed(args: &[String]) -> Result<(), String> {
    use std::io::Write as _;
    let a = parse_gen_args(args)?;
    let setup = setup_gen(&a)?;
    if !setup.include_festivals {
        return Err("generate-detailed requires festivals (drop --no-fests / use amaanta|kaundinyayana)".to_string());
    }
    let rules_by_id_ref: std::collections::HashMap<String, &jyotishar::festival::Rule> =
        setup.rules.iter().map(|r| (r.id.clone(), r)).collect();
    let tz_name = if setup.city.tz_name.is_empty() {
        "Etc/UTC".to_string()
    } else {
        setup.city.tz_name.clone()
    };
    let tz = jyotishar::day_details::TzCtx::new(&tz_name, setup.fixed_tz);
    let desc_ctx = jyotishar::desc::DescCtx {
        rules_by_id: &rules_by_id_ref,
        tz: &tz,
    };
    for year in a.start_year..=a.end_year {
        let base_path = canonical_tsv_path(
            std::path::Path::new(&a.output_dir),
            &setup.city.name,
            &setup.system_str,
            year,
        );
        let stem = base_path
            .to_str()
            .and_then(|x| x.strip_suffix(".tsv"))
            .unwrap_or_default()
            .to_string();
        let ics_path = std::path::PathBuf::from(format!("{stem}.ics"));
        if ics_path.exists() && !a.overwrite {
            println!("[{}/{}] year {} exists, skipping", setup.city.name, a.system_name, year);
            continue;
        }
        let yc = compute_year(&setup, &a, year)?;
        // ICS
        let (dtstamp, sequence) = jyotishar::ics::now_dtstamp_and_sequence(&tz);
        let meta = jyotishar::ics::IcsMeta {
            tz_name: tz_name.clone(),
            dtstamp,
            sequence,
        };
        let ics_text = jyotishar::ics::compute_calendar(
            &yc.dailies,
            &yc.dates,
            yc.core_start,
            yc.core_end,
            &yc.collection,
            &setup.eph,
            &desc_ctx,
            &meta,
        );
        if let Some(parent) = ics_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&ics_path, &ics_text).map_err(|e| e.to_string())?;
        // Details TOML (gzipped)
        let toml_text = jyotishar::day_details::details_toml_text(
            &yc.dailies,
            &yc.dates,
            yc.core_start,
            yc.core_end,
            &yc.collection,
            &setup.eph,
            &desc_ctx,
        )?;
        let gz_path = std::path::PathBuf::from(format!("{stem}.details.toml.gz"));
        let gz_file = std::fs::File::create(&gz_path).map_err(|e| e.to_string())?;
        let mut encoder = flate2::write::GzEncoder::new(
            gz_file,
            flate2::Compression::default(),
        );
        encoder
            .write_all(toml_text.as_bytes())
            .map_err(|e| e.to_string())?;
        encoder.finish().map_err(|e| e.to_string())?;
        // Summary TSV (same as generate-summary; dump_detailed parity)
        let tsv_path = std::path::PathBuf::from(format!("{stem}.tsv"));
        write_tsv_for_year(&setup, &a, year, &yc, &tsv_path)?;
        println!(
            "[{}/{}] year {} -> {} (+details, +tsv)",
            setup.city.name,
            a.system_name,
            year,
            ics_path.display()
        );
    }
    Ok(())
}

fn with_suffix(path: &std::path::Path, suffix: &str) -> std::path::PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(suffix);
    std::path::PathBuf::from(s)
}

fn is_leap_year(y: i64) -> bool {
    y.rem_euclid(4) == 0 && (y.rem_euclid(100) != 0 || y.rem_euclid(400) == 0)
}
