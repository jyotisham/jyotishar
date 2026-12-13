//! Festival core types and cross-assigner helpers.
//! Port of the shared parts of temporal/festival (Panchaanga
//! add_festival* semantics, festival_id_to_instance storage)
//! and applier/__init__.py common utilities.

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

pub(crate) fn extract_id(text: &str) -> Option<String> {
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

pub(crate) fn full_day_interval(daily: &DailyPanchaanga) -> Option<(f64, f64)> {
    Some((daily.jd_sunrise, daily.jd_next_sunrise))
}

pub(crate) fn weekday_of(date: CivilDate) -> i32 {
    crate::time::weekday_from_civil(date.0, date.1, date.2)
}

/// Port of VaraFestivalAssigner (vaara.py) operating on a prepared
/// sequence of daily panchaangas (with prior-padding days included by
/// the caller in `dailies`/`dates`, mirroring Python's index ranges).

// -- shared helpers extracted from the assigner modules --

pub(crate) fn nakshatra_at(eph: &Ephemeris, jd: f64, ayanamsha: Ayanamsha) -> Result<i32, String> {
    NakshatraDivision::new(jd, ayanamsha).get_anga(eph, NAKSHATRA)
}

pub(crate) fn tithi_at(eph: &Ephemeris, jd: f64, ayanamsha: Ayanamsha) -> Result<i32, String> {
    NakshatraDivision::new(jd, ayanamsha).get_anga(eph, TITHI)
}

pub(crate) fn full_day_of(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    date: CivilDate,
) -> Option<(f64, f64)> {
    dates
        .iter()
        .position(|d| *d == date)
        .map(|i| (dailies[i].jd_sunrise, dailies[i].jd_next_sunrise))
}

pub(crate) fn add_festival_on(
    collection: &mut FestivalCollection,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    name: &str,
    date: CivilDate,
) {
    collection.add_festival(name, date, full_day_of(dailies, dates, date));
}

#[allow(clippy::too_many_arguments)]

pub(crate) fn day_index_of_jd(dailies: &[DailyPanchaanga], jd: f64) -> Option<usize> {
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

pub(crate) fn local_day_index(dailies: &[DailyPanchaanga], jd: f64) -> Option<usize> {
    let idx = (jd - dailies[0].julian_day_start).floor() as i64;
    if idx < 0 || (idx as usize) >= dailies.len() {
        None
    } else {
        Some(idx as usize)
    }
}

pub(crate) fn graha_hk(body: Body) -> &'static str {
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

pub(crate) fn body_name_str(body: Body) -> &'static str {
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

pub(crate) fn detail_extra(d: &crate::ephemeris::GrahaPairDetail) -> GrahaDetailExtra {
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

pub(crate) fn display_date(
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

