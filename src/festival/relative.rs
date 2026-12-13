//! Post-assignment passes: festival numbering, relative
//! festivals, anadhyayana relative/cleanup, generic cleanups.
//! Port of applier/__init__.py + rule_repo_based relative logic.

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

use super::common::*;
use super::rules::*;
use super::priority::*;
use super::rule_lookup::*;
use super::tithi::*;
use super::vaara::*;
use super::solar::*;
use super::ecliptic::*;
use super::nirnaya::*;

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
pub(crate) fn assign_varalakshmi(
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
