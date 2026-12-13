//! Day-length-based periods: dinamaana/raatrimaana division,
//! eight-fold and fifteen-fold divisions, Tb (Taittiriya Brahmana)
//! muhuurtas. Port of jyotisha's temporal/interval.py.

use crate::ephemeris::Body;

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


pub(crate) const GRAHA_RASHI_BODIES: [Body; 8] = [
    Body::Mercury,
    Body::Venus,
    Body::Mars,
    Body::Jupiter,
    Body::Saturn,
    Body::Rahu,
    Body::Ketu,
    Body::Sun,
];
