//! Solar festival assigner. Port of applier/solar.py.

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
use super::ecliptic::*;
use super::nirnaya::*;
use super::relative::*;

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

pub(crate) fn solar_punyakaala(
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

pub(crate) fn solar_mahodaya_ardhodaya(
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

pub(crate) fn solar_kaaradaiyan(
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

pub(crate) fn solar_kuchela(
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

pub(crate) fn solar_ushah_kaala(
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

pub(crate) fn solar_mesha_sankranti(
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

pub(crate) fn solar_vishesha_vyatipata(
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
pub(crate) fn solar_agni_nakshatra(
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

pub(crate) fn solar_garbhottam(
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
pub(crate) fn solar_padmaka(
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
pub(crate) fn solar_anadhyayana_dvadashi(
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
pub(crate) fn solar_vaarunii(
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
pub(crate) fn solar_mahamagha(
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
