//! Per-day summary renderer: port of
//! writer/md/day_details.py `day_summary` (+ `get_festivals_md`),
//! with the city timezone handling of
//! temporal/time.py (`Hour.get_hour_str`, `Timezone`).
//!
//! Script is Devanagari throughout (the production script); Python's
//! translate_or_transliterate(DEVA->DEVA) passes are identities on
//! the already-Devanagari table strings used here.

use crate::daily::{DailyPanchaanga, Interval as DayInterval};
use crate::desc::{self, DescCtx};
use crate::ephemeris::{Body, Ephemeris};
use crate::festival::{CivilDate, EclipticExtra, FestivalCollection};
use crate::names_dev;
use crate::table;
use crate::translit;
use crate::zodiac::AngaSpan;

// ---------------------------------------------------------------------------
// Timezone context + Python Hour formatting
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct TzCtx {
    pub tz_name: String,
    pub fixed_offset: Option<f64>,
}

impl TzCtx {
    pub fn new(tz_name: &str, fixed_offset: Option<f64>) -> Self {
        TzCtx {
            tz_name: tz_name.to_string(),
            fixed_offset,
        }
    }

    /// UTC offset (hours) in effect at the given JD (UTC-based).
    pub fn offset_at(&self, jd: f64) -> f64 {
        if let Some(v) = self.fixed_offset {
            return v;
        }
        use chrono::TimeZone;
        let Ok(tz) = self.tz_name.parse::<chrono_tz::Tz>() else {
            return 0.0;
        };
        let (y, m, d, frac_hour) = crate::time::jd_to_gregorian(jd);
        let naive = chrono::NaiveDate::from_ymd_opt(y as i32, m as u32, d as u32)
            .and_then(|date| date.and_hms_opt(0, 0, 0))
            .map(|ndt| ndt + chrono::Duration::seconds((frac_hour * 3600.0) as i64));
        let Some(naive) = naive else {
            return 0.0;
        };
        let local = tz.from_utc_datetime(&naive);
        (local.naive_local() - naive).num_seconds() as f64 / 3600.0
    }

    /// Local civil date + fractional hour-of-day for a JD.
    pub fn local_components(&self, jd: f64) -> ((i64, i64, i64), f64) {
        let local_jd = jd + self.offset_at(jd) / 24.0;
        let (y, m, d, hour) = crate::time::jd_to_gregorian(local_jd);
        ((y, m, d), hour)
    }

    /// Local datetime components (y, m, d, H, M, S, microsecond)
    /// for a JD, rounding the fractional second to the nearest
    /// microsecond like astropy's JD->datetime conversion.
    pub fn local_datetime(&self, jd: f64) -> (i64, i64, i64, i64, i64, i64, i64) {
        let ((y, m, d), hour) = self.local_components(jd);
        let total_us = (hour * 3_600_000_000.0).round() as i64;
        let (date, us_of_day) = if total_us >= 86_400_000_000 {
            (crate::festival::date_add_days((y, m, d), 1), total_us - 86_400_000_000)
        } else {
            ((y, m, d), total_us)
        };
        (
            date.0,
            date.1,
            date.2,
            us_of_day / 3_600_000_000,
            (us_of_day % 3_600_000_000) / 60_000_000,
            (us_of_day % 60_000_000) / 1_000_000,
            us_of_day % 1_000_000,
        )
    }

    /// UTC offset at jd formatted as Python datetime isoformat does
    /// (+HH:MM, or +HH:MM:SS when the offset has seconds).
    pub fn offset_iso(&self, jd: f64) -> String {
        let off_sec = (self.offset_at(jd) * 3600.0).round() as i64;
        let sign = if off_sec < 0 { '-' } else { '+' };
        let a = off_sec.abs();
        if a % 60 == 0 {
            format!("{}{:02}:{:02}", sign, a / 3600, (a % 3600) / 60)
        } else {
            format!("{}{:02}:{:02}:{:02}", sign, a / 3600, (a % 3600) / 60, a % 60)
        }
    }

