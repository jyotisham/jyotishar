//! Ecliptic festival assigner (eclipses, graha-yuddha,
//! maudhya/balya/vardhakya, pushkara transits, samkranti
//! transitions). Port of applier/ecliptic.py.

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
use super::nirnaya::*;
use super::relative::*;

#[derive(Debug, Clone)]
pub(crate) struct MaudhyaInterval {
    pub(crate) t_start: f64,
    pub(crate) t_zero: f64,
    pub(crate) t_end: f64,
    pub(crate) dir_set: Option<String>,
    pub(crate) dir_rise: Option<String>,
    pub(crate) start_clamped: bool,
    pub(crate) end_clamped: bool,
}

pub(crate) fn maudhya_limits(body: Body) -> Option<(f64, f64)> {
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
pub(crate) fn compute_maudhya_intervals(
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

pub(crate) fn ecliptic_tropical_punyakaala(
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
pub(crate) fn ecliptic_tropical_sankranti(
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
pub(crate) struct GeoPos {
    pub(crate) lon: f64,
    pub(crate) lat: f64,
    pub(crate) tz_offset: f64,
}

pub(crate) fn yaama_niyama_start(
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
pub(crate) fn ecliptic_solar_eclipses(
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
pub(crate) fn ecliptic_lunar_eclipses(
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
pub(crate) fn ecliptic_chandra_darshanam(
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
pub(crate) fn ecliptic_graha_yuddhas(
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
pub(crate) fn ecliptic_transits(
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
