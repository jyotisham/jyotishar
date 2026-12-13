//! Vaara festival assigner. Port of applier/vaara.py.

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
use super::solar::*;
use super::ecliptic::*;
use super::nirnaya::*;
use super::relative::*;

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

pub(crate) fn assign_bhriguvara(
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

pub(crate) fn assign_vishesha_mahashivaratri(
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

pub(crate) fn assign_tithi_vara_budhashtami(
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

pub(crate) fn pass() {}

pub(crate) fn _get_visha_yoga_pinned_end(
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

pub(crate) fn assign_nakshatra_vara_yoga(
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

pub(crate) fn assign_vara_yoga(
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