    /// t1.isoformat() (aware-datetime form) as used in ICS UIDs.
    pub fn local_isoformat_aware(&self, jd: f64) -> String {
        let (y, m, d, hh, mm, ss, us) = self.local_datetime(jd);
        if us != 0 {
            format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:06}{}",
                y,
                m,
                d,
                hh,
                mm,
                ss,
                us,
                self.offset_iso(jd)
            )
        } else {
            format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}",
                y,
                m,
                d,
                hh,
                mm,
                ss,
                self.offset_iso(jd)
            )
        }
    }

    /// Python Hour.to_string() port ('hh:mm', 'hh:mm*', 'hh:mm!',
    /// 'hh:mm+' handling for the last-char suffix rules).
    pub fn hour_to_string_fmt(hours: f64, fmt: &str) -> String {
        // msec, secs = modf(hour*3600); msec = round(msec*1000)
        let total = hours * 3600.0;
        let mut secs = total.trunc();
        let frac = total - secs;
        let mut msec = (frac * 1000.0).round() as i64;
        if msec == 1000 {
            msec = 0;
            secs += 1.0;
        }
        let _ = msec;
        let mut hour = (secs / 3600.0).floor() as i64;
        secs %= 3600.0;
        let minute = (secs / 60.0).floor() as i64;
        let last = fmt.chars().last().unwrap_or('m');
        let mut suffix = "";
        if last == '*' || last == '!' {
            if hour >= 24 {
                suffix = if last == '*' { "*" } else { "!" };
            }
        } else if last == '+' {
            if hour >= 24 {
                hour -= 24;
                suffix = "(+1)";
            }
        } else if hour >= 24 {
            hour -= 24;
            suffix = "*";
        }
        format!("{:02}:{:02}{}", hour, minute, suffix)
    }

    /// Time.get_hour_str() (format 'hh:mm', no reference date).
    pub fn hhmm(&self, jd: f64) -> String {
        let (_, hour) = self.local_components(jd);
        Self::hour_to_string_fmt(hour, "hh:mm")
    }

    /// Time.get_hour_str(reference_date): shifts by whole days
    /// relative to the reference civil date first.
    pub fn hhmm_ref(&self, jd: f64, reference_date: CivilDate) -> String {
        let (local_date, hour) = self.local_components(jd);
        let diff = crate::festival::date_diff_days(local_date, reference_date);
        Self::hour_to_string_fmt(hour + 24.0 * diff as f64, "hh:mm")
    }

    /// strftime('%Y-%b-%d %H:%M') in local time (English month abbr).
    pub fn local_datetime_str(&self, jd: f64) -> String {
        let (y, m, d, hh, mm, _ss, _us) = self.local_datetime(jd);
        const MON: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        format!(
            "{:04}-{}-{:02} {:02}:{:02}",
            y,
            MON[(m.clamp(1, 12) - 1) as usize],
            d,
            hh,
            mm
        )
    }

    pub fn local_date_yyyymmdd(&self, jd: f64) -> String {
        let ((y, m, d), _) = self.local_components(jd);
        format!("{:04}{:02}{:02}", y, m, d)
    }

    pub fn local_date_iso(&self, jd: f64) -> String {
        let ((y, m, d), _) = self.local_components(jd);
        format!("{:04}-{:02}-{:02}", y, m, d)
    }

    /// ICS naive datetime "YYYYMMDDTHHMMSS".
    pub fn local_ics_datetime(&self, jd: f64) -> String {
        let (y, m, d, hh, mm, ss, _us) = self.local_datetime(jd);
        format!(
            "{:04}{:02}{:02}T{:02}{:02}{:02}",
            y, m, d, hh, mm, ss
        )
    }
}

// ---------------------------------------------------------------------------
// Small helpers mirroring Python names/daily helpers
// ---------------------------------------------------------------------------

fn deva_name_hk(hk: &str) -> String {
    translit::hk_to_devanagari(hk)
}

fn anga_data_md(spans: &[AngaSpan], names: &[&str], header_hk: &str, reference_jd: f64) -> String {
    let mut parts: Vec<String> = Vec::new();
    for span in spans {
        let name = names.get(span.index as usize).copied().unwrap_or("");
        let end_str = match span.jd_end {
            Some(e) => TzCtx::hour_to_string_fmt(24.0 * (e - reference_jd), "hh:mm!"),
            None => String::new(),
        };
        parts.push(format!("{name}►{end_str}"));
    }
    format!("**{}** — {}", deva_name_hk(header_hk), parts.join("; "))
}

