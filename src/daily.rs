//! Daily panchaanga core: sunrise/sunset, graha rise/set, and the
//! sunrise-day anga spans (tithi, nakshatra, yoga, karana, rashi and
//! graha rashi spans).  Port of the corresponding parts of
//! jyotisha's spatio_temporal/daily.py + temporal/time.py.
//!
//! Festival assignment, lunar-month determination, lagna/hora and
//! day-length periods are not yet ported (see README roadmap).

use std::collections::HashMap;

use crate::ephemeris::{Body, Ephemeris};
use crate::time::gregorian_to_jd;
use crate::zodiac::{
    graha_rashi, AngaSpan, AngaSpanFinder, AngaType, Ayanamsha, NakshatraDivision, KARANA,
    NAKSHATRA, RASHI, TITHI, YOGA,
};

pub const SOLAR_NAKSH: AngaType = AngaType {
    num_angas: 27,
    body_weights: &[(Body::Sun, 1.0)],
    mean_period_days: 365.242,
};

#[derive(Debug, Clone)]
pub struct DayAngas {
    pub tithis: Vec<AngaSpan>,
    pub nakshatras: Vec<AngaSpan>,
    pub yogas: Vec<AngaSpan>,
    pub karanas: Vec<AngaSpan>,
    pub rashis: Vec<AngaSpan>,
    pub solar_nakshatras: Vec<AngaSpan>,
    pub graha_rashis: HashMap<Body, Vec<AngaSpan>>,
}

impl DayAngas {
    pub fn anga_at_jd(&self, jd: f64, kind: &str) -> Option<i32> {
        let spans: &[AngaSpan] = match kind {
            "tithi" => &self.tithis,
            "nakshatra" => &self.nakshatras,
            "yoga" => &self.yogas,
            "karana" => &self.karanas,
            "rashi" => &self.rashis,
            "solar_nakshatra" => &self.solar_nakshatras,
            _ => return None,
        };
        spans
            .iter()
            .find(|s| {
                (s.jd_start.is_none() || s.jd_start.unwrap() <= jd)
                    && (s.jd_end.is_none() || jd < s.jd_end.unwrap())
            })
            .map(|s| s.index)
    }
}

#[derive(Debug, Clone)]
pub struct DailyPanchaanga {
    pub julian_day_start: f64,
    pub jd_sunrise: f64,
    pub jd_sunset: f64,
    pub jd_previous_sunset: f64,
    pub jd_next_sunrise: f64,
    pub graha_rise_jd: HashMap<Body, f64>,
    pub graha_set_jd: HashMap<Body, f64>,
    pub sunrise_day_angas: DayAngas,
    pub solar_month_at_sunset: i32,
    pub solar_day_at_sunset: i32,
    pub solar_month_transition_jd: Option<f64>,
}

const GRAHA_RASHI_BODIES: [Body; 8] = [
    Body::Mercury,
    Body::Venus,
    Body::Mars,
    Body::Jupiter,
    Body::Saturn,
    Body::Rahu,
    Body::Ketu,
    Body::Sun,
];

