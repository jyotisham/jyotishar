//! Lunar month assignment (multi-phase amaanta/purnimanta/
//! full-moon systems + solstice post-dark-10 system).
//! Port of temporal/month assigners + kauṇḍinyāyana solstice logic.

use crate::ephemeris::{Body, Ephemeris};
use crate::zodiac::{
    graha_rashi, AngaSpan, AngaSpanFinder, Ayanamsha, NakshatraDivision, TITHI, TROPICAL_MONTH,
};

use super::{DailyPanchaanga, DayAngas, LunarAssigner};

pub(crate) fn compute_lunar_month(
    eph: &Ephemeris,
    day_angas: &DayAngas,
    jd_sunrise: f64,
    jd_sunset: f64,
    jd_previous_sunset: f64,
    jd_next_sunrise: f64,
    latitude: f64,
    longitude: f64,
    tithi_at_sunrise: i32,
    ayanamsha: Ayanamsha,
    assigner: LunarAssigner,
    previous: Option<&DailyPanchaanga>,
) -> Result<(f64, i32), String> {
    if assigner == LunarAssigner::SolsticePostDark10 {
        return solstice_lunar_month_index(
            eph,
            jd_sunrise,
            jd_sunset,
            jd_previous_sunset,
            jd_next_sunrise,
            latitude,
            longitude,
            previous,
        );
    }
    let previous = previous.map(|p| (p.lunar_month_index, p.sunrise_day_angas.tithis.clone()));
    let (month_end_tithi, adhika_det_tithi) = assigner.params()?;
    let month_start_tithi = (month_end_tithi + 1) % 30;
    if let Some((prev_month, prev_tithis)) = &previous {
        let prev_tithi_at_sunrise = prev_tithis.first().map(|s| s.index).unwrap_or(0);
        let month_start_span = prev_tithis.iter().find(|s| s.index == month_start_tithi);
        let det_span = if adhika_det_tithi != month_end_tithi {
            prev_tithis.iter().find(|s| s.index == adhika_det_tithi)
        } else {
            None
        };
        let cond1 = month_start_span.map_or(false, |s| s.jd_start.is_some())
            || prev_tithi_at_sunrise == month_start_tithi;
        let cond2 = det_span.map_or(false, |s| s.jd_end.is_some())
            || prev_tithi_at_sunrise == adhika_det_tithi;
        if !cond1 && !cond2 {
            return Ok((*prev_month, tithi_at_sunrise));
        }
    }
    let _ = day_angas;
    let finder = AngaSpanFinder::new(Ayanamsha::AshviniStarting0, TITHI);
    let approx_days = if adhika_det_tithi < tithi_at_sunrise {
        (tithi_at_sunrise - adhika_det_tithi) as f64
    } else {
        (30 - (adhika_det_tithi - tithi_at_sunrise)) as f64
    };
    let prev_det = finder
        .find(
            eph,
            jd_sunrise - approx_days - 3.0,
            jd_sunrise - approx_days + 3.0,
            adhika_det_tithi,
        )?
        .ok_or("previous det tithi span not found")?;
    let prev_rashi = NakshatraDivision::new(prev_det.jd_end.unwrap(), ayanamsha)
        .get_anga(eph, graha_rashi(Body::Sun))?;
    let next_det = finder
        .find(
            eph,
            prev_det.jd_start.unwrap() + 24.0,
            prev_det.jd_start.unwrap() + 32.0,
            adhika_det_tithi,
        )?
        .ok_or("next det tithi span not found")?;
    let next_rashi = NakshatraDivision::new(next_det.jd_end.unwrap(), ayanamsha)
        .get_anga(eph, graha_rashi(Body::Sun))?;
    let is_adhika = prev_rashi == next_rashi;
    let mut month_id: f64 = if month_end_tithi == adhika_det_tithi {
        next_rashi as f64
    } else if is_adhika {
        next_rashi as f64
    } else if tithi_at_sunrise >= month_end_tithi && tithi_at_sunrise <= adhika_det_tithi {
        // Anga.__add__(1) wraps modulo 12.
        ((next_rashi - 1 + 1).rem_euclid(12) + 1) as f64
    } else {
        next_rashi as f64
    };
    if is_adhika {
        // Python: Anga + 0.5 with % num_angas wrap on the float index.
        month_id = (month_id + 0.5) % 12.0;
    }
    Ok((month_id, tithi_at_sunrise))
}

