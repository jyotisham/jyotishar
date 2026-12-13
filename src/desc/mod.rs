//! Festival description engine: port of
//! temporal/festival/__init__.py get_description/md_code, with the
//! dynamic builders in builders.rs and the TOML-rule rendering in
//! summary.rs (rules/summary.py).
//!
//! Production script is Devanagari throughout (ICS + details TOML);
//! ISO is used only inside timing-summary blurbs and backtick terms.

use std::collections::{BTreeMap, HashMap};

use crate::festival::{clean_id, CivilDate, EclipticExtra, GrahaDetailExtra, Rule, Timing, VaaraVal};
use crate::names_dev;
use crate::translit;

pub struct DescDict {
    pub blurb: String,
    pub detailed: String,
    pub image: String,
    pub references: String,
    pub url: String,
    pub shlokas: String,
}
pub fn python_title(s: &str) -> String {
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

/// custom_transliteration.tr(text, ISO, titled) for HK source text.
pub struct DescCtx<'a> {
    pub rules_by_id: &'a HashMap<String, &'a Rule>,
    pub tz: &'a crate::tz::TzCtx,
}
pub fn render_template(rule: Option<&Rule>, fields: &[(&str, String)]) -> String {
    let Some(rule) = rule else {
        return String::new();
    };
    let Some(template) = rule.description.get("en") else {
        return String::new();
    };
    let template = template.trim();
    if template.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            if chars.peek() == Some(&'{') {
                chars.next();
                out.push('{');
                continue;
            }
            let mut name = String::new();
            let mut closed = false;
            for nc in chars.by_ref() {
                if nc == '}' {
                    closed = true;
                    break;
                }
                name.push(nc);
            }
            if closed {
                if let Some((_, v)) = fields.iter().find(|(k, _)| *k == name.as_str()) {
                    out.push_str(v);
                } else {
                    out.push('{');
                    out.push_str(&name);
                    out.push('}');
                }
            } else {
                out.push('{');
                out.push_str(&name);
            }
        } else if c == '}' && chars.peek() == Some(&'}') {
            chars.next();
            out.push('}');
        } else {
            out.push(c);
        }
    }
    out
}
pub fn format_dms(value_degrees: f64) -> String {
    let total_sec = value_degrees.abs() * 3600.0;
    let d = (total_sec / 3600.0).floor() as i64;
    let m = ((total_sec % 3600.0) / 60.0).floor() as i64;
    let s = total_sec % 60.0;
    format!("{}°{:02}′{:05.2}″", d, m, s)
}

// ---------------------------------------------------------------------------
// Dynamic description builders (eclipse / graha-yuddha / pushkara /
// ekadashi / adhyayana / maudhya family) and the get_description
// dispatch, ported from temporal/festival/{eclipse_description,
// graha_yuddha_description,pushkara_description,ekadashi_description,
// adhyayana_description}.py and applier/{ecliptic,tithi_festival}.py.
// ---------------------------------------------------------------------------
pub fn body_key(body: crate::ephemeris::Body) -> &'static str {
    use crate::ephemeris::Body;
    match body {
        Body::Sun => "sun",
        Body::Moon => "moon",
        Body::Mercury => "mercury",
        Body::Venus => "venus",
        Body::Mars => "mars",
        Body::Jupiter => "jupiter",
        Body::Saturn => "saturn",
        Body::Rahu => "rahu",
        Body::Ketu => "ketu",
    }
}
fn desc_string_from_dict(d: &DescDict) -> String {
    let blurb = transliterate_backticked_terms(&d.blurb);
    let detailed = transliterate_backticked_terms(&d.detailed);
    let mut md = format!("{}\n\n{}", blurb, detailed);
    if !d.shlokas.is_empty() {
        md.push_str("\n\n");
        md.push_str(&d.shlokas);
    }
    if !d.references.is_empty() {
        md.push_str("\n\n");
        md.push_str(&d.references);
    }
    md
}

