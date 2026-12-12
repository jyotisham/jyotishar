//! Summary-table (TSV) writer: port of
//! jyotisha/panchaanga/writer/table/day_details.py
//! (`to_table_dict` + `rows_to_tsv`), Devanagari-script production mode.

use std::collections::HashMap;

use crate::daily::DailyPanchaanga;
use crate::festival::{CivilDate, EclipticExtra, FestivalCollection, Rule};
use crate::names_dev;
use crate::translit;

// ---------- calendar conversions (convertdate algorithms) ----------

fn greg_leap(y: i64) -> bool {
    y.rem_euclid(4) == 0 && (y.rem_euclid(100) != 0 || y.rem_euclid(400) == 0)
}

/// Islamic (tabular) date from jd0 = JDN - 0.5 (convertdate.islamic.from_jd).
pub fn islamic_from_jd(jd0: f64) -> (i64, i64, i64) {
    fn to_jd(y: i64, m: i64, d: i64) -> f64 {
        d as f64 + (29.5 * (m - 1) as f64).ceil() + (y - 1) as f64 * 354.0
            + ((3 + 11 * y) as f64 / 30.0).floor() + 1948439.5 - 1.0
    }
    let jd = jd0.floor() + 0.5;
    let year = ((30.0 * (jd - 1948439.5) + 10646.0) / 10631.0).floor() as i64;
    let month = (((jd - (29.0 + to_jd(year, 1, 1))) / 29.5).ceil() as i64 + 1).min(12);
    let day = (jd - to_jd(year, month, 1)) as i64 + 1;
    (year, month, day)
}

/// Julian-calendar date from jd0 (convertdate.julian.from_jd, verbatim).
pub fn julian_from_jd(jd0: f64) -> (i64, i64, i64) {
    let jd = jd0 + 0.5;
    let a = jd.floor();
    let b = a + 1524.0;
    let c = ((b - 122.1) / 365.25).floor();
    let d = (365.25 * c).floor();
    let e = ((b - d) / 30.6001).floor();
    let month = if e < 14.0 { e - 1.0 } else { e - 13.0 } as i64;
    let year = if month > 2 { c - 4716.0 } else { c - 4715.0 } as i64;
    let day = (b - d - (30.6001 * e).floor()) as i64;
    (year, month, day)
}

/// Indian civil (Śaka) date from jd0 (convertdate.indian_civil.from_jd,
/// verbatim incl. the current-year leap quirk).
pub fn indian_civil_from_jd(jd0: f64) -> (i64, i64, i64) {
    let jd = jd0.floor() + 0.5;
    let (gyear, _, _, _) = crate::time::jd_to_gregorian(jd);
    let leap = greg_leap(gyear);
    let mut year = gyear - 78;
    let mut yday = jd - crate::time::gregorian_to_jd(gyear, 1, 1, 0.0);
    let caitra = if leap { 31.0 } else { 30.0 };
    if yday < 80.0 {
        year -= 1;
        yday += caitra + 335.0;
    }
    yday -= 80.0;
    if yday < caitra {
        (year, 1, yday as i64 + 1)
    } else {
        let mday = yday - caitra;
        if mday < 155.0 {
            (year, (mday / 31.0).floor() as i64 + 2, (mday % 31.0) as i64 + 1)
        } else {
            let mday = mday - 155.0;
            (year, (mday / 30.0).floor() as i64 + 7, (mday % 30.0) as i64 + 1)
        }
    }
}

// ---------- formatting helpers ----------

