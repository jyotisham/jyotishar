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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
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

#[derive(Debug, Clone, PartialEq)]
pub struct GrahaDetailExtra {
    pub body: String,
    pub longitude: f64,
    pub latitude: f64,
    pub speed: f64,
    pub diameter: f64,
    pub diameter_trend: String,
    pub magnitude: f64,
    pub elongation: f64,
    pub elong_dir: String,
    pub nakshatra_index: i32,
    pub pada: i32,
    pub rashi_index: i32,
}

/// Extra occurrence data for ecliptic-assigner instances, rebuilt
/// into Python description-bearing instances by the shell.
#[derive(Debug, Clone, PartialEq)]
pub enum EclipticExtra {
    SolarEclipse {
        grasta: String,
        suff: String,
        is_cudamani: bool,
        magnitude: f64,
        retflag: i32,
        eclipse_type: String,
        greatest_jd: f64,
        jd_contact_start: f64,
        jd_contact_end: f64,
        nakshatra_index: i32,
        rashi_index: i32,
        niyama_start_jd: Option<f64>,
    },
    LunarEclipse {
        grasta: String,
        suff: String,
        is_cudamani: bool,
        magnitude: f64,
        retflag: i32,
        eclipse_type: String,
        greatest_jd: f64,
        jd_contact_start: f64,
        jd_contact_end: f64,
        nakshatra_index: i32,
        rashi_index: i32,
        niyama_start_jd: Option<f64>,
    },
    GrahaYuddha {
        graha1: String,
        graha2: String,
        winner: String,
        loser: String,
        separation: f64,
        disc_separation: f64,
        details: [GrahaDetailExtra; 2],
    },
    Maudhya {
        /// astamaya | udaya | vardhakya-prArambha | vardhakya-samApanam
        /// | balya-prArambha | balya-samApanam
        kind: String,
        graha: String,
        direction_sa: Option<String>,
        days: Option<i64>,
        detail: GrahaDetailExtra,
    },
    Transition {
        rashi1: i32,
        rashi2: i32,
    },
    Pushkara {
        rashi_index: i32,
        role: String,
        stage: String,
    },
}

/// Per-day instances in insertion order (Python dict semantics:
/// assignment to an existing key keeps its original position).
/// TSV festival-title joining depends on this order.
#[derive(Debug, Default, Clone)]
pub struct DayInstances(pub Vec<(String, FestivalInstance)>);

impl DayInstances {
    pub fn insert(&mut self, name: String, inst: FestivalInstance) {
        if let Some(slot) = self.0.iter_mut().find(|(n, _)| *n == name) {
            slot.1 = inst;
        } else {
            self.0.push((name, inst));
        }
    }
    pub fn remove(&mut self, name: &str) -> Option<FestivalInstance> {
        let pos = self.0.iter().position(|(n, _)| n == name)?;
        Some(self.0.remove(pos).1)
    }
    pub fn get(&self, name: &str) -> Option<&FestivalInstance> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }
    pub fn contains_key(&self, name: &str) -> bool {
        self.0.iter().any(|(n, _)| n == name)
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.iter().map(|(n, _)| n)
    }
    pub fn values(&self) -> impl Iterator<Item = &FestivalInstance> {
        self.0.iter().map(|(_, v)| v)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&String, &FestivalInstance)> {
        self.0.iter().map(|(n, v)| (n, v))
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Default, Clone)]
pub struct FestivalCollection {
    pub instances_by_date: BTreeMap<CivilDate, DayInstances>,
    pub id_to_days: BTreeMap<String, BTreeSet<CivilDate>>,
    /// (date, cleaned id) touched by add_instance since last clear —
    /// used by serve to distinguish assigner-written instances from
    /// untouched seeds (tithi phase).
    pub touched: HashSet<(CivilDate, String)>,
    /// Ecliptic-assigner extras keyed by (date, cleaned id).
    pub extras: BTreeMap<(CivilDate, String), EclipticExtra>,
    /// Festival ordinals from assign_festival_numbers, keyed alike.
    pub ordinals: BTreeMap<(CivilDate, String), i64>,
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
        self.touched.insert((date, inst.name.clone()));
        self.extras.remove(&(date, inst.name.clone()));
        self.ordinals.remove(&(date, inst.name.clone()));
        self.instances_by_date
            .entry(date)
            .or_default()
            .insert(inst.name.clone(), inst.clone());
        self.id_to_days.entry(inst.name).or_default().insert(date);
    }

    pub fn add_instance_with_extra(
        &mut self,
        inst: FestivalInstance,
        date: CivilDate,
        extra: EclipticExtra,
    ) {
        let cleaned = clean_id(&inst.name);
        self.add_instance(inst, date);
        self.extras.insert((date, cleaned), extra);
    }

    pub fn clear_touched(&mut self) {
        self.touched.clear();
    }

    /// Snapshot of (date, id) pairs currently present.
    pub fn present_pairs(&self) -> HashSet<(CivilDate, String)> {
        let mut out = HashSet::new();
        for (date, day_map) in &self.instances_by_date {
            for id in day_map.keys() {
                out.insert((*date, id.clone()));
            }
        }
        out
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
                self.extras.remove(&(d, fest_id.to_string()));
                self.ordinals.remove(&(d, fest_id.to_string()));
            }
        }
    }

    pub fn delete_festival_date(&mut self, fest_id: &str, date: CivilDate) {
        // Python always pops the instance on that date, and drops the
        // id entry entirely when its day set becomes empty.
        if let Some(day_map) = self.instances_by_date.get_mut(&date) {
            day_map.remove(fest_id);
        }
        self.extras.remove(&(date, fest_id.to_string()));
        self.ordinals.remove(&(date, fest_id.to_string()));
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
    TithiPada,
    Nakshatra,
    NakshatraPada,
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
        AngaKind::TithiPada => crate::zodiac::TITHI_PADA,
        AngaKind::Nakshatra => NAKSHATRA,
        AngaKind::NakshatraPada => crate::zodiac::NAKSHATRA_PADA,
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

// ---------------------------------------------------------------------------
// Rule loading + the TOML-driven rule-lookup engine (port of
// festival/rules loading and applier/rule_repo_based).  Descriptions
// and transliteration stay Python-side; Rust needs only timing.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum IntOrList {
    Single(i64),
    List(Vec<i64>),
}