fn rule_string(
    rule: &Rule,
    include_shlokas: bool,
    truncate: bool,
    header_md: &str,
) -> String {
    get_description_string(rule, include_shlokas, truncate, header_md)
}

/// re.match('aGgArakI.*saGkaTahara-caturthI-vratam', fest_id)
fn is_caturthi_id(fest_id: &str) -> bool {
    fest_id
        .strip_prefix("aGgArakI")
        .map(|rest| rest.contains("saGkaTahara-caturthI-vratam"))
        .unwrap_or(false)
}

/// re.match('.*-.*-EkAdazI', fest_id)
fn is_ekadashi_id(fest_id: &str) -> bool {
    let mut from = 0;
    while let Some(pos) = fest_id[from..].find("-EkAdazI") {
        let idx = from + pos;
        if fest_id[..idx].contains('-') {
            return true;
        }
        from = idx + 1;
    }
    false
}

const ALABHYAM_NAKSHATRA_TAGS: [&str; 9] = [
    "ArdrA",
    "punarvasuH",
    "puSyaH",
    "svAtI",
    "vizAkhA",
    "anUrAdhA",
    "zraviSThA",
    "zatabhiSak",
    "pUrvaprOSThapadA",
];

/// Port of festival.get_description (string version).
#[allow(clippy::too_many_arguments)]
pub fn get_description(
    fest_id_raw: &str,
    jd_start: Option<f64>,
    jd_end: Option<f64>,
    extra: Option<&EclipticExtra>,
    day: &crate::daily::DailyPanchaanga,
    ctx: &DescCtx,
    truncate: bool,
    header_md: &str,
) -> String {
    let fest_id = fest_id_raw.replace("__", "_or_");
    if let Some(d) = precomputed_description(fest_id_raw, jd_start, jd_end, extra, day, ctx) {
        return desc_string_from_dict(&d);
    }
    let mut desc: Option<String> = None;
    if is_caturthi_id(&fest_id) {
        let trimmed = fest_id.replace("aGgArakI~", "");
        if let Some(rule) = ctx.rules_by_id.get(&trimmed) {
            desc = Some(rule_string(rule, false, truncate, header_md));
        }
    } else if fest_id.contains("amAvAsyA") {
        let mut acc = String::new();
        if fest_id.contains("alabhyam") {
            // re.sub(r'.*alabhyam–(.*)\)', r'\1', fest_id)
            let tags_str = match fest_id.rfind("alabhyam\u{2013}") {
                Some(start) => {
                    let after = &fest_id[start + "alabhyam\u{2013}".len()..];
                    match after.rfind(')') {
                        Some(end) => &after[..end],
                        None => after,
                    }
                }
                None => &fest_id,
            };
            for tag in tags_str.split(",_") {
                let ama_fest = if ALABHYAM_NAKSHATRA_TAGS.contains(&tag) {
                    "alabhya-nakSatra-amAvAsyA".to_string()
                } else {
                    format!("{}-amAvAsyA", tag)
                };
                if let Some(rule) = ctx.rules_by_id.get(&ama_fest) {
                    acc.push_str(&rule_string(rule, true, truncate, header_md));
                }
            }
        }
        let mut fid = fest_id.as_str();
        if let Some(stripped) = fid.strip_prefix("sarva-") {
            fid = stripped;
        } else if let Some(stripped) = fid.strip_prefix("bOdhAyana-") {
            fid = stripped;
        }
        // re.sub('amAvAsyA.*', 'amAvAsyA', fid)
        let fid_owned = match fid.find("amAvAsyA") {
            Some(pos) => format!("{}amAvAsyA", &fid[..pos]),
            None => fid.to_string(),
        };
        desc = match ctx.rules_by_id.get(&fid_owned) {
            Some(rule) => Some(format!(
                "{}{}",
                rule_string(rule, true, truncate, header_md),
                acc
            )),
            None => Some(acc),
        };
    } else if is_ekadashi_id(&fest_id) {
        let mut ekad = fest_id
            .split('-')
            .skip(1)
            .collect::<Vec<_>>()
            .join("-");
        if let Some(pos) = ekad.find("_(") {
            ekad = ekad[..pos].to_string();
        }
        if let Some(rule) = ctx.rules_by_id.get(&ekad) {
            desc = Some(rule_string(rule, true, truncate, header_md));
        }
    } else if fest_id.contains("saGkrAntiH") {
        let planet = fest_id.split('~').next().unwrap_or("");
        if let Some(rule) = ctx.rules_by_id.get(planet) {
            desc = Some(rule_string(rule, true, truncate, header_md));
        }
    } else if fest_id.contains("saMvatsaraH") {
        let new_yr = fest_id.split('~').next().unwrap_or("");
        if let Some(rule) = ctx.rules_by_id.get(new_yr) {
            desc = Some(rule_string(rule, true, truncate, header_md));
        }
    } else if let Some(rule) = ctx.rules_by_id.get(&fest_id) {
        desc = Some(rule_string(rule, true, truncate, header_md));
    }

    if desc.is_none() {
        // Approximate match: fest_id substring of a rule key.
        let mut fid = fest_id.as_str();
        let is_ama = fid.contains("amAvAsyA");
        if is_ama && fid.starts_with("sarva-") {
            fid = &fid["sarva-".len()..];
        }
        let matched: Vec<&String> = ctx
            .rules_by_id
            .keys()
            .filter(|key| {
                if !key.contains(fid) {
                    return false;
                }
                if is_ama && !fid.contains("bOdhAyana") && key.contains("bOdhAyana") {
                    return false;
                }
                true
            })
            .collect();
        if matched.len() == 1 {
            if let Some(rule) = ctx.rules_by_id.get(matched[0].as_str()) {
                desc = Some(rule_string(rule, true, true, header_md));
            }
        }
    }
    desc.unwrap_or_default()
}

