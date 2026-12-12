//! Ayanamsha, anga types and anga span finding.
//! Port of jyotisha's temporal/zodiac (get_anga_float / AngaSpanFinder),
//! including the circular signed comparison of Anga indices.

use crate::ephemeris::{Body, Ephemeris};
use crate::time::{degnorm, lahiri_ayanamsa};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ayanamsha {
    VernalEquinoxAt0,
    ChitraAt180,
    AshviniStarting0,
    RashtriyaPanchangaTracking, // Lahiri
}

impl Ayanamsha {
    pub fn offset(&self, eph: &Ephemeris, jd: f64) -> f64 {
        match self {
            Ayanamsha::VernalEquinoxAt0 | Ayanamsha::AshviniStarting0 => 0.0,
            Ayanamsha::ChitraAt180 => eph.spica_longitude(jd) - 180.0,
            Ayanamsha::RashtriyaPanchangaTracking => lahiri_ayanamsa(jd),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AngaType {
    pub num_angas: i32,
    pub body_weights: &'static [(Body, f64)],
    pub mean_period_days: f64,
}

impl AngaType {
    pub fn arc_length(&self) -> f64 {
        360.0 / self.num_angas as f64
    }
}

pub const TITHI: AngaType = AngaType {
    num_angas: 30,
    body_weights: &[(Body::Moon, 1.0), (Body::Sun, -1.0)],
    mean_period_days: 29.530588,
};
pub const NAKSHATRA: AngaType = AngaType {
    num_angas: 27,
    body_weights: &[(Body::Moon, 1.0)],
    mean_period_days: 27.321661,
};
pub const YOGA: AngaType = AngaType {
    num_angas: 27,
    body_weights: &[(Body::Moon, 1.0), (Body::Sun, 1.0)],
    mean_period_days: 29.541,
};
pub const KARANA: AngaType = AngaType {
    num_angas: 60,
    body_weights: &[(Body::Moon, 1.0), (Body::Sun, -1.0)],
    mean_period_days: 29.4,
};
pub const RASHI: AngaType = AngaType {
    num_angas: 12,
    body_weights: &[(Body::Moon, 1.0)],
    mean_period_days: 27.321661,
};

/// Solar nakṣatra pāda (108), sun-only.
pub const SOLAR_NAKSH_PADA: AngaType = AngaType {
    num_angas: 108,
    body_weights: &[(Body::Sun, 1.0)],
    mean_period_days: 365.242 / 108.0,
};
/// Yoga pāda (108), sun+moon.
pub const YOGA_PADA: AngaType = AngaType {
    num_angas: 108,
    body_weights: &[(Body::Sun, 1.0), (Body::Moon, 1.0)],
    mean_period_days: 29.541 / 4.0,
};

/// Tropical month (sun's tropical rāśi), Ashvini-0 based in the
/// solstice (kauṇḍinyāyana) lunar assigner.
pub const TROPICAL_MONTH: AngaType = AngaType {
    num_angas: 12,
    body_weights: &[(Body::Sun, 1.0)],
    mean_period_days: 365.242,
};

/// Tithi pāda (120): (Moon - Sun) / 3°.
pub const TITHI_PADA: AngaType = AngaType {
    num_angas: 120,
    body_weights: &[(Body::Moon, 1.0), (Body::Sun, -1.0)],
    mean_period_days: 29.530588,
};
/// Nakṣatra pāda (108), Moon-only.
pub const NAKSHATRA_PADA: AngaType = AngaType {
    num_angas: 108,
    body_weights: &[(Body::Moon, 1.0)],
    mean_period_days: 27.321661,
};

pub fn graha_rashi(body: Body) -> AngaType {
    let mean_period_days = match body {
        Body::Sun => 365.242,
        Body::Mercury => 87.97,
        Body::Venus => 224.7,
        Body::Mars => 686.98,
        Body::Jupiter => 4333.0,
        Body::Saturn => 10756.0,
        Body::Rahu | Body::Ketu => 6798.383,
        Body::Moon => 27.321661,
    };
    // Leak-free static weights via match on body to &'static slices.
    let weights: &'static [(Body, f64)] = match body {
        Body::Sun => &[(Body::Sun, 1.0)],
        Body::Moon => &[(Body::Moon, 1.0)],
        Body::Mercury => &[(Body::Mercury, 1.0)],
        Body::Venus => &[(Body::Venus, 1.0)],
        Body::Mars => &[(Body::Mars, 1.0)],
        Body::Jupiter => &[(Body::Jupiter, 1.0)],
        Body::Saturn => &[(Body::Saturn, 1.0)],
        Body::Rahu => &[(Body::Rahu, 1.0)],
        Body::Ketu => &[(Body::Ketu, 1.0)],
    };
    AngaType {
        num_angas: 12,
        body_weights: weights,
        mean_period_days,
    }
}

pub fn next_anga(index: i32, num_angas: i32) -> i32 {
    (index - 1 + 1).rem_euclid(num_angas) + 1
}

/// Signed circular gap a-b in (-num/2, num/2] following Python Anga.__sub__.
pub fn anga_sub_signed(a: i32, b: i32, num_angas: i32) -> i32 {
    let gap = ((a - b).rem_euclid(num_angas)).min((b - a).rem_euclid(num_angas));
    if (a - 1 + gap).rem_euclid(num_angas) == b - 1 {
        -gap
    } else {
        gap
    }
}

pub fn anga_lt(a: i32, b: i32, num_angas: i32) -> bool {
    anga_sub_signed(a, b, num_angas) < 0
}

pub struct NakshatraDivision {
    pub jd: f64,
    pub ayanamsha: Ayanamsha,
}

impl NakshatraDivision {
    pub fn new(jd: f64, ayanamsha: Ayanamsha) -> Self {
        Self { jd, ayanamsha }
    }

    fn tropical_longitude(&self, eph: &Ephemeris, body: Body) -> Result<f64, String> {
        eph.longitude(body, self.jd)
    }

    pub fn get_anga_float(
        &self,
        eph: &Ephemeris,
        anga_type: AngaType,
    ) -> Result<f64, String> {
        // TITHI is ayanamsha-independent (Python uses VernalEquinoxAt0 for it).
        let offset = if anga_type.num_angas == 30 && anga_type.body_weights.len() == 2 {
            0.0
        } else {
            self.ayanamsha.offset(eph, self.jd)
        };
        let mut lcalc = 0.0;
        for &(body, weight) in anga_type.body_weights {
            let lon = self.tropical_longitude(eph, body)?;
            lcalc += weight * degnorm(lon - offset);
        }
        Ok(degnorm(lcalc) / anga_type.arc_length())
    }

    pub fn get_anga(&self, eph: &Ephemeris, anga_type: AngaType) -> Result<i32, String> {
        let f = self.get_anga_float(eph, anga_type)?;
        Ok(1 + f.floor() as i32)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AngaSpan {
    pub jd_start: Option<f64>,
    pub jd_end: Option<f64>,
    pub index: i32,
}

pub struct AngaSpanFinder {
    pub ayanamsha: Ayanamsha,
    pub anga_type: AngaType,
}

impl AngaSpanFinder {
    pub fn new(ayanamsha: Ayanamsha, anga_type: AngaType) -> Self {
        Self {
            ayanamsha,
            anga_type,
        }
    }

    fn division_at(&self, jd: f64) -> NakshatraDivision {
        NakshatraDivision::new(jd, self.ayanamsha)
    }

    fn get_anga(&self, eph: &Ephemeris, jd: f64) -> Result<i32, String> {
        self.division_at(jd).get_anga(eph, self.anga_type)
    }

    fn anga_float_offset(&self, eph: &Ephemeris, jd: f64, target_index: i32) -> Result<f64, String> {
        let f = self.division_at(jd).get_anga_float(eph, self.anga_type)?;
        let num = self.anga_type.num_angas as f64;
        if f > target_index as f64 {
            Ok(f - num)
        } else {
            Ok(f - (target_index - 1) as f64)
        }
    }

    fn bisect_root<F: Fn(f64) -> Result<f64, String>>(
        &self,
        func: &F,
        mut lo: f64,
        mut hi: f64,
    ) -> Result<Option<f64>, String> {
        let mut flo = func(lo)?;
        let fhi = func(hi)?;
        if flo == 0.0 {
            return Ok(Some(lo));
        }
        if flo * fhi > 0.0 {
            return Ok(None);
        }
        for _ in 0..100 {
            let mid = 0.5 * (lo + hi);
            let fm = func(mid)?;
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

    pub fn find_start_between(
        &self,
        eph: &Ephemeris,
        jd1: f64,
        jd2: f64,
        target_index: i32,
    ) -> Result<Option<f64>, String> {
        let num = self.anga_type.num_angas;
        let min_step = 0.5 * self.anga_type.mean_period_days / num as f64;
        let mut jd_bracket_l = jd1;
        let mut jd_now = jd1;
        loop {
            let anga_now = self.get_anga(eph, jd_now)?;
            if anga_lt(anga_now, target_index, num) {
                jd_bracket_l = jd_now;
            }
            if anga_now == target_index {
                let func = |x: f64| self.anga_float_offset(eph, x, target_index);
                return self.bisect_root(&func, jd_bracket_l, jd_now);
            }
            if jd_now >= jd2 {
                return Ok(None);
            }
            jd_now = (jd_now + min_step).min(jd2);
        }
    }

    pub fn find(
        &self,
        eph: &Ephemeris,
        jd1: f64,
        jd2: f64,
        target_index: i32,
    ) -> Result<Option<AngaSpan>, String> {
        let num = self.anga_type.num_angas;
        let jd_start = self.find_start_between(eph, jd1, jd2, target_index)?;
        let next = next_anga(target_index, num);
        let jd_end = self.find_start_between(eph, jd_start.unwrap_or(jd1), jd2, next)?;
        if jd_start.is_none() && jd_end.is_none() && self.get_anga(eph, jd1)? != target_index {
            return Ok(None);
        }
        Ok(Some(AngaSpan {
            jd_start,
            jd_end,
            index: target_index,
        }))
    }

    pub fn get_spans_in_period(
        &self,
        eph: &Ephemeris,
        jd_start: f64,
        jd_end: f64,
        target_index: i32,
    ) -> Result<Vec<AngaSpan>, String> {
        let mut spans = Vec::new();
        let mut jd_bracket_l = jd_start;
        while jd_bracket_l <= jd_end {
            let jd_bracket_r = (jd_bracket_l
                + (1.0 + 4.0 / self.anga_type.num_angas as f64) * self.anga_type.mean_period_days)
                .min(jd_end);
            let span = self.find(eph, jd_bracket_l, jd_bracket_r, target_index)?;
            match span {
                None => break,
                Some(span) => {
                    jd_bracket_l = span.jd_start.unwrap_or(jd_bracket_l)
                        + self.anga_type.mean_period_days
                            * (1.0 - 2.0 / self.anga_type.num_angas as f64);
                    spans.push(span);
                }
            }
        }
        Ok(spans)
    }

    /// All consecutive spans (any anga) overlapping [jd1, jd2], port of
    /// Python's get_all_angas_in_period(jd1, jd2).
    pub fn get_all_angas_in_period(
        &self,
        eph: &Ephemeris,
        jd1: f64,
        jd2: f64,
    ) -> Result<Vec<AngaSpan>, String> {
        let num = self.anga_type.num_angas;
        let mut spans = Vec::new();
        let mut anga_now = self.get_anga(eph, jd1)?;
        let mut jd_start: Option<f64> = None;
        while jd_start.unwrap_or(jd1) <= jd2 {
            let next = next_anga(anga_now, num);
            let jd_end = self.find_start_between(eph, jd_start.unwrap_or(jd1), jd2, next)?;
            spans.push(AngaSpan {
                jd_start,
                jd_end,
                index: anga_now,
            });
            match jd_end {
                None => break,
                Some(end) => {
                    anga_now = next;
                    jd_start = Some(end);
                }
            }
        }
        Ok(spans)
    }
}