/// Anga.__add__ for 12-anga types with float offsets (angas.py):
/// offset < 1: (index + offset) % 12; else (index - 1 + offset) % 12 + 1.
pub(crate) fn anga_add_f64(index: f64, offset: f64) -> f64 {
    if offset < 1.0 {
        (index + offset).rem_euclid(12.0)
    } else {
        (index - 1.0 + offset).rem_euclid(12.0) + 1.0
    }
}

pub(crate) fn is_tithi_post_dark10(eph: &Ephemeris, jd: f64) -> Result<bool, String> {
    // tithi.get_tithi(jd).index > 24 (Kṛṣṇa-daśamī or later).
    let tithi = NakshatraDivision::new(jd, Ayanamsha::AshviniStarting0).get_anga(eph, TITHI)?;
    Ok(tithi > 24)
}

/// Port of zodiac.get_previous_solstice_month_span: the span of the
/// most recent tropical month 4 (summer solstice, lon 90°) or 10
/// (winter solstice, lon 270°) at/before `jd`, chosen by the tropical
/// month containing jd.
pub(crate) fn previous_solstice_span(eph: &Ephemeris, jd: f64) -> Result<AngaSpan, String> {
    let tropical_month =
        NakshatraDivision::new(jd, Ayanamsha::AshviniStarting0).get_anga(eph, TROPICAL_MONTH)?;
    let target = if (4..10).contains(&tropical_month) { 4 } else { 10 };
    let months_past = (tropical_month - target).rem_euclid(12) as f64;
    let finder = AngaSpanFinder::new(Ayanamsha::AshviniStarting0, TROPICAL_MONTH);
    let span = finder
        .find(
            eph,
            jd - (months_past * 31.0 + 35.0),
            jd - months_past * 31.0 + 35.0,
            target,
        )?
        .ok_or("previous solstice span not found")?;
    if span.jd_start.is_none() {
        return Err("previous solstice span has no start".to_string());
    }
    Ok(span)
}

/// Port of _get_previous_post_dark_10_tropical_solar_month_span
/// (recursive in Python; loop here): the first solstice of the most
/// recent run of consecutive post-dark-10 solstices, searching back
/// from `jd`.
pub(crate) fn previous_post_dark10_span(eph: &Ephemeris, jd: f64) -> Result<AngaSpan, String> {
    let mut jd_cur = jd;
    for _ in 0..200 {
        let s = previous_solstice_span(eph, jd_cur)?;
        let s_start = s.jd_start.unwrap();
        let p = previous_solstice_span(eph, s_start - 1.0)?;
        let p_start = p.jd_start.unwrap();
        if is_tithi_post_dark10(eph, s_start)? && !is_tithi_post_dark10(eph, p_start)? {
            return Ok(s);
        }
        jd_cur = p_start + 15.0;
    }
    Err("post-dark-10 solstice search did not converge".to_string())
}

/// Port of SolsticePostDark10AdhikaAssigner._get_month(jd).
pub(crate) fn solstice_get_month(eph: &Ephemeris, jd: f64) -> Result<f64, String> {
    let tithi_finder = AngaSpanFinder::new(Ayanamsha::AshviniStarting0, TITHI);
    let next30 = tithi_finder
        .get_spans_in_period(eph, jd, jd + 35.0, 30)?
        .into_iter()
        .next()
        .ok_or("no tithi-30 span found")?;
    let next30_end = next30.jd_end.ok_or("tithi-30 span has no end")?;
    let anchor = previous_post_dark10_span(eph, next30_end)?;
    let anchor_start = anchor.jd_start.unwrap();
    let prev_month = anga_add_f64(anchor.index as f64, 0.5);
    if anchor_start >= jd {
        return Ok(prev_month);
    }
    // _month_from_previous_jd_month_provisional with an adhika prev month.
    let n = tithi_finder
        .get_spans_in_period(eph, anchor_start, jd, 1)?
        .len() as f64;
    let operand = (n - 0.5).max(0.0);
    Ok(anga_add_f64(prev_month, operand))
}

