//! Daily/range ops for the serve protocol: daily core JSON,
//! daily-chain caching, and festival assigner delegation.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Map, Value};

use crate::daily::{DailyPanchaanga, LunarAssigner};
use crate::ephemeris::{ascendant_longitude, equatorial_ra_dec_from_ecliptic_lon_lat, Body, Ephemeris};
use crate::festival::{self, CivilDate, FestivalCollection, FestivalInstance};
use crate::kernel::PackedKernel;
use crate::zodiac::{AngaSpan, Ayanamsha};

use super::ephemeris_ops::{body_name, opt_jd};
use super::load_rule_names_cached;
use super::load_rules_cached;

pub(crate) fn parse_date(s: &str) -> Result<CivilDate, String> {
    let parts: Vec<i64> = s.split('-').map(|x| x.trim().parse::<i64>()).collect::<Result<_, _>>()
        .map_err(|_| format!("bad date {s:?} (want YYYY-MM-DD)"))?;
    if parts.len() != 3 {
        return Err(format!("bad date {s:?} (want YYYY-MM-DD)"));
    }
    Ok((parts[0], parts[1], parts[2]))
}

pub(crate) fn fmt_date(d: CivilDate) -> String {
    format!("{:04}-{:02}-{:02}", d.0, d.1, d.2)
}

pub(crate) fn parse_ayanamsha(req: &Map<String, Value>) -> Ayanamsha {
    match req.get("ayanamsha").and_then(|v| v.as_str()).unwrap_or("chitra") {
        "lahiri" | "rashtriya" => Ayanamsha::RashtriyaPanchangaTracking,
        "ashvini" => Ayanamsha::AshviniStarting0,
        "none" | "equinox" => Ayanamsha::VernalEquinoxAt0,
        _ => Ayanamsha::ChitraAt180,
    }
}

pub(crate) fn parse_lunar(req: &Map<String, Value>) -> Result<LunarAssigner, String> {
    Ok(match req.get("lunar").and_then(|v| v.as_str()).unwrap_or("amaanta") {
        "amaanta" | "new_moon" => LunarAssigner::AmaantaNewMoon,
        "purnimanta" => LunarAssigner::PurnimantaNewMoon,
        "full_moon" => LunarAssigner::FullMoonSidereal,
        "solstice" | "kaundinyayana" => LunarAssigner::SolsticePostDark10,
        other => return Err(format!("unknown lunar assigner {other:?}")),
    })
}

struct Geo {
    lat: f64,
    lon: f64,
    tz_offset: f64,
}

pub(crate) fn parse_geo(req: &Map<String, Value>) -> Geo {
    Geo {
        lat: req.get("lat").and_then(|v| v.as_f64()).unwrap_or(13.09),
        lon: req.get("lon").and_then(|v| v.as_f64()).unwrap_or(80.27),
        tz_offset: req.get("tz_offset").and_then(|v| v.as_f64()).unwrap_or(0.0),
    }
}

fn span_json(s: &AngaSpan) -> Value {
    json!({"index": s.index, "jd_start": opt_jd(s.jd_start), "jd_end": opt_jd(s.jd_end)})
}

fn spans_json(spans: &[AngaSpan]) -> Value {
    Value::Array(spans.iter().map(span_json).collect())
}

fn iv_json(s: f64, e: f64) -> Value {
    json!([s, e])
}

