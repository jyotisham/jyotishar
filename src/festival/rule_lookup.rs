//! Generic rule-lookup assigner (month-day, month-anga,
//! intersection, vaara-conditioned, month-transition).
//! Port of applier/rule_repo_based.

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
use super::tithi::*;
use super::vaara::*;
use super::solar::*;
use super::ecliptic::*;
use super::nirnaya::*;
use super::relative::*;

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

pub(crate) fn anga_type_of(kind: AngaKind) -> Option<AngaType> {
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
pub(crate) fn find_vara_span(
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
pub(crate) const SANKRANTI_PUNYA_NAMES: [&str; 13] = [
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
pub(crate) const PUNYA_KAALA: [(f64, f64); 12] = [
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
pub(crate) const SAMVATSARA_NAMES: [&str; 61] = [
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

pub(crate) fn anga_at(eph: &Ephemeris, jd: f64, ayanamsha: Ayanamsha, kind: &str) -> Result<i32, String> {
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

pub struct RuleLookupOptions {
    pub aparaahna_as_second_half: bool,
    pub prefer_eight_fold: bool,
}

pub(crate) fn kind_from_str(s: &str) -> Option<AngaKind> {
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

pub(crate) fn resolve_anga_numbers(spec: &AngaSpec) -> Result<Vec<i32>, String> {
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
pub(crate) fn spans_for_kind(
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
pub(crate) fn spans_in_interval(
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
pub(crate) struct Boundary {
    pub(crate) start: i32,
    pub(crate) end: i32,
    pub(crate) jd_start: f64,
    pub(crate) jd_end: f64,
}

/// Boundary angas of `kind` touching `kaala` on `day` (port of
/// get_2_day_interval_boundary_angas for one day, incl. the
/// प्राक्तनारुणोदयः special span recomputation).
pub(crate) fn boundary_angas(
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

pub(crate) fn anga_offset(index: i32, delta: i32, num: i32) -> i32 {
    (index - 1 + delta).rem_euclid(num) + 1
}

pub(crate) fn anga_gt(a: i32, b: i32, num: i32) -> bool {
    crate::zodiac::anga_sub_signed(a, b, num) > 0
}
pub(crate) fn anga_ge(a: i32, b: i32, num: i32) -> bool {
    crate::zodiac::anga_sub_signed(a, b, num) >= 0
}
pub(crate) fn anga_lt(a: i32, b: i32, num: i32) -> bool {
    crate::zodiac::anga_sub_signed(a, b, num) < 0
}

pub(crate) fn decide_paraviddha(b0: &Boundary, b1: &Boundary, target: i32, num: i32, kaala_raw: &str) -> Option<usize> {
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

pub(crate) fn decide_puurvaviddha(b0: &Boundary, b1: &Boundary, target: i32, num: i32, kaala_raw: &str) -> Option<usize> {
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

pub(crate) fn compare_vyaapti_duration(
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

pub(crate) fn decide_vyaapti(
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

pub(crate) fn decide_priority(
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
pub(crate) fn day_month_day_trans(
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

pub(crate) fn transits_after_sunrise(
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
pub(crate) fn month_at_kaala(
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

pub(crate) fn month_matches(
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

pub(crate) fn check_lunar_month_match(fday_month: f64, tm: &Timing, collection: &FestivalCollection, fest_id: &str) -> bool {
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
pub(crate) fn should_assign_festival(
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
pub(crate) fn tithi_attributed_month(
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
pub(crate) fn month_anga_candidate(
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

pub(crate) fn day_month_value_of(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    idx: usize,
    month_type: &str,
) -> f64 {
    day_month_day_trans(&dailies[idx], dates[idx], month_type).0
}

/// Port of apply_month_day_events for one day + month system.
pub(crate) fn apply_month_day_events(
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
pub(crate) fn apply_month_anga_events(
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
pub(crate) fn apply_intersection_events(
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
pub(crate) fn apply_vaara_conditioned_events(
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
pub(crate) fn apply_month_transition_events(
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