impl DailyPanchaanga {
    pub fn new(
        eph: &Ephemeris,
        latitude: f64,
        longitude: f64,
        utc_offset_hours: f64,
        date: (i64, i64, i64),
        ayanamsha: Ayanamsha,
        previous: Option<&DailyPanchaanga>,
    ) -> Result<Self, String> {
        let julian_day_start =
            gregorian_to_jd(date.0, date.1, date.2, 0.0) - utc_offset_hours / 24.0;
        let jd_sunrise = match previous {
            Some(p) if p.jd_next_sunrise != 0.0 => p.jd_next_sunrise,
            _ => eph.find_rise(Body::Sun, julian_day_start, longitude, latitude, 0.0)?.0,
        };
        let jd_sunset = eph.find_set(Body::Sun, jd_sunrise, longitude, latitude, 0.0)?.0;
        if jd_sunset == 0.0 {
            return Err("No sunset was computed (beyond the polar circle?)".to_string());
        }
        let jd_previous_sunset = match previous {
            Some(p) if p.jd_sunset != 0.0 => p.jd_sunset,
            _ => eph.find_set(Body::Sun, jd_sunrise - 1.0, longitude, latitude, 0.0)?.0,
        };
        let jd_next_sunrise = eph.find_rise(Body::Sun, jd_sunset, longitude, latitude, 0.0)?.0;

        let mut graha_rise_jd = HashMap::new();
        let mut graha_set_jd = HashMap::new();
        for body in [
            Body::Saturn,
            Body::Jupiter,
            Body::Mars,
            Body::Venus,
            Body::Mercury,
            Body::Rahu,
            Body::Ketu,
            Body::Moon,
        ] {
            graha_rise_jd.insert(
                body,
                eph.find_rise(body, jd_sunrise, longitude, latitude, 0.0)?.0,
            );
            graha_set_jd.insert(
                body,
                eph.find_set(body, jd_sunrise, longitude, latitude, 0.0)?.0,
            );
        }

        let all_spans = |anga_type: AngaType, ay: Ayanamsha| -> Result<Vec<AngaSpan>, String> {
            AngaSpanFinder::new(ay, anga_type)
                .get_all_angas_in_period(eph, jd_sunrise, jd_next_sunrise)
        };
        let tithis = all_spans(TITHI, Ayanamsha::AshviniStarting0)?;
        let nakshatras = all_spans(NAKSHATRA, ayanamsha)?;
        let yogas = all_spans(YOGA, ayanamsha)?;
        let karanas = all_spans(KARANA, ayanamsha)?;
        let rashis = all_spans(RASHI, ayanamsha)?;
        let solar_nakshatras = all_spans(SOLAR_NAKSH, ayanamsha)?;
        let mut graha_rashis = HashMap::new();
        for body in GRAHA_RASHI_BODIES {
            graha_rashis.insert(body, all_spans(graha_rashi(body), ayanamsha)?);
        }
        let sunrise_day_angas = DayAngas {
            tithis,
            nakshatras,
            yogas,
            karanas,
            rashis,
            solar_nakshatras,
            graha_rashis,
        };

        // Solar (sidereal) date at sunset, port of compute_solar_day_sunset.
        let solar_month = NakshatraDivision::new(jd_sunset, ayanamsha)
            .get_anga(eph, graha_rashi(Body::Sun))?;
        let (solar_day, solar_transition) = match previous {
            Some(p) if p.solar_day_at_sunset < 28 => (p.solar_day_at_sunset + 1, None),
            _ => {
                let finder = AngaSpanFinder::new(ayanamsha, graha_rashi(Body::Sun));
                let span = finder.find(eph, jd_sunset - 32.0, jd_sunset + 5.0, solar_month)?;
                let (day, transition) = match span {
                    Some(span) => {
                        let start = span.jd_start.unwrap_or(jd_sunset - 32.0);
                        // Count sunsets in (span start .. sunset + 1/48 d].
                        let mut count = 0;
                        let mut jd = start;
                        let jd_end = jd_sunset + 1.0 / 48.0;
                        while jd < jd_end {
                            let jd_set =
                                eph.find_set(Body::Sun, jd, longitude, latitude, 0.0)?.0;
                            if jd_set == 0.0 || jd_set <= jd {
                                break;
                            }
                            if jd_set < jd_end {
                                count += 1;
                            }
                            jd = jd_set + 1.0 / 48.0;
                        }
                        let transition = if count == 1 && span.jd_start.map_or(false, |s| s > jd_sunrise) {
                            span.jd_start
                        } else if count >= 29 && span.jd_end.map_or(false, |e| e < jd_next_sunrise) {
                            span.jd_end
                        } else {
                            None
                        };
                        (count, transition)
                    }
                    None => (1, None),
                };
                (day, transition)
            }
        };

        Ok(Self {
            julian_day_start,
            jd_sunrise,
            jd_sunset,
            jd_previous_sunset,
            jd_next_sunrise,
            graha_rise_jd,
            graha_set_jd,
            sunrise_day_angas,
            solar_month_at_sunset: solar_month,
            solar_day_at_sunset: solar_day,
            solar_month_transition_jd: solar_transition,
        })
    }
}