fn day_json(day: &DailyPanchaanga, date: CivilDate) -> Value {
    let a = &day.sunrise_day_angas;
    let first = |spans: &[AngaSpan]| spans.first().map(|s| s.index).unwrap_or(0);
    let mut graha_rise = Map::new();
    for (b, jd) in &day.graha_rise_jd {
        graha_rise.insert(body_name(*b).to_string(), json!(jd));
    }
    let mut graha_set = Map::new();
    for (b, jd) in &day.graha_set_jd {
        graha_set.insert(body_name(*b).to_string(), json!(jd));
    }
    let mut graha_rashi_at_sunrise = Map::new();
    for (b, spans) in &a.graha_rashis {
        graha_rashi_at_sunrise.insert(body_name(*b).to_string(), json!(first(spans)));
    }
    let p = &day.periods;
    let f = &p.fifteen_fold_division;
    let e8 = &p.eight_fold_division;
    let opt_iv = |iv: &Option<crate::daily::Interval>| -> Value {
        match iv {
            Some(iv) => iv_json(iv.jd_start, iv.jd_end),
            None => Value::Null,
        }
    };
    json!({
        "date": fmt_date(date),
        "julian_day_start": day.julian_day_start,
        "jd_sunrise": day.jd_sunrise,
        "jd_sunset": day.jd_sunset,
        "jd_previous_sunset": day.jd_previous_sunset,
        "jd_next_sunrise": day.jd_next_sunrise,
        "tithi_at_sunrise": first(&a.tithis),
        "nakshatra_at_sunrise": first(&a.nakshatras),
        "yoga_at_sunrise": first(&a.yogas),
        "karana_at_sunrise": first(&a.karanas),
        "rashi_at_sunrise": first(&a.rashis),
        "solar_nakshatra_at_sunrise": first(&a.solar_nakshatras),
        "graha_rashi_at_sunrise": graha_rashi_at_sunrise,
        "tithis": spans_json(&a.tithis),
        "nakshatras": spans_json(&a.nakshatras),
        "yogas": spans_json(&a.yogas),
        "karanas": spans_json(&a.karanas),
        "rashis": spans_json(&a.rashis),
        "solar_nakshatras": spans_json(&a.solar_nakshatras),
        "graha_rise_jd": graha_rise,
        "graha_set_jd": graha_set,
        "lunar_month_index": day.lunar_month_index,
        "lunar_tithi_index": day.lunar_tithi_index,
        "solar_month_at_sunset": day.solar_month_at_sunset,
        "solar_day_at_sunset": day.solar_day_at_sunset,
        "solar_month_transition_jd": opt_jd(day.solar_month_transition_jd),
        "tropical_month_at_sunset": day.tropical_month_at_sunset,
        "tropical_day_at_sunset": day.tropical_day_at_sunset,
        "tropical_month_transition_jd": opt_jd(day.tropical_month_transition_jd),
        "lagna_data": day.lagna_data.iter().map(|(i, e)| json!([i, e])).collect::<Vec<_>>(),
        "hora_data": day.hora_data.iter().map(|(gi, b, e)| json!([gi, body_name(*b), e])).collect::<Vec<_>>(),
        "periods": {
            "dinamaana": iv_json(p.dinamaana.jd_start, p.dinamaana.jd_end),
            "puurvaahna": iv_json(p.puurvaahna.jd_start, p.puurvaahna.jd_end),
            "aparaahna": iv_json(p.aparaahna.jd_start, p.aparaahna.jd_end),
            "raatrimaana": iv_json(p.raatrimaana.jd_start, p.raatrimaana.jd_end),
            "fifteen_fold": {
                "preceding_arunodaya": iv_json(f.preceding_arunodaya.jd_start, f.preceding_arunodaya.jd_end),
                "braahma": iv_json(f.braahma.jd_start, f.braahma.jd_end),
                "praatah": iv_json(f.praatah.jd_start, f.praatah.jd_end),
                "saangava": iv_json(f.saangava.jd_start, f.saangava.jd_end),
                "madhyaahna": iv_json(f.madhyaahna.jd_start, f.madhyaahna.jd_end),
                "aparaahna": iv_json(f.aparaahna.jd_start, f.aparaahna.jd_end),
                "saayaahna": iv_json(f.saayaahna.jd_start, f.saayaahna.jd_end),
                "puurvaahna3": iv_json(f.puurvaahna3.jd_start, f.puurvaahna3.jd_end),
                "madhyaahna3": iv_json(f.madhyaahna3.jd_start, f.madhyaahna3.jd_end),
                "aparaahna3": iv_json(f.aparaahna3.jd_start, f.aparaahna3.jd_end),
                "puurvaraatri3": iv_json(f.puurvaraatri3.jd_start, f.puurvaraatri3.jd_end),
                "praatas_sandhyaa": iv_json(f.praatas_sandhyaa.jd_start, f.praatas_sandhyaa.jd_end),
                "maadhyaahnika_sandhyaa": iv_json(f.maadhyaahnika_sandhyaa.jd_start, f.maadhyaahnika_sandhyaa.jd_end),
                "saayam_sandhyaa": iv_json(f.saayam_sandhyaa.jd_start, f.saayam_sandhyaa.jd_end),
                "pradosha": iv_json(f.pradosha.jd_start, f.pradosha.jd_end),
                "madhyaraatri": iv_json(f.madhyaraatri.jd_start, f.madhyaraatri.jd_end),
                "nishiitha": iv_json(f.nishiitha.jd_start, f.nishiitha.jd_end),
                "shraaddhaarambha_mukhya": iv_json(f.shraaddhaarambha_mukhya.jd_start, f.shraaddhaarambha_mukhya.jd_end),
                "shraaddhaarambha_gauna": iv_json(f.shraaddhaarambha_gauna.jd_start, f.shraaddhaarambha_gauna.jd_end),
                "shraaddha_kaala": iv_json(f.shraaddha_kaala.jd_start, f.shraaddha_kaala.jd_end),
                "durmuhurta1": opt_iv(&f.durmuhurta1),
                "durmuhurta2": opt_iv(&f.durmuhurta2),
                "tb_muhuurtas": f.tb_muhuurtas.iter().map(|t| json!({
                    "id": t.muhurta_id, "jd_start": t.jd_start, "jd_end": t.jd_end,
                    "is_nirviirya": t.is_nirviirya})).collect::<Vec<_>>(),
            },
            "eight_fold": {
                "raahu": iv_json(e8.raahu.jd_start, e8.raahu.jd_end),
                "yama": iv_json(e8.yama.jd_start, e8.yama.jd_end),
                "gulika": iv_json(e8.gulika.jd_start, e8.gulika.jd_end),
                "raatri_gulika": iv_json(e8.raatri_gulika.jd_start, e8.raatri_gulika.jd_end),
                "raatri_yama": iv_json(e8.raatri_yama.jd_start, e8.raatri_yama.jd_end),
                "raatri_yaama": e8.raatri_yaama.iter().map(|iv| iv_json(iv.jd_start, iv.jd_end)).collect::<Vec<_>>(),
                "ahar_yaama": e8.ahar_yaama.iter().map(|iv| iv_json(iv.jd_start, iv.jd_end)).collect::<Vec<_>>(),
                "shayana": iv_json(e8.shayana.jd_start, e8.shayana.jd_end),
                "dinaanta": iv_json(e8.dinaanta.jd_start, e8.dinaanta.jd_end),
                "praatah": iv_json(e8.praatah.jd_start, e8.praatah.jd_end),
                "saangava": iv_json(e8.saangava.jd_start, e8.saangava.jd_end),
                "madhyaahna": iv_json(e8.madhyaahna.jd_start, e8.madhyaahna.jd_end),
                "aparaahna": iv_json(e8.aparaahna.jd_start, e8.aparaahna.jd_end),
                "saayaahna": iv_json(e8.saayaahna.jd_start, e8.saayaahna.jd_end),
            },
        },
    })
}

