//! Priority (paraviddha/puurvaviddha/vyaapti) decision logic.
//! Port of temporal/festival/priority_decision.py.

use crate::ephemeris::Ephemeris;
use crate::zodiac::{AngaSpanFinder, Ayanamsha};

use super::rule_lookup::{
    anga_ge, anga_gt, anga_lt, anga_offset, anga_type_of, AngaKind, Boundary,
};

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