/// FestivalInstance._show_interval.
pub fn show_interval(fest_id: &str, jd_start: Option<f64>, jd_end: Option<f64>) -> bool {
    if jd_start.is_none() && jd_end.is_none() {
        return false;
    }
    if let (Some(s), Some(e)) = (jd_start, jd_end) {
        if e - s > 0.9 {
            const LONG: [&str; 3] = ["SaDazIti", "puSkara-yOga", "gajacchAyA-yOgaH"];
            if !LONG.iter().any(|f| fest_id.contains(f)) {
                return false;
            }
        }
    }
    true
}

/// FestivalInstance.md_code (languages=["sa"], scripts=[DEVA]).
#[allow(clippy::too_many_arguments)]
pub fn md_code(
    fest_id: &str,
    jd_start: Option<f64>,
    jd_end: Option<f64>,
    extra: Option<&EclipticExtra>,
    ordinal: Option<i64>,
    day: &crate::daily::DailyPanchaanga,
    ctx: &DescCtx,
    header_md: &str,
) -> String {
    let title = crate::table::festival_full_title(fest_id, extra, ordinal, ctx.rules_by_id);
    let heading = format!("{} {}", header_md, title);
    let mut md = if (jd_start.is_none() && jd_end.is_none())
        || !show_interval(fest_id, jd_start, jd_end)
    {
        heading
    } else {
        let start_s = jd_start.map(|j| ctx.tz.hhmm(j)).unwrap_or_default();
        let end_s = jd_end.map(|j| ctx.tz.hhmm(j)).unwrap_or_default();
        format!("{}\n- {}→{}", heading, start_s, end_s)
    };
    let description = get_description(
        fest_id,
        jd_start,
        jd_end,
        extra,
        day,
        ctx,
        false,
        &format!("#{}", header_md),
    );
    if !description.is_empty() {
        md = format!("{}\n\n{}", md, description);
    }
    md
}

use summary::{get_description_dict, get_description_string, transliterate_backticked_terms};

pub mod builders;
pub mod summary;

pub use builders::precomputed_description;
pub use summary::*;
