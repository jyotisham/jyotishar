//! Daily panchaanga core: sunrise/sunset, graha rise/set, sunrise-day
//! anga spans (tithi, nakshatra, yoga, karana, rashi and graha rashi),
//! lunar date (multi-lunar-phase assigners), lagna, hora, and
//! day-length periods.  Port of jyotisha's spatio_temporal/daily.py,
//! temporal/month and temporal/interval.
//!
//! Festival assignment is in crate::festival (vaara assigner ported;
//! other assigners pending - see README roadmap).

use std::collections::HashMap;

use crate::ephemeris::{ascendant_longitude, Body, Ephemeris};
use crate::time::{gregorian_to_jd, weekday_from_civil};
use crate::zodiac::{
    graha_rashi, AngaSpan, AngaSpanFinder, AngaType, Ayanamsha, NakshatraDivision, KARANA,
    NAKSHATRA, RASHI, TITHI, TROPICAL_MONTH, YOGA,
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
    /// Civil (Gregorian) date of this day in the requested timezone frame.
    pub date: (i64, i64, i64),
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
    /// Tropical (Ashvini-0) solar date at sunset, port of Python's
    /// set_tropical_date_sunset.  Month numbering is offset by one
    /// rāśi vs the tropical longitude (month = rāśi % 12 + 1), exactly
    /// as in Python.
    pub tropical_month_at_sunset: i32,
    pub tropical_day_at_sunset: i32,
    pub tropical_month_transition_jd: Option<f64>,
    /// Lunar date: month index (x.5 = adhika month) and tithi index at sunrise.
    pub lunar_month_index: f64,
    pub lunar_tithi_index: i32,
    /// Lunar day number as reckoned by the assigner (Python
    /// `lunar_date.index`): tithi-at-sunrise for multi-phase systems,
    /// the kauṇḍinyāyana noon-based day for SolsticePostDark10.
    pub lunar_day_index: i32,
    pub periods: DayLengthBasedPeriods,
    /// (lagna index 1..12, lagna end JD) starting with the lagna at sunrise.
    pub lagna_data: Vec<(i32, f64)>,
    /// (hora graha, hora end JD) for the 24 horas from sunrise.
    pub hora_data: Vec<(usize, Body, f64)>,
}

/// Lunar month assignment systems (port of temporal/month assigners).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LunarAssigner {
    AmaantaNewMoon,
    PurnimantaNewMoon,
    FullMoonSidereal,
    SolsticePostDark10,
}

