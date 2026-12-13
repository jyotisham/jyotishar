//! Nirnaya (named-procedure) festival assigner.
//! Port of temporal/festival/nirnaya.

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
use super::rule_lookup::*;
use super::tithi::*;
use super::vaara::*;
use super::solar::*;
use super::ecliptic::*;
use super::priority::*;
use super::relative::*;

pub(crate) fn nirnaya_graha_by_name(name: &str) -> Option<Body> {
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
pub(crate) struct NirnayaCandidate {
    pub(crate) month_number: f64,
    pub(crate) kind: AngaKind,
    pub(crate) anga_type_str: String,
    pub(crate) anga_number: i32,
    pub(crate) kaala: String,
    pub(crate) priority: String,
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
