//! Festival model, rules-name loading, and the Vaara festival assigner.
//! Port of jyotisha's temporal/festival (Panchaanga.add_festival*
//! semantics from spatio_temporal/periodical.py, RulesRepo name
//! presence from temporal/festival/rules, and
//! temporal/festival/applier/vaara.py).
//!
//! Other assigners (tithi, solar, ecliptic, ...) are not yet ported;
//! `assign_vaara` operates on whatever `mahAzivarAtriH` dates are
//! already present in the collection (no-op if none, exactly as in
//! Python when the tithi assigner has not run).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use crate::daily::{interval_part, DailyPanchaanga};
use crate::ephemeris::{Body, Ephemeris};
use crate::time::gregorian_to_jd;
use crate::zodiac::{
    graha_rashi, AngaSpanFinder, AngaType, Ayanamsha, NakshatraDivision, KARANA, NAKSHATRA,
    RASHI, SOLAR_NAKSH_PADA, TITHI, YOGA, YOGA_PADA,
};

use crate::daily::SOLAR_NAKSH;

pub type CivilDate = (i64, i64, i64);

pub fn date_add_days(date: CivilDate, days: i64) -> CivilDate {
    let jd = gregorian_to_jd(date.0, date.1, date.2, 12.0) + days as f64;
    let (y, m, d, _) = crate::time::jd_to_gregorian(jd);
    (y, m, d)
}

pub fn date_diff_days(a: CivilDate, b: CivilDate) -> i64 {
    (gregorian_to_jd(a.0, a.1, a.2, 12.0) - gregorian_to_jd(b.0, b.1, b.2, 12.0)).round() as i64
}

/// Python rules.clean_id: '/' -> '__', strip {} from ends, spaces -> '_'.
pub fn clean_id(id: &str) -> String {
    let replaced: String = id.replace('/', "__");
    let trimmed = replaced.trim_matches(|c| c == '{' || c == '}');
    let mut out = String::with_capacity(trimmed.len());
    let mut last_was_space = false;
    for ch in trimmed.chars() {
        if ch == ' ' {
            if !last_was_space {
                out.push('_');
            }
            last_was_space = true;
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct FestivalInstance {
    pub name: String,
    pub jd_start: Option<f64>,
    pub jd_end: Option<f64>,
}

#[derive(Debug, Default, Clone)]
pub struct FestivalCollection {
    pub instances_by_date: BTreeMap<CivilDate, BTreeMap<String, FestivalInstance>>,
    pub id_to_days: BTreeMap<String, BTreeSet<CivilDate>>,
}

impl FestivalCollection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn has_rule(&self, name: &str, rules: &HashSet<String>) -> bool {
        rules.contains(name)
    }

    pub fn add_instance(&mut self, mut inst: FestivalInstance, date: CivilDate) {
        inst.name = clean_id(&inst.name);
        self.instances_by_date
            .entry(date)
            .or_default()
            .insert(inst.name.clone(), inst.clone());
        self.id_to_days.entry(inst.name).or_default().insert(date);
    }

    /// add_festival in Python: instance interval = the day's full-day
    /// interval (sunrise to next sunrise) unless overridden.
    pub fn add_festival(
        &mut self,
        name: &str,
        date: CivilDate,
        interval: Option<(f64, f64)>,
    ) {
        let (jd_start, jd_end) = match interval {
            Some((s, e)) => (Some(s), Some(e)),
            None => (None, None),
        };
        self.add_instance(
            FestivalInstance {
                name: name.to_string(),
                jd_start,
                jd_end,
            },
            date,
        );
    }

    pub fn delete_festival(&mut self, fest_id: &str) {
        if let Some(days) = self.id_to_days.remove(fest_id) {
            for d in days {
                if let Some(day_map) = self.instances_by_date.get_mut(&d) {
                    day_map.remove(fest_id);
                }
            }
        }
    }

    pub fn delete_festival_date(&mut self, fest_id: &str, date: CivilDate) {
        // Python always pops the instance on that date, and drops the
        // id entry entirely when its day set becomes empty.
        if let Some(day_map) = self.instances_by_date.get_mut(&date) {
            day_map.remove(fest_id);
        }
        let became_empty = match self.id_to_days.get_mut(fest_id) {
            Some(days) => {
                days.remove(&date);
                days.is_empty()
            }
            None => false,
        };
        if became_empty {
            self.id_to_days.remove(fest_id);
        }
    }

    pub fn days_of(&self, fest_id: &str) -> Vec<CivilDate> {
        self.id_to_days
            .get(fest_id)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default()
    }
}

/// Load rule names (event ids) from an adyatithi-style data directory:
/// recursively scan .md/.toml files, extracting `id = "..."` from the
/// TOML frontmatter (/// +++ block) or whole-file TOML.  Mirrors the
/// presence semantics of Python's RulesRepo.name_to_rule keys.
pub fn load_rule_names(dir: &Path) -> HashSet<String> {
    let mut names = HashSet::new();
    fn walk(dir: &Path, names: &mut HashSet<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, names);
            } else if path.extension().map_or(false, |e| e == "md" || e == "toml") {
                let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if fname == "_index.md" || fname == "README.md" {
                    continue;
                }
                if let Ok(text) = std::fs::read_to_string(&path) {
                    if let Some(id) = extract_id(&text) {
                        names.insert(id);
                        continue;
                    }
                }
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    names.insert(stem.to_string());
                }
            }
        }
    }
    walk(dir, &mut names);
    names
}

fn extract_id(text: &str) -> Option<String> {
    // Frontmatter between +++ lines (first block), else whole file.
    let body = if let Some(rest) = text.strip_prefix("+++\n").or_else(|| text.strip_prefix("+++\r\n")) {
        rest.split("\n+++").next().unwrap_or(rest)
    } else {
        text
    };
    for line in body.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("id") {
            let rest = rest.trim_start();
            if let Some(rest) = rest.strip_prefix('=') {
                let rest = rest.trim();
                if let Some(rest) = rest.strip_prefix('"') {
                    if let Some(end) = rest.find('"') {
                        return Some(rest[..end].to_string());
                    }
                }
            }
        }
    }
    None
}

fn full_day_interval(daily: &DailyPanchaanga) -> Option<(f64, f64)> {
    Some((daily.jd_sunrise, daily.jd_next_sunrise))
}

fn weekday_of(date: CivilDate) -> i32 {
    crate::time::weekday_from_civil(date.0, date.1, date.2)
}

