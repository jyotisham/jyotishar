//! Tithi festival assigner. Port of applier/tithi_festival.py.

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
use super::vaara::*;
use super::solar::*;
use super::ecliptic::*;
use super::nirnaya::*;
use super::relative::*;

// ---------------------------------------------------------------------------

pub(crate) const CHANDRA_MASA_HK: [&str; 13] = [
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
pub(crate) const NAKSHATRA_HK: [&str; 28] = [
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
pub(crate) const SANKATAHARA_HK: [&str; 14] = [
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
pub(crate) const SHUKLA_EKADASHI_HK: [&str; 14] = [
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
pub(crate) const KRISHNA_EKADASHI_HK: [&str; 14] = [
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
pub(crate) fn chandra_masa_hk(month: f64) -> String {
    let full = if month == month.trunc() {
        CHANDRA_MASA_HK[(month as i32).rem_euclid(13) as usize].to_string()
    } else {
        format!("adhika-{}", CHANDRA_MASA_HK[(month as i32 + 1).rem_euclid(13) as usize])
    };
    full.strip_suffix('H').map(str::to_string).unwrap_or(full)
}

pub(crate) fn ekadashi_base_hk(krishna: bool, month_index: f64) -> String {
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

pub(crate) fn tithi_at_sunrise(day: &DailyPanchaanga) -> i32 {
    day.sunrise_day_angas.tithis.first().map(|s| s.index).unwrap_or(0)
}

pub(crate) fn nak_at_sunrise(day: &DailyPanchaanga) -> i32 {
    day.sunrise_day_angas.nakshatras.first().map(|s| s.index).unwrap_or(0)
}

pub(crate) fn add_fd(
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
pub(crate) fn idx_of_date(dates: &[CivilDate], date: CivilDate) -> Option<usize> {
    dates.iter().position(|d| *d == date)
}

/// (start, end) anga indices touching kaala interval on a day.
#[allow(clippy::too_many_arguments)]
pub(crate) fn boundary_pair(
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

pub(crate) fn tithi_solar_sidereal_amaavaasyaa(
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

pub(crate) fn tithi_ishti(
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

pub(crate) fn tithi_amaavaasya_vyatiipaata(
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

pub(crate) fn is_month_amaavaasyaa(id: &str) -> bool {
    id.contains("amAvAsyA") && !id.contains('~')
}

pub(crate) fn tithi_bodhaayana_amaavaasyaa(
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

pub(crate) fn tithi_amaavaasyaa_soma(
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

pub(crate) fn tithi_chaturthi(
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

pub(crate) fn tithi_shasthi(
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

pub(crate) fn tithi_vishesha_saptami(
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

pub(crate) fn tithi_vishesha_akshaya(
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

pub(crate) fn tithi_ekaadashii(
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

pub(crate) fn tithi_mahaadvaadashii(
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

pub(crate) fn tithi_pradosha(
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

pub(crate) fn tithi_mahaa_paurnamii(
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

pub(crate) fn tithi_dinakshaya(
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

pub(crate) fn tithi_anadhyayana_days(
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

pub(crate) fn tithi_check_vinayaka(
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

pub(crate) const RASHI_HK: [&str; 13] = [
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
pub(crate) const PUSHKARA_HK: [&str; 13] = [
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
pub(crate) const TROPICAL_PUNYA_HK: [&str; 13] = [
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
pub(crate) const RTU_MASA_HK: [&str; 13] = [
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