pub fn basic_date_str(year: Option<i64>, month: f64, day: i32) -> String {
    let month_str = if month == month.trunc() {
        format!("{:02}", month as i64)
    } else {
        format!("{:02.1}", month)
    };
    match year {
        Some(y) => format!("{:04}-{:02}-{:02}", y, month as i64, day),
        None => format!("{month_str}-{:02}", day),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum HourFmt {
    Plain,   // hh:mm  (hour wraps at 24, suffix '*')
    Star,    // hh:mm* (hour kept, suffix '*' if >= 24)
    Bang,    // hh:mm! (hour kept, suffix '!' if >= 24)
}

/// Python Hour.to_string for hh:mm* / hh:mm! / hh:mm (see time.py):
/// seconds from fractional hour with msec carry; minutes truncated
/// (rounding=False in all writer uses).
pub fn hour_to_string(hour: f64, fmt: HourFmt) -> String {
    let total_ms = (hour * 3600.0 * 1000.0).round_ties_even() as i64;
    let total_sec = total_ms / 1000;
    let mut hh = total_sec.div_euclid(3600);
    let mm = (total_sec % 3600) / 60;
    let suffix = match fmt {
        HourFmt::Plain => {
            if hh >= 24 {
                hh -= 24;
                "*"
            } else {
                ""
            }
        }
        HourFmt::Star => if hh >= 24 { "*" } else { "" },
        HourFmt::Bang => if hh >= 24 { "!" } else { "" },
    };
    format!("{:02}:{:02}{}", hh, mm, suffix)
}

pub fn chandra_masa_dev(month: f64) -> String {
    if month == month.trunc() {
        names_dev::CHANDRA_MASA_NAMES_DEV[(month as i32).rem_euclid(13) as usize].to_string()
    } else {
        let idx = (month.trunc() as i32 + 1).rem_euclid(13);
        format!("अधिक-{}", names_dev::CHANDRA_MASA_NAMES_DEV[idx as usize])
    }
}

pub fn tipu_month_str(month: f64) -> String {
    let abjad = names_dev::TIPU_ABJAD_MONTH_NAMES_FA;
    let abtath = names_dev::TIPU_ABTATH_MONTH_NAMES_FA;
    if month == month.trunc() {
        let i = (month as i32 - 1).rem_euclid(12) as usize;
        format!("{} / {}", abjad[i], abtath[i])
    } else {
        let i = (month as i32).rem_euclid(12) as usize;
        format!("{} / {} (adhika)", abjad[i], abtath[i])
    }
}

// ---------- eras / samvatsara ----------

pub fn era_offset(era: &str) -> i64 {
    match era {
        "shaka" => -78,
        "vikrama" => 57,
        "kali" => 3101,
        "tipu-mauludi" | "Tipu-Mauludi" | "mauludi" => -572,
        _ => 0,
    }
}

/// get_year_number: referent month >=7 and civil month <=5 -> year-1+offset.
pub fn year_number(civil: CivilDate, referent_month: f64, offset: i64) -> i64 {
    if referent_month >= 7.0 && civil.1 <= 5 {
        civil.0 - 1 + offset
    } else {
        civil.0 + offset
    }
}

/// Southern samvatsara name index (1=Prabhava): offset from 1987
/// (1988 when referent month>=7 and civil month<=5).
pub fn southern_samvatsara_index(civil: CivilDate, referent_month: f64) -> usize {
    let offset = if referent_month >= 7.0 && civil.1 <= 5 {
        (civil.0 - 1988).rem_euclid(60)
    } else {
        (civil.0 - 1987).rem_euclid(60)
    };
    (offset + 1) as usize
}

/// Bārhaspatya samvatsara index (1..60) for expired śaka `s`.
pub fn barhaspatya_index(s: i64, siddhanta: &str) -> usize {
    let siddhanta_owned;
    let siddhanta = if siddhanta == "auto" {
        siddhanta_owned = if s >= 1423 { "surya_bija" } else { "surya" };
        siddhanta_owned
    } else {
        siddhanta
    };
    let idx = match siddhanta {
        "surya_bija" => {
            let k = s + 3179;
            let q = (k * 117 - 60).div_euclid(10000);
            (q + k + 27).rem_euclid(60)
        }
        "arya" => {
            let k = s + 3179;
            let q = (k * 22 - 11).div_euclid(1875);
            (q + k + 27).rem_euclid(60)
        }
        "brihatsamhita" => {
            let q = (s * 44 + 8589).div_euclid(3750);
            (q + s + 1).rem_euclid(60)
        }
        _ => {
            // surya
            let k = s + 3179;
            let q = (k * 211 - 108).div_euclid(18000);
            (q + k + 27).rem_euclid(60)
        }
    };
    if idx == 0 { 60 } else { idx as usize }
}

pub fn barhaspatya_kshaya_expunged(s: i64) -> Option<usize> {
    let idx = barhaspatya_index(s, "auto") as i64;
    let nxt = barhaspatya_index(s + 1, "auto") as i64;
    if (nxt - idx).rem_euclid(60) == 2 {
        Some(((idx % 60) + 1) as usize)
    } else {
        None
    }
}

// ---------- anga data md ----------

fn anga_data_md(
    spans: &[crate::zodiac::AngaSpan],
    names: &[&str],
    header: &str,
    reference_jd: f64,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    for span in spans {
        let name = names.get(span.index as usize).copied().unwrap_or("");
        let end_str = match span.jd_end {
            Some(e) => hour_to_string(24.0 * (e - reference_jd), HourFmt::Bang),
            None => String::new(),
        };
        parts.push(format!("{name}►{end_str}"));
    }
    format!("**{header}** — {}", parts.join("; "))
}

// ---------- festival titles ----------

pub(crate) fn devanagari_digits(s: &str) -> String {
    let digits = ['०', '१', '२', '३', '४', '५', '६', '७', '८', '९'];
    s.chars()
        .map(|c| if c.is_ascii_digit() { digits[c as usize - '0' as usize] } else { c })
        .collect()
}

fn inverse_clean_id(id: &str) -> String {
    id.replace("__", "/").replace('_', " ")
}

/// Python get_human_names + get_best_transliterated_name for
/// languages=["sa"], scripts=[DEVANAGARI].  `precomputed_sa` is the
/// instance's own names dict sa[0] when present (eclipse/pushkara).
fn best_name(
    fest_id_cleaned: &str,
    precomputed_sa: Option<&str>,
    rules_by_id: &HashMap<String, &Rule>,
) -> String {
    if let Some(n) = precomputed_sa {
        return n.to_string();
    }
    if let Some(rule) = rules_by_id.get(fest_id_cleaned) {
        if let Some(names) = &rule.names {
            if let Some(sa) = names.get("sa").and_then(|v| v.first()) {
                return sa.clone();
            }
            // First language present (dict order in Python; sorted
            // here except sa handled above — ta/hi are the only others).
            for lang in ["ta", "hi"] {
                if let Some(text) = names.get(lang).and_then(|v| v.first()) {
                    if lang == "ta" {
                        let protected = text.replace('~', "##~##");
                        let t = translit::hk_to_devanagari(&protected)
                            .replace('C', "Ch")
                            .replace('c', "ch");
                        return python_title(&t);
                    }
                    return text.clone();
                }
            }
            if let Some((_, v)) = names.iter().next() {
                if let Some(text) = v.first() {
                    return text.clone();
                }
            }
        }
    }
    // Fallback: transliterate the id itself.
    let sa_name = translit::hk_to_devanagari(&fest_id_cleaned.replace('~', " "));
    inverse_clean_id(&sa_name)
}

/// Python str.title() approximation (sufficient for transliterated
/// Latin segments; Devanagari unaffected).
fn python_title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_is_letter = false;
    for c in s.chars() {
        if c.is_alphabetic() {
            if prev_is_letter {
                out.extend(c.to_lowercase());
            } else {
                out.extend(c.to_uppercase());
            }
            prev_is_letter = true;
        } else {
            out.push(c);
            prev_is_letter = false;
        }
    }
    out
}

const NODE_SA_ROOTS: [(&str, &str); 2] = [
    ("rAhumukhagrast", "राहुमुखग्रस्त"),
    ("rAhupucchagrast", "राहुपुच्छग्रस्त"),
];
const SUFF_SA: [(&str, &str); 3] = [("a", ""), ("Odaya", "ोदय"), ("Astamana", "ास्तमन")];

fn instance_precomputed_sa(
    extra: Option<&EclipticExtra>,
) -> Option<String> {
    match extra {
        Some(EclipticExtra::SolarEclipse { grasta, suff, is_cudamani, .. }) => {
            Some(eclipse_sa_name("सूर्य", grasta, suff, *is_cudamani))
        }
        Some(EclipticExtra::LunarEclipse { grasta, suff, is_cudamani, .. }) => {
            Some(eclipse_sa_name("चन्द्र", grasta, suff, *is_cudamani))
        }
        Some(EclipticExtra::Pushkara { rashi_index, role, stage }) => {
            let river = names_dev::PUSHKARA_NAMES_DEV[*rashi_index as usize];
            let role_sa = if role == "Adya" { "आद्य" } else { "अन्त्य" };
            let stage_sa = if stage == "ArambhaH" { "आरम्भः" } else { "समापनम्" };
            Some(format!("{river}-{role_sa}-पुष्कर-{stage_sa}"))
        }
        _ => None,
    }
}

fn eclipse_sa_name(luminary_sa: &str, grasta: &str, suff: &str, is_cudamani: bool) -> String {
    let node = NODE_SA_ROOTS
        .iter()
        .find(|(k, _)| *k == grasta)
        .map(|(_, v)| *v)
        .unwrap_or("");
    let suff_sa = SUFF_SA
        .iter()
        .find(|(k, _)| *k == suff)
        .map(|(_, v)| *v)
        .unwrap_or("");
    let base = format!("{luminary_sa}-ग्रहणम्~({node}{suff_sa})");
    if is_cudamani {
        format!("★चूडामणि-{base}")
    } else {
        base
    }
}

/// Best human name text (before the `~` replacement that differs
/// between the table/md title (`-`) and the ICS summary (` `)).
pub fn festival_name_text(
    fest_id: &str,
    extra: Option<&EclipticExtra>,
    rules_by_id: &HashMap<String, &Rule>,
) -> String {
    let text = best_name(fest_id, instance_precomputed_sa(extra).as_deref(), rules_by_id);
    // Python's sa->Devanagari pass composes nukta sequences even for
    // verbatim rule names.
    translit::compose_nukta(&text)
}

pub fn festival_full_title(
    fest_id: &str,
    extra: Option<&EclipticExtra>,
    ordinal: Option<i64>,
    rules_by_id: &HashMap<String, &Rule>,
) -> String {
    let text = festival_name_text(fest_id, extra, rules_by_id);
    let mut title = text.replace('~', "-");
    if let Some(o) = ordinal {
        title.push_str(&format!(" #{}", devanagari_digits(&o.to_string())));
    }
    title
}

// ---------- row builder ----------

pub struct TableContext {
    pub annual_start_year: i64,
    pub city_name: String,
    pub include_festivals: bool,
}

pub const TABLE_COLUMN_ORDER: [&str; 27] = [
    "gregorian",
    "julian",
    "islamic",
    "islamic_month",
    "Indian_civil",
    "lunar",
    "lunar_month",
    "lunar_samvatsara",
    "barhaspatya_samvatsara",
    "barhaspatya_samvatsara_surya",
    "barhaspatya_samvatsara_surya_bija",
    "barhaspatya_samvatsara_arya",
    "barhaspatya_samvatsara_brihatsamhita",
    "barhaspatya_kshaya_expunged",
    "lunar_year (shaka)",
    "lunar_year (vikrama)",
    "lunar_year (kali)",
    "lunar_year (maudUdI)",
    "lunar_month_tipu",
    "tropical",
    "tropical_month",
    "sidereal_solar",
    "sidereal_solar_month",
    "tithis",
    "vaara",
    "lunar_nakshatras",
    "festivals",
];

/// One TSV row as ordered (column, value) pairs (missing columns omitted).
pub fn day_row(
    date: CivilDate,
    day: &DailyPanchaanga,
    ctx: &TableContext,
    collection: Option<&FestivalCollection>,
    rules_by_id: &HashMap<String, &Rule>,
) -> Vec<(&'static str, String)> {
    let mut row: Vec<(&'static str, String)> = Vec::new();
    let mut push = |row: &mut Vec<(&'static str, String)>, col: &'static str, val: String| {
        row.push((col, val));
    };
    push(&mut row, "gregorian", format!("{:04}-{:02}-{:02}", date.0, date.1, date.2));
    let jd0 = crate::time::gregorian_to_jd(date.0, date.1, date.2, 0.0);
    if ctx.annual_start_year <= 1800 {
        let (y, m, d) = julian_from_jd(jd0);
        push(&mut row, "julian", basic_date_str(Some(y), m as f64, d as i32));
    }
    let (iy, im, idd) = islamic_from_jd(jd0);
    if iy > 0 {
        push(&mut row, "islamic", basic_date_str(Some(iy), im as f64, idd as i32));
        push(
            &mut row,
            "islamic_month",
            names_dev::ARAB_MONTH_NAMES_AR[(im - 1).rem_euclid(12) as usize].to_string(),
        );
    }
    let (cy, cm, cd) = indian_civil_from_jd(jd0);
    push(&mut row, "Indian_civil", basic_date_str(Some(cy), cm as f64, cd as i32));
    push(
        &mut row,
        "lunar",
        basic_date_str(None, day.lunar_month_index, day.lunar_day_index),
    );
    push(&mut row, "lunar_month", chandra_masa_dev(day.lunar_month_index));
    let s_idx = southern_samvatsara_index(date, day.lunar_month_index);
    push(
        &mut row,
        "lunar_samvatsara",
        names_dev::SAMVATSARA_NAMES_DEV[s_idx].to_string(),
    );
    let expired_saka = year_number(date, day.solar_month_at_sunset as f64, era_offset("shaka"));
    push(
        &mut row,
        "barhaspatya_samvatsara",
        names_dev::SAMVATSARA_NAMES_DEV[barhaspatya_index(expired_saka, "auto")].to_string(),
    );
    for (col, sidd) in [
        ("barhaspatya_samvatsara_surya", "surya"),
        ("barhaspatya_samvatsara_surya_bija", "surya_bija"),
        ("barhaspatya_samvatsara_arya", "arya"),
        ("barhaspatya_samvatsara_brihatsamhita", "brihatsamhita"),
    ] {
        push(
            &mut row,
            col,
            names_dev::SAMVATSARA_NAMES_DEV[barhaspatya_index(expired_saka, sidd)].to_string(),
        );
    }
    let kshaya = barhaspatya_kshaya_expunged(expired_saka)
        .map(|i| names_dev::SAMVATSARA_NAMES_DEV[i].to_string())
        .unwrap_or_default();
    push(&mut row, "barhaspatya_kshaya_expunged", kshaya);
    push(
        &mut row,
        "lunar_year (shaka)",
        year_number(date, day.lunar_month_index, era_offset("shaka")).to_string(),
    );
    push(
        &mut row,
        "lunar_year (vikrama)",
        year_number(date, day.lunar_month_index, era_offset("vikrama")).to_string(),
    );
    push(
        &mut row,
        "lunar_year (kali)",
        year_number(date, day.lunar_month_index, era_offset("kali")).to_string(),
    );
    if ctx.city_name == "Mysore" && (1700..1820).contains(&ctx.annual_start_year) {
        push(
            &mut row,
            "lunar_year (maudUdI)",
            year_number(date, day.lunar_month_index, era_offset("tipu-mauludi")).to_string(),
        );
        push(&mut row, "lunar_month_tipu", tipu_month_str(day.lunar_month_index));
    }
    push(
        &mut row,
        "tropical",
        basic_date_str(None, day.tropical_month_at_sunset as f64, day.tropical_day_at_sunset),
    );
    push(
        &mut row,
        "tropical_month",
        names_dev::RTU_MASA_NAMES_SHORT_DEV[day.tropical_month_at_sunset as usize].to_string(),
    );
    push(
        &mut row,
        "sidereal_solar",
        basic_date_str(None, day.solar_month_at_sunset as f64, day.solar_day_at_sunset),
    );
    push(
        &mut row,
        "sidereal_solar_month",
        names_dev::RASHI_NAMES_DEV[day.solar_month_at_sunset as usize].to_string(),
    );
    push(
        &mut row,
        "tithis",
        anga_data_md(
            &day.sunrise_day_angas.tithis,
            names_dev::TITHI_NAMES_DEV,
            "तिथिः",
            day.julian_day_start,
        ),
    );
    push(
        &mut row,
        "vaara",
        names_dev::VARA_NAMES_DEV[crate::time::weekday_from_civil(date.0, date.1, date.2) as usize]
            .to_string(),
    );
    push(
        &mut row,
        "lunar_nakshatras",
        anga_data_md(
            &day.sunrise_day_angas.nakshatras,
            names_dev::NAKSHATRA_NAMES_DEV,
            "नक्षत्रम्",
            day.julian_day_start,
        ),
    );
    if ctx.include_festivals {
        let festivals = match collection {
            Some(coll) => {
                let mut titles: Vec<String> = Vec::new();
                if let Some(day_map) = coll.instances_by_date.get(&date) {
                    for (fid, _inst) in day_map.iter() {
                        let extra = coll.extras.get(&(date, fid.clone()));
                        let ordinal = coll.ordinals.get(&(date, fid.clone())).copied();
                        titles.push(festival_full_title(fid, extra, ordinal, rules_by_id));
                    }
                }
                titles.join(", ")
            }
            None => String::new(),
        };
        push(&mut row, "festivals", festivals);
    } else {
        push(&mut row, "festivals", String::new());
    }
    row
}

/// Serialize rows (each a list of (column, value)) to TSV text with
/// the canonical header (present columns in TABLE_COLUMN_ORDER, then
/// any extras sorted), minimal quoting, trailing newline.
pub fn rows_to_tsv(rows: &[Vec<(&str, String)>]) -> String {
    let mut present: Vec<&str> = Vec::new();
    for row in rows {
        for (c, _) in row {
            if !present.contains(c) {
                present.push(c);
            }
        }
    }
    let mut header: Vec<&str> = TABLE_COLUMN_ORDER
        .iter()
        .copied()
        .filter(|c| present.contains(c))
        .collect();
    let mut extras: Vec<&str> = present
        .iter()
        .copied()
        .filter(|c| !TABLE_COLUMN_ORDER.contains(c))
        .collect();
    extras.sort_unstable();
    header.extend(extras);
    let esc = |v: &str| -> String {
        assert!(!v.contains('\t') && !v.contains('\n') && !v.contains('\r'), "TSV-unsafe value: {v:?}");
        if v.contains('"') {
            format!("\"{}\"", v.replace('"', "\"\""))
        } else {
            v.to_string()
        }
    };
    let mut out = header.join("\t") + "\n";
    for row in rows {
        let vals: Vec<String> = header
            .iter()
            .map(|col| {
                row.iter()
                    .find(|(c, _)| c == col)
                    .map(|(_, v)| esc(v))
                    .unwrap_or_default()
            })
            .collect();
        out.push_str(&vals.join("\t"));
        out.push('\n');
    }
    out
}