/// Port of VaraFestivalAssigner (vaara.py) operating on a prepared
/// sequence of daily panchaangas (with prior-padding days included by
/// the caller in `dailies`/`dates`, mirroring Python's index ranges).
pub fn assign_vaara(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    assign_bhriguvara(dailies, dates, collection, rule_names);
    assign_nakshatra_vara_yoga(eph, dailies, dates, collection, rule_names, ayanamsha)?;
    assign_vara_yoga(eph, dailies, dates, collection, rule_names, ayanamsha)?;
    assign_tithi_vara_budhashtami(dailies, dates, collection, rule_names);
    assign_vishesha_mahashivaratri(dailies, dates, collection, rule_names, ayanamsha);
    Ok(())
}

fn assign_bhriguvara(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
) {
    let festival_name = "bhRguvAra-subrahmaNya-vratam";
    if !rule_names.contains(festival_name) {
        return;
    }
    for (d, day) in dailies.iter().enumerate() {
        if day.solar_month_at_sunset == 7 && weekday_of(dates[d]) == 5 {
            if collection.id_to_days.contains_key(festival_name) {
                continue;
            }
            if day.solar_day_at_sunset == 1 {
                let madhyaahna_start = day.periods.fifteen_fold_division.madhyaahna.jd_start;
                let sankranti_time = day.solar_month_transition_jd;
                if sankranti_time.is_none() || sankranti_time.unwrap() < madhyaahna_start {
                    collection.add_festival(festival_name, dates[d], full_day_interval(day));
                } else {
                    let d7 = date_add_days(dates[d], 7);
                    // Python add_festival resolves the interval from the
                    // target date's daily panchaanga if present in range.
                    let iv = dates
                        .iter()
                        .position(|x| *x == d7)
                        .map(|i2| (dailies[i2].jd_sunrise, dailies[i2].jd_next_sunrise));
                    collection.add_festival(festival_name, d7, iv);
                }
            } else {
                collection.add_festival(festival_name, dates[d], full_day_interval(day));
            }
        }
    }
}

fn assign_vishesha_mahashivaratri(
    dailies: &[DailyPanchaanga],
    _dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) {
    if !rule_names.contains("mahAzivarAtriH") {
        return;
    }
    let Some(first_date) = dailies.first().and_then(|_| _dates.first().copied()) else {
        return;
    };
    for day_date in collection.days_of("mahAzivarAtriH") {
        let d = date_diff_days(day_date, first_date) as usize;
        if d >= dailies.len() || d + 1 >= dailies.len() {
            continue;
        }
        let yoga_sunrise = dailies[d]
            .sunrise_day_angas
            .anga_at_jd(dailies[d].jd_sunrise, "yoga");
        let yoga_next = dailies[d + 1]
            .sunrise_day_angas
            .anga_at_jd(dailies[d + 1].jd_sunrise, "yoga");
        let has_shiva_yoga = yoga_sunrise == Some(20) || yoga_next == Some(20);
        let weekday = weekday_of(day_date);
        let fdate = day_date;
        let _ = ayanamsha;
        if weekday == 2 {
            collection.delete_festival_date("mahAzivarAtriH", fdate);
            let name = if has_shiva_yoga {
                "★bhaumavAra-mahAzivarAtriH"
            } else {
                "bhaumavAra-mahAzivarAtriH"
            };
            // Interval: full day of fdate if present in dailies.
            let iv = dailies
                .iter()
                .zip(_dates.iter())
                .find(|(_, dt)| **dt == fdate)
                .map(|(dd, _)| (dd.jd_sunrise, dd.jd_next_sunrise));
            collection.add_festival(name, fdate, iv);
        } else if weekday == 0 {
            collection.delete_festival_date("mahAzivarAtriH", fdate);
            let name = if has_shiva_yoga {
                "★ravivAra-mahAzivarAtriH"
            } else {
                "ravivAra-mahAzivarAtriH"
            };
            let iv = dailies
                .iter()
                .zip(_dates.iter())
                .find(|(_, dt)| **dt == fdate)
                .map(|(dd, _)| (dd.jd_sunrise, dd.jd_next_sunrise));
            collection.add_festival(name, fdate, iv);
        }
    }
}

fn assign_tithi_vara_budhashtami(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
) {
    if !rule_names.contains("budhASTamI") {
        return;
    }
    for (d, day) in dailies.iter().enumerate() {
        if weekday_of(dates[d]) == 3 && day.lunar_tithi_index == 8 {
            if day.lunar_month_index == 10.0 {
                collection.add_festival(
                    "mahAbhadrA~budhASTamI",
                    dates[d],
                    full_day_interval(day),
                );
            } else if [1.0, 5.0, 6.0, 7.0, 8.0].contains(&day.lunar_month_index.ceil()) {
                pass();
            } else {
                collection.add_festival("budhASTamI", dates[d], full_day_interval(day));
            }
        }
    }
}

fn pass() {}

fn nakshatra_at(eph: &Ephemeris, jd: f64, ayanamsha: Ayanamsha) -> Result<i32, String> {
    NakshatraDivision::new(jd, ayanamsha).get_anga(eph, NAKSHATRA)
}

fn tithi_at(eph: &Ephemeris, jd: f64, ayanamsha: Ayanamsha) -> Result<i32, String> {
    NakshatraDivision::new(jd, ayanamsha).get_anga(eph, TITHI)
}