/// Port of SolsticePostDark10AdhikaAssigner.set_date, returning only
/// the lunar month index.  The kauṇḍinyāyana day number is computed
/// locally; only its ==1 test matters here (the other branches yield
/// 2, 29 or 30, or prev+1 >= 2), so `lunar_tithi_index` keeps its
/// tithi-at-sunrise meaning (spec option A).
#[allow(clippy::too_many_arguments)]
pub(crate) fn solstice_lunar_month_index(
    eph: &Ephemeris,
    jd_sunrise: f64,
    jd_sunset: f64,
    jd_previous_sunset: f64,
    jd_next_sunrise: f64,
    latitude: f64,
    longitude: f64,
    previous: Option<&DailyPanchaanga>,
) -> Result<(f64, i32), String> {
    let jd_noon = 0.5 * (jd_sunrise + jd_sunset);
    let noon_tithi =
        NakshatraDivision::new(jd_noon, Ayanamsha::AshviniStarting0).get_anga(eph, TITHI)?;
    // Full _get_day port (month/__init__.py:222).
    let day: i32 = if noon_tithi == 1 || noon_tithi == 2 {
        // get_jd_prev_day_noon, incl. its literal fallback (previous
        // sunset to next-rise after jd_next_sunrise-1.2).
        let jd_prev_day_noon = match previous {
            Some(p) => 0.5 * (p.jd_sunrise + p.jd_sunset),
            None => {
                let rise = eph
                    .find_rise(Body::Sun, jd_next_sunrise - 1.2, longitude, latitude, 0.0)?
                    .0;
                if rise == 0.0 {
                    return Err("no sunrise found for prev-day-noon fallback".to_string());
                }
                0.5 * (jd_previous_sunset + rise)
            }
        };
        let finder = AngaSpanFinder::new(Ayanamsha::AshviniStarting0, TITHI);
        match finder.find(eph, jd_prev_day_noon, jd_noon, 1)? {
            Some(span) if span.jd_start.map_or(false, |s| s > jd_prev_day_noon) => 1,
            _ => 2,
        }
    } else if noon_tithi < 29 {
        match previous {
            Some(p) => p.lunar_day_index + 1,
            None => noon_tithi,
        }
    } else {
        // noon_tithi in {29, 30}: get_jd_next_day_noon uses rising
        // time after jd_next_sunrise (Python's literal code).
        let rise_next = eph
            .find_rise(Body::Sun, jd_next_sunrise, longitude, latitude, 0.0)?
            .0;
        if rise_next == 0.0 {
            return Err("no sunrise found for next-day-noon".to_string());
        }
        let jd_next_day_noon = 0.5 * (jd_next_sunrise + rise_next);
        let finder = AngaSpanFinder::new(Ayanamsha::AshviniStarting0, TITHI);
        match finder.find(eph, jd_noon, jd_next_day_noon, 1)? {
            None => 29,
            Some(_) => 30,
        }
    };
    let month = if day == 1 {
        solstice_get_month(eph, jd_noon + 2.0)?
    } else if let Some(p) = previous {
        p.lunar_month_index
    } else {
        solstice_get_month(eph, jd_noon)?
    };
    Ok((month, day))
}

pub(crate) fn bisect_sign_change<F: Fn(f64) -> Result<f64, String>>(
    f: &F,
    mut lo: f64,
    mut hi: f64,
) -> Result<Option<f64>, String> {
    let mut flo = f(lo)?;
    let fhi = f(hi)?;
    if flo == 0.0 {
        return Ok(Some(lo));
    }
    if flo * fhi > 0.0 {
        return Ok(None);
    }
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        let fm = f(mid)?;
        if fm == 0.0 || hi - lo < 1e-10 {
            return Ok(Some(mid));
        }
        if (flo < 0.0) == (fm < 0.0) {
            lo = mid;
            flo = fm;
        } else {
            hi = mid;
        }
    }
    Ok(Some(0.5 * (lo + hi)))
}