impl LunarAssigner {
    fn params(&self) -> Result<(i32, i32), String> {
        // (month_end_tithi, adhika_maasa_det_tithi)
        Ok(match self {
            LunarAssigner::AmaantaNewMoon => (30, 30),
            LunarAssigner::PurnimantaNewMoon => (15, 30),
            LunarAssigner::FullMoonSidereal => (15, 15),
            // Handled by solstice_lunar_month_index(); params unused.
            LunarAssigner::SolsticePostDark10 => (30, 30),
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Interval {
    pub jd_start: f64,
    pub jd_end: f64,
}

/// Fraction-of-span interval (port of temporal/interval.get_interval):
/// the sub-interval covering parts lo..=hi (1-based part indices in the
/// Python call are converted by callers to inclusive 0-based lo..hi).
pub fn interval_part(start_jd: f64, end_jd: f64, lo: i32, hi: i32, num_parts: i32) -> Interval {
    Interval {
        jd_start: start_jd + (end_jd - start_jd) * (lo as f64 / num_parts as f64),
        jd_end: start_jd + (end_jd - start_jd) * ((hi + 1) as f64 / num_parts as f64),
    }
}

pub fn interval_one(start_jd: f64, end_jd: f64, part: i32, num_parts: i32) -> Interval {
    interval_part(start_jd, end_jd, part, part, num_parts)
}

#[derive(Debug, Clone)]
pub struct TbMuhurta {
    pub jd_start: f64,
    pub jd_end: f64,
    pub muhurta_id: i32,
    /// Python TbSayanaMuhuurta.is_nirviirya (faithful port, incl. the
    /// inverted VIRILE_MUHUURTA_INDICES naming in the original).
    pub is_nirviirya: bool,
}

pub const VIRILE_MUHUURTA_INDICES: [i32; 8] = [2, 3, 5, 6, 8, 9, 11, 12];

#[derive(Debug, Clone)]
pub struct FifteenFold {
    pub preceding_arunodaya: Interval,
    pub braahma: Interval,
    pub praatah: Interval,
    pub saangava: Interval,
    pub madhyaahna: Interval,
    pub aparaahna: Interval,
    pub saayaahna: Interval,
    pub puurvaahna3: Interval,
    pub madhyaahna3: Interval,
    pub aparaahna3: Interval,
    pub puurvaraatri3: Interval,
    pub praatas_sandhyaa: Interval,
    pub maadhyaahnika_sandhyaa: Interval,
    pub saayam_sandhyaa: Interval,
    pub pradosha: Interval,
    pub madhyaraatri: Interval,
    pub nishiitha: Interval,
    pub shraaddhaarambha_mukhya: Interval,
    pub shraaddhaarambha_gauna: Interval,
    pub shraaddha_kaala: Interval,
    pub raudra: Interval,
    pub chaitra: Interval,
    pub maitra: Interval,
    pub saalakata: Interval,
    pub saavitra: Interval,
    pub jayanta: Interval,
    pub gaandharva: Interval,
    pub kutapa: Interval,
    pub rauhina: Interval,
    pub virinchi: Interval,
    pub vijaya: Interval,
    pub nairrita: Interval,
    pub mahendra: Interval,
    pub varuna: Interval,
    pub bodha: Interval,
    pub shankara: Interval,
    pub ajapaat: Interval,
    pub ahirbudhnya: Interval,
    pub puushaka: Interval,
    pub aashvina: Interval,
    pub yaamyava: Interval,
    pub aahneya: Interval,
    pub vaidhaatra: Interval,
    pub chaandra: Interval,
    pub aaditeya: Interval,
    pub jaiva: Interval,
    pub vaishnava: Interval,
    pub saura: Interval,
    pub succeeding_braahma: Interval,
    pub naabhasvata: Interval,
    pub durmuhurta1: Option<Interval>,
    pub durmuhurta2: Option<Interval>,
    pub tb_muhuurtas: Vec<TbMuhurta>,
}

#[derive(Debug, Clone)]
pub struct EightFold {
    pub raahu: Interval,
    pub yama: Interval,
    pub gulika: Interval,
    pub raatri_gulika: Interval,
    pub raatri_yama: Interval,
    pub raatri_yaama: [Interval; 4],
    pub ahar_yaama: [Interval; 4],
    pub shayana: Interval,
    pub dinaanta: Interval,
    pub praatah: Interval,
    pub saangava: Interval,
    pub madhyaahna: Interval,
    pub aparaahna: Interval,
    pub saayaahna: Interval,
}

#[derive(Debug, Clone)]
pub struct DayLengthBasedPeriods {
    pub dinamaana: Interval,
    pub puurvaahna: Interval,
    pub aparaahna: Interval,
    pub raatrimaana: Interval,
    pub eight_fold_division: EightFold,
    pub fifteen_fold_division: FifteenFold,
}

impl DayLengthBasedPeriods {
    pub fn new(
        jd_previous_sunset: f64,
        jd_sunrise: f64,
        jd_sunset: f64,
        jd_next_sunrise: f64,
        weekday: i32,
    ) -> Self {
        let day_span = (jd_sunrise, jd_sunset);
        let night_span = (jd_sunset, jd_next_sunrise);
        let prev_night = (jd_previous_sunset, jd_sunrise);
        let fifteen = {
            let mut tb = Vec::new();
            for id in 0..15 {
                let iv = interval_one(day_span.0, day_span.1, id, 15);
                tb.push(TbMuhurta {
                    jd_start: iv.jd_start,
                    jd_end: iv.jd_end,
                    muhurta_id: id,
                    is_nirviirya: VIRILE_MUHUURTA_INDICES.contains(&id),
                });
            }
            const DURMUHURTA1: [i32; 7] = [13, 8, 3, 7, 5, 3, 0];
            const DURMUHURTA2: [i32; 7] = [-1, 11, 21, -1, 11, 8, 1];
            let durmuhurta2 = match DURMUHURTA2[weekday as usize] {
                -1 => None,
                p if p >= 15 => Some(interval_one(night_span.0, night_span.1, p - 15, 15)),
                p => Some(interval_one(day_span.0, day_span.1, p, 15)),
            };
            FifteenFold {
                preceding_arunodaya: interval_part(prev_night.0, prev_night.1, 13, 14, 15),
                braahma: interval_one(prev_night.0, prev_night.1, 13, 15),
                praatah: interval_one(day_span.0, day_span.1, 0, 5),
                saangava: interval_one(day_span.0, day_span.1, 1, 5),
                madhyaahna: interval_one(day_span.0, day_span.1, 2, 5),
                aparaahna: interval_one(day_span.0, day_span.1, 3, 5),
                saayaahna: interval_one(day_span.0, day_span.1, 4, 5),
                puurvaahna3: interval_one(day_span.0, day_span.1, 0, 3),
                madhyaahna3: interval_one(day_span.0, day_span.1, 1, 3),
                aparaahna3: interval_one(day_span.0, day_span.1, 2, 3),
                puurvaraatri3: interval_one(night_span.0, night_span.1, 0, 3),
                praatas_sandhyaa: Interval {
                    jd_start: interval_one(prev_night.0, prev_night.1, 14, 15).jd_start,
                    jd_end: interval_part(day_span.0, day_span.1, 0, 3, 15).jd_end,
                },
                maadhyaahnika_sandhyaa: interval_part(day_span.0, day_span.1, 5, 12, 15),
                saayam_sandhyaa: Interval {
                    jd_start: interval_one(day_span.0, day_span.1, 14, 15).jd_start,
                    jd_end: interval_one(night_span.0, night_span.1, 0, 15).jd_end,
                },
                pradosha: interval_one(night_span.0, night_span.1, 0, 8),
                madhyaraatri: interval_one(night_span.0, night_span.1, 2, 5),
                nishiitha: interval_one(night_span.0, night_span.1, 7, 15),
                shraaddhaarambha_mukhya: interval_one(day_span.0, day_span.1, 7, 15),
                shraaddhaarambha_gauna: interval_one(day_span.0, day_span.1, 6, 15),
                shraaddha_kaala: interval_part(day_span.0, day_span.1, 7, 11, 15),
                raudra: interval_one(day_span.0, day_span.1, 0, 15),
                chaitra: interval_one(day_span.0, day_span.1, 1, 15),
                maitra: interval_one(day_span.0, day_span.1, 2, 15),
                saalakata: interval_one(day_span.0, day_span.1, 3, 15),
                saavitra: interval_one(day_span.0, day_span.1, 4, 15),
                jayanta: interval_one(day_span.0, day_span.1, 5, 15),
                gaandharva: interval_one(day_span.0, day_span.1, 6, 15),
                kutapa: interval_one(day_span.0, day_span.1, 7, 15),
                rauhina: interval_one(day_span.0, day_span.1, 8, 15),
                virinchi: interval_one(day_span.0, day_span.1, 9, 15),
                vijaya: interval_one(day_span.0, day_span.1, 10, 15),
                nairrita: interval_one(day_span.0, day_span.1, 11, 15),
                mahendra: interval_one(day_span.0, day_span.1, 12, 15),
                varuna: interval_one(day_span.0, day_span.1, 13, 15),
                bodha: interval_one(day_span.0, day_span.1, 14, 15),
                shankara: interval_one(night_span.0, night_span.1, 0, 15),
                ajapaat: interval_one(night_span.0, night_span.1, 1, 15),
                ahirbudhnya: interval_one(night_span.0, night_span.1, 2, 15),
                puushaka: interval_one(night_span.0, night_span.1, 3, 15),
                aashvina: interval_one(night_span.0, night_span.1, 4, 15),
                yaamyava: interval_one(night_span.0, night_span.1, 5, 15),
                aahneya: interval_one(night_span.0, night_span.1, 6, 15),
                vaidhaatra: interval_one(night_span.0, night_span.1, 7, 15),
                chaandra: interval_one(night_span.0, night_span.1, 8, 15),
                aaditeya: interval_one(night_span.0, night_span.1, 9, 15),
                jaiva: interval_one(night_span.0, night_span.1, 10, 15),
                vaishnava: interval_one(night_span.0, night_span.1, 11, 15),
                saura: interval_one(night_span.0, night_span.1, 12, 15),
                succeeding_braahma: interval_one(night_span.0, night_span.1, 13, 15),
                naabhasvata: interval_one(night_span.0, night_span.1, 14, 15),
                durmuhurta1: Some(interval_one(
                    day_span.0,
                    day_span.1,
                    DURMUHURTA1[weekday as usize],
                    15,
                )),
                durmuhurta2,
                tb_muhuurtas: tb,
            }
        };
        let eight = {
            const RAHUKALA: [i32; 7] = [7, 1, 6, 4, 5, 3, 2];
            const YAMAGHANTA: [i32; 7] = [4, 3, 2, 1, 0, 6, 5];
            const YAMAGHANTA_NIGHT: [i32; 7] = [0, 6, 5, 4, 3, 2, 1];
            const GULIKAKALA: [i32; 7] = [6, 5, 4, 3, 2, 1, 0];
            const GULIKAKALA_NIGHT: [i32; 7] = [2, 1, 0, 6, 5, 4, 3];
            let w = weekday as usize;
            EightFold {
                raahu: interval_one(day_span.0, day_span.1, RAHUKALA[w], 8),
                yama: interval_one(day_span.0, day_span.1, YAMAGHANTA[w], 8),
                gulika: interval_one(day_span.0, day_span.1, GULIKAKALA[w], 8),
                raatri_gulika: interval_one(night_span.0, night_span.1, GULIKAKALA_NIGHT[w], 8),
                raatri_yama: interval_one(night_span.0, night_span.1, YAMAGHANTA_NIGHT[w], 8),
                raatri_yaama: [
                    interval_one(night_span.0, night_span.1, 0, 4),
                    interval_one(night_span.0, night_span.1, 1, 4),
                    interval_one(night_span.0, night_span.1, 2, 4),
                    interval_one(night_span.0, night_span.1, 3, 4),
                ],
                ahar_yaama: [
                    interval_one(day_span.0, day_span.1, 0, 4),
                    interval_one(day_span.0, day_span.1, 1, 4),
                    interval_one(day_span.0, day_span.1, 2, 4),
                    interval_one(day_span.0, day_span.1, 3, 4),
                ],
                shayana: interval_one(night_span.0, night_span.1, 3, 8),
                dinaanta: interval_one(night_span.0, night_span.1, 5, 8),
                praatah: interval_one(day_span.0, day_span.1, 0, 8),
                saangava: interval_one(day_span.0, day_span.1, 2, 8),
                madhyaahna: interval_one(day_span.0, day_span.1, 4, 8),
                aparaahna: interval_one(day_span.0, day_span.1, 6, 8),
                saayaahna: interval_one(night_span.0, night_span.1, 0, 8),
            }
        };
        Self {
            dinamaana: interval_one(day_span.0, day_span.1, 0, 1),
            puurvaahna: interval_one(day_span.0, day_span.1, 0, 2),
            aparaahna: interval_one(day_span.0, day_span.1, 1, 2),
            raatrimaana: interval_one(night_span.0, night_span.1, 0, 1),
            eight_fold_division: eight,
            fifteen_fold_division: fifteen,
        }
    }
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
        lunar_assigner: LunarAssigner,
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

        // Tropical date at sunset, port of set_tropical_date_sunset.
        let tropical_rashi = NakshatraDivision::new(jd_sunset, Ayanamsha::AshviniStarting0)
            .get_anga(eph, graha_rashi(Body::Sun))?;
        let (tropical_month, tropical_day, tropical_transition) = match previous {
            Some(p) if p.tropical_day_at_sunset <= 28 => {
                (p.tropical_month_at_sunset, p.tropical_day_at_sunset + 1, None)
            }
            _ => {
                let month = tropical_rashi % 12 + 1;
                let finder =
                    AngaSpanFinder::new(Ayanamsha::AshviniStarting0, graha_rashi(Body::Sun));
                let span = finder.find(eph, jd_sunset - 32.0, jd_sunset + 5.0, tropical_rashi)?;
                match span {
                    Some(span) => {
                        let start = span.jd_start.unwrap_or(jd_sunset - 32.0);
                        if let Some(s) = span.jd_start {
                            if s > jd_previous_sunset && s <= jd_sunset {
                                (month, 1, Some(s))
                            } else {
                                // Count sunsets in [start, sunset + 1/48].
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
                                (month, count, None)
                            }
                        } else {
                            (month, 1, None)
                        }
                    }
                    None => (month, 1, None),
                }
            }
        };

        let weekday = weekday_from_civil(date.0, date.1, date.2);
        let periods = DayLengthBasedPeriods::new(
            jd_previous_sunset,
            jd_sunrise,
            jd_sunset,
            jd_next_sunrise,
            weekday,
        );
        let tithi_at_sunrise = sunrise_day_angas
            .tithis
            .first()
            .map(|s| s.index)
            .unwrap_or(1);
        let (lunar_month_index, lunar_day_index) = compute_lunar_month(
            eph,
            &sunrise_day_angas,
            jd_sunrise,
            jd_sunset,
            jd_previous_sunset,
            jd_next_sunrise,
            latitude,
            longitude,
            tithi_at_sunrise,
            ayanamsha,
            lunar_assigner,
            previous,
        )?;
        let lagna_data = compute_lagna_data(
            eph,
            jd_sunrise,
            jd_next_sunrise,
            latitude,
            longitude,
            ayanamsha,
        )?;
        let hora_data = compute_hora_data(eph, julian_day_start, weekday)?;

        Ok(Self {
            date,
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
            tropical_month_at_sunset: tropical_month,
            tropical_day_at_sunset: tropical_day,
            tropical_month_transition_jd: tropical_transition,
            lunar_month_index,
            lunar_tithi_index: tithi_at_sunrise,
            lunar_day_index,
            periods,
            lagna_data,
            hora_data,
        })
    }
}

/// Devanagari kaāla name -> Python interval attribute name (reverse of
/// temporal/names.py `python_to_devanaagarii`); unknown names pass
/// through unchanged (English names, "full_day", "julian_day", ...).
pub fn devanagarii_to_python(name: &str) -> &'static str {
    match name {
        "ब्राह्मं मुहूर्तम्" => "braahma",
        "प्रातः" => "praatah",
        "अपराह्णः" => "aparaahna",
        "अपराह्णः~(त्रेधा)" => "aparaahna3",
        "साङ्गवः" => "saangava",
        "मध्याह्नः" => "madhyaahna",
        "मध्याह्नः~(त्रेधा)" => "madhyaahna3",
        "सायाह्नः" => "saayaahna",
        "प्रदोषः" => "pradosha",
        "सायंसन्ध्यावन्दनकालः" => "saayam_sandhyaa",
        "प्रातःसन्ध्यावन्दनकालः" => "praatas_sandhyaa",
        "मध्यरात्रिः" => "madhyaraatri",
        "निशीथः" => "nishiitha",
        "राहुकालः" => "raahu",
        "गुलिककालः" => "gulika",
        "रात्रौ गुलिककालः" => "raatri_gulika",
        "यमघण्टः" => "yama",
        "रात्रौ यमघण्टः" => "raatri_yama",
        "रात्रौ यामाः" => "raatri_yaama",
        "रात्रौ यामः १" => "raatri_yaama_1",
        "रात्रौ यामः २" => "raatri_yaama_2",
        "रात्रौ यामः ३" => "raatri_yaama_3",
        "रात्रौ यामः ४" => "raatri_yaama_4",
        "अह्नि यामाः" => "ahar_yaama",
        "अह्नि यामः १" => "ahar_yaama_1",
        "अह्नि यामः २" => "ahar_yaama_2",
        "अह्नि यामः ३" => "ahar_yaama_3",
        "अह्नि यामः ४" => "ahar_yaama_4",
        "श्राद्धारम्भ-कालः (मुख्यः)" => "shraaddhaarambha_mukhya",
        "श्राद्धारम्भ-कालः (गौणः)" => "shraaddhaarambha_gauna",
        "श्राद्ध-कालः" => "shraaddha_kaala",
        "शयनकालः" => "shayana",
        "दिनान्तम्" => "dinaanta",
        "प्राक्तनारुणोदयः" => "preceding_arunodaya",
        "माध्याह्निकसन्ध्यावन्दनकालः" => "maadhyaahnika_sandhyaa",
        "पूर्वाह्णः" => "puurvaahna",
        "पूर्वाह्णः~(त्रेधा)" => "puurvaahna3",
        "पूर्वरात्रिः~(त्रेधा)" => "puurvaraatri3",
        "रात्रिमानम्" => "raatrimaana",
        "दिनमानम्" => "dinamaana",
        "सूर्योदयः" => "sunrise",
        "सूर्यास्तमयः" => "sunset",
        "चन्द्रोदयः" => "moonrise",
        "रौद्रः" => "raudra",
        "चैत्रः" => "chaitra",
        "मैत्रः" => "maitra",
        "सालकटः" => "saalakata",
        "सावित्रः" => "saavitra",
        "जयन्तः" => "jayanta",
        "गान्धर्वः" => "gaandharva",
        "कुतपः" => "kutapa",
        "रौहिणः" => "rauhina",
        "विरिञ्चिः" => "virinchi",
        "विजयः" => "vijaya",
        "नैर्‌ऋतः" => "nairrita",
        "महेन्द्रः" => "mahendra",
        "वरुणः" => "varuna",
        "बोधः" => "bodha",
        "शङ्करः" => "shankara",
        "अजपात्" => "ajapaat",
        "अहिर्बुध्न्यः" => "ahirbudhnya",
        "पूषकः" => "puushaka",
        "आश्विनः" => "aashvina",
        "याम्यः" => "yaamyava",
        "आह्नेयः" => "aahneya",
        "वैधात्रः" => "vaidhaatra",
        "चान्द्रः" => "chaandra",
        "आदितेयः" => "aaditeya",
        "जैवः" => "jaiva",
        "वैष्णवः" => "vaishnava",
        "सौरः" => "saura",
        "ब्राह्मः" => "succeeding_braahma",
        "नाभस्वतः" => "naabhasvata",
        "दुर्मुहूर्तः १" => "durmuhurta1",
        "दुर्मुहूर्तः २" => "durmuhurta2",
        _ => "",
    }
}

impl DailyPanchaanga {
    /// Port of DailyPanchaanga.get_interval: resolve a kaāla/interval
    /// name (Devanagari or English) to this day's interval, honouring
    /// the aparaahna-as-second-half and prefer-eight-fold options.
    /// Returns None when the name is unknown (Python cold crash sites
    /// become None here; callers treat as no-match).
    pub fn interval_by_name(
        &self,
        raw_name: &str,
        aparaahna_as_second_half: bool,
        prefer_eight_fold: bool,
    ) -> Option<Interval> {
        let translated = devanagarii_to_python(raw_name);
        let name: &str = if translated.is_empty() { raw_name } else { translated };
        let p = &self.periods;
        let f = &p.fifteen_fold_division;
        let e8 = &p.eight_fold_division;
        let iv = |i: Interval| Some(i);
        match name {
            "moonrise" => {
                let jd = *self.graha_rise_jd.get(&Body::Moon)?;
                return iv(Interval { jd_start: jd, jd_end: jd });
            }
            "sunrise" => {
                return iv(Interval {
                    jd_start: self.jd_sunrise,
                    jd_end: self.jd_sunrise,
                })
            }
            "sunset" => {
                return iv(Interval {
                    jd_start: self.jd_sunset,
                    jd_end: self.jd_sunset,
                })
            }
            "full_day" => {
                return iv(Interval {
                    jd_start: self.jd_sunrise,
                    jd_end: self.jd_next_sunrise,
                })
            }
            "julian_day" => {
                return iv(Interval {
                    jd_start: self.julian_day_start,
                    jd_end: self.julian_day_start + 1.0,
                })
            }
            "aparaahna" => {
                return iv(if aparaahna_as_second_half {
                    p.aparaahna
                } else {
                    f.aparaahna
                })
            }
            _ => {}
        }
        let lookup_top = |n: &str| -> Option<Interval> {
            Some(match n {
                "dinamaana" => p.dinamaana,
                "puurvaahna" => p.puurvaahna,
                "aparaahna" => p.aparaahna,
                "raatrimaana" => p.raatrimaana,
                _ => return None,
            })
        };
        let lookup_fifteen = |n: &str| -> Option<Interval> {
            Some(match n {
                "preceding_arunodaya" => f.preceding_arunodaya,
                "braahma" => f.braahma,
                "praatah" => f.praatah,
                "saangava" => f.saangava,
                "madhyaahna" => f.madhyaahna,
                "aparaahna" => f.aparaahna,
                "saayaahna" => f.saayaahna,
                "puurvaahna3" => f.puurvaahna3,
                "madhyaahna3" => f.madhyaahna3,
                "aparaahna3" => f.aparaahna3,
                "puurvaraatri3" => f.puurvaraatri3,
                "praatas_sandhyaa" => f.praatas_sandhyaa,
                "maadhyaahnika_sandhyaa" => f.maadhyaahnika_sandhyaa,
                "saayam_sandhyaa" => f.saayam_sandhyaa,
                "pradosha" => f.pradosha,
                "madhyaraatri" => f.madhyaraatri,
                "nishiitha" => f.nishiitha,
                "shraaddhaarambha_mukhya" => f.shraaddhaarambha_mukhya,
                "shraaddhaarambha_gauna" => f.shraaddhaarambha_gauna,
                "shraaddha_kaala" => f.shraaddha_kaala,
                "raudra" => f.raudra,
                "chaitra" => f.chaitra,
                "maitra" => f.maitra,
                "saalakata" => f.saalakata,
                "saavitra" => f.saavitra,
                "jayanta" => f.jayanta,
                "gaandharva" => f.gaandharva,
                "kutapa" => f.kutapa,
                "rauhina" => f.rauhina,
                "virinchi" => f.virinchi,
                "vijaya" => f.vijaya,
                "nairrita" => f.nairrita,
                "mahendra" => f.mahendra,
                "varuna" => f.varuna,
                "bodha" => f.bodha,
                "shankara" => f.shankara,
                "ajapaat" => f.ajapaat,
                "ahirbudhnya" => f.ahirbudhnya,
                "puushaka" => f.puushaka,
                "aashvina" => f.aashvina,
                "yaamyava" => f.yaamyava,
                "aahneya" => f.aahneya,
                "vaidhaatra" => f.vaidhaatra,
                "chaandra" => f.chaandra,
                "aaditeya" => f.aaditeya,
                "jaiva" => f.jaiva,
                "vaishnava" => f.vaishnava,
                "saura" => f.saura,
                "succeeding_braahma" => f.succeeding_braahma,
                "naabhasvata" => f.naabhasvata,
                "durmuhurta1" => f.durmuhurta1?,
                "durmuhurta2" => f.durmuhurta2?,
                _ => return None,
            })
        };
        let lookup_eight = |n: &str| -> Option<Interval> {
            Some(match n {
                "raahu" => e8.raahu,
                "yama" => e8.yama,
                "gulika" => e8.gulika,
                "raatri_gulika" => e8.raatri_gulika,
                "raatri_yama" => e8.raatri_yama,
                "shayana" => e8.shayana,
                "dinaanta" => e8.dinaanta,
                "praatah" => e8.praatah,
                "saangava" => e8.saangava,
                "madhyaahna" => e8.madhyaahna,
                "aparaahna" => e8.aparaahna,
                "saayaahna" => e8.saayaahna,
                "raatri_yaama_1" => e8.raatri_yaama[0],
                "raatri_yaama_2" => e8.raatri_yaama[1],
                "raatri_yaama_3" => e8.raatri_yaama[2],
                "raatri_yaama_4" => e8.raatri_yaama[3],
                "ahar_yaama_1" => e8.ahar_yaama[0],
                "ahar_yaama_2" => e8.ahar_yaama[1],
                "ahar_yaama_3" => e8.ahar_yaama[2],
                "ahar_yaama_4" => e8.ahar_yaama[3],
                _ => return None,
            })
        };
        if let Some(v) = lookup_top(name) {
            return Some(v);
        }
        if prefer_eight_fold {
            lookup_eight(name).or_else(|| lookup_fifteen(name))
        } else {
            lookup_fifteen(name).or_else(|| lookup_eight(name))
        }
    }
}

/// Port of MultiLunarPhaseSolarMonthAdhikaAssigner._get_month + set_date
/// shortcut logic (and, for SolsticePostDark10, of
/// SolsticePostDark10AdhikaAssigner.set_date — see
/// solstice_lunar_month_index).
#[allow(clippy::too_many_arguments)]
fn compute_lunar_month(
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
fn anga_add_f64(index: f64, offset: f64) -> f64 {
    if offset < 1.0 {
        (index + offset).rem_euclid(12.0)
    } else {
        (index - 1.0 + offset).rem_euclid(12.0) + 1.0
    }
}

fn is_tithi_post_dark10(eph: &Ephemeris, jd: f64) -> Result<bool, String> {
    // tithi.get_tithi(jd).index > 24 (Kṛṣṇa-daśamī or later).
    let tithi = NakshatraDivision::new(jd, Ayanamsha::AshviniStarting0).get_anga(eph, TITHI)?;
    Ok(tithi > 24)
}

/// Port of zodiac.get_previous_solstice_month_span: the span of the
/// most recent tropical month 4 (summer solstice, lon 90°) or 10
/// (winter solstice, lon 270°) at/before `jd`, chosen by the tropical
/// month containing jd.
fn previous_solstice_span(eph: &Ephemeris, jd: f64) -> Result<AngaSpan, String> {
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
fn previous_post_dark10_span(eph: &Ephemeris, jd: f64) -> Result<AngaSpan, String> {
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
fn solstice_get_month(eph: &Ephemeris, jd: f64) -> Result<f64, String> {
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
fn solstice_lunar_month_index(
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

fn bisect_sign_change<F: Fn(f64) -> Result<f64, String>>(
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

/// Port of City.get_lagna_float (spatio_temporal/__init__.py).
pub fn lagna_float(
    eph: &Ephemeris,
    jd: f64,
    latitude: f64,
    longitude: f64,
    offset: i32,
    ayanamsha: Ayanamsha,
) -> Result<f64, String> {
    let asc = ascendant_longitude(jd, latitude, longitude);
    let lcalc = crate::time::degnorm(asc - ayanamsha.offset(eph, jd));
    let base = lcalc / 30.0;
    if offset == 0 {
        Ok(base)
    } else if base + offset as f64 >= 3.0 {
        Ok(base + offset as f64 - 12.0)
    } else if base + offset as f64 <= -3.0 {
        Ok(base)
    } else {
        Ok(base + offset as f64)
    }
}

fn compute_lagna_data(
    eph: &Ephemeris,
    jd_sunrise: f64,
    jd_next_sunrise: f64,
    latitude: f64,
    longitude: f64,
    ayanamsha: Ayanamsha,
) -> Result<Vec<(i32, f64)>, String> {
    let lagna_sunrise = 1 + lagna_float(eph, jd_sunrise, latitude, longitude, 0, ayanamsha)?.floor() as i32;
    let mut result = Vec::new();
    let mut lbrack = jd_sunrise;
    let mut rbrack = jd_sunrise + 3.0 / 24.0;
    for x in 0..13 {
        let lagna = (x + lagna_sunrise - 1) % 12 + 1;
        let func = |jd: f64| lagna_float(eph, jd, latitude, longitude, -lagna, ayanamsha);
        match bisect_sign_change(&func, lbrack, rbrack)? {
            Some(end) => {
                lbrack = end + 1.0 / 24.0;
                rbrack = end + 3.0 / 24.0;
                if end < jd_next_sunrise {
                    result.push((lagna, end));
                }
            }
            None => {
                lbrack += 1.0 / 24.0;
                rbrack += 1.0 / 24.0;
            }
        }
    }
    Ok(result)
}

fn compute_hora_data(
    eph: &Ephemeris,
    julian_day_start: f64,
    weekday: i32,
) -> Result<Vec<(usize, Body, f64)>, String> {
    const HORA_SUNRISE: [Body; 7] = [
        Body::Sun,
        Body::Moon,
        Body::Mars,
        Body::Mercury,
        Body::Jupiter,
        Body::Venus,
        Body::Saturn,
    ];
    // HORA_GRAHAS = (HORA_SUNRISE * 5)[0::5]
    let mut hora_grahas = Vec::new();
    for rep in 0..5 {
        for (i, b) in HORA_SUNRISE.iter().enumerate() {
            if (rep * 7 + i) % 5 == 0 {
                hora_grahas.push(*b);
            }
        }
    }
    let hora_sunrise_body = HORA_SUNRISE[weekday as usize];
    let hora_sunrise_index = hora_grahas
        .iter()
        .position(|b| *b == hora_sunrise_body)
        .unwrap_or(0);
    // Lanka (lat 0, lon 75.7682178): sunrise today-loop and tomorrow's.
    let lanka_longitude = 75.7682178;
    let lanka_sunrise = eph.find_rise(Body::Sun, julian_day_start, lanka_longitude, 0.0, 0.0)?.0;
    let lanka_next =
        eph.find_rise(Body::Sun, julian_day_start + 1.0, lanka_longitude, 0.0, 0.0)?.0;
    let mut result = Vec::new();
    for i in 0..24 {
        let graha_idx = (i + hora_sunrise_index) % 7;
        let end = lanka_sunrise
            + (lanka_next - lanka_sunrise) * ((i as f64 + 1.0) / 24.0);
        result.push((graha_idx, hora_grahas[graha_idx], end));
    }
    Ok(result)
}

impl DailyPanchaanga {
    /// Mauḍhya/amauḍhya grahas for this day (port of
    /// DailyPanchaanga.set_mauDhyas).  `lopa_measures` maps graha ->
    /// conjunction gap in degrees; missing entries fall back to the
    /// mean of the two angular diameters (Python default).  Returns
    /// (mauDhyas, amauDhyas) as (graha, [diff@sunrise, diff@next_sunrise])
    /// in Mercury,Venus,Mars,Jupiter,Saturn order; diffs are signed
    /// wrapped (sun - graha) tropical longitude differences.
    pub fn mauDhyas(
        &self,
        eph: &Ephemeris,
        lopa_measures: &[(Body, f64)],
    ) -> Result<(Vec<(Body, [f64; 2])>, Vec<(Body, [f64; 2])>), String> {
        const ANG_DIA_DEG: [(Body, f64); 6] = [
            (Body::Sun, 0.53),
            (Body::Jupiter, 0.0147222),
            (Body::Venus, 0.0183333),
            (Body::Saturn, 0.005583),
            (Body::Mars, 0.006972),
            (Body::Mercury, 0.00361111),
        ];
        let dia = |b: Body| -> f64 {
            ANG_DIA_DEG.iter().find(|(x, _)| *x == b).map(|(_, v)| *v).unwrap_or(0.0)
        };
        let diff = |jd: f64, graha: Body| -> Result<f64, String> {
            let d = crate::time::degnorm(
                eph.longitude(Body::Sun, jd)? - eph.longitude(graha, jd)? + 180.0,
            ) - 180.0;
            Ok(d)
        };
        let mut mau = Vec::new();
        let mut amau = Vec::new();
        for graha in [Body::Mercury, Body::Venus, Body::Mars, Body::Jupiter, Body::Saturn] {
            let gap = lopa_measures
                .iter()
                .find(|(b, _)| *b == graha)
                .map(|(_, v)| *v)
                .unwrap_or_else(|| (dia(Body::Sun) + dia(graha)) / 2.0);
            let d0 = diff(self.jd_sunrise, graha)?;
            let d1 = diff(self.jd_next_sunrise, graha)?;
            let sign = |x: f64| if x < 0.0 { -1 } else if x > 0.0 { 1 } else { 0 };
            let crossover = sign(d0) != sign(d1) && d0.abs() < 90.0;
            let conj = d0.abs() < gap || d1.abs() < gap || crossover;
            if conj {
                mau.push((graha, [d0, d1]));
            } else {
                amau.push((graha, [d0, d1]));
            }
        }
        Ok((mau, amau))
    }
}