fn detail_json(d: &festival::GrahaDetailExtra) -> Value {
    json!({
        "body": d.body, "longitude": d.longitude, "latitude": d.latitude,
        "speed": d.speed, "diameter": d.diameter, "diameter_trend": d.diameter_trend,
        "magnitude": d.magnitude, "elongation": d.elongation, "elong_dir": d.elong_dir,
        "nakshatra_index": d.nakshatra_index, "pada": d.pada, "rashi_index": d.rashi_index,
    })
}

fn extra_json(extra: &festival::EclipticExtra) -> Value {
    use festival::EclipticExtra::*;
    match extra {
        SolarEclipse { grasta, suff, is_cudamani, magnitude, retflag, eclipse_type, greatest_jd, jd_contact_start, jd_contact_end, nakshatra_index, rashi_index, niyama_start_jd }
        | LunarEclipse { grasta, suff, is_cudamani, magnitude, retflag, eclipse_type, greatest_jd, jd_contact_start, jd_contact_end, nakshatra_index, rashi_index, niyama_start_jd } => {
            let kind = if matches!(extra, SolarEclipse { .. }) { "solar_eclipse" } else { "lunar_eclipse" };
            json!({
                "kind": kind, "grasta": grasta, "suff": suff, "is_cudamani": is_cudamani,
                "magnitude": magnitude, "retflag": retflag, "eclipse_type": eclipse_type,
                "greatest_jd": greatest_jd, "jd_contact_start": jd_contact_start,
                "jd_contact_end": jd_contact_end, "nakshatra_index": nakshatra_index,
                "rashi_index": rashi_index, "niyama_start_jd": opt_jd(*niyama_start_jd),
            })
        }
        GrahaYuddha { graha1, graha2, winner, loser, separation, disc_separation, details } => json!({
            "kind": "graha_yuddha", "graha1": graha1, "graha2": graha2,
            "winner": winner, "loser": loser, "separation": separation,
            "disc_separation": disc_separation,
            "details": [detail_json(&details[0]), detail_json(&details[1])],
        }),
        Maudhya { kind, graha, direction_sa, days, detail } => json!({
            "kind": "maudhya", "maudhya_kind": kind, "graha": graha,
            "direction_sa": direction_sa, "days": days, "detail": detail_json(detail),
        }),
        Transition { rashi1, rashi2 } => json!({
            "kind": "transition", "rashi1": rashi1, "rashi2": rashi2,
        }),
        Pushkara { rashi_index, role, stage } => json!({
            "kind": "pushkara", "rashi_index": rashi_index, "role": role, "stage": stage,
        }),
    }
}