fn py_to_deva(field_name: &str) -> String {
    names_dev::PY_TO_DEVANAGARII
        .iter()
        .find(|(k, _)| *k == field_name)
        .map(|(_, v)| v.to_string())
        .unwrap_or_else(|| field_name.to_string())
}

struct NamedInterval {
    name_dev: String,
    jd_start: f64,
    jd_end: f64,
}

fn intervals_to_md(intervals: &[NamedInterval], tz: &TzCtx) -> String {
    intervals
        .iter()
        .map(|iv| {
            format!(
                "**{}**—{}-{}",
                iv.name_dev,
                tz.hhmm(iv.jd_start),
                tz.hhmm(iv.jd_end)
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn named(field: &str, iv: &DayInterval) -> NamedInterval {
    NamedInterval {
        name_dev: py_to_deva(field),
        jd_start: iv.jd_start,
        jd_end: iv.jd_end,
    }
}

fn pad_to(s: &str, width: usize) -> String {
    let n = s.chars().count();
    if n >= width {
        s.to_string()
    } else {
        format!("{}{}", s, " ".repeat(width - n))
    }
}

// ---------------------------------------------------------------------------
// day_summary
// ---------------------------------------------------------------------------

pub fn day_summary(
    day: &DailyPanchaanga,
    eph: &Ephemeris,
    tz: &TzCtx,
    subsection_md: &str,
    mau_order_alpha: bool,
) -> (String, String) {
    let date = day.date;
    let weekday = crate::time::weekday_from_civil(date.0, date.1, date.2) as usize;
    let angas = &day.sunrise_day_angas;
    let first_index = |spans: &[AngaSpan]| spans.first().map(|s| s.index).unwrap_or(0) as usize;

    let lunar_position = format!(
        "{}-{}",
        names_dev::RASHI_NAMES_DEV[first_index(&angas.rashis)],
        names_dev::NAKSHATRA_NAMES_DEV[first_index(&angas.nakshatras)]
    );
    let solar_position = format!(
        "{}-{}",
        names_dev::RASHI_NAMES_DEV[day.solar_month_at_sunset as usize],
        names_dev::NAKSHATRA_NAMES_DEV[first_index(&angas.solar_nakshatras)]
    );
    let lunar_month_str = table::chandra_masa_dev(day.lunar_month_index);
    let lunar_date_str = table::basic_date_str(None, day.lunar_month_index, day.lunar_day_index);
    let tropical_month_str =
        names_dev::RTU_MASA_NAMES_SHORT_DEV[day.tropical_month_at_sunset as usize].to_string();
    let vaara = names_dev::VARA_NAMES_DEV[weekday];
    let solar_date_str = table::basic_date_str(
        None,
        day.solar_month_at_sunset as f64,
        day.solar_day_at_sunset,
    );
    let tropical_date_str = table::basic_date_str(
        None,
        day.tropical_month_at_sunset as f64,
        day.tropical_day_at_sunset,
    );
    let title = format!(
        "{}-{}  ,{}🌛🌌  ,  {}-{}🌞🌌  ,  {}-{}🌞🪐  , {}",
        lunar_month_str,
        lunar_date_str,
        lunar_position,
        solar_position,
        solar_date_str,
        tropical_month_str,
        tropical_date_str,
        vaara
    );

    let mut out = String::new();
    print_year_details(day, date, &mut out);
    print_ayana_rtu_maasa_info(day, &mut out);
    print_khachakra_stithi(day, eph, &mut out, subsection_md, mau_order_alpha);
    print_dinamaana_kaala_vibhaaga(day, tz, &mut out, subsection_md);
    out.push_str("___________________\n");
    add_shuula_info(day, tz, &mut out);
    out.push_str("___________________\n");
    (title, out)
}

fn print_year_details(day: &DailyPanchaanga, date: CivilDate, out: &mut String) {
    let jd0 = crate::time::gregorian_to_jd(date.0, date.1, date.2, 0.0);
    let (iy, im, idd) = table::islamic_from_jd(jd0);
    let islamic_month_name = names_dev::ARAB_MONTH_NAMES_AR[(im - 1).rem_euclid(12) as usize];
    let sm = day.solar_month_at_sunset as usize;
    let sidereal_month_name = format!(
        "सं- {}, तं- {}, म- {}, प- {}, अ- {}",
        names_dev::RASHI_NAMES_DEV[sm],
        names_dev::SIDEREAL_SOLAR_MONTH_NAMES_TA[sm - 1],
        names_dev::SIDEREAL_SOLAR_MONTH_NAMES_ML[sm - 1],
        names_dev::SIDEREAL_SOLAR_MONTH_NAMES_PA[sm - 1],
        names_dev::SIDEREAL_SOLAR_MONTH_NAMES_AS[sm - 1],
    );
    let (cy, cm, cd) = table::indian_civil_from_jd(jd0);
    out.push_str(&format!(
        "- Indian civil date: {}, Islamic: {:04}-{:02}-{:02} {}, 🌌🌞: {}\n",
        table::basic_date_str(Some(cy), cm as f64, cd as i32),
        iy,
        im,
        idd,
        islamic_month_name,
        sidereal_month_name
    ));

    let samv_name = |referent: f64| -> String {
        let idx = table::southern_samvatsara_index(date, referent);
        names_dev::SAMVATSARA_NAMES_DEV[idx].to_string()
    };
    let sam_lunar = samv_name(day.lunar_month_index);
    let sam_sidereal = samv_name(day.solar_month_at_sunset as f64);
    let sam_tropical = samv_name(day.tropical_month_at_sunset as f64);
    let year_nums = |referent: f64| -> String {
        format!(
            "शकाब्दः {}, विक्रमाब्दः {}, कलियुगे {}",
            table::year_number(date, referent, table::era_offset("shaka")),
            table::year_number(date, referent, table::era_offset("vikrama")),
            table::year_number(date, referent, table::era_offset("kali"))
        )
    };
    if sam_lunar == sam_sidereal && sam_lunar == sam_tropical {
        out.push_str(&format!("- संवत्सरः - {}\n", sam_lunar));
    } else {
        out.push_str(&format!(
            "- संवत्सरः 🌛- {}, 🌌🌞- {}, 🪐🌞- {}\n",
            sam_lunar, sam_sidereal, sam_tropical
        ));
    }
    out.push_str(&format!(
        "- वर्षसङ्ख्या 🌛- {}\n",
        year_nums(day.lunar_month_index)
    ));
    if !(sam_lunar == sam_sidereal && sam_lunar == sam_tropical) {
        out.push_str(&format!(
            "- वर्षसङ्ख्या 🌌🌞- {}\n",
            year_nums(day.solar_month_at_sunset as f64)
        ));
        out.push_str(&format!(
            "- वर्षसङ्ख्या 🪐🌞 - {}\n",
            year_nums(day.tropical_month_at_sunset as f64)
        ));
    }

    let expired_saka = table::year_number(
        date,
        day.solar_month_at_sunset as f64,
        table::era_offset("shaka"),
    );
    let barh = |sidd: &str| -> String {
        names_dev::SAMVATSARA_NAMES_DEV[table::barhaspatya_index(expired_saka, sidd)].to_string()
    };
    let (b_surya, b_bija, b_arya, b_bs) = (
        barh("surya"),
        barh("surya_bija"),
        barh("arya"),
        barh("brihatsamhita"),
    );
    let b_sewell = barh("auto");
    let kshaya_note = match table::barhaspatya_kshaya_expunged(expired_saka) {
        Some(idx) => format!(", क्षयः: {}", names_dev::SAMVATSARA_NAMES_DEV[idx]),
        None => String::new(),
    };
    if b_surya == b_bija && b_surya == b_arya && b_surya == b_bs {
        out.push_str(&format!(
            "- संवत्सरः (बार्हस्पत्यः) - {}{}\n",
            b_sewell, kshaya_note
        ));
    } else {
        out.push_str(&format!(
            "- संवत्सरः (बार्हस्पत्यः) - सेवेल्: {}, सूर्यः: {}, सबीजसूर्यः: {}, आर्यः: {}, बृहत्संहिता: {}{}\n",
            b_sewell, b_surya, b_bija, b_arya, b_bs, kshaya_note
        ));
    }
}

fn print_ayana_rtu_maasa_info(day: &DailyPanchaanga, out: &mut String) {
    let sm = day.solar_month_at_sunset as usize;
    let tm = day.tropical_month_at_sunset as usize;
    let ayanam_sidereal = names_dev::AYANA_NAMES_DEV[sm % 12 + 1];
    let ayanam = names_dev::AYANA_NAMES_DEV[tm];
    let rtu_solar = names_dev::RTU_NAMES_DEV[sm % 12 + 1];
    let rtu_tropical = names_dev::RTU_NAMES_DEV[tm];
    let rtu_lunar = names_dev::RTU_NAMES_DEV[day.lunar_month_index.ceil() as usize];

    out.push_str("___________________\n");
    out.push_str(&format!(
        "- 🪐🌞**ऋतुमानम्** — {} {}\n",
        rtu_tropical, ayanam
    ));
    out.push_str(&format!(
        "- 🌌🌞**सौरमानम्** — {} {}\n",
        rtu_solar, ayanam_sidereal
    ));
    let lunar_month_str = table::chandra_masa_dev(day.lunar_month_index);
    // get_chandra_masa(month, name_type=RTU_MASA_NAMES_SHORT)
    let tropical_lunar_month_str = if day.lunar_month_index == day.lunar_month_index.trunc() {
        names_dev::RTU_MASA_NAMES_SHORT_DEV
            [(day.lunar_month_index as i32).rem_euclid(13) as usize]
            .to_string()
    } else {
        format!(
            "अधिक-{}",
            names_dev::RTU_MASA_NAMES_SHORT_DEV
                [((day.lunar_month_index as i32) + 1).rem_euclid(13) as usize]
        )
    };
    out.push_str(&format!(
        "- 🌛**चान्द्रमानम्** — {} {} (≈{})\n",
        rtu_lunar, lunar_month_str, tropical_lunar_month_str
    ));
    out.push_str("___________________\n");
}

fn print_khachakra_stithi(
    day: &DailyPanchaanga,
    eph: &Ephemeris,
    out: &mut String,
    subsection_md: &str,
    mau_order_alpha: bool,
) {
    let angas = &day.sunrise_day_angas;
    let ref_jd = day.julian_day_start;
    out.push_str(&format!("\n\n{} खचक्रस्थितिः\n", subsection_md));
    out.push_str(&format!(
        "- |🌞-🌛|{}  \n",
        anga_data_md(&angas.tithis, names_dev::TITHI_NAMES_DEV, "tithiH", ref_jd)
    ));
    let raashi_data_str = anga_data_md(&angas.rashis, names_dev::RASHI_NAMES_DEV, "rAziH", ref_jd);
    out.push_str(&format!(
        "- 🌌🌛{} ({})  \n",
        anga_data_md(
            &angas.nakshatras,
            names_dev::NAKSHATRA_NAMES_DEV,
            "nakSatram",
            ref_jd
        ),
        raashi_data_str
    ));
    let solar_nak_str = anga_data_md(
        &angas.solar_nakshatras,
        names_dev::NAKSHATRA_NAMES_DEV,
        "saura-nakSatram",
        ref_jd,
    );
    let solar_rashi_str = anga_data_md(
        angas.graha_rashis.get(&Body::Sun).map(|v| v.as_slice()).unwrap_or(&[]),
        names_dev::RASHI_NAMES_DEV,
        "sUrya-rAziH",
        ref_jd,
    );
    out.push_str(&format!("- 🌌🌞{}  \n  - {} \n", solar_nak_str, solar_rashi_str));
    out.push_str("___________________\n");
    out.push_str(&format!(
        "- 🌛+🌞{}  \n",
        anga_data_md(&angas.yogas, names_dev::YOGA_NAMES_DEV, "yOgaH", ref_jd)
    ));
    out.push_str(&format!(
        "- २|🌛-🌞|{}  \n",
        anga_data_md(&angas.karanas, names_dev::KARANA_NAMES_DEV, "karaNam", ref_jd)
    ));
    // MauDhyas lines (computed on the fly; Python guards on empty).
    // Lopa measures = GrahaLopaMeasures preset defaults (degrees).
    const LOPA_MEASURES: [(Body, f64); 5] = [
        (Body::Jupiter, 11.0),
        (Body::Venus, 9.0),
        (Body::Mercury, 13.0),
        (Body::Mars, 17.0),
        (Body::Saturn, 15.0),
    ];
    if let Ok((mau, amau)) = day.mauDhyas(eph, &LOPA_MEASURES) {
        let graha_name = |b: Body| -> String {
            names_dev::GRAHA_NAMES_DEV
                .iter()
                .find(|(k, _)| *k == desc::body_key(b))
                .map(|(_, v)| v.to_string())
                .unwrap_or_default()
        };
        let fmt_list = |pairs: &[(Body, [f64; 2])]| -> String {
            // Details TOML is rendered from the precomputed-JSON
            // round trip (sort_keys=True -> alphabetical dict order);
            // ICS from the in-memory panchaanga (insertion order
            // Mercury,Venus,Mars,Jupiter,Saturn from set_mauDhyas).
            let mut by_key: Vec<&(Body, [f64; 2])> = pairs.iter().collect();
            if mau_order_alpha {
                by_key.sort_by_key(|(b, _)| desc::body_key(*b));
            }
            let mut strs: Vec<String> = by_key
                .iter()
                .map(|(b, a)| format!("{} ({:.2}° → {:.2}°)", graha_name(*b), a[0], a[1]))
                .collect();
            strs.sort_by_key(|s| {
                let chars: Vec<char> = s.chars().collect();
                let n = chars.len();
                chars[n.saturating_sub(4)..].iter().collect::<String>()
            });
            strs.join(", ")
        };
        if !mau.is_empty() {
            out.push_str("___________________\n");
            out.push_str(&format!(
                "- 🌞-🪐 **मूढग्रहाः** - {}\n",
                fmt_list(&mau)
            ));
        }
        if !amau.is_empty() {
            out.push_str(&format!(
                "- 🌞-🪐 **अमूढग्रहाः** - {}\n",
                fmt_list(&amau)
            ));
        }
    }
    out.push_str("___________________\n");
    // Per-graha rashi line.
    let mut raashi_str = String::from("राशयः  \n");
    let reverse_order: [Body; 7] = [
        Body::Saturn,
        Body::Jupiter,
        Body::Mars,
        Body::Venus,
        Body::Mercury,
        Body::Rahu,
        Body::Ketu,
    ];
    let header_hk = |b: Body| -> String {
        match b {
            Body::Sun => "sUrya-rAziH".to_string(),
            Body::Mercury => "budha-rAziH".to_string(),
            Body::Venus => "zukra-rAziH".to_string(),
            Body::Mars => "maGgala-rAziH".to_string(),
            Body::Jupiter => "guru-rAziH".to_string(),
            Body::Saturn => "zani-rAziH".to_string(),
            Body::Rahu => "rAhu-rAziH".to_string(),
            Body::Ketu => "kEtu-rAziH".to_string(),
            Body::Moon => "candra-rAziH".to_string(),
        }
    };
    let body_strs: Vec<String> = reverse_order
        .iter()
        .map(|b| {
            anga_data_md(
                angas.graha_rashis.get(b).map(|v| v.as_slice()).unwrap_or(&[]),
                names_dev::RASHI_NAMES_DEV,
                &header_hk(*b),
                ref_jd,
            )
        })
        .collect();
    raashi_str.push_str(&body_strs.join(". ").replace("-राशिः", ""));
    out.push_str(&format!("{}. \n", raashi_str));
    out.push_str("___________________\n");
}

fn print_dinamaana_kaala_vibhaaga(
    day: &DailyPanchaanga,
    tz: &TzCtx,
    out: &mut String,
    subsection_md: &str,
) {
    out.push_str(&format!("\n\n{} दिनमान-कालविभागाः\n", subsection_md));
    add_sun_moon_rise_info(day, tz, out);
    // lagna line: Python presets have set_lagnas unset (falsy) -> skipped.
    out.push_str("___________________\n");
    let ef = &day.periods.eight_fold_division;
    let eight_virile: Vec<NamedInterval> = vec![
        named("praatah", &ef.praatah),
        named("saangava", &ef.saangava),
        named("madhyaahna", &ef.madhyaahna),
        named("aparaahna", &ef.aparaahna),
        named("saayaahna", &ef.saayaahna),
    ];
    out.push_str(&format!(
        "- 🌞⚝भट्टभास्कर-मते वीर्यवन्तः— {}  \n",
        intervals_to_md(&eight_virile, tz)
    ));
    let ff = &day.periods.fifteen_fold_division;
    let fifteen_virile: Vec<NamedInterval> = ff
        .tb_muhuurtas
        .iter()
        .filter(|x| !x.is_nirviirya)
        .map(|x| {
            let parts = ["प्रातः", "साङ्गवः", "पूर्वाह्णः", "अपराह्णः", "सायाह्नः"];
            NamedInterval {
                name_dev: format!(
                    "{}-मु॰{}",
                    parts[(x.muhurta_id / 3) as usize],
                    (x.muhurta_id % 3) + 1
                ),
                jd_start: x.jd_start,
                jd_end: x.jd_end,
            }
        })
        .collect();
    out.push_str(&format!(
        "- 🌞⚝सायण-मते वीर्यवन्तः— {}  \n",
        intervals_to_md(&fifteen_virile, tz)
    ));
    let kaalaantara: Vec<NamedInterval> = vec![
        named("braahma", &ff.braahma),
        named("madhyaraatri", &ff.madhyaraatri),
    ];
    out.push_str(&format!(
        "- 🌞कालान्तरम्— {}  \n",
        intervals_to_md(&kaalaantara, tz)
    ));
    out.push_str("___________________\n");
    // raahu/yama/gulika
    let ryg: Vec<NamedInterval> = vec![
        named("raahu", &ef.raahu),
        named("yama", &ef.yama),
        named("gulika", &ef.gulika),
    ];
    out.push_str(&format!("- {}  \n", intervals_to_md(&ryg, tz)));
}

fn add_sun_moon_rise_info(day: &DailyPanchaanga, tz: &TzCtx, out: &mut String) {
    let sunrise = tz.hhmm(day.jd_sunrise);
    let sunset = tz.hhmm(day.jd_sunset);
    let midday = tz.hhmm(day.periods.aparaahna.jd_start);
    out.push_str(&format!("- 🌅—{}-{}🌞-{}🌇  \n\n", sunrise, midday, sunset));
    out.push_str("|      |⬇     |⬆     |⬇     |\n");
    out.push_str("|------|-----|-----|------|\n");
    const COLUMN_WIDTH: usize = 7; // len("⬆03:08*")
    let mut bodies: Vec<Body> = vec![Body::Moon];
    bodies.extend([
        Body::Saturn,
        Body::Jupiter,
        Body::Mars,
        Body::Venus,
        Body::Mercury,
        Body::Rahu,
        Body::Ketu,
    ]);
    for body in bodies {
        let Some(&rise_jd) = day.graha_rise_jd.get(&body) else {
            continue;
        };
        let Some(&set_jd) = day.graha_set_jd.get(&body) else {
            continue;
        };
        let mut rise_str = pad_to(&format!("⬆{}", tz.hhmm_ref(rise_jd, day.date)), COLUMN_WIDTH);
        let mut set_str = pad_to(&format!("⬇{}", tz.hhmm_ref(set_jd, day.date)), COLUMN_WIDTH);
        if rise_jd > day.jd_next_sunrise {
            rise_str = "---".to_string();
        }
        if set_jd > day.jd_next_sunrise {
            set_str = "---".to_string();
        }
        let body_name = names_dev::GRAHA_NAMES_DEV
            .iter()
            .find(|(k, _)| *k == desc::body_key(body))
            .map(|(_, v)| v.to_string())
            .unwrap_or_default();
        let body_final = pad_to(&body_name, COLUMN_WIDTH);
        if rise_jd <= set_jd {
            out.push_str(&format!("|{}|     |{}|{}|\n", body_final, rise_str, set_str));
        } else {
            out.push_str(&format!("|{}|{}|{}|     |\n", body_final, set_str, rise_str));
        }
    }
}

fn add_shuula_info(day: &DailyPanchaanga, tz: &TzCtx, out: &mut String) {
    let weekday = crate::time::weekday_from_civil(day.date.0, day.date.1, day.date.2) as usize;
    let (dik, end_muhuurta, parihaara) = names_dev::SHULAM_DEV[weekday];
    let shulam_end_jd = day.jd_sunrise
        + (day.jd_sunset - day.jd_sunrise) * (end_muhuurta as f64 / 30.0);
    out.push_str(&format!(
        "- **शूलम्**—{} (►{}); **परिहारः**–{}  \n",
        dik,
        tz.hhmm(shulam_end_jd),
        parihaara
    ));
}

// ---------------------------------------------------------------------------
// Festivals markdown (details TOML `festivals` field)
// ---------------------------------------------------------------------------

/// Full festivals-md with intervals (mirrors get_festivals_md).
pub fn get_festivals_md_full(
    day: &DailyPanchaanga,
    instances: &[(String, Option<f64>, Option<f64>, Option<EclipticExtra>, Option<i64>)],
    ctx: &DescCtx,
) -> String {
    let mut sorted: Vec<&(String, Option<f64>, Option<f64>, Option<EclipticExtra>, Option<i64>)> =
        instances.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::new();
    let mut titles: Vec<String> = instances
        .iter()
        .map(|(fid, _, _, extra, ordinal)| {
            crate::table::festival_full_title(fid, extra.as_ref(), *ordinal, ctx.rules_by_id)
        })
        .collect();
    titles.sort();
    let fest_summary = titles.join(", ");
    if !fest_summary.is_empty() {
        out.push_str(&format!("- {}\n", fest_summary));
    }
    for (fid, jd_start, jd_end, extra, ordinal) in sorted {
        let md = desc::md_code(
            fid,
            *jd_start,
            *jd_end,
            extra.as_ref(),
            *ordinal,
            day,
            ctx,
            "#####",
        );
        out.push_str(&format!("{}\n", md));
    }
    out
}

/// Port of generation_project/details.py `_quote_literal`.
pub fn quote_literal(value: &str) -> Result<String, String> {
    if value.contains("'''") {
        return Err(format!(
            "TOML-unsafe triple-quote in value: {:.80}",
            value
        ));
    }
    if !value.contains('\n') {
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        return Ok(format!("\"{}\"", escaped));
    }
    for line in value.split('\n') {
        let t = line.trim();
        if t == "'''" || t == "[[day]]" {
            return Err(format!("unsafe line in TOML value: {:.80}", value));
        }
        for key in ["gregorian", "title", "details", "festivals"] {
            if let Some(rest) = t.strip_prefix(key) {
                if rest.trim_start().starts_with('=') {
                    return Err(format!("key-like line in TOML value: {:.80}", value));
                }
            }
        }
    }
    Ok(format!("'''\n{}\n'''", value))
}

/// Assemble one year's details TOML text (uncompressed), mirroring
/// dump_details_toml's per-day assembly (subsection_md="####" for
/// day_summary, "#####" handled inside festivals_md_for_date).
pub fn details_toml_text(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &FestivalCollection,
    eph: &Ephemeris,
    ctx: &DescCtx,
) -> Result<String, String> {
    let mut parts = String::new();
    for idx in core_start..core_end.min(dailies.len()) {
        let day = &dailies[idx];
        let (title, details) = day_summary(day, eph, ctx.tz, "####", true);
        let festival_md = festivals_md_for_date(dates[idx], day, collection, ctx);
        let date_str = format!("{:04}-{:02}-{:02}", dates[idx].0, dates[idx].1, dates[idx].2);
        parts.push_str("[[day]]\n");
        parts.push_str(&format!(
            "gregorian = {}\n",
            quote_literal(&date_str)?
        ));
        parts.push_str(&format!("title = {}\n", quote_literal(&title)?));
        parts.push_str(&format!(
            "details = {}\n",
            quote_literal(&details)?
        ));
        parts.push_str(&format!(
            "festivals = {}\n",
            quote_literal(&festival_md)?
        ));
    }
    Ok(parts)
}

/// Convenience: festivals-md straight from a FestivalCollection for one date.
pub fn festivals_md_for_date(
    date: CivilDate,
    day: &DailyPanchaanga,
    collection: &FestivalCollection,
    ctx: &DescCtx,
) -> String {
    let instances = day_instances_for_date(date, collection);
    get_festivals_md_full(day, &instances, ctx)
}

/// (fest_id, jd_start, jd_end, extra, ordinal) tuples for one date, in
/// collection insertion order.
pub fn day_instances_for_date(
    date: CivilDate,
    collection: &FestivalCollection,
) -> Vec<(String, Option<f64>, Option<f64>, Option<EclipticExtra>, Option<i64>)> {
    let mut out = Vec::new();
    if let Some(day_map) = collection.instances_by_date.get(&date) {
        for (fid, inst) in day_map.iter() {
            let extra = collection.extras.get(&(date, fid.clone())).cloned();
            let ordinal = collection.ordinals.get(&(date, fid.clone())).copied();
            out.push((fid.clone(), inst.jd_start, inst.jd_end, extra, ordinal));
        }
    }
    out
}