fn _get_visha_yoga_pinned_end(
    day: &DailyPanchaanga,
    visha_yoga_tithi: i32,
    jd1: f64,
    jd2: f64,
) -> Option<f64> {
    for span in &day.sunrise_day_angas.tithis {
        if span.index % 15 == visha_yoga_tithi {
            if let Some(s) = span.jd_start {
                if jd1 < s && s < jd2 {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn assign_nakshatra_vara_yoga(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    const AMRITA_SIDDHI_YOGAS: [(i32, i32, &str, Option<i32>); 9] = [
        (13, 0, "Adityahasta", Some(5)),
        (8, 0, "ravipuSya", None),
        (22, 1, "sOmazravaNa", Some(6)),
        (5, 1, "sOmamRgazIrSa", Some(6)),
        (1, 2, "bhaumAzvinI", Some(7)),
        (17, 3, "budhAnurAdhA", Some(8)),
        (8, 4, "gurupuSya", Some(9)),
        (27, 5, "bhRgurEvatI", Some(10)),
        (4, 6, "zanirOhiNI", Some(11)),
    ];
    // Python returns from the whole method when the amrita-siddhi rule
    // is absent, skipping the naktavrata block below as well.
    if !rule_names.contains("Adityahasta-yOgaH") {
        return Ok(());
    }
    {
        for (d, day) in dailies.iter().enumerate() {
            for &(festival_nakshatra, festival_weekday, festival_name, visha_yoga_tithi) in
                &AMRITA_SIDDHI_YOGAS
            {
                if weekday_of(dates[d]) != festival_weekday {
                    continue;
                }
                let nakshatram_praatah = day
                    .sunrise_day_angas
                    .nakshatras
                    .first()
                    .map(|s| s.index)
                    .unwrap_or(0);
                let raatri_end = day.periods.eight_fold_division.raatri_yaama[0].jd_end;
                let nakshatram_raatri = nakshatra_at(eph, raatri_end, ayanamsha)?;
                if festival_nakshatra != nakshatram_praatah
                    && festival_nakshatra != nakshatram_raatri
                {
                    continue;
                }
                let tithi_sunset = (tithi_at(eph, day.jd_sunset, ayanamsha)? % 15 + 15) % 15;
                let tithi_sunrise = day.lunar_tithi_index % 15;
                if festival_nakshatra == nakshatram_praatah
                    && festival_nakshatra == nakshatram_raatri
                {
                    let visha_bad = visha_yoga_tithi
                        .map_or(false, |v| v == tithi_sunrise || v == tithi_sunset);
                    if !visha_bad {
                        collection.add_instance(
                            FestivalInstance {
                                name: format!("{festival_name}-yOgaH"),
                                jd_start: None,
                                jd_end: None,
                            },
                            dates[d],
                        );
                    } else if let Some(v) = visha_yoga_tithi {
                        if let Some(pinned) = _get_visha_yoga_pinned_end(
                            day,
                            v,
                            day.jd_sunrise,
                            day.jd_sunset,
                        ) {
                            collection.add_instance(
                                FestivalInstance {
                                    name: format!("{festival_name}-yOgaH"),
                                    jd_start: None,
                                    jd_end: Some(pinned),
                                },
                                dates[d],
                            );
                        }
                    }
                } else {
                    let nakshatra_end_jd = day
                        .sunrise_day_angas
                        .nakshatras
                        .first()
                        .and_then(|s| s.jd_end)
                        .unwrap_or(day.jd_next_sunrise);
                    let (tithi_start, tithi_end, interval, search_jd1, search_jd2) =
                        if festival_nakshatra == nakshatram_praatah {
                            let te = (tithi_at(eph, nakshatra_end_jd, ayanamsha)? % 15 + 15) % 15;
                            (
                                tithi_sunrise,
                                te,
                                FestivalInstance {
                                    name: format!("{festival_name}-yOgaH"),
                                    jd_start: None,
                                    jd_end: Some(nakshatra_end_jd),
                                },
                                day.jd_sunrise,
                                nakshatra_end_jd,
                            )
                        } else {
                            let ts = (tithi_at(eph, nakshatra_end_jd, ayanamsha)? % 15 + 15) % 15;
                            let te = (tithi_at(eph, raatri_end, ayanamsha)? % 15 + 15) % 15;
                            (
                                ts,
                                te,
                                FestivalInstance {
                                    name: format!("{festival_name}-yOgaH"),
                                    jd_start: Some(nakshatra_end_jd),
                                    jd_end: None,
                                },
                                nakshatra_end_jd,
                                raatri_end,
                            )
                        };
                    let visha_bad = visha_yoga_tithi
                        .map_or(false, |v| v == tithi_start || v == tithi_end);
                    if !visha_bad {
                        collection.add_instance(interval, dates[d]);
                    } else if let Some(v) = visha_yoga_tithi {
                        if let Some(pinned) =
                            _get_visha_yoga_pinned_end(day, v, search_jd1, search_jd2)
                        {
                            let mut inst = interval;
                            inst.jd_end = Some(pinned);
                            collection.add_instance(inst, dates[d]);
                        }
                    }
                }
            }
        }
    }

    if !rule_names.contains("Adityahasta-naktavrata-yOgaH") {
        return Ok(());
    }
    const VARA_VRATA_YOGAS: [(i32, i32, &str); 7] = [
        (13, 0, "Adityahasta"),
        (14, 1, "sOmacitrA"),
        (15, 2, "aGgArakasvAtI"),
        (16, 3, "budhavizAkhA"),
        (17, 4, "guru-anurAdhA"),
        (18, 5, "bhRgujyESTha"),
        (19, 6, "zanimUlA"),
    ];
    for (d, day) in dailies.iter().enumerate() {
        for &(festival_nakshatra, festival_weekday, festival_name) in &VARA_VRATA_YOGAS {
            if weekday_of(dates[d]) != festival_weekday {
                continue;
            }
            let nakshatram_saayam = nakshatra_at(eph, day.jd_sunset, ayanamsha)?;
            let raatri_end = day.periods.eight_fold_division.raatri_yaama[0].jd_end;
            let nakshatram_raatri = nakshatra_at(eph, raatri_end, ayanamsha)?;
            if festival_nakshatra == nakshatram_saayam
                || festival_nakshatra == nakshatram_raatri
            {
                collection.add_instance(
                    FestivalInstance {
                        name: format!("{festival_name}-naktavrata-yOgaH"),
                        jd_start: None,
                        jd_end: None,
                    },
                    dates[d],
                );
            }
        }
    }
    Ok(())
}

fn assign_vara_yoga(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    if !rule_names.contains("pAtArka-yOgaH") {
        return Ok(());
    }
    const PAATA_YOGA: i32 = 17;
    for (d, day) in dailies.iter().enumerate() {
        if weekday_of(dates[d]) == 0 {
            let start_yoga = NakshatraDivision::new(
                day.periods.dinamaana.jd_start,
                ayanamsha,
            )
            .get_anga(eph, YOGA)?;
            let end_yoga = NakshatraDivision::new(
                day.periods.dinamaana.jd_end,
                ayanamsha,
            )
            .get_anga(eph, YOGA)?;
            if start_yoga == PAATA_YOGA || end_yoga == PAATA_YOGA {
                collection.add_instance(
                    FestivalInstance {
                        name: "pAtArka-yOgaH".to_string(),
                        jd_start: None,
                        jd_end: None,
                    },
                    dates[d],
                );
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Generic anga-intersection machinery (port of
// FestivalAssigner._assign_anga_intersection + _find_vara_span) and the
// Solar festival assigner (port of applier/solar.py).
//
// Indexing convention for assign_solar: `dailies`/`dates` are the FULL
// prepared sequence (2 prior-padding days, core days, >=1 posterior
// day), `core_start`..`core_end` (exclusive) is the core index range in
// it -- mirroring Python's daily_panchaangas list and its
// duration_prior_padding offsets.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AngaKind {
    Tithi,
    Nakshatra,
    Yoga,
    Karana,
    RashiMoon,
    SolarNaksh,
    SolarNakshPada,
    YogaPada,
    GrahaRashiSun,
    GrahaRashiJupiter,
    Vara,
}

fn anga_type_of(kind: AngaKind) -> Option<AngaType> {
    Some(match kind {
        AngaKind::Tithi => TITHI,
        AngaKind::Nakshatra => NAKSHATRA,
        AngaKind::Yoga => YOGA,
        AngaKind::Karana => KARANA,
        AngaKind::RashiMoon => RASHI,
        AngaKind::SolarNaksh => SOLAR_NAKSH,
        AngaKind::SolarNakshPada => SOLAR_NAKSH_PADA,
        AngaKind::YogaPada => YOGA_PADA,
        AngaKind::GrahaRashiSun => graha_rashi(Body::Sun),
        AngaKind::GrahaRashiJupiter => graha_rashi(Body::Jupiter),
        AngaKind::Vara => return None,
    })
}

/// Port of _find_vara_span: the whole sunrise-to-next-sunrise day span
/// whose weekday (Sunday=1 .. Saturday=7 as target index) matches.
fn find_vara_span(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    jd1: f64,
    jd2: f64,
    target_anga_id: i32,
) -> Option<(f64, f64)> {
    for (i, day) in dailies.iter().enumerate() {
        if day.jd_next_sunrise <= jd1 {
            continue;
        }
        if day.jd_sunrise >= jd2 {
            break;
        }
        if weekday_of(dates[i]) + 1 == target_anga_id {
            return Some((day.jd_sunrise, day.jd_next_sunrise));
        }
    }
    None
}

/// Port of FestivalAssigner._assign_anga_intersection.  `intersect`
/// entries may carry several candidate indices (any-of semantics,
/// expanded combinatorially exactly as in Python).  Returns whether
/// the yoga was found (even if then rejected for overlap/duration,
/// matching Python's yoga_happens return).
#[allow(clippy::too_many_arguments)]
pub fn assign_anga_intersection(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
    yoga_name: &str,
    intersect: &[(AngaKind, &[i32])],
    jd_start: f64,
    jd_end: f64,
) -> Result<bool, String> {
    // Expand the first multi-candidate entry (Python recurses in this
    // order, trying every candidate).
    if let Some(i) = intersect.iter().position(|(_, c)| c.len() != 1) {
        let (kind, cands) = intersect[i];
        let mut any_happened = false;
        for cand in cands {
            let mut expanded: Vec<(AngaKind, Vec<i32>)> =
                intersect.iter().map(|(k, c)| (*k, c.to_vec())).collect();
            expanded[i] = (kind, vec![*cand]);
            let expanded_refs: Vec<(AngaKind, &[i32])> = expanded
                .iter()
                .map(|(k, c)| (*k, c.as_slice()))
                .collect();
            let happened = assign_anga_intersection(
                eph,
                dailies,
                dates,
                collection,
                ayanamsha,
                pancha_jd_start,
                pancha_jd_end,
                yoga_name,
                &expanded_refs,
                jd_start,
                jd_end,
            )?;
            any_happened = happened || any_happened;
        }
        return Ok(any_happened);
    }

    let mut cur_start = jd_start;
    let mut cur_end = jd_end;
    let mut spans: Vec<(f64, f64)> = Vec::new();
    for &(kind, cands) in intersect {
        let target = cands[0];
        let span = match kind {
            AngaKind::Vara => find_vara_span(dailies, dates, cur_start, cur_end, target),
            _ => {
                let finder = AngaSpanFinder::new(ayanamsha, anga_type_of(kind).unwrap());
                match finder.find(eph, cur_start, cur_end, target)? {
                    Some(s) => Some((
                        s.jd_start.unwrap_or(cur_start),
                        s.jd_end.unwrap_or(cur_end),
                    )),
                    None => None,
                }
            }
        };
        let Some((s, e)) = span else {
            return Ok(false);
        };
        cur_start = s;
        cur_end = e;
        spans.push((s, e));
    }
    let final_start = spans.iter().map(|s| s.0).fold(f64::MIN, f64::max);
    let final_end = spans.iter().map(|s| s.1).fold(f64::INFINITY, f64::min);
    if final_start > final_end || final_start > pancha_jd_end {
        return Ok(true);
    }
    if final_end - final_start < 1.0 / 1800.0 {
        return Ok(true);
    }
    // Python resolves the festival day from floor(jd_start) relative
    // to the first (prior-padding) day's local midnight.
    let mut fday = (final_start.floor() - dailies[0].julian_day_start.floor()) as i64;
    if fday < 0 || (fday as usize) >= dailies.len() {
        return Ok(true);
    }
    if final_start < dailies[fday as usize].jd_sunrise {
        fday -= 1;
    }
    if fday < 0 || (fday as usize) + 1 >= dailies.len() {
        return Ok(true);
    }
    let fu = fday as usize;
    let jd_midnight_local = dailies[fu + 1].julian_day_start;
    let fday = if final_start > jd_midnight_local && final_end > dailies[fu + 1].jd_sunrise {
        fu + 1
    } else {
        fu
    };
    collection.add_instance(
        FestivalInstance {
            name: yoga_name.to_string(),
            jd_start: Some(final_start),
            jd_end: Some(final_end),
        },
        dates[fday],
    );
    Ok(true)
}

// Embedded tables from jyotisha's data (festival/data/misc_data/
// sankranti_punyakaala.toml and temporal/names.py, HK transliteration).
const SANKRANTI_PUNYA_NAMES: [&str; 13] = [
    "aspaSTam",
    "mESa-saGkramaNa",
    "vRSabha-ravi-saGkramaNa-viSNupadI",
    "mithuna-ravi-saGkramaNa-SaDazIti",
    "karkaTa-saGkramaNa",
    "siMha-ravi-saGkramaNa-viSNupadI",
    "kanyA-ravi-saGkramaNa-SaDazIti",
    "tulA-saGkramaNa",
    "vRzcika-ravi-saGkramaNa-viSNupadI",
    "dhanUravi-saGkramaNa-SaDazIti",
    "makara-saGkramaNa",
    "kumbha-ravi-saGkramaNa-viSNupadI",
    "mIna-ravi-saGkramaNa-SaDazIti",
];
/// (before, after) in nāḍikās (= 1/60 day each), indexed by
/// sankrānti_id - 1.
const PUNYA_KAALA: [(f64, f64); 12] = [
    (10.0, 10.0),
    (16.0, 16.0),
    (0.0, 60.0),
    (30.0, 0.0),
    (16.0, 16.0),
    (0.0, 60.0),
    (10.0, 10.0),
    (16.0, 16.0),
    (0.0, 60.0),
    (0.0, 20.0),
    (16.0, 16.0),
    (0.0, 60.0),
];
const SAMVATSARA_NAMES: [&str; 61] = [
    "aspaSTam",
    "prabhavaH",
    "vibhavaH",
    "zuklaH",
    "pramOdaH",
    "prajApatiH",
    "aGgirAH",
    "zrImukhaH",
    "bhAvaH",
    "yuvA",
    "dhAtA",
    "IzvaraH",
    "bahudhAnyaH",
    "pramAthI",
    "vikramaH",
    "vRSaH",
    "citrabhAnuH",
    "subhAnuH",
    "tAraNaH",
    "pArthivaH",
    "vyayaH",
    "sarvajit",
    "sarvadhArI",
    "virOdhI",
    "vikRtiH",
    "kharaH",
    "nandanaH",
    "vijayaH",
    "jayaH",
    "manmathaH",
    "durmukhaH",
    "hEmalambaH",
    "vilambaH",
    "vikArI",
    "zArvarI",
    "plavaH",
    "zubhakRt",
    "zObhanaH",
    "krOdhI",
    "vizvAvasuH",
    "parAbhavaH",
    "plavaGgaH",
    "kIlakaH",
    "saumyaH",
    "sAdhAraNaH",
    "virOdhikRt",
    "paritApI",
    "pramAdI",
    "AnandaH",
    "rAkSasaH",
    "nalaH",
    "piGgalaH",
    "kAlayuktiH",
    "siddhArthI",
    "raudraH",
    "durmatiH",
    "dundubhiH",
    "rudhirOdgArI",
    "raktAkSaH",
    "krOdhanaH",
    "kSayaH",
];

fn anga_at(eph: &Ephemeris, jd: f64, ayanamsha: Ayanamsha, kind: &str) -> Result<i32, String> {
    let at = match kind {
        "tithi" => TITHI,
        "nakshatra" => NAKSHATRA,
        "yoga" => YOGA,
        "karana" => KARANA,
        "sun_rashi" => graha_rashi(Body::Sun),
        _ => unreachable!(),
    };
    NakshatraDivision::new(jd, ayanamsha).get_anga(eph, at)
}

fn full_day_of(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    date: CivilDate,
) -> Option<(f64, f64)> {
    dates
        .iter()
        .position(|d| *d == date)
        .map(|i| (dailies[i].jd_sunrise, dailies[i].jd_next_sunrise))
}

fn add_festival_on(
    collection: &mut FestivalCollection,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    name: &str,
    date: CivilDate,
) {
    collection.add_festival(name, date, full_day_of(dailies, dates, date));
}

#[allow(clippy::too_many_arguments)]
pub fn assign_solar(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    solar_punyakaala(eph, dailies, dates, core_end, collection, rule_names, ayanamsha)?;
    solar_mahodaya_ardhodaya(eph, dailies, dates, collection, ayanamsha)?;
    solar_kaaradaiyan(eph, dailies, dates, collection, rule_names, ayanamsha)?;
    solar_kuchela(dailies, dates, collection, rule_names);
    solar_ushah_kaala(dailies, dates, collection, rule_names, "dhanurmAsa", false)?;
    solar_ushah_kaala(dailies, dates, collection, rule_names, "sahOmAsa", true)?;
    solar_mesha_sankranti(dailies, dates, collection, rule_names);
    solar_vishesha_vyatipata(dailies, dates, collection);
    solar_agni_nakshatra(eph, dailies, dates, core_start, core_end, collection, rule_names, ayanamsha)?;
    solar_garbhottam(eph, dailies, dates, collection, rule_names, ayanamsha, pancha_jd_start, pancha_jd_end)?;
    solar_padmaka(eph, dailies, dates, collection, rule_names, ayanamsha, pancha_jd_start, pancha_jd_end)?;
    solar_anadhyayana_dvadashi(eph, dailies, dates, collection, rule_names, ayanamsha, pancha_jd_start, pancha_jd_end)?;
    solar_vaarunii(eph, dailies, dates, core_start, core_end, collection, rule_names, ayanamsha, pancha_jd_start, pancha_jd_end)?;
    solar_mahamagha(eph, dailies, dates, collection, rule_names, ayanamsha, pancha_jd_start, pancha_jd_end)?;
    Ok(())
}

fn solar_punyakaala(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    if !rule_names.contains("viSu-puNyakAlaH") {
        return Ok(());
    }
    // Python: for d in range(duration + duration_prior_padding), i.e.
    // full-list indices 0..core_end, using d+1 as needed.
    for d in 0..core_end.min(dailies.len()) {
        let Some(jd_transition) = dailies[d].solar_month_transition_jd else {
            continue;
        };
        if d + 1 >= dailies.len() {
            continue;
        }
        let sankranti_id = dailies[d + 1].solar_month_at_sunset as usize;
        let punya_name = format!("{}-puNyakAlaH", SANKRANTI_PUNYA_NAMES[sankranti_id]);
        let (before, after) = PUNYA_KAALA[sankranti_id - 1];
        let pk_start = jd_transition - before * (1.0 / 60.0);
        let pk_end = jd_transition + after * (1.0 / 60.0);
        let day = &dailies[d];
        let fifteen = &day.periods.fifteen_fold_division;
        let (mut fday, mut is_puurva) = (d, true);
        if jd_transition < fifteen.aahneya.jd_end {
            fday = d;
            is_puurva = jd_transition < day.periods.puurvaahna.jd_end;
            if sankranti_id == 10 {
                if jd_transition < day.jd_sunset {
                    fday = d;
                    is_puurva = jd_transition < day.periods.puurvaahna.jd_end;
                } else {
                    fday = d + 1;
                    is_puurva = true;
                }
            }
        } else if sankranti_id == 4 {
            fday = d;
            is_puurva = jd_transition < day.periods.puurvaahna.jd_end;
        } else if jd_transition > fifteen.vaidhaatra.jd_end {
            fday = d + 1;
            is_puurva = true;
        } else if sankranti_id % 3 == 0 {
            fday = d + 1;
            is_puurva = true;
        } else {
            let tithi_sunset = anga_at(eph, day.jd_sunset, ayanamsha, "tithi")?;
            let tithi_transit = anga_at(eph, jd_transition, ayanamsha, "tithi")?;
            if tithi_sunset == tithi_transit {
                fday = d;
                is_puurva = false;
            } else {
                fday = d + 1;
                is_puurva = true;
            }
        }
        if fday >= dailies.len() {
            continue;
        }
        let fday_p = &dailies[fday];
        let (half_day_name, half_iv) = if is_puurva {
            ("pUrvAhNa", fday_p.periods.puurvaahna)
        } else {
            ("aparAhNa", fday_p.periods.aparaahna)
        };
        collection.add_instance(
            FestivalInstance {
                name: format!("saGkramaNa-dina-{half_day_name}-puNyakAlaH"),
                jd_start: Some(half_iv.jd_start),
                jd_end: Some(half_iv.jd_end),
            },
            dates[fday],
        );
        let clipped_start = pk_start.max(fday_p.jd_sunrise);
        let clipped_end = pk_end.min(fday_p.jd_sunset);
        let (s, e) = if clipped_end > clipped_start {
            (Some(clipped_start), Some(clipped_end))
        } else {
            (None, None)
        };
        collection.add_instance(
            FestivalInstance { name: punya_name, jd_start: s, jd_end: e },
            dates[fday],
        );
        if ![2usize, 5, 8, 11].contains(&sankranti_id) {
            let ss = (jd_transition - 16.0 * (1.0 / 60.0)).max(fday_p.jd_sunrise);
            let se = (jd_transition + 16.0 * (1.0 / 60.0)).min(fday_p.jd_sunset);
            if se > ss {
                collection.add_instance(
                    FestivalInstance {
                        name: "ravi-saGkramaNa-puNyakAlaH".to_string(),
                        jd_start: Some(ss),
                        jd_end: Some(se),
                    },
                    dates[fday],
                );
            }
        }
    }
    Ok(())
}

fn solar_mahodaya_ardhodaya(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    for (d, day) in dailies.iter().enumerate() {
        if ![10.0, 11.0].contains(&day.lunar_month_index) {
            continue;
        }
        // Python checks tithi_at_sunrise.index == 30 (twice, via two
        // equivalent routes); both reduce to the sunrise tithi here.
        if day.sunrise_day_angas.tithis.first().map(|s| s.index) != Some(30)
            && anga_at(eph, day.jd_sunrise, ayanamsha, "tithi")? != 30
        {
            continue;
        }
        let yoga_sunrise = anga_at(eph, day.jd_sunrise, ayanamsha, "yoga")?;
        let yoga_sunset = anga_at(eph, day.jd_sunset, ayanamsha, "yoga")?;
        let nak_sunrise = anga_at(eph, day.jd_sunrise, ayanamsha, "nakshatra")?;
        let nak_sunset = anga_at(eph, day.jd_sunset, ayanamsha, "nakshatra")?;
        if (yoga_sunrise == 17 || yoga_sunset == 17)
            && (nak_sunrise == 22 || nak_sunset == 22)
        {
            match weekday_of(dates[d]) {
                1 => add_festival_on(collection, dailies, dates, "mahOdaya-puNyakAlaH", dates[d]),
                0 => add_festival_on(collection, dailies, dates, "ardhOdaya-puNyakAlaH", dates[d]),
                _ => {}
            }
        }
    }
    Ok(())
}

fn solar_kaaradaiyan(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    if !rule_names.contains("kAraDaiyAn2_nOn2bu") {
        return Ok(());
    }
    for (d, day) in dailies.iter().enumerate() {
        if day.solar_month_at_sunset == 12 && day.solar_day_at_sunset == 1 && d > 0 {
            let jd_probe = day.jd_sunrise
                - (1.0 / 15.0) * (day.jd_sunrise - dailies[d - 1].jd_sunrise);
            let rashi = anga_at(eph, jd_probe, ayanamsha, "sun_rashi")?;
            let target = if rashi == 12 { dates[d - 1] } else { dates[d] };
            add_festival_on(collection, dailies, dates, "kAraDaiyAn2 nOn2bu", target);
        }
    }
    Ok(())
}

fn solar_kuchela(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
) {
    if !rule_names.contains("kucEla-dinam") {
        return;
    }
    for (d, day) in dailies.iter().enumerate() {
        if day.solar_month_at_sunset == 9
            && day.solar_day_at_sunset <= 7
            && weekday_of(dates[d]) == 3
        {
            add_festival_on(collection, dailies, dates, "kucEla-dinam", dates[d]);
        }
    }
}

fn solar_ushah_kaala(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    fest_id: &str,
    tropical: bool,
) -> Result<(), String> {
    if !rule_names.contains("dhanurmAsa-uSaHkAla-pUjA-ArambhaH")
        && !rule_names.contains("sahOmAsa-uSaHkAla-pUjA-ArambhaH")
    {
        return Ok(());
    }
    let start_fest_id = format!("{fest_id}-uSaHkAla-pUjA-ArambhaH");
    let end_fest_id = format!("{fest_id}-uSaHkAla-pUjA-samApanam");
    if !rule_names.contains(&start_fest_id) {
        return Ok(());
    }
    let target_month = 9 + if tropical { 1 } else { 0 };
    let month_day_trans = |day: &DailyPanchaanga| -> (i32, i32, Option<f64>) {
        if tropical {
            (
                day.tropical_month_at_sunset,
                day.tropical_day_at_sunset,
                day.tropical_month_transition_jd,
            )
        } else {
            (
                day.solar_month_at_sunset,
                day.solar_day_at_sunset,
                day.solar_month_transition_jd,
            )
        }
    };
    for d in 0..dailies.len() {
        let day = &dailies[d];
        let (month, mday, trans) = month_day_trans(day);
        if month == target_month && mday == 1 {
            let ushah = interval_part(day.jd_previous_sunset, day.jd_sunrise, 25, 27, 30);
            let jd_transition = trans.or_else(|| {
                if d > 0 {
                    month_day_trans(&dailies[d - 1]).2
                } else {
                    None
                }
            });
            if let Some(jt) = jd_transition {
                if jt > ushah.jd_end {
                    if d + 1 < dates.len() {
                        add_festival_on(collection, dailies, dates, &start_fest_id, dates[d + 1]);
                    }
                } else {
                    add_festival_on(collection, dailies, dates, &start_fest_id, dates[d]);
                }
            }
        }
        if let Some(jt) = trans {
            let prev_month = if d > 0 { month_day_trans(&dailies[d - 1]).0 } else { 0 };
            if prev_month == target_month {
                let ushah = interval_part(day.jd_sunset, day.jd_next_sunrise, 25, 27, 30);
                if jt < ushah.jd_start {
                    add_festival_on(collection, dailies, dates, &end_fest_id, dates[d]);
                } else if d + 1 < dates.len() {
                    add_festival_on(collection, dailies, dates, &end_fest_id, dates[d + 1]);
                }
            }
        }
    }
    Ok(())
}

fn solar_mesha_sankranti(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
) {
    if !rule_names.contains("sauramAna-saMvatsarArambhaH") {
        return;
    }
    for d in 1..dailies.len() {
        if dailies[d].solar_month_at_sunset == 1 && dailies[d - 1].solar_month_at_sunset == 12 {
            let samvatsara_id = (dates[d].0 - 1568).rem_euclid(60) + 1;
            let raw = SAMVATSARA_NAMES[(samvatsara_id % 60 + 1) as usize];
            let mut yname = raw.trim_end_matches('H').to_string();
            if yname.ends_with('I') {
                yname.pop();
                yname.push('i');
            }
            let new_yr = format!("sauramAna-saMvatsarArambhaH~({yname}-saMvatsaraH)");
            add_festival_on(collection, dailies, dates, &new_yr, dates[d]);
            add_festival_on(collection, dailies, dates, "paJcAGga-paThanam", dates[d]);
            add_festival_on(collection, dailies, dates, "viSukkan2i", dates[d]);
        }
    }
}

fn solar_vishesha_vyatipata(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
) {
    for day_date in collection.days_of("vyatIpAta-zrAddham") {
        let Some(idx) = dates.iter().position(|d| *d == day_date) else {
            continue;
        };
        if dailies[idx].solar_month_at_sunset == 9 {
            collection.delete_festival_date("vyatIpAta-zrAddham", day_date);
            add_festival_on(
                collection,
                dailies,
                dates,
                "mahAdhanurvyatIpAta-zrAddham",
                day_date,
            );
        } else if dailies[idx].lunar_month_index == 6.0 {
            collection.delete_festival_date("vyatIpAta-zrAddham", day_date);
            add_festival_on(collection, dailies, dates, "mahAvyatIpAta-zrAddham", day_date);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn solar_agni_nakshatra(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    if !rule_names.contains("agninakSatra-ArambhaH") {
        return Ok(());
    }
    let finder = AngaSpanFinder::new(ayanamsha, SOLAR_NAKSH_PADA);
    let (mut agni_start, mut agni_end): (Option<f64>, Option<f64>) = (None, None);
    for d in core_start..core_end.min(dailies.len()) {
        let day = &dailies[d];
        if day.solar_month_at_sunset == 1 && day.solar_day_at_sunset == 10 {
            if let Some(span) = finder.find(eph, day.jd_sunrise, day.jd_sunrise + 30.0, 7)? {
                agni_start = span.jd_start;
                if let Some(s) = agni_start {
                    if let Some(span13) = finder.find(eph, s, s + 30.0, 13)? {
                        agni_end = span13.jd_end;
                    }
                }
            }
        }
        if d + 1 >= dailies.len() {
            continue;
        }
        if day.solar_month_at_sunset == 1 && day.solar_day_at_sunset > 10 {
            if let Some(s) = agni_start {
                if day.jd_sunrise < s && s < dailies[d + 1].jd_sunrise {
                    collection.add_instance(
                        FestivalInstance {
                            name: "agninakSatra-ArambhaH".to_string(),
                            jd_start: Some(s),
                            jd_end: None,
                        },
                        dates[d],
                    );
                }
            }
        }
        if day.solar_month_at_sunset == 2 && day.solar_day_at_sunset > 10 {
            if let Some(e) = agni_end {
                if day.jd_sunrise < e && e < dailies[d + 1].jd_sunrise {
                    collection.add_instance(
                        FestivalInstance {
                            name: "agninakSatra-samApanam".to_string(),
                            jd_start: None,
                            jd_end: Some(e),
                        },
                        dates[d],
                    );
                }
            }
        }
    }
    Ok(())
}

fn day_index_of_jd(dailies: &[DailyPanchaanga], jd: f64) -> Option<usize> {
    let mut idx = (jd.floor() - dailies[0].julian_day_start.floor()) as i64;
    if idx < 0 || (idx as usize) >= dailies.len() {
        return None;
    }
    if jd < dailies[idx as usize].jd_sunrise {
        idx -= 1;
    }
    if idx < 0 || (idx as usize) >= dailies.len() {
        return None;
    }
    Some(idx as usize)
}

#[allow(clippy::too_many_arguments)]
fn solar_garbhottam(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    if !rule_names.contains("garbhOTTam-Arambham") {
        return Ok(());
    }
    let finder = AngaSpanFinder::new(ayanamsha, SOLAR_NAKSH);
    let Some(span) = finder.find(eph, pancha_jd_start, pancha_jd_end, 20)? else {
        return Ok(());
    };
    let (Some(start), Some(end)) = (span.jd_start, span.jd_end) else {
        return Ok(());
    };
    if let Some(fday) = day_index_of_jd(dailies, start) {
        collection.add_instance(
            FestivalInstance {
                name: "garbhOTTam-Arambham".to_string(),
                jd_start: Some(start),
                jd_end: None,
            },
            dates[fday],
        );
    }
    if let Some(fday) = day_index_of_jd(dailies, end) {
        collection.add_instance(
            FestivalInstance {
                name: "garbhOTTam-muDivu".to_string(),
                jd_start: None,
                jd_end: Some(end),
            },
            dates[fday],
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn solar_padmaka(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    if !rule_names.contains("padmaka-yOga-puNyakAlaH") {
        return Ok(());
    }
    const VISHTI: [i32; 8] = [8, 15, 22, 29, 36, 43, 50, 57];
    for (d, day) in dailies.iter().enumerate() {
        if weekday_of(dates[d]) != 0 {
            continue;
        }
        let yoga_sunrise = anga_at(eph, day.jd_sunrise, ayanamsha, "yoga")?;
        let yoga_sunset = anga_at(eph, day.jd_sunset, ayanamsha, "yoga")?;
        let karana_sunrise = anga_at(eph, day.jd_sunrise, ayanamsha, "karana")?;
        let karana_sunset = anga_at(eph, day.jd_sunset, ayanamsha, "karana")?;
        if (yoga_sunrise == 17 || yoga_sunset == 17)
            && (VISHTI.contains(&karana_sunrise) || VISHTI.contains(&karana_sunset))
        {
            let karana_id = if VISHTI.contains(&karana_sunrise) {
                karana_sunrise
            } else {
                karana_sunset
            };
            assign_anga_intersection(
                eph,
                dailies,
                dates,
                collection,
                ayanamsha,
                pancha_jd_start,
                pancha_jd_end,
                "padmaka-yOga-puNyakAlaH",
                &[(AngaKind::Karana, &[karana_id]), (AngaKind::Yoga, &[17])],
                day.jd_sunrise,
                day.jd_sunset,
            )?;
        }
        let tithi_sunrise = day.lunar_tithi_index;
        let tithi_sunset = anga_at(eph, day.jd_sunset, ayanamsha, "tithi")?;
        if tithi_sunrise % 30 == 6 && tithi_sunset % 30 == 7 {
            collection.add_instance(
                FestivalInstance {
                    name: "padmaka-yOgaH-2".to_string(),
                    jd_start: None,
                    jd_end: None,
                },
                dates[d],
            );
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn solar_anadhyayana_dvadashi(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    if !rule_names.contains("anadhyAyaH~dvAdazI-yOgaH") {
        return Ok(());
    }
    for (d, day) in dailies.iter().enumerate() {
        if ![4.0, 6.0, 8.0].contains(&day.lunar_month_index) {
            continue;
        }
        let tithi_today = day.sunrise_day_angas.tithis.first().map(|s| s.index).unwrap_or(0);
        let tithi_tomorrow = if d + 1 < dailies.len() {
            dailies[d + 1].sunrise_day_angas.tithis.first().map(|s| s.index).unwrap_or(0)
        } else {
            0
        };
        if tithi_today == 12 || tithi_tomorrow == 12 {
            for nak in [17, 22, 27] {
                assign_anga_intersection(
                    eph,
                    dailies,
                    dates,
                    collection,
                    ayanamsha,
                    pancha_jd_start,
                    pancha_jd_end,
                    "anadhyAyaH~dvAdazI-yOgaH",
                    &[(AngaKind::Nakshatra, &[nak]), (AngaKind::Tithi, &[12])],
                    day.jd_sunrise - 1.0,
                    day.jd_sunset + 2.0,
                )?;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn solar_vaarunii(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    if !rule_names.contains("vAruNI~trayOdazI") {
        return Ok(());
    }
    for d in core_start..core_end.min(dailies.len()) {
        let day = &dailies[d];
        if day.lunar_month_index != 12.0 {
            continue;
        }
        // Python tithi_at_sunrise is the sunrise tithi itself.
        let tithi_sunrise = day.lunar_tithi_index;
        let tithi_sunset = anga_at(eph, day.jd_sunset, ayanamsha, "tithi")?;
        if tithi_sunrise != 28 && tithi_sunset != 28 {
            continue;
        }
        if weekday_of(dates[d]) == 6 {
            let happened = assign_anga_intersection(
                eph,
                dailies,
                dates,
                collection,
                ayanamsha,
                pancha_jd_start,
                pancha_jd_end,
                "mahAmahAvAruNI~trayOdazI",
                &[
                    (AngaKind::Nakshatra, &[24]),
                    (AngaKind::Tithi, &[28]),
                    (AngaKind::Yoga, &[23]),
                ],
                day.jd_sunrise,
                day.jd_next_sunrise,
            )?;
            if !happened {
                assign_anga_intersection(
                    eph,
                    dailies,
                    dates,
                    collection,
                    ayanamsha,
                    pancha_jd_start,
                    pancha_jd_end,
                    "mahAvAruNI~trayOdazI",
                    &[(AngaKind::Nakshatra, &[24]), (AngaKind::Tithi, &[28])],
                    day.jd_sunrise,
                    day.jd_next_sunrise,
                )?;
            }
        } else {
            assign_anga_intersection(
                eph,
                dailies,
                dates,
                collection,
                ayanamsha,
                pancha_jd_start,
                pancha_jd_end,
                "vAruNI~trayOdazI",
                &[(AngaKind::Nakshatra, &[24]), (AngaKind::Tithi, &[28])],
                day.jd_sunrise,
                day.jd_next_sunrise,
            )?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn solar_mahamagha(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    if !rule_names.contains("mahAmaghOtsavaH") {
        return Ok(());
    }
    const SIMHA: i32 = 5;
    const KUMBHA: i32 = 11;
    const MAGHA: i32 = 10;
    const VRISHABHA: i32 = 2;
    let jupiter_finder = AngaSpanFinder::new(ayanamsha, graha_rashi(Body::Jupiter));
    let Some(jupiter_span) = jupiter_finder.find(eph, pancha_jd_start, pancha_jd_end, SIMHA)? else {
        return Ok(());
    };
    let mut jd1 = jupiter_span.jd_start.unwrap_or(pancha_jd_start);
    let mut jd2 = jupiter_span.jd_end.unwrap_or(pancha_jd_end);
    let sun_finder = AngaSpanFinder::new(ayanamsha, graha_rashi(Body::Sun));
    let Some(sun_span) = sun_finder.find(eph, jd1, jd2, KUMBHA)? else {
        return Ok(());
    };
    if let Some(s) = sun_span.jd_start {
        jd1 = s;
    }
    if let Some(e) = sun_span.jd_end {
        jd2 = e;
    }
    let nak_finder = AngaSpanFinder::new(ayanamsha, NAKSHATRA);
    let Some(magha_span) = nak_finder.find(eph, jd1, jd2, MAGHA)? else {
        return Ok(());
    };
    let jd_start = magha_span.jd_start.unwrap_or(jd1);
    let jd_end = magha_span.jd_end.unwrap_or(jd2);
    if jd_start >= jd_end {
        return Ok(());
    }
    let (Some(fday_start), Some(fday_end)) = (
        day_index_of_jd(dailies, jd_start),
        day_index_of_jd(dailies, jd_end),
    ) else {
        return Ok(());
    };
    let candidates: Vec<usize> = (fday_start..=fday_end).collect();
    let fday = if candidates.len() == 1 {
        candidates[0]
    } else {
        // Prefer the candidate day the yoga overlaps Vṛṣabha-lagna;
        // fall back to madhyāhna overlap, then lagna-best, then first.
        let best_by_overlap = |get_interval: &dyn Fn(usize) -> Option<(f64, f64)>| -> Option<(f64, usize)> {
            let mut best: Option<(f64, usize)> = None;
            for fday in &candidates {
                let Some((s, e)) = get_interval(*fday) else {
                    continue;
                };
                let overlap = jd_end.min(e) - jd_start.max(s);
                let cand = (overlap, *fday);
                // Python max() on (overlap, fday) tuples: ties go to
                // the larger fday.
                if best.map_or(true, |b| cand.0 > b.0 || (cand.0 == b.0 && cand.1 > b.1)) {
                    best = Some(cand);
                }
            }
            best
        };
        let vrishabha_interval = |fday: usize| -> Option<(f64, f64)> {
            let day = &dailies[fday];
            let mut lagna_start = day.jd_sunrise;
            for (lagna_id, lagna_end) in &day.lagna_data {
                if *lagna_id == VRISHABHA {
                    return Some((lagna_start, *lagna_end));
                }
                lagna_start = *lagna_end;
            }
            None
        };
        let madhyaahna_interval = |fday: usize| -> Option<(f64, f64)> {
            let m = &dailies[fday].periods.fifteen_fold_division.madhyaahna;
            Some((m.jd_start, m.jd_end))
        };
        let lagna_best = best_by_overlap(&vrishabha_interval);
        let madhyaahna_best = best_by_overlap(&madhyaahna_interval);
        if lagna_best.map_or(false, |b| b.0 > 0.0) {
            lagna_best.unwrap().1
        } else if let Some(b) = madhyaahna_best {
            b.1
        } else if let Some(b) = lagna_best {
            b.1
        } else {
            fday_start
        }
    };
    collection.add_instance(
        FestivalInstance {
            name: "mahAmaghOtsavaH".to_string(),
            jd_start: Some(jd_start),
            jd_end: Some(jd_end),
        },
        dates[fday],
    );
    Ok(())
}