pub(crate) fn handle_daily(eph: &Ephemeris, req: &Map<String, Value>) -> Result<Value, String> {
    let date = parse_date(req.get("date").and_then(|v| v.as_str()).unwrap_or(""))?;
    let geo = parse_geo(req);
    let day = DailyPanchaanga::new(
        eph,
        geo.lat,
        geo.lon,
        geo.tz_offset,
        date,
        parse_ayanamsha(req),
        parse_lunar(req)?,
        None,
    )?;
    Ok(json!({"ok": true, "day": day_json(&day, date)}))
}

pub(crate) fn handle_range(eph: &Ephemeris, req: &Map<String, Value>) -> Result<Value, String> {
    let start = parse_date(req.get("start").and_then(|v| v.as_str()).unwrap_or(""))?;
    let end = parse_date(req.get("end").and_then(|v| v.as_str()).unwrap_or(""))?;
    let geo = parse_geo(req);
    let ayanamsha = parse_ayanamsha(req);
    let lunar = parse_lunar(req)?;
    let want_festivals = req.get("festivals").and_then(|v| v.as_bool()).unwrap_or(false);
    let want_solar = req.get("festivals_solar").and_then(|v| v.as_bool()).unwrap_or(false);
    let want_rule_lookup = req
        .get("festivals_rule_lookup")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let want_tithi = req
        .get("festivals_tithi")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let want_ecliptic = req
        .get("festivals_ecliptic")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let want_ecliptic_post = req
        .get("festivals_ecliptic_post_clear")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let want_nirnaya = req
        .get("festivals_nirnaya")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // Two prior-padding days (as in Python's Panchaanga) + posterior
    // days so look-ahead assigners have d+1/d+2 (vishesha mahashivaratri,
    // month-anga look-ahead, ekadashi d+2); the ecliptic assigner
    // prepares ~30 posterior days in Python (pushkara/transit windows).
    let compute_start = festival::date_add_days(start, -2);
    // 32 posterior days when any festival engine runs: Python prepares
    // ~30, and rule-lookup's replace-previous (<=32d gap) plus ecliptic
    // pushkara windows need that look-ahead to match truncated ranges.
    let posterior_extra = if want_festivals
        || want_solar
        || want_rule_lookup
        || want_tithi
        || want_nirnaya
        || want_ecliptic
        || want_ecliptic_post
    {
        32
    } else {
        1
    };
    let compute_end = festival::date_add_days(end, posterior_extra);
    let n = (festival::date_diff_days(compute_end, compute_start) + 1) as usize;

    // Cache the computed daily chain: the Python shell issues one
    // range request per assigner over the same span/geo, and daily
    // computation dominates the Rust-side cost of each request.
    static DAILIES_CACHE: OnceLock<
        Mutex<HashMap<(String, String, u64, u64, u64, String, String), Arc<(Vec<DailyPanchaanga>, Vec<CivilDate>)>>>,
    > = OnceLock::new();
    let cache_key = (
        fmt_date(compute_start),
        fmt_date(compute_end),
        geo.lat.to_bits(),
        geo.lon.to_bits(),
        geo.tz_offset.to_bits(),
        format!("{ayanamsha:?}"),
        format!("{lunar:?}"),
    );
    let dailies_cache = DAILIES_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let cached = dailies_cache.lock().unwrap().get(&cache_key).cloned();
    let (dailies, dates): (Vec<DailyPanchaanga>, Vec<CivilDate>) = match cached {
        Some(arc) => (*arc).clone(),
        None => {
            let mut dailies: Vec<DailyPanchaanga> = Vec::with_capacity(n);
            let mut dates: Vec<CivilDate> = Vec::with_capacity(n);
            for i in 0..n as i64 {
                let date = festival::date_add_days(compute_start, i);
                let prev = dailies.last();
                let day = DailyPanchaanga::new(
                    eph, geo.lat, geo.lon, geo.tz_offset, date, ayanamsha, lunar, prev,
                )?;
                dates.push(date);
                dailies.push(day);
            }
            dailies_cache
                .lock()
                .unwrap()
                .insert(cache_key, Arc::new((dailies.clone(), dates.clone())));
            (dailies, dates)
        }
    };

    let days: Vec<Value> = dailies
        .iter()
        .zip(dates.iter())
        .filter(|(_, d)| **d >= start && **d <= end)
        .map(|(day, d)| day_json(day, *d))
        .collect();

    let mut festivals_json = Map::new();
    let mut deleted_festivals_json: Vec<Value> = Vec::new();
    if want_festivals || want_solar || want_rule_lookup || want_tithi || want_ecliptic || want_ecliptic_post || want_nirnaya {
        // rules_dir: a single directory, or a list of directories whose
        // rule names are unioned (Python passes its RulesRepos here).
        let dirs: Vec<String> = match req.get("rules_dir") {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            _ => return Err("festivals requested but no rules_dir given".to_string()),
        };
        let rule_names: HashSet<String> = (*load_rule_names_cached(&dirs)).clone();
        if rule_names.is_empty() {
            return Err(format!("no festival rules found under {dirs:?}"));
        }
        let mut collection = FestivalCollection::new();
        // Seed instances untouched by the assigners are omitted from
        // the response (the Python caller already has them, with
        // their original intervals).
        let mut seed_echo: Vec<(CivilDate, String, Option<f64>, Option<f64>)> = Vec::new();
        if let Some(seed) = req.get("seed_festivals").and_then(|v| v.as_object()) {
            // Optional real intervals for seeded instances (nirnaya's
            // eclipse-flaw check needs true interval starts, not the
            // fabricated full-day seed intervals).
            let seed_intervals = req.get("seed_intervals").and_then(|v| v.as_object());
            for (ds, ids) in seed {
                let date = parse_date(ds)?;
                let iv = dailies
                    .iter()
                    .zip(dates.iter())
                    .find(|(_, d)| **d == date)
                    .map(|(day, _)| (Some(day.jd_sunrise), Some(day.jd_next_sunrise)));
                let (s, e) = iv.unwrap_or((None, None));
                if let Some(arr) = ids.as_array() {
                    for id in arr {
                        if let Some(id) = id.as_str() {
                            let (s, e) = seed_intervals
                                .and_then(|si| si.get(ds))
                                .and_then(|m| m.get(id))
                                .and_then(|v| v.as_array())
                                .map(|a| {
                                    (
                                        a.first().and_then(|x| x.as_f64()),
                                        a.get(1).and_then(|x| x.as_f64()),
                                    )
                                })
                                .unwrap_or((s, e));
                            // Python's add_festival_instance cleans ids;
                            // mirror that for the echo comparison.
                            let cleaned = festival::clean_id(id);
                            seed_echo.push((date, cleaned.clone(), s, e));
                            collection.add_instance(
                                FestivalInstance { name: id.to_string(), jd_start: s, jd_end: e },
                                date,
                            );
                        }
                    }
                }
            }
        }
        let pancha_jd_start = crate::time::gregorian_to_jd(start.0, start.1, start.2, 0.0);
        let pancha_jd_end = crate::time::gregorian_to_jd(end.0, end.1, end.2, 0.0);
        let opts = festival::RuleLookupOptions {
            aparaahna_as_second_half: req
                .get("aparaahna_as_second_half")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            prefer_eight_fold: req
                .get("prefer_eight_fold_day_division")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        };
        // Rule-lookup engine first (Python pipeline order), then Solar.
        if want_rule_lookup {
            let julian_to_gregorian = req
                .get("julian_handling")
                .and_then(|v| v.as_str())
                .map_or(true, |s| s != "as_gregorian");
            let rules = load_rules_cached(&dirs, julian_to_gregorian)?;
            if rules.is_empty() {
                return Err(format!("no festival rules found under {dirs:?}"));
            }
            festival::assign_rule_lookup(
                eph,
                &dailies,
                &dates,
                2,
                2 + days.len(),
                &mut collection,
                &rules,
                ayanamsha,
                pancha_jd_start,
                pancha_jd_end,
                &opts,
            )?;
        }
        // Ecliptic assigner (assign_all phase).
        if want_ecliptic {
            let tropical_month_start = req
                .get("tropical_month_start")
                .and_then(|v| v.as_str())
                .unwrap_or("mAdhava_at_equinox");
            festival::assign_ecliptic(
                eph,
                &dailies,
                &dates,
                2,
                2 + days.len(),
                &mut collection,
                &rule_names,
                ayanamsha,
                pancha_jd_start,
                pancha_jd_end,
                (geo.lon, geo.lat, geo.tz_offset),
                tropical_month_start,
            )?;
        }
        // Nirnaya assigner (after ecliptic, before tithi).
        if want_nirnaya {
            let pre_nirnaya_present = collection.present_pairs();
            let julian_to_gregorian = req
                .get("julian_handling")
                .and_then(|v| v.as_str())
                .map_or(true, |s| s != "as_gregorian");
            let rules = load_rules_cached(&dirs, julian_to_gregorian)?;
            festival::assign_nirnaya(
                eph,
                &dailies,
                &dates,
                2,
                2 + days.len(),
                &mut collection,
                &rules,
                ayanamsha,
                pancha_jd_start,
                pancha_jd_end,
                (geo.lon, geo.lat),
                &opts,
            )?;
            let after_pairs = collection.present_pairs();
            let mut deleted: Vec<(CivilDate, String)> = pre_nirnaya_present
                .difference(&after_pairs)
                .filter(|(d, _)| *d >= start && *d <= end)
                .cloned()
                .collect();
            deleted.sort();
            for (d, id) in deleted {
                deleted_festivals_json.push(json!([fmt_date(d), id]));
            }
        }
        // Tithi assigner (after rule-lookup/ecliptic seeds, before
        // solar/vaara, as in Python's pipeline).
        let mut pre_tithi_present: HashSet<(CivilDate, String)> = HashSet::new();
        let mut tithi_touched: HashSet<(CivilDate, String)> = HashSet::new();
        if want_tithi {
            pre_tithi_present = collection.present_pairs();
            collection.clear_touched();
            festival::assign_tithi(
                eph,
                &dailies,
                &dates,
                2,
                2 + days.len(),
                &mut collection,
                &rule_names,
                ayanamsha,
                pancha_jd_start,
                pancha_jd_end,
                &opts,
            )?;
            tithi_touched = collection.touched.clone();
            let after_pairs = collection.present_pairs();
            let mut deleted: Vec<(CivilDate, String)> = pre_tithi_present
                .difference(&after_pairs)
                .filter(|(d, _)| *d >= start && *d <= end)
                .cloned()
                .collect();
            deleted.sort();
            deleted_festivals_json = deleted
                .iter()
                .map(|(d, id)| json!([fmt_date(*d), id]))
                .collect();
        }
        // Solar assigner (full prepared sequence incl. prior padding,
        // core = indices 2..2+core_len), then Vaara on core days only
        // (skip the 2 prior-padding days), matching Python's assigner
        // index ranges and pipeline order; the posterior day is
        // included for look-ahead and filtered out below.
        if want_solar {
            let core_len = days.len();
            let pancha_jd_start = crate::time::gregorian_to_jd(start.0, start.1, start.2, 0.0);
            let pancha_jd_end = crate::time::gregorian_to_jd(end.0, end.1, end.2, 0.0);
            festival::assign_solar(
                eph,
                &dailies,
                &dates,
                2,
                2 + core_len,
                &mut collection,
                &rule_names,
                ayanamsha,
                pancha_jd_start,
                pancha_jd_end,
            )?;
        }
        if want_festivals {
            festival::assign_vaara(eph, &dailies[2..], &dates[2..], &mut collection, &rule_names, ayanamsha)?;
        }
        // Post-clear ecliptic events (māudhya/bālya/vārdhakya): run
        // last, like Python after clear_padding_day_festivals.
        if want_ecliptic_post {
            collection.clear_touched();
            festival::assign_ecliptic_post_clear(
                eph,
                &dailies,
                &dates,
                &mut collection,
                ayanamsha,
                pancha_jd_start,
                pancha_jd_end,
                (geo.lon, geo.lat, geo.tz_offset),
            )?;
        }
        for (date, day_map) in &collection.instances_by_date {
            if day_map.is_empty() {
                continue;
            }
            let in_core_range = *date >= start && *date <= end;
            let mut inner = Map::new();
            for (id, inst) in day_map.iter() {
                if !in_core_range {
                    // Only post-clear ecliptic events may land outside
                    // the requested range (touched in that phase).
                    if !(want_ecliptic_post
                        && collection.touched.contains(&(*date, id.clone())))
                    {
                        continue;
                    }
                }
                if seed_echo
                    .iter()
                    .any(|(d, sid, ss, se)| d == date && sid == id && *ss == inst.jd_start && *se == inst.jd_end)
                {
                    continue;
                }
                // Untouched pre-tithi instances are the caller's own
                // (e.g. rule-lookup results from an earlier phase).
                if want_tithi
                    && pre_tithi_present.contains(&(*date, id.clone()))
                    && !tithi_touched.contains(&(*date, id.clone()))
                {
                    continue;
                }
                let interval_json = json!([opt_jd(inst.jd_start), opt_jd(inst.jd_end)]);
                let entry = match collection.extras.get(&(*date, id.clone())) {
                    Some(extra) => json!({"interval": interval_json, "extra": extra_json(extra)}),
                    None => interval_json,
                };
                inner.insert(id.clone(), entry);
            }
            if !inner.is_empty() {
                festivals_json.insert(fmt_date(*date), Value::Object(inner));
            }
        }
    }

    Ok(json!({
        "ok": true, "days": days, "festivals": festivals_json,
        "deleted_festivals": deleted_festivals_json,
    }))
}