impl IntOrList {
    pub fn vec(&self) -> Vec<i64> {
        match self {
            IntOrList::Single(v) => vec![*v],
            IntOrList::List(v) => v.clone(),
        }
    }
    pub fn single(&self) -> Option<i64> {
        match self {
            IntOrList::Single(v) => Some(*v),
            IntOrList::List(v) => v.first().copied(),
        }
    }
    pub fn contains(&self, x: i64) -> bool {
        self.vec().contains(&x)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AngaNumVal {
    Int(i64),
    Str(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AngaSpec {
    pub anga_type: String,
    pub numbers: Vec<AngaNumVal>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VaaraVal {
    Index(i32),
    Name(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Timing {
    pub month_type: Option<String>,
    pub month_number: Option<IntOrList>,
    pub adhika_maasa_handling: Option<String>,
    pub anga_type: Option<String>,
    pub anga_number: Option<i64>,
    pub kaala: Option<String>,
    pub priority: Option<String>,
    pub year_start: Option<i64>,
    pub year_start_era: Option<String>,
    pub anchor_festival_id: Option<String>,
    pub offset: Option<i64>,
    pub intersection_groups: Option<Vec<Vec<AngaSpec>>>,
    pub window: Option<String>,
    pub vaara: Option<VaaraVal>,
    pub angas: Option<Vec<AngaSpec>>,
    pub nirnaya: Option<String>,
    pub nirnaya_options: Option<toml::Value>,
    pub julian_handling: Option<String>,
}

impl Timing {
    pub fn kaala(&self) -> &str {
        self.kaala.as_deref().unwrap_or("सूर्योदयः")
    }
    pub fn priority(&self) -> &str {
        self.priority.as_deref().unwrap_or("puurvaviddha")
    }
    pub fn window(&self) -> &str {
        self.window.as_deref().unwrap_or("full_period")
    }
    pub fn adhika_handling(&self) -> Option<&str> {
        if self.month_type.as_deref() == Some("lunar_month") {
            Some(
                self.adhika_maasa_handling
                    .as_deref()
                    .unwrap_or("nija_only"),
            )
        } else {
            self.adhika_maasa_handling.as_deref()
        }
    }
    pub fn is_lunar(&self) -> bool {
        self.month_type.as_deref() == Some("lunar_month")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub id: String,
    pub timing: Option<Timing>,
    /// `[names]` lang -> [roman/devanagari name strings] as in the
    /// rule file (None when the file has no names table).
    pub names: Option<std::collections::BTreeMap<String, Vec<String>>>,
    /// Description texts by language (frontmatter `[description]`
    /// overridden/extended by `## Description (lang)` body sections).
    pub description: std::collections::BTreeMap<String, String>,
    pub shlokas: Option<String>,
    pub references_primary: Option<Vec<String>>,
    pub references_secondary: Option<Vec<String>>,
    pub tags: Vec<String>,
    pub image: Option<String>,
    /// Path relative to the repo (rules) root, '/' separators.
    pub path_rel: String,
    /// Repo name (rules-dir basename) for URL construction.
    pub repo_name: String,
    /// Julian-handling applied at load ("converted to Gregorian" etc.).
    pub julian_handling: Option<String>,
}

pub fn shift_heading_levels(content: &str, delta: i32) -> String {
    let mut out = String::with_capacity(content.len());
    let mut in_fence = false;
    for line in content.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if !in_fence && trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|c| *c == '#').count();
            let rest = &trimmed[level..];
            if rest.starts_with(' ') || rest.is_empty() {
                let new_level = (level as i32 + delta).clamp(1, 6);
                out.push_str(&"#".repeat(new_level as usize));
                out.push_str(rest);
                continue;
            }
        }
        out.push_str(line);
    }
    out
}

fn unmarkdownify_linebreaks(text: &str) -> String {
    text.replace("\r\n", "\n")
        .trim()
        .split('\n')
        .map(|l| l.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_bullet_list(text: &str) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    for line in text.replace("\r\n", "\n").split('\n') {
        let stripped = line.trim();
        if stripped.is_empty() {
            continue;
        }
        let is_bullet = (stripped.starts_with("- ") || stripped.starts_with("* "))
            && stripped.len() > 2;
        if is_bullet {
            items.push(stripped[2..].trim().to_string());
        } else if let Some(last) = items.last_mut() {
            last.push('\n');
            last.push_str(stripped);
        } else {
            items.push(stripped.to_string());
        }
    }
    items
}

/// Parse `## Section` body sections from a festival .md body (after
/// frontmatter), returning (title, body) pairs in order.
fn split_h2_sections(body: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut current: Option<(String, String)> = None;
    for line in body.split_inclusive('\n') {
        let t = line.trim_end_matches(['\n', '\r']);
        if t.starts_with("## ") && !t.starts_with("###") {
            if let Some((title, text)) = current.take() {
                sections.push((title, text));
            }
            current = Some((t[3..].trim().trim_end_matches('#').trim().to_string(), String::new()));
        } else if let Some((_, text)) = current.as_mut() {
            text.push_str(line);
        }
    }
    if let Some((title, text)) = current {
        sections.push((title, text));
    }
    sections
}

/// `vaara` name/index resolution (rules.VAARA_NAME_TO_INDEX), 1=Sunday.
pub fn resolve_vaara_index(v: &VaaraVal) -> Result<i32, String> {
    Ok(match v {
        VaaraVal::Index(i) => *i,
        VaaraVal::Name(s) => {
            let key = s.trim().to_lowercase();
            match key.as_str() {
                "bhanu" => 1,
                "indu" | "soma" => 2,
                "bhauma" | "maggala" | "mangala" => 3,
                "budha" | "saumya" => 4,
                "guru" => 5,
                "bhrgu" | "bhrigu" | "zukra" | "shukra" => 6,
                "zani" | "shani" | "sthira" => 7,
                _ => return Err(format!("unrecognized vaara name {s:?}")),
            }
        }
    })
}

fn toml_str<'a>(t: &'a toml::map::Map<String, toml::Value>, k: &str) -> Option<String> {
    t.get(k).and_then(|v| v.as_str()).map(|s| s.to_string())
}

fn toml_int_or_list(v: &toml::Value) -> Option<IntOrList> {
    if let Some(i) = v.as_integer() {
        Some(IntOrList::Single(i))
    } else if let Some(a) = v.as_array() {
        let mut out = Vec::new();
        for x in a {
            out.push(x.as_integer()?);
        }
        Some(IntOrList::List(out))
    } else {
        None
    }
}

fn parse_anga_specs(arr: &[toml::Value]) -> Vec<AngaSpec> {
    let mut out = Vec::new();
    for item in arr {
        let Some(t) = item.as_table() else { continue };
        let Some(anga_type) = toml_str(t, "anga_type") else {
            continue;
        };
        let mut numbers = Vec::new();
        if let Some(n) = t.get("anga_number") {
            match n {
                toml::Value::Integer(i) => numbers.push(AngaNumVal::Int(*i)),
                toml::Value::String(s) => numbers.push(AngaNumVal::Str(s.clone())),
                toml::Value::Array(a) => {
                    for x in a {
                        match x {
                            toml::Value::Integer(i) => numbers.push(AngaNumVal::Int(*i)),
                            toml::Value::String(s) => numbers.push(AngaNumVal::Str(s.clone())),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        out.push(AngaSpec { anga_type, numbers });
    }
    out
}

fn parse_timing(v: &toml::Value) -> Option<Timing> {
    let t = v.as_table()?;
    let intersection_groups = t.get("intersection_groups").and_then(|g| g.as_array()).map(|groups| {
        groups
            .iter()
            .filter_map(|g| g.as_table())
            .map(|gt| {
                gt.get("angas")
                    .and_then(|a| a.as_array())
                    .map(|a| parse_anga_specs(a))
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
    });
    let angas = t
        .get("angas")
        .and_then(|a| a.as_array())
        .map(|a| parse_anga_specs(a));
    let vaara = t.get("vaara").map(|v| match v {
        toml::Value::Integer(i) => VaaraVal::Index(*i as i32),
        toml::Value::String(s) => VaaraVal::Name(s.clone()),
        _ => VaaraVal::Name(String::new()),
    });
    Some(Timing {
        month_type: toml_str(t, "month_type"),
        month_number: t.get("month_number").and_then(toml_int_or_list),
        adhika_maasa_handling: toml_str(t, "adhika_maasa_handling"),
        anga_type: toml_str(t, "anga_type"),
        anga_number: t.get("anga_number").and_then(|v| v.as_integer()),
        kaala: toml_str(t, "kaala"),
        priority: toml_str(t, "priority"),
        year_start: t.get("year_start").and_then(|v| v.as_integer()),
        year_start_era: toml_str(t, "year_start_era"),
        anchor_festival_id: toml_str(t, "anchor_festival_id"),
        offset: t.get("offset").and_then(|v| v.as_integer()),
        intersection_groups,
        window: toml_str(t, "window"),
        vaara,
        angas,
        nirnaya: toml_str(t, "nirnaya"),
        nirnaya_options: t.get("nirnaya_options").cloned(),
        julian_handling: toml_str(t, "julian_handling"),
    })
}

fn collect_files(dir: &Path, ext: &str, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, ext, out);
        } else if path.extension().map_or(false, |e| e == ext) {
            out.push(path);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_event_value(
    v: &toml::Value,
    julian_to_gregorian: bool,
    body: Option<&str>,
    path_rel: &str,
    repo_name: &str,
) -> Option<Rule> {
    let t = v.as_table()?;
    if t.get("jsonClass").and_then(|x| x.as_str()) != Some("HinduCalendarEvent") {
        return None;
    }
    let id = toml_str(t, "id")?;
    let names = t.get("names").and_then(|n| n.as_table()).map(|nt| {
        let mut out = std::collections::BTreeMap::new();
        for (lang, v) in nt {
            if let Some(arr) = v.as_array() {
                out.insert(
                    lang.clone(),
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect(),
                );
            }
        }
        out
    });
    let mut timing = t.get("timing").and_then(parse_timing);
    let mut julian_handling_applied: Option<String> = None;
    if let Some(tm) = timing.as_mut() {
        if tm.month_type.as_deref() == Some("julian") {
            julian_handling_applied = Some(
                if julian_to_gregorian {
                    "converted to Gregorian"
                } else {
                    "treated as Gregorian"
                }
                .to_string(),
            );
            if julian_to_gregorian {
                if let (Some(y), Some(m), Some(d)) = (
                    tm.year_start,
                    tm.month_number.as_ref().and_then(|mm| mm.single()),
                    tm.anga_number,
                ) {
                    let (_gy, gm, gd) = julian_calendar_to_gregorian(y, m, d);
                    tm.month_number = Some(IntOrList::Single(gm));
                    tm.anga_number = Some(gd);
                    tm.month_type = Some("gregorian".to_string());
                }
            } else {
                tm.month_type = Some("gregorian".to_string());
            }
            tm.julian_handling = julian_handling_applied.clone();
        }
    }
    // Content fields (frontmatter first, body sections override).
    let mut description: std::collections::BTreeMap<String, String> = Default::default();
    if let Some(dt) = t.get("description").and_then(|x| x.as_table()) {
        for (lang, val) in dt {
            if let Some(s) = val.as_str() {
                description.insert(lang.clone(), s.to_string());
            }
        }
    }
    let mut shlokas = toml_str(t, "shlokas");
    let mut references_primary = t
        .get("references_primary")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect::<Vec<_>>()
        });
    let mut references_secondary = t
        .get("references_secondary")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect::<Vec<_>>()
        });
    let tags = t
        .get("tags")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let image = toml_str(t, "image");
    if let Some(body_text) = body {
        for (heading, section_body) in split_h2_sections(body_text) {
            let lower = heading.to_lowercase();
            if lower == "timing" || lower == "comments" {
                continue;
            }
            if lower.starts_with("description") {
                // Heading like "Description (en)".
                if let Some(open) = heading.find('(') {
                    if let Some(close) = heading.find(')') {
                        if close > open + 1 {
                            let lang = heading[open + 1..close].trim().to_string();
                            let unfolded = shift_heading_levels(section_body.trim(), -1);
                            let unfolded = unfolded.trim();
                            if !unfolded.is_empty() {
                                description.insert(lang, unfolded.to_string());
                            }
                        }
                    }
                }
                continue;
            }
            if lower == "shlokas" {
                let parsed = unmarkdownify_linebreaks(&section_body);
                if !parsed.is_empty() {
                    shlokas = Some(parsed);
                }
                continue;
            }
            if lower == "references" {
                // Subsections ### Primary / ### Secondary.
                let mut subs: Vec<(String, String)> = Vec::new();
                let mut cur: Option<(String, String)> = None;
                let mut has_subs = false;
                for line in section_body.split_inclusive('\n') {
                    let lt = line.trim_end_matches(['\n', '\r']);
                    if lt.starts_with("### ") {
                        has_subs = true;
                        if let Some((t2, b2)) = cur.take() {
                            subs.push((t2, b2));
                        }
                        cur = Some((lt[4..].trim().to_string(), String::new()));
                    } else if let Some((_, text)) = cur.as_mut() {
                        text.push_str(line);
                    }
                }
                if let Some((t2, b2)) = cur.take() {
                    subs.push((t2, b2));
                }
                if has_subs {
                    for (title, sub_body) in subs {
                        let items = parse_bullet_list(&sub_body);
                        if items.is_empty() {
                            continue;
                        }
                        match title.to_lowercase().as_str() {
                            "primary" => references_primary = Some(items),
                            "secondary" => references_secondary = Some(items),
                            _ => {}
                        }
                    }
                } else {
                    let items = parse_bullet_list(&section_body);
                    if !items.is_empty() {
                        references_primary = Some(items);
                    }
                }
            }
        }
    }
    Some(Rule {
        id,
        timing,
        names,
        description,
        shlokas,
        references_primary,
        references_secondary,
        tags,
        image,
        path_rel: path_rel.to_string(),
        repo_name: repo_name.to_string(),
        julian_handling: julian_handling_applied,
    })
}

fn stem_of(p: &std::path::Path) -> std::path::PathBuf {
    p.with_extension("")
}

/// Load festival rules from adyatithi-style directories (Python
/// `get_festival_rules_map` per repo, unioned with later dirs winning
/// on duplicate ids, as `RulesCollection.name_to_rule.update` does).
/// `.md` files (TOML `+++` frontmatter, jsonClass filter) win over
/// same-stem `.toml` files.  With `julian_to_gregorian`, julian
/// month-day rules are converted (month_number/anga_number become the
/// Gregorian month/day of that Julian-calendar date in year_start).
pub fn load_rules(dirs: &[String], julian_to_gregorian: bool) -> Result<Vec<Rule>, String> {
    load_rules_filtered(dirs, julian_to_gregorian, None)
}

/// Like load_rules, but skips files whose path contains
/// `exclude_path_substr` (used for the tropical-ayanAdi/viSuvAdi
/// repo pair, which duplicate rule ids across the two repos:
/// filtering must happen before id dedup, at load time).
pub fn load_rules_filtered(
    dirs: &[String],
    julian_to_gregorian: bool,
    exclude_path_substr: Option<&str>,
) -> Result<Vec<Rule>, String> {
    let mut rules: Vec<Rule> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    let mut insert = |rule: Rule, rules: &mut Vec<Rule>| {
        if let Some(&i) = positions.get(&rule.id) {
            rules[i] = rule;
        } else {
            positions.insert(rule.id.clone(), rules.len());
            rules.push(rule);
        }
    };
    for dir in dirs {
        let base = Path::new(dir);
        let mut md_files = Vec::new();
        collect_files(base, "md", &mut md_files);
        md_files.sort();
        let mut loaded_stems: HashSet<std::path::PathBuf> = HashSet::new();
        for path in &md_files {
            if let Some(excl) = exclude_path_substr {
                if path.to_string_lossy().contains(excl) {
                    continue;
                }
            }
            let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if fname == "_index.md" || fname == "README.md" {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(path) else {
                continue;
            };
            let Some(front) = extract_frontmatter(&text) else {
                continue;
            };
            let Ok(value) = front.parse::<toml::Value>() else {
                continue;
            };
            let body_text = extract_body(&text).unwrap_or("");
            let rel = path
                .strip_prefix(base)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| path.to_string_lossy().to_string());
            let repo_name = base
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if let Some(rule) = parse_event_value(&value, julian_to_gregorian, Some(body_text), &rel, &repo_name) {
                insert(rule, &mut rules);
                loaded_stems.insert(stem_of(path));
            }
        }
        let mut toml_files = Vec::new();
        collect_files(base, "toml", &mut toml_files);
        toml_files.sort();
        for path in &toml_files {
            if loaded_stems.contains(&stem_of(path)) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(path) else {
                continue;
            };
            let Ok(value) = text.parse::<toml::Value>() else {
                continue;
            };
            let rel = path
                .strip_prefix(base)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| path.to_string_lossy().to_string());
            let repo_name = base
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if let Some(rule) = parse_event_value(&value, julian_to_gregorian, None, &rel, &repo_name) {
                insert(rule, &mut rules);
            }
        }
    }
    Ok(rules)
}

fn extract_body(text: &str) -> Option<&str> {
    let rest = text
        .strip_prefix("+++\r\n")
        .or_else(|| text.strip_prefix("+++\n"))?;
    let end = rest.find("\n+++")?;
    let after = &rest[end + 4..];
    Some(after.strip_prefix('\n').unwrap_or(after))
}

fn extract_frontmatter(text: &str) -> Option<String> {
    let rest = text
        .strip_prefix("+++\r\n")
        .or_else(|| text.strip_prefix("+++\n"))?;
    let end = rest.find("\n+++")?;
    Some(rest[..end].to_string())
}

/// Proleptic Julian-calendar date -> JDN (Richards/F&F forms; anchored
/// at Julian -4712-01-01 = JDN 0 and Julian 2000-01-01 = JDN 2451558).
fn julian_jdn(y: i64, m: i64, d: i64) -> i64 {
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = y_adj.div_euclid(4);
    let yoe = y_adj - era * 4;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + doy;
    era * 1461 + doe + 1721118
}

pub fn julian_calendar_to_gregorian(y: i64, m: i64, d: i64) -> (i64, i64, i64) {
    let jdn = julian_jdn(y, m, d);
    let (gy, gm, gd, _) = crate::time::jd_to_gregorian(jdn as f64);
    (gy, gm, gd)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RuleLookupOptions {
    pub aparaahna_as_second_half: bool,
    pub prefer_eight_fold: bool,
}

fn kind_from_str(s: &str) -> Option<AngaKind> {
    Some(match s {
        "tithi" => AngaKind::Tithi,
        "tithi_pada" => AngaKind::TithiPada,
        "nakshatra" => AngaKind::Nakshatra,
        "nakshatra_pada" => AngaKind::NakshatraPada,
        "rashi" => AngaKind::RashiMoon,
        "yoga" => AngaKind::Yoga,
        "yoga_pada" => AngaKind::YogaPada,
        "karana" => AngaKind::Karana,
        "vaara" => AngaKind::Vara,
        "solar_nakshatra" => AngaKind::SolarNaksh,
        "solar_nakshatra_pada" => AngaKind::SolarNakshPada,
        _ => return None,
    })
}

fn resolve_anga_numbers(spec: &AngaSpec) -> Result<Vec<i32>, String> {
    let mut out = Vec::new();
    for n in &spec.numbers {
        match n {
            AngaNumVal::Int(i) => out.push(*i as i32),
            AngaNumVal::Str(s) => {
                if spec.anga_type == "vaara" {
                    out.push(resolve_vaara_index(&VaaraVal::Name(s.clone()))?);
                } else {
                    return Err(format!("non-integer anga_number {s:?} for {}", spec.anga_type));
                }
            }
        }
    }
    Ok(out)
}

/// Spans of `kind` over the day's sunrise-day (computed via finder
/// for kinds not stored in DayAngas).
fn spans_for_kind(
    eph: &Ephemeris,
    day: &DailyPanchaanga,
    kind: AngaKind,
    ayanamsha: Ayanamsha,
) -> Result<Vec<crate::zodiac::AngaSpan>, String> {
    let a = &day.sunrise_day_angas;
    Ok(match kind {
        AngaKind::Tithi => a.tithis.clone(),
        AngaKind::Nakshatra => a.nakshatras.clone(),
        AngaKind::Yoga => a.yogas.clone(),
        AngaKind::Karana => a.karanas.clone(),
        AngaKind::RashiMoon => a.rashis.clone(),
        AngaKind::SolarNaksh => a.solar_nakshatras.clone(),
        AngaKind::Vara => Vec::new(),
        _ => {
            let finder = AngaSpanFinder::new(ayanamsha, anga_type_of(kind).unwrap());
            finder.get_all_angas_in_period(eph, day.jd_sunrise, day.jd_next_sunrise)?
        }
    })
}

/// Port of DayAngas.get_anga_spans_in_interval (exact conditions).
fn spans_in_interval(
    spans: &[crate::zodiac::AngaSpan],
    iv_start: f64,
    iv_end: f64,
) -> Vec<crate::zodiac::AngaSpan> {
    let mut out = Vec::new();
    for span in spans {
        if span.jd_end.map_or(false, |e| e < iv_start) {
            continue;
        } else if span.jd_start.map_or(false, |s| s >= iv_start && s <= iv_end) {
            out.push(*span);
        } else if span.jd_end.map_or(false, |e| e >= iv_start && e <= iv_end) {
            out.push(*span);
        } else if (span.jd_start.is_none() || span.jd_start.unwrap() <= iv_start)
            && (span.jd_end.is_none() || span.jd_end.unwrap() >= iv_end)
        {
            out.push(*span);
        } else if span.jd_start.map_or(false, |s| s > iv_end) {
            break;
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
struct Boundary {
    start: i32,
    end: i32,
    jd_start: f64,
    jd_end: f64,
}

/// Boundary angas of `kind` touching `kaala` on `day` (port of
/// get_2_day_interval_boundary_angas for one day, incl. the
/// प्राक्तनारुणोदयः special span recomputation).
fn boundary_angas(
    eph: &Ephemeris,
    day: &DailyPanchaanga,
    kaala_raw: &str,
    kind: AngaKind,
    ayanamsha: Ayanamsha,
    opts: &RuleLookupOptions,
) -> Result<Option<Boundary>, String> {
    let Some(iv) = day.interval_by_name(kaala_raw, opts.aparaahna_as_second_half, opts.prefer_eight_fold) else {
        return Ok(None);
    };
    let spans = if kaala_raw == "प्राक्तनारुणोदयः"
        && matches!(kind, AngaKind::Tithi | AngaKind::Nakshatra | AngaKind::Yoga)
    {
        let finder = AngaSpanFinder::new(ayanamsha, anga_type_of(kind).unwrap());
        finder.get_all_angas_in_period(eph, day.jd_sunrise - 0.2, day.jd_next_sunrise)?
    } else {
        spans_for_kind(eph, day, kind, ayanamsha)?
    };
    let filtered = spans_in_interval(&spans, iv.jd_start, iv.jd_end);
    match (filtered.first(), filtered.last()) {
        (Some(f), Some(l)) => Ok(Some(Boundary {
            start: f.index,
            end: l.index,
            jd_start: iv.jd_start,
            jd_end: iv.jd_end,
        })),
        _ => Ok(None),
    }
}

fn anga_offset(index: i32, delta: i32, num: i32) -> i32 {
    (index - 1 + delta).rem_euclid(num) + 1
}

fn anga_gt(a: i32, b: i32, num: i32) -> bool {
    crate::zodiac::anga_sub_signed(a, b, num) > 0
}
fn anga_ge(a: i32, b: i32, num: i32) -> bool {
    crate::zodiac::anga_sub_signed(a, b, num) >= 0
}
fn anga_lt(a: i32, b: i32, num: i32) -> bool {
    crate::zodiac::anga_sub_signed(a, b, num) < 0
}

fn decide_paraviddha(b0: &Boundary, b1: &Boundary, target: i32, num: i32, kaala_raw: &str) -> Option<usize> {
    let prev = anga_offset(target, -1, num);
    let next = anga_offset(target, 1, num);
    if (b0.end == target && b1.end == target) || (b1.start == target && b1.end == target) {
        Some(1)
    } else if b0.start == target && b0.end == target && b1.start == target {
        Some(if kaala_raw == "प्रातः" { 0 } else { 1 })
    } else if b0.start == target && b0.end == target {
        Some(0)
    } else if b0.end == target && b1.start != target {
        Some(0)
    } else if b1.start == target {
        Some(if kaala_raw == "प्रातः" { 0 } else { 1 })
    } else if b0.start == target && b0.end == next {
        if kaala_raw == "अपराह्णः" {
            Some(0)
        } else {
            None
        }
    } else if b0.end == prev && b1.start == next {
        Some(0)
    } else {
        None
    }
}

fn decide_puurvaviddha(b0: &Boundary, b1: &Boundary, target: i32, num: i32, kaala_raw: &str) -> Option<usize> {
    let prev = anga_offset(target, -1, num);
    let next = anga_offset(target, 1, num);
    if anga_ge(b0.start, target, num) || anga_ge(b0.end, target, num) {
        Some(0)
    } else if b1.start == target || b1.end == target {
        Some(1)
    } else if b0.end == prev && b1.start == next {
        // priority_decision d_offset_map, keyed by raw kaala name.
        Some(match kaala_raw {
            "सूर्योदयः" | "sunrise" | "चन्द्रोदयः" | "moonrise" | "पूर्वाह्णः" | "प्रातः"
            | "साङ्गवः" | "चैत्रः" => 0,
            "मध्याह्नः" | "मध्याह्नः~(त्रेधा)" | "अपराह्णः" | "सायाह्नः" | "मध्यरात्रिः"
            | "रात्रिमानम्" | "सूर्यास्तमयः" | "sunset" | "प्रदोषः" | "पूर्वरात्रिः~(त्रेधा)"
            | "निशीथः" | "प्राक्तनारुणोदयः" => 1,
            _ => return None,
        })
    } else {
        None
    }
}

fn compare_vyaapti_duration(
    eph: &Ephemeris,
    b0: &Boundary,
    b1: &Boundary,
    target: i32,
    kind: AngaKind,
    kaala_raw: &str,
    ayanamsha: Ayanamsha,
) -> Result<usize, String> {
    if kaala_raw == "अपराह्णः"
        && b0.start == target
        && b0.end == target
        && b1.start == target
        && b1.end == target
    {
        return Ok(1);
    }
    let finder = AngaSpanFinder::new(ayanamsha, anga_type_of(kind).unwrap());
    let span = finder.find(eph, b0.jd_start, b1.jd_end, target)?;
    let (Some(span),) = (span,) else {
        return Ok(0);
    };
    let anga_start = span.jd_start.unwrap_or(b0.jd_start);
    let anga_end = span.jd_end.unwrap_or(b1.jd_end);
    let vyapti_0 = (b0.jd_end - anga_start).max(0.0);
    let vyapti_1 = (anga_end - b1.jd_start).max(0.0);
    Ok(if vyapti_1 > vyapti_0 { 1 } else { 0 })
}

fn decide_vyaapti(
    eph: &Ephemeris,
    b0: &Boundary,
    b1: &Boundary,
    target: i32,
    num: i32,
    kind: AngaKind,
    kaala_raw: &str,
    ayanamsha: Ayanamsha,
) -> Result<Option<usize>, String> {
    let q = target;
    if anga_gt(b0.start, q, num) {
        return Ok(None);
    } else if anga_gt(b0.end, q, num) {
        return Ok(Some(0));
    } else if b0.start == q && b0.end == q && anga_gt(b1.end, q, num) {
        return Ok(Some(0));
    } else if b0.end == q && anga_gt(b1.start, q, num) {
        return Ok(Some(0));
    } else if b1.start == q && b1.end == q {
        if b0.start == q && b0.end == q {
            return Ok(Some(compare_vyaapti_duration(
                eph, b0, b1, target, kind, kaala_raw, ayanamsha,
            )?));
        }
        return Ok(Some(1));
    } else if anga_lt(b0.end, q, num) && anga_ge(b1.start, q, num) {
        return Ok(Some(1));
    } else if b0.end == q && b1.start == q {
        return Ok(Some(compare_vyaapti_duration(
            eph, b0, b1, target, kind, kaala_raw, ayanamsha,
        )?));
    }
    Ok(None)
}

fn decide_priority(
    eph: &Ephemeris,
    b0: &Boundary,
    b1: &Boundary,
    target: i32,
    num: i32,
    kind: AngaKind,
    kaala_raw: &str,
    priority: &str,
    ayanamsha: Ayanamsha,
) -> Result<Option<usize>, String> {
    Ok(match priority {
        "paraviddha" => decide_paraviddha(b0, b1, target, num, kaala_raw),
        "puurvaviddha" => decide_puurvaviddha(b0, b1, target, num, kaala_raw),
        "vyaapti" => decide_vyaapti(eph, b0, b1, target, num, kind, kaala_raw, ayanamsha)?,
        _ => return Err(format!("unknown priority {priority:?}")),
    })
}

/// (month, day-of-month, month transition jd) of a day under a month
/// system: "lunar_month" | "sidereal_solar_month" | "tropical" |
/// "gregorian" (civil date from `dates`).
fn day_month_day_trans(
    day: &DailyPanchaanga,
    date: CivilDate,
    month_type: &str,
) -> (f64, i32, Option<f64>) {
    match month_type {
        "lunar_month" => (day.lunar_month_index, day.lunar_tithi_index, None),
        "sidereal_solar_month" => (
            day.solar_month_at_sunset as f64,
            day.solar_day_at_sunset,
            day.solar_month_transition_jd,
        ),
        "tropical" | "tropical_month" => (
            day.tropical_month_at_sunset as f64,
            day.tropical_day_at_sunset,
            day.tropical_month_transition_jd,
        ),
        _ => (date.1 as f64, date.2 as i32, None),
    }
}

fn transits_after_sunrise(
    day: &DailyPanchaanga,
    date: CivilDate,
    month_type: &str,
) -> Option<f64> {
    if month_type != "sidereal_solar_month" && month_type != "tropical" && month_type != "tropical_month" {
        return None;
    }
    let (_, mday, trans) = day_month_day_trans(day, date, month_type);
    match trans {
        Some(t) if mday == 1 && t > day.jd_sunrise => Some(t),
        _ => None,
    }
}

/// Month current at the kaala's start (solar systems; _month_at_kaala).
fn month_at_kaala(
    day: &DailyPanchaanga,
    date: CivilDate,
    month_type: &str,
    kaala_raw: &str,
    opts: &RuleLookupOptions,
) -> Result<f64, String> {
    let (month, _, _) = day_month_day_trans(day, date, month_type);
    let Some(transit) = transits_after_sunrise(day, date, month_type) else {
        return Ok(month);
    };
    let Some(iv) = day.interval_by_name(kaala_raw, opts.aparaahna_as_second_half, opts.prefer_eight_fold) else {
        return Ok(month);
    };
    if transit > iv.jd_start {
        Ok((month - 2.0).rem_euclid(12.0) + 1.0)
    } else {
        Ok(month)
    }
}

fn month_matches(
    day: &DailyPanchaanga,
    date: CivilDate,
    month_type: Option<&str>,
    month_number: &Option<IntOrList>,
) -> bool {
    let Some(mn) = month_number else {
        return true;
    };
    let months = mn.vec();
    if months.contains(&0) {
        return true;
    }
    let Some(mt) = month_type else {
        return true;
    };
    let (m, _, _) = day_month_day_trans(day, date, mt);
    months.iter().any(|x| *x as f64 == m)
}

fn check_lunar_month_match(fday_month: f64, tm: &Timing, collection: &FestivalCollection, fest_id: &str) -> bool {
    let mn = tm.month_number.as_ref().and_then(|m| m.single()).unwrap_or(0) as f64;
    match tm.adhika_handling().unwrap_or("nija_only") {
        "adhika_and_nija" => fday_month == mn - 0.5 || fday_month == mn || mn == 0.0,
        "adhika_only" => {
            fday_month.fract() != 0.0 && (fday_month == mn || mn == 0.0)
        }
        "adhika_if_exists" => {
            fday_month == mn - 0.5 && collection.days_of(fest_id).is_empty()
        }
        "nija_only" => fday_month == mn || mn == 0.0,
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn should_assign_festival(
    collection: &FestivalCollection,
    day: &DailyPanchaanga,
    date: CivilDate,
    rule: &Rule,
    opts: &RuleLookupOptions,
) -> Result<bool, String> {
    let tm = rule.timing.as_ref().unwrap();
    if collection.days_of(&rule.id).contains(&date) {
        return Ok(false);
    }
    let month_type = tm.month_type.as_deref().unwrap_or("");
    let (fmonth, fmonth_day, _) = day_month_day_trans(day, date, month_type);
    let month_match = if tm.is_lunar() {
        check_lunar_month_match(fmonth, tm, collection, &rule.id)
    } else {
        let mn = tm.month_number.as_ref().and_then(|m| m.single()).unwrap_or(0) as f64;
        month_at_kaala(day, date, month_type, tm.kaala(), opts)? == mn || mn == 0.0
    };
    if !month_match && !(fmonth_day == 30 && tm.is_lunar()) {
        return Ok(false);
    }
    let priority = tm.priority();
    Ok(!matches!(priority, "puurvaviddha" | "vyaapti" | "paraviddha")
        || rule.id.contains("anadhyAyaH")
        || !collection.days_of(&rule.id).contains(&date_add_days(date, -1)))
}

/// Tithi span month attribution (Panchaanga.get_interval_anga_spans):
/// spans with index 1 or 2 belong to the next day's lunar month.
fn tithi_attributed_month(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    idx: usize,
    span_index: i32,
) -> f64 {
    if span_index == 1 || span_index == 2 {
        if idx + 1 < dailies.len() {
            dailies[idx + 1].lunar_month_index
        } else {
            dailies[idx].lunar_month_index + 1.0
        }
    } else {
        dailies[idx].lunar_month_index
    }
}

/// Candidate filter replicating RulesCollection.get_possibly_relevant_fests
/// for the month-anga engine (tree buckets + adhika relevance +
/// tithi month-attribution), evaluated structurally.
#[allow(clippy::too_many_arguments)]
fn month_anga_candidate(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    p0_idx: usize,
    p1_idx: usize,
    rule: &Rule,
    month_type: &str,
    anga_type_str: &str,
    ayanamsha: Ayanamsha,
) -> Result<bool, String> {
    let Some(tm) = &rule.timing else {
        return Ok(false);
    };
    if tm.nirnaya.is_some() || tm.vaara.is_some() {
        return Ok(false);
    }
    if tm.month_type.as_deref() != Some(month_type) || tm.anga_type.as_deref() != Some(anga_type_str) {
        return Ok(false);
    }
    let Some(target) = tm.anga_number else {
        return Ok(false);
    };
    let target = target as i32;
    let kind = kind_from_str(anga_type_str).unwrap();
    // Full-day spans of p0/p1 for this anga type.
    let mut span_pairs: Vec<(usize, crate::zodiac::AngaSpan)> = Vec::new();
    for &idx in &[p0_idx, p1_idx] {
        let day = &dailies[idx];
        let spans = spans_for_kind(eph, day, kind, ayanamsha)?;
        for s in spans_in_interval(&spans, day.jd_sunrise, day.jd_next_sunrise) {
            span_pairs.push((idx, s));
        }
    }
    if !span_pairs.iter().any(|(_, s)| s.index == target) {
        return Ok(false);
    }
    let month_param = day_month_value_of(dailies, dates, p1_idx, month_type);
    let rule_month = tm.month_number.as_ref().and_then(|m| m.single()).unwrap_or(0) as f64;
    if month_type != "lunar_month" {
        if rule_month == month_param || rule_month == 0.0 {
            return Ok(true);
        }
        // _get_relevant_festivals adds the ending month's bucket when
        // the month changes after sunrise on p1.
        if transits_after_sunrise(&dailies[p1_idx], dates[p1_idx], month_type).is_some() {
            let prev_month = (month_param - 2.0).rem_euclid(12.0) + 1.0;
            return Ok(rule_month == prev_month);
        }
        return Ok(false);
    }
    // Lunar: Python's tree lookup is per-anga-span — the month bucket
    // list derives from the attributed month of the matched span
    // itself, not from any span of that day.
    let handling = tm.adhika_handling().unwrap_or("nija_only");
    let mut bucket_ok = false;
    for (idx, s) in &span_pairs {
        if s.index != target {
            continue;
        }
        let m_attr = if anga_type_str == "tithi" {
            tithi_attributed_month(dailies, dates, *idx, s.index)
        } else {
            month_param
        };
        let is_adhika = m_attr.fract() != 0.0;
        let mut months_list = vec![m_attr, 0.0];
        if is_adhika {
            months_list.push(m_attr + 0.5);
        } else {
            months_list.push(m_attr - 0.5);
        }
        if month_param.fract() != 0.0 {
            months_list.retain(|x| *x != month_param - 1.0 && *x != month_param - 0.5);
        }
        for m in months_list {
            if rule_month != m {
                continue;
            }
            let filter_month = if m == 0.0 { month_param } else { m_attr };
            let filter_adhika = filter_month.fract() != 0.0;
            if handling == "adhika_only" && !filter_adhika {
                continue;
            }
            if handling == "nija_only" && filter_adhika {
                continue;
            }
            bucket_ok = true;
        }
    }
    if !bucket_ok {
        return Ok(false);
    }
    // _check_month_tithi_match (lunar tithi rules only).
    if anga_type_str == "tithi" {
        let ok = span_pairs.iter().any(|(idx, s)| {
            let am = tithi_attributed_month(dailies, dates, *idx, s.index);
            (am == month_param || am == rule_month) && s.index == target
        });
        return Ok(ok);
    }
    Ok(true)
}

fn day_month_value_of(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    idx: usize,
    month_type: &str,
) -> f64 {
    day_month_day_trans(&dailies[idx], dates[idx], month_type).0
}

/// Port of apply_month_day_events for one day + month system.
fn apply_month_day_events(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    idx: usize,
    month_type: &str,
    collection: &mut FestivalCollection,
    rules: &[Rule],
) {
    let day = &dailies[idx];
    let date = dates[idx];
    let (month_f, day_of_month, _) = day_month_day_trans(day, date, month_type);
    let mut days: Vec<i64> = vec![day_of_month as i64];
    if month_type == "gregorian" {
        let tomorrow = date_add_days(date, 1);
        if tomorrow.1 != date.1 {
            days = match date.2 {
                28 => vec![28, 29, 30, 31],
                29 => vec![29, 30, 31],
                30 => vec![30, 31],
                _ => days,
            };
        }
    }
    for rule in rules {
        let Some(tm) = &rule.timing else { continue };
        if tm.nirnaya.is_some() || tm.vaara.is_some() || tm.kaala.is_some() {
            continue;
        }
        if tm.month_type.as_deref() != Some(month_type) || tm.anga_type.as_deref() != Some("day") {
            continue;
        }
        let Some(mn) = &tm.month_number else { continue };
        if !mn.contains(month_f as i64) {
            continue;
        }
        let Some(anga_number) = tm.anga_number else {
            continue;
        };
        if !days.contains(&anga_number) {
            continue;
        }
        let iv = if month_type == "gregorian" {
            Some((day.julian_day_start, day.julian_day_start + 1.0))
        } else {
            Some((day.jd_sunrise, day.jd_next_sunrise))
        };
        collection.add_festival(&rule.id, date, iv);
    }
}

/// Port of apply_month_anga_events for the pair ending at index `idx`
/// (day_panchaanga = dailies[idx], p0 = dailies[idx-1]).
#[allow(clippy::too_many_arguments)]
fn apply_month_anga_events(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    idx: usize,
    month_type: &str,
    kind: AngaKind,
    anga_type_str: &str,
    collection: &mut FestivalCollection,
    rules: &[Rule],
    ayanamsha: Ayanamsha,
    opts: &RuleLookupOptions,
) -> Result<(), String> {
    if idx == 0 {
        return Ok(());
    }
    let (p0_idx, p1_idx) = (idx - 1, idx);
    let p0 = &dailies[p0_idx];
    let p1 = &dailies[p1_idx];
    let month_param = day_month_value_of(dailies, dates, p1_idx, month_type);
    let num = anga_type_of(kind).unwrap().num_angas;
    for rule in rules {
        if !month_anga_candidate(eph, dailies, dates, p0_idx, p1_idx, rule, month_type, anga_type_str, ayanamsha)? {
            continue;
        }
        let tm = rule.timing.as_ref().unwrap();
        let kaala_raw = tm.kaala().to_string();
        let priority = tm.priority().to_string();
        let target = tm.anga_number.unwrap() as i32;
        let (Some(b0), Some(b1)) = (
            boundary_angas(eph, p0, &kaala_raw, kind, ayanamsha, opts)?,
            boundary_angas(eph, p1, &kaala_raw, kind, ayanamsha, opts)?,
        ) else {
            continue;
        };
        let mut decision = decide_priority(eph, &b0, &b1, target, num, kind, &kaala_raw, &priority, ayanamsha)?;
        // After a look-ahead re-decision the pair is (today, tomorrow),
        // so fday indexes into that pair, not the original one.
        let mut fday_base = p0_idx;
        if matches!(priority.as_str(), "vyaapti" | "paraviddha")
            && decision == Some(1)
            && !rule.id.contains("anadhyAyaH")
        {
            if p1_idx + 1 < dailies.len() {
                let tomorrow = &dailies[p1_idx + 1];
                if let Some(bt) = boundary_angas(eph, tomorrow, &kaala_raw, kind, ayanamsha, opts)? {
                    if bt.start == target || bt.end == target {
                        decision = decide_priority(
                            eph, &b1, &bt, target, num, kind, &kaala_raw, &priority, ayanamsha,
                        )?;
                        fday_base = p1_idx;
                    }
                }
            }
        }
        let Some(fday) = decision else {
            continue;
        };
        let fday_idx = fday_base + fday;
        let fday_date = dates[fday_idx];
        if !should_assign_festival(collection, &dailies[fday_idx], fday_date, rule, opts)? {
            continue;
        }
        // Replace-previous logic.
        let existing = collection.days_of(&rule.id);
        if let Some(&prev_date) = existing.iter().max() {
            if let Some(prev_idx) = dates.iter().position(|d| *d == prev_date) {
                let same_month = if month_type == "lunar_month" {
                    day_month_value_of(dailies, dates, prev_idx, month_type) == month_param
                } else {
                    month_at_kaala(&dailies[prev_idx], prev_date, month_type, &kaala_raw, opts)?
                        == month_at_kaala(&dailies[fday_idx], fday_date, month_type, &kaala_raw, opts)?
                };
                let mn0 = tm.month_number.as_ref().and_then(|m| m.single()).unwrap_or(0);
                if mn0 != 0
                    && date_diff_days(fday_date, prev_date) <= 32
                    && same_month
                {
                    collection.delete_festival_date(&rule.id, prev_date);
                }
            }
        }
        add_festival_on(collection, dailies, dates, &rule.id, fday_date);
    }
    Ok(())
}

/// Port of apply_anga_intersection_events.
#[allow(clippy::too_many_arguments)]
fn apply_intersection_events(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rules: &[Rule],
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    for rule in rules {
        let Some(tm) = &rule.timing else { continue };
        if tm.nirnaya.is_some() {
            continue;
        }
        let Some(groups_raw) = &tm.intersection_groups else {
            continue;
        };
        let mut groups: Vec<Vec<(AngaKind, Vec<i32>)>> = Vec::new();
        for g in groups_raw {
            let mut group = Vec::new();
            for spec in g {
                let Some(kind) = kind_from_str(&spec.anga_type) else {
                    continue;
                };
                group.push((kind, resolve_anga_numbers(spec)?));
            }
            groups.push(group);
        }
        let window = tm.window().to_string();
        if window == "full_period" {
            for group in &groups {
                let refs: Vec<(AngaKind, &[i32])> =
                    group.iter().map(|(k, v)| (*k, v.as_slice())).collect();
                assign_anga_intersection(
                    eph,
                    dailies,
                    dates,
                    collection,
                    ayanamsha,
                    pancha_jd_start,
                    pancha_jd_end,
                    &rule.id,
                    &refs,
                    pancha_jd_start,
                    pancha_jd_end,
                )?;
            }
        } else {
            for d in core_start..core_end.min(dailies.len()) {
                let day = &dailies[d];
                if !month_matches(day, dates[d], tm.month_type.as_deref(), &tm.month_number) {
                    continue;
                }
                let (jd_start, jd_end) = match window.as_str() {
                    "sunrise_to_sunset" => (day.jd_sunrise, day.jd_sunset),
                    "sunrise_to_next_sunrise" => (day.jd_sunrise, day.jd_next_sunrise),
                    "padded_1_day" => (day.jd_sunrise - 1.0, day.jd_sunset + 2.0),
                    other => return Err(format!("unknown window {other:?} for {}", rule.id)),
                };
                for group in &groups {
                    let refs: Vec<(AngaKind, &[i32])> =
                        group.iter().map(|(k, v)| (*k, v.as_slice())).collect();
                    assign_anga_intersection(
                        eph,
                        dailies,
                        dates,
                        collection,
                        ayanamsha,
                        pancha_jd_start,
                        pancha_jd_end,
                        &rule.id,
                        &refs,
                        jd_start,
                        jd_end,
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// Port of apply_vaara_conditioned_events.
#[allow(clippy::too_many_arguments)]
fn apply_vaara_conditioned_events(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rules: &[Rule],
    ayanamsha: Ayanamsha,
    opts: &RuleLookupOptions,
) -> Result<(), String> {
    for rule in rules {
        let Some(tm) = &rule.timing else { continue };
        if tm.nirnaya.is_some() || (tm.vaara.is_none() && tm.angas.is_none()) {
            continue;
        }
        let vaara_index = match &tm.vaara {
            Some(v) => Some(resolve_vaara_index(v)?),
            None => None,
        };
        // Target anga groups: OR within, AND across.
        let mut groups: Vec<Vec<(AngaKind, i32)>> = Vec::new();
        if let Some(angas) = &tm.angas {
            for spec in angas {
                let Some(kind) = kind_from_str(&spec.anga_type) else {
                    continue;
                };
                let mut g = Vec::new();
                for n in resolve_anga_numbers(spec)? {
                    g.push((kind, n));
                }
                groups.push(g);
            }
        } else if let (Some(at), Some(an)) = (&tm.anga_type, tm.anga_number) {
            if let Some(kind) = kind_from_str(at) {
                groups.push(vec![(kind, an as i32)]);
            }
        }
        let kaala_raw = tm.kaala.clone().unwrap_or_else(|| "dinamaana".to_string());
        for d in core_start..core_end.min(dailies.len()) {
            let day = &dailies[d];
            if let Some(vi) = vaara_index {
                if weekday_of(dates[d]) + 1 != vi {
                    continue;
                }
            }
            if !month_matches(day, dates[d], tm.month_type.as_deref(), &tm.month_number) {
                continue;
            }
            if !groups.is_empty() {
                let Some(iv) = day.interval_by_name(&kaala_raw, opts.aparaahna_as_second_half, opts.prefer_eight_fold) else {
                    continue;
                };
                let mut all_touch = true;
                for group in &groups {
                    let mut any_touch = false;
                    for &(kind, target) in group {
                        if kind == AngaKind::Vara {
                            if weekday_of(dates[d]) + 1 == target {
                                any_touch = true;
                            }
                            continue;
                        }
                        let spans = spans_for_kind(eph, day, kind, ayanamsha)?;
                        if spans_in_interval(&spans, iv.jd_start, iv.jd_end)
                            .iter()
                            .any(|s| s.index == target)
                        {
                            any_touch = true;
                            break;
                        }
                    }
                    if !any_touch {
                        all_touch = false;
                        break;
                    }
                }
                if !all_touch {
                    continue;
                }
            }
            add_festival_on(collection, dailies, dates, &rule.id, dates[d]);
        }
    }
    Ok(())
}

/// Port of apply_month_transition_events.
fn apply_month_transition_events(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rules: &[Rule],
    opts: &RuleLookupOptions,
) -> Result<(), String> {
    for rule in rules {
        let Some(tm) = &rule.timing else { continue };
        if tm.nirnaya.is_some() || tm.anga_type.as_deref() != Some("day") || tm.kaala.is_none() {
            continue;
        }
        let month_type = tm.month_type.as_deref().unwrap_or("");
        if month_type != "sidereal_solar_month" && month_type != "tropical" && month_type != "tropical_month" {
            continue;
        }
        let Some(target_day) = tm.anga_number else { continue };
        let Some(target_month) = tm.month_number.as_ref().and_then(|m| m.single()) else {
            continue;
        };
        let kaala_raw = tm.kaala.as_ref().unwrap();
        for d in 0..dailies.len().saturating_sub(1) {
            let day = &dailies[d];
            let (month, mday, trans) = day_month_day_trans(day, dates[d], month_type);
            if month as i64 == target_month && mday as i64 == target_day {
                let Some(iv) = day.interval_by_name(kaala_raw, opts.aparaahna_as_second_half, opts.prefer_eight_fold) else {
                    continue;
                };
                match trans {
                    None => add_festival_on(collection, dailies, dates, &rule.id, dates[d]),
                    Some(t) if t < iv.jd_start => {
                        add_festival_on(collection, dailies, dates, &rule.id, dates[d])
                    }
                    Some(_) => add_festival_on(collection, dailies, dates, &rule.id, dates[d + 1]),
                }
            }
        }
    }
    Ok(())
}

/// Port of RuleLookupAssigner.apply_festival_from_rules_repos()
/// (phase 1: month-day, month-anga, intersection, vaara-conditioned,
/// month-transition; relative events stay in Python for now).
#[allow(clippy::too_many_arguments)]
pub fn assign_rule_lookup(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rules: &[Rule],
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
    opts: &RuleLookupOptions,
) -> Result<(), String> {
    for idx in 0..dailies.len() {
        apply_month_day_events(dailies, dates, idx, "sidereal_solar_month", collection, rules);
        apply_month_day_events(dailies, dates, idx, "tropical", collection, rules);
        apply_month_day_events(dailies, dates, idx, "gregorian", collection, rules);
        apply_month_anga_events(
            eph, dailies, dates, idx, "sidereal_solar_month", AngaKind::Tithi, "tithi",
            collection, rules, ayanamsha, opts,
        )?;
        apply_month_anga_events(
            eph, dailies, dates, idx, "sidereal_solar_month", AngaKind::Nakshatra, "nakshatra",
            collection, rules, ayanamsha, opts,
        )?;
        apply_month_anga_events(
            eph, dailies, dates, idx, "sidereal_solar_month", AngaKind::Yoga, "yoga",
            collection, rules, ayanamsha, opts,
        )?;
        apply_month_anga_events(
            eph, dailies, dates, idx, "lunar_month", AngaKind::Tithi, "tithi",
            collection, rules, ayanamsha, opts,
        )?;
        apply_month_anga_events(
            eph, dailies, dates, idx, "lunar_month", AngaKind::Nakshatra, "nakshatra",
            collection, rules, ayanamsha, opts,
        )?;
        apply_month_anga_events(
            eph, dailies, dates, idx, "lunar_month", AngaKind::Yoga, "yoga",
            collection, rules, ayanamsha, opts,
        )?;
    }
    apply_intersection_events(
        eph, dailies, dates, core_start, core_end, collection, rules, ayanamsha,
        pancha_jd_start, pancha_jd_end,
    )?;
    apply_vaara_conditioned_events(
        eph, dailies, dates, core_start, core_end, collection, rules, ayanamsha, opts,
    )?;
    apply_month_transition_events(dailies, dates, collection, rules, opts)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tithi festival assigner (port of applier/tithi_festival.py assign_all).
// Ekadashi description instances are rebuilt Python-side from the
// (name, interval, date) triples emitted here.
// ---------------------------------------------------------------------------

const CHANDRA_MASA_HK: [&str; 13] = [
    "aspaSTam",
    "caitraH",
    "vaizAkhaH",
    "jyaiSThaH",
    "ASADhaH",
    "zrAvaNaH",
    "bhAdrapadaH",
    "AzvayujaH",
    "kArttikaH",
    "mArgazIrSaH",
    "pauSaH",
    "mAghaH",
    "phAlgunaH",
];
const NAKSHATRA_HK: [&str; 28] = [
    "aspaSTam",
    "azvinI",
    "apabharaNI",
    "kRttikA",
    "rOhiNI",
    "mRgazIrSam",
    "ArdrA",
    "punarvasuH",
    "puSyaH",
    "AzrESA",
    "maghA",
    "pUrvaphalgunI",
    "uttaraphalgunI",
    "hastaH",
    "citrA",
    "svAtI",
    "vizAkhA",
    "anUrAdhA",
    "jyESThA",
    "mUlA",
    "pUrvASADhA",
    "uttarASADhA",
    "zravaNaH",
    "zraviSThA",
    "zatabhiSak",
    "pUrvaprOSThapadA",
    "uttaraprOSThapadA",
    "rEvatI",
];
const SANKATAHARA_HK: [&str; 14] = [
    "aspaSTam",
    "vikaTa",
    "Ekadanta",
    "kRSNapiGgala",
    "gajAnana",
    "hEramba",
    "vighnarAja",
    "vakratuNDa",
    "gaNAdhipa",
    "Akhuratha",
    "lambOdara",
    "dvijapriya",
    "bhAlacandra",
    "vibhuvana",
];
const SHUKLA_EKADASHI_HK: [&str; 14] = [
    "aspaSTam",
    "kAmadA",
    "mOhinI",
    "pANDava-nirjalA",
    "zayana",
    "zravaNa-putradA",
    "parivartinI",
    "pApAGkuzA",
    "utthAna",
    "mOkSadA",
    "pauSa-putradA",
    "bhaimI",
    "AmalakI",
    "padminI",
];
const KRISHNA_EKADASHI_HK: [&str; 14] = [
    "aspaSTam",
    "varUthinI",
    "aparA",
    "yOginI",
    "kAmikA",
    "ajA",
    "indirA",
    "ramA",
    "utpannA",
    "saphalA",
    "SaTtilA",
    "vijayA",
    "pApamOcanI",
    "paramA",
];

/// names.get_chandra_masa(month, HK, visarga=False): adhika months get
/// the "adhika-" prefix on the next month's name; trailing visarga
/// 'H' stripped (Python [:-1] on the visarga=True form).
fn chandra_masa_hk(month: f64) -> String {
    let full = if month == month.trunc() {
        CHANDRA_MASA_HK[(month as i32).rem_euclid(13) as usize].to_string()
    } else {
        format!("adhika-{}", CHANDRA_MASA_HK[(month as i32 + 1).rem_euclid(13) as usize])
    };
    full.strip_suffix('H').map(str::to_string).unwrap_or(full)
}

fn ekadashi_base_hk(krishna: bool, month_index: f64) -> String {
    let table = if krishna {
        &KRISHNA_EKADASHI_HK
    } else {
        &SHUKLA_EKADASHI_HK
    };
    let idx = if month_index == month_index.trunc() {
        month_index as i32
    } else {
        13
    };
    format!("{}-EkAdazI", table[idx.rem_euclid(14) as usize])
}

fn tithi_at_sunrise(day: &DailyPanchaanga) -> i32 {
    day.sunrise_day_angas.tithis.first().map(|s| s.index).unwrap_or(0)
}

fn nak_at_sunrise(day: &DailyPanchaanga) -> i32 {
    day.sunrise_day_angas.nakshatras.first().map(|s| s.index).unwrap_or(0)
}

fn add_fd(
    collection: &mut FestivalCollection,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    name: &str,
    idx: usize,
) {
    if idx < dailies.len() {
        add_festival_on(collection, dailies, dates, name, dates[idx]);
    }
}

/// Index of the civil (local-midnight) day containing jd, relative to
/// dailies[0].julian_day_start (Python's daily_panchaanga_for_jd date).
fn local_day_index(dailies: &[DailyPanchaanga], jd: f64) -> Option<usize> {
    let idx = (jd - dailies[0].julian_day_start).floor() as i64;
    if idx < 0 || (idx as usize) >= dailies.len() {
        None
    } else {
        Some(idx as usize)
    }
}

fn idx_of_date(dates: &[CivilDate], date: CivilDate) -> Option<usize> {
    dates.iter().position(|d| *d == date)
}

/// (start, end) anga indices touching kaala interval on a day.
#[allow(clippy::too_many_arguments)]
fn boundary_pair(
    eph: &Ephemeris,
    day: &DailyPanchaanga,
    kaala_raw: &str,
    kind: AngaKind,
    ayanamsha: Ayanamsha,
    opts: &RuleLookupOptions,
) -> Result<Option<(i32, i32)>, String> {
    Ok(boundary_angas(eph, day, kaala_raw, kind, ayanamsha, opts)?
        .map(|b| (b.start, b.end)))
}

#[allow(clippy::too_many_arguments)]
pub fn assign_tithi(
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
    opts: &RuleLookupOptions,
) -> Result<(), String> {
    tithi_solar_sidereal_amaavaasyaa(eph, dailies, dates, collection, rule_names, ayanamsha, opts)?;
    tithi_ishti(eph, dailies, dates, collection, rule_names, pancha_jd_start, pancha_jd_end)?;
    tithi_amaavaasya_vyatiipaata(eph, dailies, dates, core_start, core_end, collection, rule_names, ayanamsha)?;
    tithi_bodhaayana_amaavaasyaa(dailies, dates, collection, rule_names);
    tithi_amaavaasyaa_soma(dailies, dates, core_start, core_end, collection, rule_names);
    tithi_chaturthi(eph, dailies, dates, core_start, core_end, collection, rule_names)?;
    tithi_shasthi(eph, dailies, dates, core_end, collection, rule_names, ayanamsha, opts)?;
    tithi_vishesha_saptami(eph, dailies, dates, core_start, core_end, collection, rule_names, ayanamsha)?;
    tithi_vishesha_akshaya(eph, dailies, dates, collection, rule_names, ayanamsha)?;
    tithi_ekaadashii(eph, dailies, dates, core_end, collection, rule_names, ayanamsha)?;
    tithi_mahaadvaadashii(eph, dailies, dates, core_start, core_end, collection, rule_names, ayanamsha)?;
    tithi_pradosha(eph, dailies, dates, core_start, core_end, collection, rule_names)?;
    tithi_mahaa_paurnamii(eph, dailies, dates, core_start, core_end, collection, rule_names, ayanamsha)?;
    tithi_dinakshaya(dailies, dates, core_end, collection, rule_names);
    tithi_anadhyayana_days(dailies, dates, core_end, collection, rule_names);
    tithi_check_vinayaka(eph, dailies, dates, collection, rule_names, ayanamsha, opts)?;
    Ok(())
}

fn tithi_solar_sidereal_amaavaasyaa(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
    opts: &RuleLookupOptions,
) -> Result<(), String> {
    if !rule_names.contains("sidereal_solar_month_amAvAsyA") {
        return Ok(());
    }
    let ama_days = collection.days_of("sidereal_solar_month_amAvAsyA");
    if ama_days.is_empty() {
        return Ok(());
    }
    for ama_day in ama_days {
        let Some(d) = idx_of_date(dates, ama_day) else {
            continue;
        };
        let day = &dailies[d];
        let lunar_month = day.lunar_month_index;
        let pref = if lunar_month == 6.0 {
            format!("({}) mahAlaya ", chandra_masa_hk(lunar_month))
        } else if day.solar_month_at_sunset == 4 {
            format!("{} (karkaTa) ", chandra_masa_hk(lunar_month))
        } else if day.solar_month_at_sunset == 10 {
            format!("mauni ({}/makara) ", chandra_masa_hk(lunar_month))
        } else {
            format!("{}-", chandra_masa_hk(lunar_month))
        };
        // Aparaahna endpoint nakshatras (point evaluations).
        let Some(iv) = day.interval_by_name("अपराह्णः", opts.aparaahna_as_second_half, opts.prefer_eight_fold) else {
            continue;
        };
        let nak_today = [
            nakshatra_at(eph, iv.jd_start, ayanamsha)?,
            nakshatra_at(eph, iv.jd_end, ayanamsha)?,
        ];
        let mut suff = String::new();
        if nak_today.contains(&23) && lunar_month == 11.0 {
            suff = " (alabhyam–mAgha-zraviSThA)".to_string();
        } else if nak_today.contains(&24) && lunar_month == 11.0 {
            suff = " (alabhyam–mAgha-zatabhiSak)".to_string();
        } else if [15, 16, 17, 6, 7, 8, 23, 24, 25].contains(&nak_today[0]) {
            suff = format!(" (alabhyam–{})", NAKSHATRA_HK[nak_today[0] as usize]);
        } else if [15, 16, 17, 6, 7, 8, 23, 24, 25].contains(&nak_today[1]) {
            suff = format!(" (alabhyam–{})", NAKSHATRA_HK[nak_today[1] as usize]);
        }
        if [1, 2, 4].contains(&weekday_of(dates[d])) {
            if suff.is_empty() {
                suff = " (alabhyam–puSkalA)".to_string();
            } else {
                suff = suff.replace(')', ", puSkalA)");
            }
        }
        add_fd(collection, dailies, dates, &format!("{pref}amAvAsyA{suff}"), d);
    }
    collection.delete_festival("sidereal_solar_month_amAvAsyA");
    Ok(())
}

fn tithi_ishti(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    if !rule_names.contains("darsheShTiH") {
        return Ok(());
    }
    let finder = AngaSpanFinder::new(Ayanamsha::AshviniStarting0, TITHI);
    let tithi_list = finder.get_all_angas_in_period(eph, pancha_jd_start, pancha_jd_end + 3.0)?;
    let ishti_names = |idx: i32| match idx {
        15 => Some(("pUrNamAseShTiH", "sthAlIpAkaH_16")),
        30 => Some(("darsheShTiH", "sthAlIpAkaH_1")),
        _ => None,
    };
    if tithi_list.len() < 3 {
        return Ok(());
    }
    for i in 0..tithi_list.len() - 2 {
        let tithi = &tithi_list[i];
        let Some((ishti, sthaali)) = ishti_names(tithi.index) else {
            continue;
        };
        let (Some(sandhi_end), Some(next_start), Some(next_end)) =
            (tithi.jd_end, tithi_list[i + 1].jd_start, tithi_list[i + 1].jd_end)
        else {
            continue;
        };
        let prathama_len = next_end - next_start;
        let tech_sandhi = sandhi_end + (prathama_len - 1.0) / 2.0;
        let Some(p_fday) = local_day_index(dailies, tech_sandhi) else {
            continue;
        };
        let midday = 0.5 * (dailies[p_fday].jd_sunrise + dailies[p_fday].jd_sunset);
        let target = if tech_sandhi < midday { p_fday } else { p_fday + 1 };
        add_fd(collection, dailies, dates, ishti, target);
        add_fd(collection, dailies, dates, sthaali, target);
    }
    Ok(())
}

fn tithi_amaavaasya_vyatiipaata(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    if !rule_names.contains("vyatIpAta-yOgaH_(alabhyam)") {
        return Ok(());
    }
    for d in core_start..core_end.min(dailies.len()) {
        let day = &dailies[d];
        if weekday_of(dates[d]) != 0 {
            continue;
        }
        let tithi_sunrise = tithi_at_sunrise(day);
        let tithi_sunset = tithi_at(eph, day.jd_sunset, ayanamsha)?;
        if tithi_sunrise != 30 && tithi_sunset != 30 {
            continue;
        }
        let nak_sunrise = nak_at_sunrise(day);
        let nak_sunset = nakshatra_at(eph, day.jd_sunset, ayanamsha)?;
        let hit = (tithi_sunrise == 30 && [1, 6, 9, 22, 23].contains(&nak_sunrise))
            || (tithi_sunset == 30 && [1, 6, 9, 22, 23].contains(&nak_sunset));
        if hit {
            add_fd(collection, dailies, dates, "vyatIpAta-yOgaH (alabhyam)", d);
        }
    }
    Ok(())
}

fn is_month_amaavaasyaa(id: &str) -> bool {
    id.contains("amAvAsyA") && !id.contains('~')
}

fn tithi_bodhaayana_amaavaasyaa(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
) {
    let mut cdd_days: Vec<CivilDate> = collection.days_of("candra-darzanam");
    cdd_days.extend(collection.days_of("bhAdrapada-candra-darzanam"));
    for cdd in cdd_days {
        let Some(cdd_idx) = idx_of_date(dates, cdd) else {
            continue;
        };
        fn has_darshe(
            collection: &FestivalCollection,
            dates: &[CivilDate],
            dailies_len: usize,
            idx: usize,
        ) -> bool {
            idx < dailies_len
                && collection
                    .instances_by_date
                    .get(&dates[idx])
                    .map_or(false, |m| m.contains_key("darsheShTiH"))
        }
        if has_darshe(collection, dates, dailies.len(), cdd_idx) {
            if cdd_idx >= 1 {
                add_fd(collection, dailies, dates, "bOdhAyana-kAtyAyana-iSTiH", cdd_idx - 1);
            }
        }
        if cdd_idx >= 1 {
            let ama_names: Vec<String> = collection
                .instances_by_date
                .get(&dates[cdd_idx - 1])
                .map(|m| {
                    m.keys()
                        .filter(|k| is_month_amaavaasyaa(k))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            if let Some(first) = ama_names.first() {
                let truncated = {
                    let pos = first.find("amAvAsyA").unwrap();
                    format!("bOdhAyana-kAtyAyana-{}", &first[..pos + "amAvAsyA".len()])
                };
                if cdd_idx >= 2 {
                    add_fd(collection, dailies, dates, &truncated, cdd_idx - 2);
                }
                if !has_darshe(collection, dates, dailies.len(), cdd_idx - 1) {
                    add_fd(collection, dailies, dates, "bOdhAyana-kAtyAyana-iSTiH", cdd_idx - 1);
                }
            } else if cdd_idx >= 2 {
                let keys: Vec<String> = collection
                    .instances_by_date
                    .get(&dates[cdd_idx - 2])
                    .map(|m| m.keys().cloned().collect())
                    .unwrap_or_default();
                for key in keys.iter().filter(|k| is_month_amaavaasyaa(k)) {
                    collection.delete_festival_date(key, dates[cdd_idx - 2]);
                    add_fd(collection, dailies, dates, &format!("sarva-{key}"), cdd_idx - 2);
                }
            }
        }
    }
    if !rule_names.contains("candra-darzanam") {
        collection.delete_festival("candra-darzanam");
        collection.delete_festival("bhAdrapada-candra-darzanam");
    }
}

fn tithi_amaavaasyaa_soma(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
) {
    if !rule_names.contains("sOmavatI_amAvAsyA") {
        return;
    }
    for d in core_start..core_end.min(dailies.len()) {
        if tithi_at_sunrise(&dailies[d]) == 30 && weekday_of(dates[d]) == 1 {
            add_fd(collection, dailies, dates, "sOmavatI amAvAsyA", d);
        }
    }
}

fn tithi_chaturthi(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
) -> Result<(), String> {
    if !rule_names.contains("vikaTa-mahAgaNapati-saGkaTahara-caturthI-vratam")
    {
        return Ok(());
    }
    let _ = eph;
    let moonrise_tithi = |idx: usize| -> Option<i32> {
        let day = &dailies[idx];
        let jd = *day.graha_rise_jd.get(&Body::Moon)?;
        if jd == 0.0 {
            return None;
        }
        day.sunrise_day_angas.anga_at_jd(jd, "tithi")
    };
    for d in core_start..core_end.min(dailies.len()) {
        let t_sunrise = tithi_at_sunrise(&dailies[d]);
        if t_sunrise != 18 && t_sunrise != 19 {
            continue;
        }
        if d == 0 || d + 1 >= dailies.len() {
            continue;
        }
        let (Some(t_moon_yest), Some(t_moon), Some(t_moon_tmrw)) = (
            moonrise_tithi(d - 1),
            moonrise_tithi(d),
            moonrise_tithi(d + 1),
        ) else {
            continue;
        };
        let m = dailies[d].lunar_month_index;
        let m_idx = if m.fract() != 0.0 { 13 } else { m as i32 };
        let chaturthi_name = format!(
            "{}-mahAgaNapati-",
            SANKATAHARA_HK[m_idx.rem_euclid(14) as usize]
        );
        let add_fest = |collection: &mut FestivalCollection, p_idx: usize| {
            let p = &dailies[p_idx];
            let vaara_tag = match weekday_of(dates[p_idx]) {
                2 => "aGgArakI~",
                0 => "ravivAra-",
                _ => "",
            };
            let maha = if p.lunar_month_index == 5.0 { "mahA" } else { "" };
            let name = format!(
                "{vaara_tag}{chaturthi_name}{maha}saGkaTahara-caturthI-vratam"
            );
            add_fd(collection, dailies, dates, &name, p_idx);
            if p.lunar_month_index == 7.0 {
                add_fd(collection, dailies, dates, "karaka-caturthI", p_idx);
            }
        };
        if t_moon == 19 {
            if t_moon_yest != 19 {
                add_fest(collection, d);
            }
        } else if t_moon_tmrw == 19 {
            add_fest(collection, d + 1);
        } else if t_moon_yest != 19 && t_moon == 18 && t_moon_tmrw == 20 {
            add_fest(collection, d + 1);
        }
    }
    Ok(())
}

fn tithi_shasthi(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
    opts: &RuleLookupOptions,
) -> Result<(), String> {
    if !rule_names.contains("SaSThI-vratam") {
        return Ok(());
    }
    for d in 0..core_end.min(dailies.len()) {
        let day = &dailies[d];
        let mut festival_name = "SaSThI-vratam".to_string();
        match day.lunar_month_index {
            m if m == 8.0 => festival_name = format!("skanda{festival_name}"),
            m if m == 4.0 => festival_name = format!("kumAra-{festival_name}"),
            m if m == 6.0 => festival_name = format!("SaSThIdEvI-{festival_name}"),
            m if m == 9.0 => festival_name = format!("subrahmaNya-{festival_name}"),
            _ => {}
        }
        let t_sunrise = tithi_at_sunrise(day);
        if t_sunrise != 5 && t_sunrise != 6 {
            continue;
        }
        if d + 1 >= dailies.len() {
            continue;
        }
        let (Some(d0), Some(d1)) = (
            boundary_pair(eph, day, "madhyaahna", AngaKind::Tithi, ayanamsha, opts)?,
            boundary_pair(eph, &dailies[d + 1], "madhyaahna", AngaKind::Tithi, ayanamsha, opts)?,
        ) else {
            continue;
        };
        let yesterday_has = d > 0
            && collection
                .days_of(&festival_name)
                .contains(&dates[d - 1]);
        if d0.0 == 6 || d0.1 == 6 {
            if !yesterday_has {
                add_fd(collection, dailies, dates, &festival_name, d);
            }
        } else if d1.0 == 6 || d1.1 == 6 {
            add_fd(collection, dailies, dates, &festival_name, d + 1);
        } else if d1.0 == 7 || d1.1 == 7 {
            if !yesterday_has {
                add_fd(collection, dailies, dates, &festival_name, d);
            }
        }
    }
    Ok(())
}

fn tithi_vishesha_saptami(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    if rule_names.contains("bhAnusaptamI") {
        for d in core_start..core_end.min(dailies.len()) {
            let day = &dailies[d];
            let t = tithi_at_sunrise(day);
            if weekday_of(dates[d]) == 0 && t % 15 == 7 {
                let mut name = String::new();
                if t == 7 {
                    name.push_str("vijayA~");
                }
                name.push_str("bhAnusaptamI");
                if nak_at_sunrise(day) == 27 {
                    name.push('★');
                }
                add_fd(collection, dailies, dates, &name, d);
            }
        }
    }
    if rule_names.contains("bhadrA~saptamI") {
        for d in core_start..core_end.min(dailies.len()) {
            let day = &dailies[d];
            let pada =
                NakshatraDivision::new(day.jd_sunrise, ayanamsha).get_anga(eph, crate::zodiac::NAKSHATRA_PADA)?;
            if pada == 49 && tithi_at_sunrise(day) == 7 {
                add_fd(collection, dailies, dates, "bhadrA~saptamI", d);
            }
        }
    }
    if rule_names.contains("mahAjayA~saptamI") {
        for d in core_start..core_end.min(dailies.len()) {
            let day = &dailies[d];
            if day.solar_month_transition_jd.is_some() && tithi_at_sunrise(day) == 7 {
                add_fd(collection, dailies, dates, "mahAjayA~saptamI", d);
            }
        }
    }
    Ok(())
}

fn tithi_vishesha_akshaya(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    if !rule_names.contains("akSaya-tRtIyA") {
        return Ok(());
    }
    for day_date in collection.days_of("akSaya-tRtIyA") {
        let Some(d) = idx_of_date(dates, day_date) else {
            continue;
        };
        let day = &dailies[d];
        let _ = eph;
        let _ = ayanamsha;
        let nak_sunrise = day.sunrise_day_angas.anga_at_jd(day.jd_sunrise, "nakshatra");
        let nak_sunset = day.sunrise_day_angas.anga_at_jd(day.jd_sunset, "nakshatra");
        if weekday_of(day_date) == 3
            && (nak_sunrise == Some(4) || nak_sunset == Some(4))
        {
            collection.delete_festival_date("akSaya-tRtIyA", day_date);
            add_fd(collection, dailies, dates, "akSaya-tRtIyA~(alabhyam–budha-rOhiNI)", d);
        }
    }
    Ok(())
}

fn tithi_ekaadashii(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    if !rule_names.contains("ajA-EkAdazI") {
        return Ok(());
    }
    let _ = ayanamsha;
    let tithi_mod = |idx: usize| -> i32 { tithi_at_sunrise(&dailies[idx]) % 15 };
    for d in 0..core_end.min(dailies.len()) {
        let day_panchaanga = &dailies[d];
        let t0 = tithi_at_sunrise(day_panchaanga);
        if t0 % 15 != 10 && t0 % 15 != 11 {
            continue;
        }
        if d + 2 >= dailies.len() {
            continue;
        }
        let krishna = t0 > 15;
        let paksha = if krishna { "krishna" } else { "shukla" };
        let month_index = day_panchaanga.lunar_month_index;
        let base = ekadashi_base_hk(krishna, month_index);
        let days3: [i32; 3] = [tithi_mod(d), tithi_mod(d + 1), tithi_mod(d + 2)];
        let (mut smaarta, mut vaishnava, mut yati): (Option<usize>, Option<usize>, Option<usize>) =
            (None, None, None);
        let arunodayam_mod = |idx: usize, prev_idx: usize| -> Result<i32, String> {
            let jd = dailies[idx].jd_sunrise
                - (1.0 / 15.0) * (dailies[idx].jd_sunrise - dailies[prev_idx].jd_sunrise);
            Ok(tithi_at(eph, jd, Ayanamsha::AshviniStarting0)? % 15)
        };
        if days3 == [11, 11, 12] || days3 == [10, 12, 12] {
            smaarta = Some(d + 1);
            if arunodayam_mod(d + 1, d)? == 10 {
                vaishnava = Some(d + 2);
            } else {
                vaishnava = Some(d + 1);
            }
        } else if [[10, 12, 13], [11, 12, 13], [11, 12, 12], [11, 12, 14]].contains(&days3) {
            smaarta = Some(d);
            let ar = arunodayam_mod(d, d.saturating_sub(1))?;
            if ar == 11 && (days3 == [11, 12, 13] || days3 == [11, 12, 14]) {
                vaishnava = Some(d);
            } else {
                vaishnava = Some(d + 1);
            }
        } else if days3 == [10, 11, 13] || days3 == [11, 11, 13] {
            smaarta = Some(d);
            vaishnava = Some(d + 1);
            yati = Some(d + 1);
        }
        let Some(sm) = smaarta else {
            continue;
        };
        let va = vaishnava.unwrap();
        let solar_month = day_panchaanga.solar_month_at_sunset;
        let add_plain = |collection: &mut FestivalCollection, name: &str, idx: usize| {
            add_fd(collection, dailies, dates, name, idx);
        };
        if yati.is_none() {
            if sm == va {
                add_plain(collection, &format!("sarva-{base}"), sm);
                if solar_month == 9 && !krishna {
                    add_plain(collection, "sarva-vaikuNTha-EkAdazI", sm);
                }
            } else {
                add_plain(collection, &format!("smArta-{base}"), sm);
                add_plain(collection, &format!("vaiSNava-{base}"), va);
                if solar_month == 9 && !krishna {
                    add_plain(collection, "smArta-vaikuNTha-EkAdazI", sm);
                    add_plain(collection, "vaiSNava-vaikuNTha-EkAdazI", va);
                }
            }
        } else {
            let yt = yati.unwrap();
            add_plain(collection, &format!("smArta-{base}_(gRhastha)"), sm);
            add_plain(collection, &format!("smArta-{base}_(sannyasta)"), yt);
            add_plain(collection, &format!("vaiSNava-{base}"), va);
            if solar_month == 9 && !krishna {
                add_plain(collection, "smArta-vaikuNTha-EkAdazI (gRhastha)", sm);
                add_plain(collection, "smArta-vaikuNTha-EkAdazI (sannyasta)", yt);
                add_plain(collection, "vaiSNava-vaikuNTha-EkAdazI", va);
            }
        }
        if solar_month == 8 && !krishna {
            add_plain(collection, "guruvAyupura-EkAdazI", va);
            add_plain(collection, "kaizika-EkAdazI", va);
        }
        if month_index.trunc() as i32 == 12 && !krishna {
            add_plain(collection, "raMgabharI_EkAdazI", sm);
        }
        if month_index.trunc() as i32 == 4 && !krishna {
            add_plain(collection, "ASADhI-vArI", sm);
        }
        // Harivāsara: tithi-pāda float crossing 45 (shukla) / 105
        // (krishna) within smaarta day sunrise ±2d.
        let target_pada = if krishna { 106 } else { 46 };
        let finder = AngaSpanFinder::new(ayanamsha, crate::zodiac::TITHI_PADA);
        if let Some(hv_end) =
            finder.find_start_between(eph, dailies[sm].jd_sunrise - 2.0, dailies[sm].jd_sunrise + 2.0, target_pada)?
        {
            if sm + 1 < dailies.len() && hv_end > dailies[sm + 1].jd_sunrise {
                if let Some(fday_hv) = local_day_index(dailies, hv_end) {
                    collection.add_instance(
                        FestivalInstance {
                            name: "harivAsaraH".to_string(),
                            jd_start: None,
                            jd_end: Some(hv_end),
                        },
                        dates[fday_hv],
                    );
                }
            }
        }
    }
    Ok(())
}

fn tithi_mahaadvaadashii(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    if !rule_names.contains("pakSavardhinI~mahAdvAdazI") {
        return Ok(());
    }
    let add_shravana = |collection: &mut FestivalCollection, t12: i32, idx: usize| {
        let suff = if weekday_of(dates[idx]) == 3 {
            " (budhayutA★)"
        } else {
            ""
        };
        let name = if t12 < 15 {
            format!("vijayA~zravaNa-mahAdvAdazI{suff}")
        } else {
            format!("zravaNa-mahAdvAdazI{suff}")
        };
        add_fd(collection, dailies, dates, &name, idx);
    };
    for d in core_start..core_end.min(dailies.len()) {
        if d + 1 >= dailies.len() {
            break;
        }
        let day = &dailies[d];
        let t = tithi_at_sunrise(day);
        let t_mod = t % 15;
        let t_next_mod = tithi_at_sunrise(&dailies[d + 1]) % 15;
        let nak = nak_at_sunrise(day);
        if t_mod == 11 && t_next_mod == 11 {
            add_fd(collection, dailies, dates, "unmIlanI~mahAdvAdazI", d + 1);
        }
        if t_mod == 12 && t_next_mod == 12 {
            add_fd(collection, dailies, dates, "vyaJjulI~mahAdvAdazI", d);
        }
        if t_mod == 11 && t_next_mod == 13 {
            add_fd(collection, dailies, dates, "trisprzA~mahAdvAdazI", d);
        }
        if t_mod == 0 && t_next_mod == 0 && d >= 3 {
            add_fd(collection, dailies, dates, "pakSavardhinI~mahAdvAdazI", d - 3);
        }
        if nak == 8 && t_mod == 12 {
            add_fd(collection, dailies, dates, "pApanAzinI~mahAdvAdazI", d);
        }
        if nak == 4 && t == 12 {
            add_fd(collection, dailies, dates, "jayantI~mahAdvAdazI", d);
        }
        if nak == 7 && t_mod == 12 {
            add_fd(collection, dailies, dates, "jayA~mahAdvAdazI", d);
        }
        if nak == 8 && t_mod == 12 && day.lunar_month_index == 12.0 {
            add_fd(collection, dailies, dates, "gOvinda~mahAdvAdazI", d);
        }
        if t_mod == 12 && [21, 22, 23].contains(&nak) {
            for td_idx in [d, d + 1] {
                let Some(first) = dailies[td_idx].sunrise_day_angas.tithis.first() else {
                    continue;
                };
                let (t12, t12_end) = (first.index, first.jd_end);
                let Some(t12_end) = t12_end else {
                    continue;
                };
                if t12 % 15 == 11 || t12 % 15 == 12 {
                    if nakshatra_at(eph, t12_end, ayanamsha)? == 22 {
                        if t_mod == 12 && t_next_mod == 12 {
                            add_shravana(collection, t12, d);
                        } else if t_mod == 12 {
                            add_shravana(collection, t12, d);
                        } else if t_next_mod == 12 {
                            add_shravana(collection, t12, d + 1);
                        }
                    }
                }
            }
        }
        if nak == 22 && t_mod == 12 {
            add_shravana(collection, t, d);
        }
    }
    Ok(())
}

fn tithi_pradosha(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
) -> Result<(), String> {
    if !rule_names.contains("pradOSa-vratam") {
        return Ok(());
    }
    let _ = eph;
    for d in core_start..core_end.min(dailies.len()) {
        if d + 1 >= dailies.len() {
            break;
        }
        let day = &dailies[d];
        let Some(t_sunset_raw) = day.sunrise_day_angas.anga_at_jd(day.jd_sunset, "tithi") else {
            continue;
        };
        let is_shukla = t_sunset_raw <= 15;
        let t_sunset = t_sunset_raw % 15;
        let Some(t_tmrw) = dailies[d + 1].sunrise_day_angas.anga_at_jd(dailies[d + 1].jd_sunset, "tithi") else {
            continue;
        };
        let t_sunset_tmrw = t_tmrw % 15;
        if t_sunset_tmrw == 13 {
            continue;
        }
        let mut fday: Option<usize> = None;
        if [12, 13].contains(&t_sunset) && [14, 0].contains(&t_sunset_tmrw) {
            let jd_pradosha_end =
                day.periods.fifteen_fold_division.pradosha.jd_end;
            let at_end = day
                .sunrise_day_angas
                .anga_at_jd(jd_pradosha_end, "tithi")
                .map(|i| i % 15);
            fday = Some(if at_end == Some(12) { d + 1 } else { d });
        }
        if let Some(fday) = fday {
            let wd = weekday_of(dates[fday]);
            let pref = if wd == 1 {
                "sOma-"
            } else if wd == 0 && is_shukla {
                "ravivAra-zukla-"
            } else if wd == 2 && is_shukla {
                "bhaumavAra-zukla-"
            } else if wd == 5 && is_shukla {
                "zukravAra-zukla-"
            } else if wd == 6 && is_shukla {
                "zanivAra-zukla-"
            } else if wd == 6 {
                "zani-"
            } else {
                ""
            };
            let iv = dailies[fday].periods.fifteen_fold_division.pradosha;
            collection.add_festival(
                &format!("{pref}pradOSa-vratam"),
                dates[fday],
                Some((iv.jd_start, iv.jd_end)),
            );
        }
    }
    Ok(())
}

fn tithi_mahaa_paurnamii(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
) -> Result<(), String> {
    if !rule_names.contains("mahA-caitrI-yOgaH") {
        return Ok(());
    }
    const LUNAR_MONTH_NAKSHATRA: [i32; 13] = [0, 14, 16, 18, 20, 22, 25, 1, 3, 5, 8, 10, 11];
    const FEST_YOGA_NAMES: [&str; 13] = [
        "",
        "caitrI",
        "vaizAkhI",
        "jyaiSThI",
        "ASADhI",
        "zrAvaNI",
        "bhAdrapadI",
        "AzvayujI",
        "kArtikI",
        "mArgazIrSI",
        "pauSI",
        "mAghI",
        "phAlgunI",
    ];
    for d in core_start..core_end.min(dailies.len()) {
        let day = &dailies[d];
        if weekday_of(dates[d]) != 4 {
            continue;
        }
        let t_sunrise = tithi_at_sunrise(day);
        let t_sunset = tithi_at(eph, day.jd_sunset, ayanamsha)?;
        if t_sunrise != 15 && t_sunset != 15 {
            continue;
        }
        let lunar_month = day.lunar_month_index.trunc() as i32;
        if !(1..=12).contains(&lunar_month) {
            continue;
        }
        let want_nak = LUNAR_MONTH_NAKSHATRA[lunar_month as usize];
        let hit = (nak_at_sunrise(day) == want_nak && t_sunrise == 15)
            || (t_sunset == 15 && nakshatra_at(eph, day.jd_sunset, ayanamsha)? == want_nak);
        if hit {
            add_fd(
                collection,
                dailies,
                dates,
                &format!("mahA-{}-yOgaH", FEST_YOGA_NAMES[lunar_month as usize]),
                d,
            );
        }
    }
    Ok(())
}

fn tithi_dinakshaya(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
) {
    if !rule_names.contains("dinakSayaH") {
        return;
    }
    for d in 0..core_end.min(dailies.len()) {
        if dailies[d].sunrise_day_angas.tithis.len() == 3 {
            add_fd(collection, dailies, dates, "dinakSayaH", d);
        }
    }
}

fn tithi_anadhyayana_days(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
) {
    if !rule_names.contains("anadhyAyaH~1") {
        return;
    }
    let add_iv = |collection: &mut FestivalCollection,
                  name: &str,
                  iv: (f64, f64),
                  date: CivilDate| {
        collection.add_festival(name, date, Some(iv));
    };
    for d in 0..core_end.min(dailies.len()) {
        let day = &dailies[d];
        if day.sunrise_day_angas.tithis.is_empty() && tithi_at_sunrise(day) % 15 == 13 {
            add_fd(collection, dailies, dates, "anadhyAyaH~adhika-trayOdazI", d);
            if d + 1 < dates.len() {
                add_fd(collection, dailies, dates, "anadhyAyaH~14", d + 1);
            }
        }
        for trans in [day.solar_month_transition_jd, day.tropical_month_transition_jd]
            .into_iter()
            .flatten()
        {
            if day.jd_sunrise < trans && trans < day.jd_sunset {
                if d > 0 {
                    let prev = &dailies[d - 1];
                    add_iv(
                        collection,
                        "anadhyAyaH~divAsaGkramaNa~pUrvarAtrau",
                        (prev.periods.raatrimaana.jd_start, prev.periods.raatrimaana.jd_end),
                        dates[d - 1],
                    );
                }
                add_fd(collection, dailies, dates, "anadhyAyaH~divAsaGkramaNa", d);
            } else if day.jd_sunset < trans && trans < day.jd_next_sunrise {
                add_fd(collection, dailies, dates, "anadhyAyaH~rAtrisaGkramaNa", d);
                if d + 1 < dailies.len() {
                    let next = &dailies[d + 1];
                    add_iv(
                        collection,
                        "anadhyAyaH~rAtrisaGkramaNa~parAhNE",
                        (next.periods.dinamaana.jd_start, next.periods.dinamaana.jd_end),
                        dates[d + 1],
                    );
                }
            } else if day.jd_previous_sunset < trans && trans < day.jd_sunrise {
                if d > 0 {
                    add_fd(collection, dailies, dates, "anadhyAyaH~rAtrisaGkramaNa", d - 1);
                }
                add_iv(
                    collection,
                    "anadhyAyaH~rAtrisaGkramaNa~parAhNE",
                    (day.periods.dinamaana.jd_start, day.periods.dinamaana.jd_end),
                    dates[d],
                );
            }
        }
    }
}

fn nirnaya_graha_by_name(name: &str) -> Option<Body> {
    Some(match name {
        "guru" | "bRhaspati" | "jupiter" => Body::Jupiter,
        "zukra" | "venus" => Body::Venus,
        "maGgala" | "aGgAraka" | "kuja" | "mars" => Body::Mars,
        "budha" | "mercury" => Body::Mercury,
        "zani" | "saturn" => Body::Saturn,
        _ => return None,
    })
}

#[derive(Debug, Clone)]
struct NirnayaCandidate {
    month_number: f64,
    kind: AngaKind,
    anga_type_str: String,
    anga_number: i32,
    kaala: String,
    priority: String,
}

#[allow(clippy::too_many_arguments)]
pub fn assign_nirnaya(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rules: &[Rule],
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
    geo: (f64, f64),
    opts: &RuleLookupOptions,
) -> Result<(), String> {
    let mut nirnaya_rules: Vec<&Rule> = rules
        .iter()
        .filter(|r| r.timing.as_ref().map_or(false, |t| t.nirnaya.is_some()))
        .collect();
    nirnaya_rules.sort_by(|a, b| a.id.cmp(&b.id));
    let mut maudhya_cache: HashMap<Body, Vec<MaudhyaInterval>> = HashMap::new();
    for rule in nirnaya_rules {
        let tm = rule.timing.as_ref().unwrap();
        if tm.nirnaya.as_deref() != Some("upaakarma") {
            continue;
        }
        // Dispatcher deletes pre-existing ids (incl. companion) first.
        collection.delete_festival(&rule.id.clone());
        collection.delete_festival(&format!("{}~zAntipUrvakam", rule.id));
        let options = tm.nirnaya_options.clone().unwrap_or(toml::Value::Table(Default::default()));
        let graha_name = options
            .get("maudhya_graha")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let Some(graha) = nirnaya_graha_by_name(graha_name) else {
            return Err(format!(
                "{}: nirnaya_options.maudhya_graha must be a known graha, not {graha_name:?}",
                rule.id
            ));
        };
        let on_flaw = options
            .get("on_flaw")
            .and_then(|v| v.as_str())
            .unwrap_or("keep");
        if !matches!(on_flaw, "chain" | "switch" | "keep") {
            return Err(format!("{}: unknown on_flaw {on_flaw:?}", rule.id));
        }
        let primary_kind = kind_from_str(tm.anga_type.as_deref().unwrap_or(""))
            .ok_or_else(|| format!("{}: unsupported nirnaya anga_type", rule.id))?;
        let make_candidate = |over: Option<&toml::map::Map<String, toml::Value>>| -> Result<NirnayaCandidate, String> {
            let get = |k: &str| over.and_then(|t| t.get(k));
            Ok(NirnayaCandidate {
                month_number: get("month_number")
                    .and_then(|v| v.as_integer().map(|i| i as f64))
                    .or_else(|| tm.month_number.as_ref().and_then(|m| m.single()).map(|i| i as f64))
                    .unwrap_or(0.0),
                kind: get("anga_type")
                    .and_then(|v| v.as_str())
                    .and_then(kind_from_str)
                    .unwrap_or(primary_kind),
                anga_type_str: get("anga_type")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| tm.anga_type.clone().unwrap_or_default()),
                anga_number: get("anga_number")
                    .and_then(|v| v.as_integer())
                    .or(tm.anga_number)
                    .unwrap_or(0) as i32,
                kaala: get("kaala")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| tm.kaala().to_string()),
                priority: get("priority")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| tm.priority().to_string()),
            })
        };
        let mut candidates = vec![make_candidate(None)?];
        if let Some(fbs) = options.get("fallbacks").and_then(|v| v.as_array()) {
            for fb in fbs {
                if let Some(t) = fb.as_table() {
                    candidates.push(make_candidate(Some(t))?);
                }
            }
        }
        let first_occurrence = |cand: &NirnayaCandidate| -> Result<Option<usize>, String> {
            let num = anga_type_of(cand.kind).unwrap().num_angas;
            for d in core_start..core_end.min(dailies.len()) {
                if dailies[d].lunar_month_index != cand.month_number {
                    continue;
                }
                if d + 1 >= dailies.len() {
                    break;
                }
                let (Some(b0), Some(b1)) = (
                    boundary_angas(eph, &dailies[d], &cand.kaala, cand.kind, ayanamsha, opts)?,
                    boundary_angas(eph, &dailies[d + 1], &cand.kaala, cand.kind, ayanamsha, opts)?,
                ) else {
                    continue;
                };
                let mut decision = decide_priority(
                    eph, &b0, &b1, cand.anga_number, num, cand.kind, &cand.kaala,
                    &cand.priority, ayanamsha,
                )?;
                let mut base = d;
                if matches!(cand.priority.as_str(), "vyaapti" | "paraviddha") && decision == Some(1) {
                    if d + 2 < dailies.len() {
                        if let Some(bt) = boundary_angas(
                            eph, &dailies[d + 2], &cand.kaala, cand.kind, ayanamsha, opts,
                        )? {
                            if bt.start == cand.anga_number || bt.end == cand.anga_number {
                                decision = decide_priority(
                                    eph, &b1, &bt, cand.anga_number, num, cand.kind,
                                    &cand.kaala, &cand.priority, ayanamsha,
                                )?;
                                base = d + 1;
                            }
                        }
                    }
                }
                if let Some(fday) = decision {
                    return Ok(Some(base + fday));
                }
            }
            Ok(None)
        };
        let has_eclipse_flaw = |collection: &FestivalCollection, idx: usize| -> bool {
            let day = &dailies[idx];
            let cutoff = day.jd_sunset + 0.5 * (day.jd_next_sunrise - day.jd_sunset);
            collection
                .instances_by_date
                .get(&dates[idx])
                .map_or(false, |m| {
                    m.values().any(|inst| {
                        inst.name.contains("grahaNam")
                            && inst.jd_start.map_or(false, |s| s < cutoff)
                    })
                })
        };
        let has_sankramana_flaw = |idx: usize| -> bool {
            dailies[idx].solar_month_transition_jd.is_some()
        };
        // Maudhya intervals (cached per graha).
        if !maudhya_cache.contains_key(&graha) {
            let intervals = compute_maudhya_intervals(
                eph, graha, pancha_jd_start - 30.0, pancha_jd_end + 30.0, geo.0, geo.1, ayanamsha,
            )?;
            maudhya_cache.insert(graha, intervals);
        }
        let maudhya = maudhya_cache.get(&graha).unwrap();
        let has_maudhya_flaw = |idx: usize| -> bool {
            let day = &dailies[idx];
            maudhya
                .iter()
                .any(|mi| mi.t_start <= day.jd_sunset && mi.t_end >= day.jd_sunrise)
        };
        let has_bv_flaw = |idx: usize| -> bool {
            let (baalya, vardhakya) = match graha {
                Body::Venus => (5.0f64, 15.0f64),
                Body::Jupiter => (15.0, 15.0),
                _ => return false,
            };
            let day = &dailies[idx];
            maudhya.iter().any(|mi| {
                (mi.t_start - vardhakya <= day.jd_sunset && mi.t_start >= day.jd_sunrise)
                    || (mi.t_end <= day.jd_sunset && mi.t_end + baalya >= day.jd_sunrise)
            })
        };
        let has_hard = |collection: &FestivalCollection, idx: usize| -> bool {
            has_eclipse_flaw(collection, idx) || has_sankramana_flaw(idx)
        };
        let has_flaw = |collection: &FestivalCollection, idx: usize| -> bool {
            has_hard(collection, idx) || has_maudhya_flaw(idx) || has_bv_flaw(idx)
        };
        let results: Vec<(String, usize)> = if on_flaw == "chain" {
            let mut dates_idx: Vec<Option<usize>> = Vec::new();
            for c in &candidates {
                dates_idx.push(first_occurrence(c)?);
            }
            let mut chosen: Vec<(String, usize)> = Vec::new();
            let mut found_unflawed = None;
            for &d in &dates_idx {
                if let Some(i) = d {
                    if !has_flaw(collection, i) {
                        found_unflawed = Some(i);
                        break;
                    }
                }
            }
            if let Some(i) = found_unflawed {
                chosen.push((rule.id.clone(), i));
            } else if let Some(primary_idx) = dates_idx.first().copied().flatten() {
                if !has_hard(collection, primary_idx) {
                    chosen.push((rule.id.clone(), primary_idx));
                    chosen.push((format!("{}~zAntipUrvakam", rule.id), primary_idx));
                } else if let Some(i) = dates_idx[1..].iter().flatten().next() {
                    chosen.push((rule.id.clone(), *i));
                }
            } else if let Some(i) = dates_idx[1..].iter().flatten().next() {
                chosen.push((rule.id.clone(), *i));
            }
            chosen
        } else {
            match first_occurrence(&candidates[0])? {
                None => Vec::new(),
                Some(primary_idx) => {
                    if has_flaw(collection, primary_idx) && on_flaw == "switch" && candidates.len() > 1 {
                        match first_occurrence(&candidates[1])? {
                            Some(sw) => vec![(rule.id.clone(), sw)],
                            None => vec![(rule.id.clone(), primary_idx)],
                        }
                    } else {
                        vec![(rule.id.clone(), primary_idx)]
                    }
                }
            }
        };
        for (fest_id, idx) in results {
            add_fd(collection, dailies, dates, &fest_id, idx);
        }
    }
    Ok(())
}

fn tithi_check_vinayaka(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
    opts: &RuleLookupOptions,
) -> Result<(), String> {
    let festival_name = "zrIvinAyaka-caturthI";
    if !rule_names.contains(festival_name) {
        return Ok(());
    }
    for assigned_date in collection.days_of(festival_name) {
        let Some(idx) = idx_of_date(dates, assigned_date) else {
            continue;
        };
        if idx + 1 >= dailies.len() {
            continue;
        }
        let Some((s, e)) = boundary_pair(
            eph,
            &dailies[idx + 1],
            "aparaahna",
            AngaKind::Tithi,
            ayanamsha,
            opts,
        )?
        else {
            continue;
        };
        if s == 4 || e == 4 {
            collection.delete_festival_date(festival_name, assigned_date);
            add_fd(collection, dailies, dates, festival_name, idx + 1);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Ecliptic festival assigner (port of applier/ecliptic.py).
// ---------------------------------------------------------------------------

const RASHI_HK: [&str; 13] = [
    "aspaSTam",
    "mESaH",
    "vRSabhaH",
    "mithunam",
    "karkaTaH",
    "siMhaH",
    "kanyA",
    "tulA",
    "vRzcikaH",
    "dhanuH",
    "makaraH",
    "kumbhaH",
    "mInaH",
];
const PUSHKARA_HK: [&str; 13] = [
    "aspaSTam",
    "gaGgA",
    "narmadA",
    "sarasvatI",
    "yamunA",
    "gOdAvarI",
    "kRSNA",
    "kAvErI",
    "tAmraparNI",
    "sindhu/brahmaputra",
    "bhadrA",
    "bhImarathI",
    "prANahitA",
];
const TROPICAL_PUNYA_HK: [&str; 13] = [
    "aspaSTam",
    "viSu",
    "viSNupadI",
    "SaDazIti",
    "dakSiNAyana",
    "viSNupadI",
    "SaDazIti",
    "viSu",
    "viSNupadI",
    "SaDazIti",
    "uttarAyaNa",
    "viSNupadI",
    "SaDazIti",
];
const RTU_MASA_HK: [&str; 13] = [
    "aspaSTam",
    "madhu-mAsaH",
    "mAdhava-mAsaH",
    "zukra-mAsaH",
    "zuci-mAsaH",
    "nabhO-mAsaH",
    "nabhasya-mAsaH",
    "iSa-mAsaH",
    "Urja-mAsaH",
    "sahO-mAsaH",
    "sahasya-mAsaH",
    "tapO-mAsaH",
    "tapasya-mAsaH",
];

fn graha_hk(body: Body) -> &'static str {
    match body {
        Body::Sun => "sUryaH",
        Body::Moon => "candraH",
        Body::Venus => "zukraH",
        Body::Mercury => "budhaH",
        Body::Mars => "aGgArakaH",
        Body::Saturn => "zaniH",
        Body::Jupiter => "guruH",
        Body::Rahu => "rAhuH",
        Body::Ketu => "kEtuH",
    }
}

fn body_name_str(body: Body) -> &'static str {
    match body {
        Body::Sun => "sun",
        Body::Moon => "moon",
        Body::Mercury => "mercury",
        Body::Venus => "venus",
        Body::Mars => "mars",
        Body::Jupiter => "jupiter",
        Body::Saturn => "saturn",
        Body::Rahu => "rahu",
        Body::Ketu => "ketu",
    }
}

#[derive(Debug, Clone)]
struct MaudhyaInterval {
    t_start: f64,
    t_zero: f64,
    t_end: f64,
    dir_set: Option<String>,
    dir_rise: Option<String>,
    start_clamped: bool,
    end_clamped: bool,
}

fn maudhya_limits(body: Body) -> Option<(f64, f64)> {
    // (prograde, retrograde) degrees.
    Some(match body {
        Body::Mercury => (14.0, 12.0),
        Body::Venus => (10.0, 8.0),
        Body::Mars => (17.0, 17.0),
        Body::Jupiter => (11.0, 11.0),
        Body::Saturn => (15.0, 15.0),
        Body::Moon => (12.0, 12.0),
        _ => return None,
    })
}

#[allow(clippy::too_many_arguments)]
fn compute_maudhya_intervals(
    eph: &Ephemeris,
    graha: Body,
    jd_start: f64,
    jd_end: f64,
    geo_lon: f64,
    geo_lat: f64,
    ayanamsha: Ayanamsha,
) -> Result<Vec<MaudhyaInterval>, String> {
    let (prograde, retrograde) = maudhya_limits(graha).ok_or("no maudhya limits")?;
    let scan_delta = prograde.max(retrograde);
    let candidates = eph.conjunction_intervals(
        graha, Body::Sun, jd_start, jd_end, scan_delta, 0.5, true, geo_lat, ayanamsha,
    )?;
    let mut conjunctions = Vec::new();
    for ci in candidates {
        let is_retro = eph.speed_deg_per_day(graha, ci.t_zero)? < 0.0;
        let delta = if is_retro { retrograde } else { prograde };
        if delta == scan_delta {
            conjunctions.push(ci);
            continue;
        }
        let refined = eph.conjunction_intervals(
            graha, Body::Sun, ci.t_start, ci.t_end, delta, 0.5, true, geo_lat, ayanamsha,
        )?;
        if let Some(first) = refined.into_iter().next() {
            conjunctions.push(first);
        }
    }
    let mut out = Vec::new();
    for ci in conjunctions {
        let dir_set = if ci.start_clamped {
            None
        } else {
            let (_, az) = eph.find_set(graha, ci.t_start, geo_lon, geo_lat, 0.0)?;
            Some(if az < 180.0 { "prAk".to_string() } else { "pratyak".to_string() })
        };
        let dir_rise = if ci.end_clamped {
            None
        } else {
            let (_, az) = eph.find_rise(graha, ci.t_end, geo_lon, geo_lat, 0.0)?;
            Some(if az < 180.0 { "prAk".to_string() } else { "pratyak".to_string() })
        };
        out.push(MaudhyaInterval {
            t_start: ci.t_start,
            t_zero: ci.t_zero,
            t_end: ci.t_end,
            dir_set,
            dir_rise,
            start_clamped: ci.start_clamped,
            end_clamped: ci.end_clamped,
        });
    }
    Ok(out)
}

fn detail_extra(d: &crate::ephemeris::GrahaPairDetail) -> GrahaDetailExtra {
    GrahaDetailExtra {
        body: body_name_str(d.body).to_string(),
        longitude: d.longitude,
        latitude: d.latitude,
        speed: d.speed,
        diameter: d.diameter,
        diameter_trend: if d.diameter_next > d.diameter {
            "increasing".to_string()
        } else {
            "decreasing".to_string()
        },
        magnitude: d.magnitude,
        elongation: d.elongation,
        elong_dir: if d.elong_diff < 0.0 {
            "W".to_string()
        } else {
            "E".to_string()
        },
        nakshatra_index: d.nakshatra_index,
        pada: d.pada,
        rashi_index: d.rashi_index,
    }
}

#[allow(clippy::too_many_arguments)]
fn ecliptic_tropical_punyakaala(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) {
    if !rule_names.contains("viSu-puNyakAlaH") {
        return;
    }
    for d in core_start..core_end.min(dailies.len()) {
        let Some(jd_transition) = dailies[d].tropical_month_transition_jd else {
            continue;
        };
        if !(pancha_jd_start <= jd_transition && jd_transition <= pancha_jd_end) {
            continue;
        }
        // Containing day: sunrise < jd < next_sunrise (core range search).
        let Some(pos) = (core_start..core_end.min(dailies.len()))
            .find(|&i| dailies[i].jd_sunrise < jd_transition && jd_transition < dailies[i].jd_next_sunrise)
        else {
            continue;
        };
        if pos + 1 >= dailies.len() {
            continue;
        }
        let sankranti_id = ((dailies[pos + 1].tropical_month_at_sunset - 2).rem_euclid(12) + 1) as usize;
        let mut punya_name = format!("{}-puNyakAlaH", TROPICAL_PUNYA_HK[sankranti_id]);
        if sankranti_id % 3 != 1 {
            punya_name = format!("sAyana-{punya_name}");
        }
        let (before, after) = PUNYA_KAALA[sankranti_id - 1];
        let pk_start0 = jd_transition - before * (1.0 / 60.0);
        let pk_end0 = jd_transition + after * (1.0 / 60.0);
        let day = &dailies[pos];
        let fifteen = &day.periods.fifteen_fold_division;
        let (mut fday, mut is_puurva) = (pos, true);
        if jd_transition < fifteen.aahneya.jd_end {
            fday = pos;
            is_puurva = jd_transition < day.periods.puurvaahna.jd_end;
            if sankranti_id == 10 {
                if jd_transition < day.jd_sunset {
                    fday = pos;
                    is_puurva = jd_transition < day.periods.puurvaahna.jd_end;
                } else {
                    fday = pos + 1;
                    is_puurva = true;
                }
            }
        } else if sankranti_id == 4 {
            fday = pos;
            is_puurva = jd_transition < day.periods.puurvaahna.jd_end;
        } else if jd_transition > fifteen.vaidhaatra.jd_end {
            fday = pos + 1;
            is_puurva = true;
        } else if sankranti_id % 3 == 0 {
            fday = pos + 1;
            is_puurva = true;
        } else {
            let t_sunset = day.sunrise_day_angas.anga_at_jd(day.jd_sunset, "tithi");
            let t_transit = day.sunrise_day_angas.anga_at_jd(jd_transition, "tithi");
            if t_sunset.is_some() && t_sunset == t_transit {
                fday = pos;
                is_puurva = false;
            } else {
                fday = pos + 1;
                is_puurva = true;
            }
        }
        if fday >= dailies.len() {
            continue;
        }
        let fday_p = &dailies[fday];
        let (half_name, half_iv) = if is_puurva {
            ("pUrvAhNa", fday_p.periods.puurvaahna)
        } else {
            ("aparAhNa", fday_p.periods.aparaahna)
        };
        collection.add_instance(
            FestivalInstance {
                name: format!("sAyana-saGkramaNa-dina-{half_name}-puNyakAlaH"),
                jd_start: Some(half_iv.jd_start),
                jd_end: Some(half_iv.jd_end),
            },
            dates[fday],
        );
        let cs = pk_start0.max(fday_p.jd_sunrise);
        let ce = pk_end0.min(fday_p.jd_sunset);
        let (s, e) = if ce > cs { (Some(cs), Some(ce)) } else { (None, None) };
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
                        name: "sAyana-ravi-saGkramaNa-puNyakAlaH".to_string(),
                        jd_start: Some(ss),
                        jd_end: Some(se),
                    },
                    dates[fday],
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn ecliptic_tropical_sankranti(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    tropical_month_start: &str,
) {
    if !rule_names.contains("viSu-puNyakAlaH") {
        return;
    }
    let mAdhava = tropical_month_start == "mAdhava_at_equinox";
    const TAGS_MADHAVA: [&str; 13] = [
        "",
        "/vasantaRtuH",
        "",
        "/grISmaRtuH",
        "",
        "/varSaRtuH/dakSiNAyanam",
        "",
        "/zaradRtuH",
        "",
        "/hEmantaRtuH",
        "",
        "/ziziraRtuH/uttarAyaNam",
        "",
    ];
    const TAGS_ALT: [&str; 13] = [
        "",
        "/vasantaRtuH",
        "",
        "/grISmaRtuH",
        "/dakSiNAyanam",
        "/varSaRtuH",
        "",
        "/zaradRtuH",
        "",
        "/hEmantaRtuH",
        "/uttarAyaNam",
        "/ziziraRtuH",
        "",
    ];
    let tags = if mAdhava { &TAGS_MADHAVA } else { &TAGS_ALT };
    for d in core_start..core_end.min(dailies.len()) {
        let Some(jd_transit) = dailies[d].tropical_month_transition_jd else {
            continue;
        };
        if d + 1 >= dailies.len() {
            continue;
        }
        let next_month = dailies[d + 1].tropical_month_at_sunset;
        let masa_id = if mAdhava {
            next_month
        } else {
            (next_month - 2).rem_euclid(12) + 1
        } as usize;
        let name = format!("{}{}", RTU_MASA_HK[masa_id], tags[masa_id]);
        let fday = if jd_transit < dailies[d].jd_sunrise {
            if d == 0 {
                continue;
            }
            d - 1
        } else {
            d
        };
        collection.add_instance(
            FestivalInstance {
                name,
                jd_start: Some(jd_transit),
                jd_end: None,
            },
            dates[fday],
        );
    }
}

#[derive(Debug, Clone, Copy)]
struct GeoPos {
    lon: f64,
    lat: f64,
    tz_offset: f64,
}

fn yaama_niyama_start(
    dailies: &[DailyPanchaanga],
    fday: usize,
    jd_contact_start: f64,
    n_yaamas: usize,
) -> Option<f64> {
    if fday == 0 || fday + 1 >= dailies.len() {
        return None;
    }
    let prev = &dailies[fday - 1].periods.eight_fold_division;
    let cur = &dailies[fday].periods.eight_fold_division;
    let mut intervals: Vec<(f64, f64)> = Vec::new();
    for iv in prev.ahar_yaama.iter().chain(prev.raatri_yaama.iter()) {
        intervals.push((iv.jd_start, iv.jd_end));
    }
    for iv in cur.ahar_yaama.iter().chain(cur.raatri_yaama.iter()) {
        intervals.push((iv.jd_start, iv.jd_end));
    }
    let idx = intervals
        .iter()
        .position(|(s, e)| *s <= jd_contact_start && jd_contact_start < *e)?;
    if idx < n_yaamas {
        return None;
    }
    Some(intervals[idx - n_yaamas].0)
}

#[allow(clippy::too_many_arguments)]
fn ecliptic_solar_eclipses(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    geo: GeoPos,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    if !rule_names.contains("sUrya-grahaNam") {
        return Ok(());
    }
    let mut jd = pancha_jd_start;
    loop {
        let Some(info) = eph.next_solar_eclipse(jd, geo.lon, geo.lat, 0.0, 1830.0)? else {
            break;
        };
        jd = info.greatest_jd;
        let mut eclipse_start = info.first_contact_jd;
        let mut eclipse_end = info.fourth_contact_jd;
        let contact_start = eclipse_start;
        let contact_end = eclipse_end;
        if eclipse_start > pancha_jd_end + 1.0 {
            break;
        }
        let Some(fday0) = local_day_index(dailies, eclipse_end) else {
            jd += 25.0;
            continue;
        };
        let mut suff = "a";
        if eclipse_start < dailies[fday0].jd_sunrise {
            suff = "Odaya";
            eclipse_start = dailies[fday0].jd_sunrise;
        }
        if eclipse_end > dailies[fday0].jd_sunset {
            suff = "Astamana";
            eclipse_end = dailies[fday0].jd_sunset;
        }
        if eclipse_start == 0.0 || eclipse_end == 0.0 {
            jd += 25.0;
            continue;
        }
        let sun_lon = eph.longitude(Body::Sun, eclipse_end)?;
        let rahu_lon = eph.longitude(Body::Rahu, eclipse_end)?;
        let grasta = if (sun_lon - rahu_lon).abs() < 10.0 {
            "rAhumukhagrast"
        } else {
            "rAhupucchagrast"
        };
        let is_cudamani = weekday_of(dates[fday0]) == 0;
        let mut name = format!("sUrya-grahaNam~({grasta}{suff})");
        if is_cudamani {
            name = format!("★cUDAmaNi-{name}");
        }
        let div = NakshatraDivision::new(info.greatest_jd, ayanamsha);
        let nak_idx = div.get_anga(eph, NAKSHATRA)?;
        let rashi_idx = div.get_anga(eph, RASHI)?;
        let niyama = yaama_niyama_start(dailies, fday0, contact_start, 4);
        collection.add_instance_with_extra(
            FestivalInstance {
                name,
                jd_start: Some(eclipse_start),
                jd_end: Some(eclipse_end),
            },
            dates[fday0],
            EclipticExtra::SolarEclipse {
                grasta: grasta.to_string(),
                suff: suff.to_string(),
                is_cudamani,
                magnitude: info.magnitude,
                retflag: info.retflag,
                eclipse_type: info.eclipse_type.to_string(),
                greatest_jd: info.greatest_jd,
                jd_contact_start: contact_start,
                jd_contact_end: contact_end,
                nakshatra_index: nak_idx,
                rashi_index: rashi_idx,
                niyama_start_jd: niyama,
            },
        );
        jd += 25.0;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn ecliptic_lunar_eclipses(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    geo: GeoPos,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    if !rule_names.contains("★cUDAmaNi-candra-grahaNam") {
        return Ok(());
    }
    let mut jd = pancha_jd_start;
    loop {
        let Some(info) = eph.next_lunar_eclipse(jd, geo.lon, geo.lat, 0.0, 1830.0)? else {
            break;
        };
        jd = info.greatest_jd;
        let mut eclipse_start = info.first_contact_jd;
        let mut eclipse_end = info.fourth_contact_jd;
        let mut contact_start = info.penumbral_start_jd;
        let mut contact_end = info.penumbral_end_jd;
        if jd > pancha_jd_end {
            break;
        }
        if eclipse_start == 0.0 || eclipse_end == 0.0 {
            jd += 25.0;
            continue;
        }
        let mut suff = "a";
        let moonrise_jd = eph.find_rise(Body::Moon, eclipse_start - 0.3, geo.lon, geo.lat, 0.0)?.0;
        if moonrise_jd != 0.0 && eclipse_start < moonrise_jd && moonrise_jd <= eclipse_end {
            suff = "Odaya";
            eclipse_start = moonrise_jd;
        } else {
            let moonset_jd = eph.find_set(Body::Moon, eclipse_start, geo.lon, geo.lat, 0.0)?.0;
            if moonset_jd != 0.0 && eclipse_start < moonset_jd && moonset_jd < eclipse_end {
                suff = "Astamana";
                eclipse_end = moonset_jd;
            }
        }
        let Some(mut fday) = local_day_index(dailies, eclipse_start) else {
            jd += 25.0;
            continue;
        };
        if eclipse_start < dailies[fday].jd_sunrise {
            if fday == 0 { jd += 25.0; continue; }
            fday -= 1;
        }
        let moon_lon = eph.longitude(Body::Moon, eclipse_end)?;
        let rahu_lon = eph.longitude(Body::Rahu, eclipse_end)?;
        let grasta = if (moon_lon - rahu_lon).abs() < 10.0 {
            "rAhumukhagrast"
        } else {
            "rAhupucchagrast"
        };
        let mut name = format!("candra-grahaNam~({grasta}{suff})");
        let is_cudamani = weekday_of(dates[fday]) == 1;
        if is_cudamani {
            name = format!("★cUDAmaNi-{name}");
        }
        if contact_start == 0.0 {
            contact_start = eclipse_start;
        }
        if contact_end == 0.0 {
            contact_end = eclipse_end;
        }
        let div = NakshatraDivision::new(info.greatest_jd, ayanamsha);
        let nak_idx = div.get_anga(eph, NAKSHATRA)?;
        let rashi_idx = div.get_anga(eph, RASHI)?;
        let niyama = yaama_niyama_start(dailies, fday, contact_start, 3);
        collection.add_instance_with_extra(
            FestivalInstance {
                name,
                jd_start: Some(eclipse_start),
                jd_end: Some(eclipse_end),
            },
            dates[fday],
            EclipticExtra::LunarEclipse {
                grasta: grasta.to_string(),
                suff: suff.to_string(),
                is_cudamani,
                magnitude: info.magnitude,
                retflag: info.retflag,
                eclipse_type: info.eclipse_type.to_string(),
                greatest_jd: info.greatest_jd,
                jd_contact_start: contact_start,
                jd_contact_end: contact_end,
                nakshatra_index: nak_idx,
                rashi_index: rashi_idx,
                niyama_start_jd: niyama,
            },
        );
        jd += 25.0;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn ecliptic_chandra_darshanam(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    geo: GeoPos,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    let intervals = compute_maudhya_intervals(
        eph, Body::Moon, pancha_jd_start, pancha_jd_end, geo.lon, geo.lat, ayanamsha,
    )?;
    for mi in intervals {
        let Some(mut fday) = local_day_index(dailies, mi.t_end) else {
            continue;
        };
        if mi.t_end < dailies[fday].jd_sunrise {
            if fday == 0 {
                continue;
            }
            fday -= 1;
        }
        if mi.t_end > dailies[fday].jd_sunset {
            fday += 1;
        }
        if fday >= dailies.len() {
            continue;
        }
        let Some(&moonset) = dailies[fday].graha_set_jd.get(&Body::Moon) else {
            continue;
        };
        let name = if dailies[fday].lunar_month_index == 6.0 {
            "bhAdrapada-candra-darzanam"
        } else {
            "candra-darzanam"
        };
        collection.add_instance(
            FestivalInstance {
                name: name.to_string(),
                jd_start: Some(dailies[fday].jd_sunset),
                jd_end: Some(moonset),
            },
            dates[fday],
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn ecliptic_graha_yuddhas(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    geo: GeoPos,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
) -> Result<(), String> {
    const TARA: [Body; 5] = [
        Body::Mercury,
        Body::Venus,
        Body::Mars,
        Body::Jupiter,
        Body::Saturn,
    ];
    for g1 in TARA {
        for g2 in TARA {
            // Python: Graha constants are body-name strings; the
            // `graha1 < graha2` filter is lexicographic on names.
            if body_name_str(g1) >= body_name_str(g2) {
                continue;
            }
            let intervals = eph.yuddha_intervals(
                g1, g2, geo.lon, geo.lat, pancha_jd_start, pancha_jd_end, 1.0, 0.5, ayanamsha,
            )?;
            for (t_start, t_zero, t_end) in intervals {
                if !(pancha_jd_start < t_zero && t_zero < pancha_jd_end) {
                    continue;
                }
                let Some(mut fday) = local_day_index(dailies, t_zero) else {
                    continue;
                };
                if t_zero < dailies[fday].jd_sunrise {
                    if fday == 0 {
                        continue;
                    }
                    fday -= 1;
                }
                let (separation, disc, winner_first, details) =
                    eph.graha_pair_details(g1, g2, t_zero, geo.lon, geo.lat, ayanamsha)?;
                let winner = if winner_first { g1 } else { g2 };
                let loser = if winner_first { g2 } else { g1 };
                let peak_nak = NAKSHATRA_HK[details[0].nakshatra_index as usize];
                let peak_rashi = RASHI_HK[details[0].rashi_index as usize];
                let name = format!(
                    "graha-yuddhaH~(★{}-{},~{}~{})",
                    graha_hk(winner),
                    graha_hk(loser),
                    peak_nak,
                    peak_rashi
                );
                collection.add_instance_with_extra(
                    FestivalInstance {
                        name,
                        jd_start: Some(t_start),
                        jd_end: Some(t_end),
                    },
                    dates[fday],
                    EclipticExtra::GrahaYuddha {
                        graha1: body_name_str(g1).to_string(),
                        graha2: body_name_str(g2).to_string(),
                        winner: body_name_str(winner).to_string(),
                        loser: body_name_str(loser).to_string(),
                        separation,
                        disc_separation: disc,
                        details: [detail_extra(&details[0]), detail_extra(&details[1])],
                    },
                );
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn ecliptic_transits(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_len: usize,
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
    geo: GeoPos,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
) -> Result<(), String> {
    let _ = geo;
    if !rule_names.contains("guru-saGkrAntiH") {
        return Ok(());
    }
    let duration = core_len as f64;
    // Jupiter transits + pushkara.
    {
        let jd_end = pancha_jd_start + duration + 13.0;
        let transits = eph.get_transits(
            Body::Jupiter,
            pancha_jd_start - 13.0,
            jd_end + 400.0,
            ayanamsha,
        )?;
        for (i, tr) in transits.iter().enumerate() {
            if !(pancha_jd_start - 13.0 < tr.jd && tr.jd < jd_end) {
                continue;
            }
            let Some(mut fday) = local_day_index(dailies, tr.jd) else {
                continue;
            };
            if tr.jd < dailies[fday].jd_sunrise {
                if fday == 0 {
                    continue;
                }
                fday -= 1;
            }
            collection.add_instance_with_extra(
                FestivalInstance {
                    name: "guru-saGkrAntiH".to_string(),
                    jd_start: Some(tr.jd),
                    jd_end: None,
                },
                dates[fday],
                EclipticExtra::Transition { rashi1: tr.value_1, rashi2: tr.value_2 },
            );
            let forward = (tr.value_1 % 12 + 1) == tr.value_2;
            let next_forward = transits
                .get(i + 1)
                .map_or(false, |nx| (nx.value_1 % 12 + 1) == nx.value_2);
            if forward && next_forward {
                let day = &dailies[fday];
                let madhya = interval_part(day.jd_sunrise, day.jd_sunset, 2, 2, 5);
                let fday_push = if tr.jd < madhya.jd_end { fday } else { fday + 1 };
                // (rashi_index, role, stage, day offset from pushkara date)
                for (rashi_idx, role, stage, off) in [
                    (tr.value_2, "Adya", "ArambhaH", 0i64),
                    (tr.value_2, "Adya", "samApanam", 11),
                    (tr.value_1, "antya", "samApanam", -1),
                    (tr.value_1, "antya", "ArambhaH", -12),
                ] {
                    let target_date = date_add_days(dates[fday_push.min(dates.len() - 1)], off);
                    let Some(t_idx) = idx_of_date(dates, target_date) else {
                        continue;
                    };
                    let river = PUSHKARA_HK[rashi_idx as usize];
                    collection.add_instance_with_extra(
                        FestivalInstance {
                            name: format!("{river}-{role}-puSkara-{stage}"),
                            jd_start: Some(dailies[t_idx].jd_sunrise),
                            jd_end: Some(dailies[t_idx].jd_next_sunrise),
                        },
                        target_date,
                        EclipticExtra::Pushkara {
                            rashi_index: rashi_idx,
                            role: role.to_string(),
                            stage: stage.to_string(),
                        },
                    );
                }
            }
        }
    }
    // Other graha transits (Ketu deliberately not looped in Python).
    let jd_end = pancha_jd_start + duration;
    for graha in [Body::Mercury, Body::Venus, Body::Mars, Body::Saturn, Body::Rahu] {
        let transits = eph.get_transits(graha, pancha_jd_start, jd_end, ayanamsha)?;
        for tr in &transits {
            if !(pancha_jd_start < tr.jd && tr.jd < jd_end) {
                continue;
            }
            let Some(mut fday) = local_day_index(dailies, tr.jd) else {
                continue;
            };
            if tr.jd < dailies[fday].jd_sunrise {
                if fday == 0 {
                    continue;
                }
                fday -= 1;
            }
            let hk = graha_hk(graha);
            let stem = hk.strip_suffix('H').unwrap_or(hk);
            collection.add_instance_with_extra(
                FestivalInstance {
                    name: format!("{stem}-saGkrAntiH"),
                    jd_start: Some(tr.jd),
                    jd_end: None,
                },
                dates[fday],
                EclipticExtra::Transition { rashi1: tr.value_1, rashi2: tr.value_2 },
            );
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn assign_ecliptic(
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
    geo: (f64, f64, f64),
    tropical_month_start: &str,
) -> Result<(), String> {
    let geo_pos = GeoPos { lon: geo.0, lat: geo.1, tz_offset: geo.2 };
    ecliptic_transits(eph, dailies, dates, core_end - core_start, collection, rule_names, geo_pos, ayanamsha, pancha_jd_start)?;
    ecliptic_solar_eclipses(eph, dailies, dates, collection, rule_names, geo_pos, ayanamsha, pancha_jd_start, pancha_jd_end)?;
    ecliptic_lunar_eclipses(eph, dailies, dates, collection, rule_names, geo_pos, ayanamsha, pancha_jd_start, pancha_jd_end)?;
    ecliptic_tropical_punyakaala(dailies, dates, core_start, core_end, collection, rule_names, pancha_jd_start, pancha_jd_end);
    ecliptic_tropical_sankranti(dailies, dates, core_start, core_end, collection, rule_names, tropical_month_start);
    ecliptic_graha_yuddhas(eph, dailies, dates, collection, geo_pos, ayanamsha, pancha_jd_start, pancha_jd_end)?;
    ecliptic_chandra_darshanam(eph, dailies, dates, collection, geo_pos, ayanamsha, pancha_jd_start, pancha_jd_end)?;
    Ok(())
}

fn display_date(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    jd: f64,
    tz_offset: f64,
) -> CivilDate {
    let mut fday = (jd - dailies[0].julian_day_start) as i64;
    if fday >= 0 && (fday as usize) < dailies.len() {
        if jd < dailies[fday as usize].jd_sunrise {
            fday -= 1;
        }
        if fday >= 0 && (fday as usize) < dailies.len() {
            return dates[fday as usize];
        }
    }
    let (y, m, d, _) = crate::time::jd_to_gregorian(jd + tz_offset / 24.0);
    (y, m, d)
}

#[allow(clippy::too_many_arguments)]
pub fn assign_ecliptic_post_clear(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    ayanamsha: Ayanamsha,
    pancha_jd_start: f64,
    pancha_jd_end: f64,
    geo: (f64, f64, f64),
) -> Result<(), String> {
    let geo_pos = GeoPos { lon: geo.0, lat: geo.1, tz_offset: geo.2 };
    let pad = 60.0;
    // Māudhya astamaya/udaya for the five tārā grahas.
    for graha in [Body::Mercury, Body::Venus, Body::Mars, Body::Jupiter, Body::Saturn] {
        let intervals = compute_maudhya_intervals(
            eph, graha, pancha_jd_start - pad, pancha_jd_end + pad, geo.0, geo.1, ayanamsha,
        )?;
        for mi in &intervals {
            let detail_at = |jd: f64| -> Result<GrahaDetailExtra, String> {
                let (_, _, _, details) =
                    eph.graha_pair_details(graha, Body::Sun, jd, geo.0, geo.1, ayanamsha)?;
                Ok(detail_extra(&details[0]))
            };
            if !mi.start_clamped {
                let name = format!("{}–astamayaH ({})", graha_hk(graha), mi.dir_set.as_deref().unwrap_or(""));
                collection.add_instance_with_extra(
                    FestivalInstance { name, jd_start: Some(mi.t_start), jd_end: None },
                    display_date(dailies, dates, mi.t_start, geo_pos.tz_offset),
                    EclipticExtra::Maudhya {
                        kind: "astamaya".to_string(),
                        graha: body_name_str(graha).to_string(),
                        direction_sa: mi.dir_set.clone(),
                        days: None,
                        detail: detail_at(mi.t_start)?,
                    },
                );
            }
            if !mi.end_clamped {
                let name = format!("{}–udayaH ({})", graha_hk(graha), mi.dir_rise.as_deref().unwrap_or(""));
                collection.add_instance_with_extra(
                    FestivalInstance { name, jd_start: None, jd_end: Some(mi.t_end) },
                    display_date(dailies, dates, mi.t_end, geo_pos.tz_offset),
                    EclipticExtra::Maudhya {
                        kind: "udaya".to_string(),
                        graha: body_name_str(graha).to_string(),
                        direction_sa: mi.dir_rise.clone(),
                        days: None,
                        detail: detail_at(mi.t_end)?,
                    },
                );
            }
        }
    }
    // Bālya/vārdhakya for Venus/Jupiter.
    for (graha, genitive, baalya, vardhakya) in [
        (Body::Venus, "zukrasya", 5i64, 15i64),
        (Body::Jupiter, "gurOH", 15, 15),
    ] {
        let intervals = compute_maudhya_intervals(
            eph, graha, pancha_jd_start - pad, pancha_jd_end + pad, geo.0, geo.1, ayanamsha,
        )?;
        for mi in &intervals {
            let detail_at = |jd: f64| -> Result<GrahaDetailExtra, String> {
                let (_, _, _, details) =
                    eph.graha_pair_details(graha, Body::Sun, jd, geo.0, geo.1, ayanamsha)?;
                Ok(detail_extra(&details[0]))
            };
            let point = |collection: &mut FestivalCollection,
                         name: String,
                         jd: f64,
                         kind: &str,
                         days: Option<i64>|
             -> Result<(), String> {
                collection.add_instance_with_extra(
                    FestivalInstance { name, jd_start: Some(jd), jd_end: None },
                    display_date(dailies, dates, jd, geo_pos.tz_offset),
                    EclipticExtra::Maudhya {
                        kind: kind.to_string(),
                        graha: body_name_str(graha).to_string(),
                        direction_sa: None,
                        days,
                        detail: detail_at(jd)?,
                    },
                );
                Ok(())
            };
            if !mi.start_clamped {
                point(collection, format!("{genitive}~vArdhakya-prArambhaH"), mi.t_start - vardhakya as f64, "vardhakya-prArambha", Some(vardhakya))?;
                point(collection, format!("{genitive}~vArdhakya-samApanam"), mi.t_start, "vardhakya-samApanam", None)?;
            }
            if !mi.end_clamped {
                point(collection, format!("{genitive}~bAlya-prArambhaH"), mi.t_end, "balya-prArambha", Some(baalya))?;
                point(collection, format!("{genitive}~bAlya-samApanam"), mi.t_end + baalya as f64, "balya-samApanam", None)?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Post-assignment passes ported for standalone generation:
// relative festivals (+varalakṣmī), festival numbers, anadhyāyana
// relative/cleanup, and generic cleanups (applier/__init__.py +
// rule_repo_based.assign_relative_festivals).
// ---------------------------------------------------------------------------

pub fn assign_festival_numbers(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_end: usize,
    collection: &mut FestivalCollection,
    rules_by_id: &HashMap<String, &Rule>,
    annual_start_year: i64,
) {
    if dailies.is_empty() {
        return;
    }
    let mut solar_starts: Vec<i64> = Vec::new();
    let mut lunar_starts: Vec<i64> = Vec::new();
    if dailies[0].lunar_month_index == 1.0 {
        lunar_starts.push(0);
    }
    for d in 1..core_end.min(dailies.len()) {
        if dailies[d].solar_month_at_sunset == 1 && dailies[d - 1].solar_month_at_sunset != 1 {
            solar_starts.push(d as i64);
        }
        if dailies[d].lunar_month_index == 1.0 && dailies[d - 1].lunar_month_index != 1.0 {
            lunar_starts.push(d as i64);
        }
    }
    let snapshot: Vec<(CivilDate, String)> = collection
        .instances_by_date
        .iter()
        .flat_map(|(d, m)| m.keys().map(move |id| (*d, id.clone())))
        .collect();
    for (date, fest_id) in snapshot {
        let Some(rule) = rules_by_id.get(&fest_id) else {
            continue;
        };
        let Some(tm) = &rule.timing else {
            continue;
        };
        let Some(year_start) = tm.year_start else {
            continue;
        };
        let era_off = crate::table::era_offset(tm.year_start_era.as_deref().unwrap_or("gregorian"));
        let base = annual_start_year + era_off - year_start;
        let Some(idx) = idx_of_date(dates, date) else {
            continue;
        };
        let idx = idx as i64;
        let fest_num: Option<i64> = match tm.month_type.as_deref() {
            Some("sidereal_solar_month") => {
                Some(base + solar_starts.iter().filter(|s| **s <= idx).count() as i64)
            }
            Some("lunar_month") => {
                Some(base + lunar_starts.iter().filter(|s| **s <= idx).count() as i64)
            }
            Some("gregorian") => Some(base),
            // Python hits an unbound variable for other month types
            // (one anomalous "solar_month" rule); skip ordinal there.
            _ => None,
        };
        let fest_num = match fest_num {
            Some(n) => n,
            None => continue,
        };
        if fest_num <= 0 {
            collection.delete_festival_date(&fest_id, date);
        } else {
            collection.ordinals.insert((date, fest_id), fest_num);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn assign_relative_festivals(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    rules: &[Rule],
    rule_names: &HashSet<String>,
    ayanamsha: Ayanamsha,
    opts: &RuleLookupOptions,
) -> Result<(), String> {
    if rule_names.contains("varalakSmI-vratam") {
        assign_varalakshmi(eph, dailies, dates, core_start, core_end, collection, ayanamsha, opts)?;
    }
    for rule in rules {
        let Some(tm) = &rule.timing else { continue };
        let Some(offset) = tm.offset else { continue };
        let anchor_raw = tm.anchor_festival_id.clone().unwrap_or_default();
        let anchor_days = collection.days_of(&anchor_raw);
        let anchor_days: Vec<CivilDate> = if !anchor_days.is_empty() || collection.id_to_days.contains_key(&anchor_raw) {
            anchor_days
        } else {
            let mut anchor_id = anchor_raw.clone();
            if anchor_id.contains("amAvAsyA") {
                anchor_id = anchor_id.trim_matches(|c| "sarva-".contains(c)).to_string();
            }
            let mut matched: Vec<String> = Vec::new();
            for fest_key in collection.id_to_days.keys() {
                if fest_key.contains(&anchor_id) {
                    if anchor_id.contains("amAvAsyA")
                        && !anchor_id.contains("bOdhAyana")
                        && fest_key.contains("bOdhAyana")
                    {
                        continue;
                    }
                    matched.push(fest_key.clone());
                }
            }
            if matched.len() == 1 {
                collection.days_of(&matched[0])
            } else {
                continue;
            }
        };
        for d in anchor_days {
            let target = date_add_days(d, offset);
            if let Some(idx) = idx_of_date(dates, target) {
                add_fd(collection, dailies, dates, &rule.id, idx);
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn assign_varalakshmi(
    eph: &Ephemeris,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
    ayanamsha: Ayanamsha,
    opts: &RuleLookupOptions,
) -> Result<(), String> {
    let mut purnima_idx: Option<usize> = None;
    for d in core_start..core_end.min(dailies.len()) {
        if dailies[d].lunar_month_index != 5.0 && dailies[d - 1].lunar_month_index != 5.0 {
            continue;
        }
        let (Some(b0), Some(b1)) = (
            boundary_angas(eph, &dailies[d - 1], "madhyaahna", AngaKind::Tithi, ayanamsha, opts)?,
            boundary_angas(eph, &dailies[d], "madhyaahna", AngaKind::Tithi, ayanamsha, opts)?,
        ) else {
            continue;
        };
        let mut decision = decide_paraviddha(&b0, &b1, 15, TITHI.num_angas, "madhyaahna");
        let mut base = d - 1;
        if decision == Some(1) && d + 1 < dailies.len() {
            if let Some(bt) = boundary_angas(eph, &dailies[d + 1], "madhyaahna", AngaKind::Tithi, ayanamsha, opts)? {
                if bt.start == 15 || bt.end == 15 {
                    decision = decide_paraviddha(&b1, &bt, 15, TITHI.num_angas, "madhyaahna");
                    base = d;
                }
            }
        }
        if let Some(fday) = decision {
            purnima_idx = Some(base + fday);
        }
    }
    let Some(pidx) = purnima_idx else {
        return Ok(());
    };
    let purnima_date = dates[pidx];
    let days_since_friday = (weekday_of(purnima_date) - 5).rem_euclid(7) as i64;
    let offset: i64 = if days_since_friday == 0 { 7 } else { days_since_friday };
    let target = date_add_days(purnima_date, -offset);
    if let Some(idx) = idx_of_date(dates, target) {
        add_fd(collection, dailies, dates, "varalakSmI-vratam", idx);
    }
    Ok(())
}

pub fn assign_relative_anadhyayana_days(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_end: usize,
    collection: &mut FestivalCollection,
) {
    for d in 1..core_end.min(dailies.len()) {
        let today_names: Vec<String> = collection
            .instances_by_date
            .get(&dates[d])
            .map(|m| m.keys().filter(|k| k.contains("anadhyAyaH")).cloned().collect())
            .unwrap_or_default();
        if today_names.is_empty() {
            continue;
        }
        let prev_names: Vec<String> = collection
            .instances_by_date
            .get(&dates[d - 1])
            .map(|m| m.keys().filter(|k| k.contains("anadhyAyaH")).cloned().collect())
            .unwrap_or_default();
        for f in today_names {
            if f.contains("pUrvarAtrau") {
                continue;
            }
            let should_add = if prev_names.is_empty() {
                true
            } else {
                prev_names.iter().all(|p| p.contains("AhNE"))
            };
            if should_add {
                let prev = &dailies[d - 1];
                collection.add_festival(
                    "anadhyAyaH~pUrvarAtrau",
                    dates[d - 1],
                    Some((prev.periods.raatrimaana.jd_start, prev.periods.raatrimaana.jd_end)),
                );
            }
        }
    }
}

pub fn cleanup_anadhyayana_festivals(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &mut FestivalCollection,
    rule_names: &HashSet<String>,
) {
    let _ = dailies;
    if !rule_names.contains("anadhyAyaH~1") {
        return;
    }
    const GROUPS: [(&str, &str, &str); 4] = [
        ("anadhyAyaH~14", "anadhyAyaH~15", "anadhyAyaH~16"),
        ("anadhyAyaH~15", "anadhyAyaH~16", "anadhyAyaH~16"),
        ("anadhyAyaH~29", "anadhyAyaH~30", "anadhyAyaH~1"),
        ("anadhyAyaH~30", "anadhyAyaH~1", "anadhyAyaH~1"),
    ];
    for (prev_f, next_f, nnext_f) in GROUPS {
        let mut prev_days = collection.days_of(prev_f);
        prev_days.sort();
        for d in prev_days {
            let next_date = date_add_days(d, 1);
            if idx_of_date(dates, next_date).is_none() {
                continue;
            }
            let has = |date: CivilDate, fid: &str| {
                collection
                    .instances_by_date
                    .get(&date)
                    .map_or(false, |m| m.contains_key(fid))
            };
            if !has(d, next_f) && !has(next_date, next_f) && !has(next_date, nnext_f) {
                if has(next_date, "anadhyAyaH~pUrvarAtrau") {
                    collection.delete_festival_date("anadhyAyaH~pUrvarAtrau", next_date);
                }
                if let Some(idx) = idx_of_date(dates, next_date) {
                    add_fd(collection, dailies, dates, next_f, idx);
                }
            }
        }
    }
}

pub fn cleanup_festivals(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &mut FestivalCollection,
) {
    if !collection.days_of("tripurOtsavaH").is_empty() {
        collection.delete_festival("mahA~kArttikI");
    }
    let purti_days = collection.days_of("mahAlaya-pakSa-tarpaNa-pUrtiH");
    let arambha_days = collection.days_of("mahAlaya-pakSa-ArambhaH");
    if !purti_days.is_empty() && !arambha_days.is_empty() {
        let end = *purti_days.iter().max().unwrap();
        let start = *arambha_days.iter().min().unwrap();
        let len = date_diff_days(end, start) + 1;
        if len < 16 {
            collection.delete_festival_date("mahAlaya-pakSa-tarpaNa-pUrtiH", end);
            let target = date_add_days(end, 1);
            if let Some(idx) = idx_of_date(dates, target) {
                add_fd(collection, dailies, dates, "mahAlaya-pakSa-tarpaNa-pUrtiH", idx);
            }
        }
    }
    for d in core_start..core_end.min(dailies.len()) {
        if d + 1 >= dailies.len() {
            break;
        }
        let today: Vec<String> = collection
            .instances_by_date
            .get(&dates[d])
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        for f in today {
            if f.contains("sAyana") || f.contains("anadhyAyaH") {
                continue;
            }
            let also_tomorrow = collection
                .instances_by_date
                .get(&dates[d + 1])
                .map_or(false, |m| m.contains_key(&f));
            if also_tomorrow {
                collection.delete_festival_date(&f, dates[d]);
            }
        }
    }
}
