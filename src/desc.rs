//! Festival description engine: port of
//! temporal/festival/__init__.py get_description/md_code and
//! festival/rules/summary.py describe_fest/get_timing_summary, plus
//! the dynamic description builders (eclipse/yuddha/pushkara/
//! ekadashi/adhyayana) formerly in the Python shell.
//!
//! Production script is Devanagari throughout (ICS + details TOML);
//! ISO is used only inside timing-summary blurbs and backtick terms.

use std::collections::{BTreeMap, HashMap};

use crate::festival::{clean_id, CivilDate, EclipticExtra, GrahaDetailExtra, Rule, Timing, VaaraVal};
use crate::names_dev;
use crate::translit;

#[derive(Debug, Clone, Default, PartialEq)]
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
fn tr_hk_to_iso(text: &str, titled: bool) -> String {
    let protected = text.replace('~', "##~##");
    let mut t = translit::hk_to_iso(&protected)
        .replace('C', "Ch")
        .replace('c', "ch");
    if titled {
        t = python_title(&t);
    }
    // ISO cleanup in tr(): ṉ -> n (accent chars stripped of casing;
    // no-ops for our inputs beyond ṉ).
    t.replace('ṉ', "n")
}

/// rules.transliterate_quoted_text(text, ISO): backtick spans via
/// tr(..., titled=True).
pub fn transliterate_quoted_text_iso(text: &str) -> String {
    let pieces: Vec<&str> = text.split('`').collect();
    if pieces.len() <= 1 {
        return text.to_string();
    }
    if pieces.len() % 2 == 1 {
        pieces
            .iter()
            .enumerate()
            .map(|(i, p)| if i % 2 == 1 { tr_hk_to_iso(p, true) } else { p.to_string() })
            .collect::<Vec<_>>()
            .join("")
    } else {
        text.to_string()
    }
}

/// summary.transliterate_backticked_terms: HK->ISO, titled=False.
pub fn transliterate_backticked_terms(text: &str) -> String {
    let pieces: Vec<&str> = text.split('`').collect();
    if pieces.len() <= 1 {
        return text.to_string();
    }
    if pieces.len() % 2 == 1 {
        pieces
            .iter()
            .enumerate()
            .map(|(i, p)| if i % 2 == 1 { tr_hk_to_iso(p, false) } else { p.to_string() })
            .collect::<Vec<_>>()
            .join("")
    } else {
        text.to_string()
    }
}

fn get_month_name_en_iso(tm: &Timing) -> String {
    // names.get_month_name_en: month_number == 0 -> "every"
    let month_number = match &tm.month_number {
        Some(crate::festival::IntOrList::Single(0)) => return "every".to_string(),
        Some(crate::festival::IntOrList::Single(n)) => *n,
        Some(crate::festival::IntOrList::List(v)) => v.first().copied().unwrap_or(0),
        None => 0,
    };
    match tm.month_type.as_deref() {
        Some("lunar_month") => {
            let m = month_number as f64;
            if m == m.trunc() {
                names_dev::CHANDRA_MASA_NAMES_ISO[(m as i32).rem_euclid(13) as usize].to_string()
            } else {
                format!("adhika-{}", names_dev::CHANDRA_MASA_NAMES_ISO[((m as i32) + 1).rem_euclid(13) as usize])
            }
        }
        Some("sidereal_solar_month") | Some("solar_month") => {
            names_dev::RASHI_NAMES_ISO[(month_number as i32).rem_euclid(13) as usize].to_string()
        }
        Some("tropical") | Some("tropical_month") => {
            names_dev::RTU_MASA_NAMES_SHORT_ISO[(month_number as i32).rem_euclid(13) as usize]
                .to_string()
        }
        Some("gregorian") => {
            const MONTH_MAP: [&str; 13] = [
                "", "January", "February", "March", "April", "May", "June", "July", "August",
                "September", "October", "November", "December",
            ];
            MONTH_MAP[(month_number as i32).rem_euclid(13) as usize].to_string()
        }
        _ => String::new(),
    }
}

fn anga_name_iso(anga_type: &str, anga_number: i64) -> String {
    let idx = anga_number as usize;
    let table: &[&str] = match anga_type {
        "tithi" => names_dev::TITHI_NAMES_ISO,
        "nakshatra" => names_dev::NAKSHATRA_NAMES_ISO,
        "yoga" => names_dev::YOGA_NAMES_ISO,
        _ => &[],
    };
    table.get(idx).copied().unwrap_or("").to_string()
}

fn kaala_iso(tm: &Timing) -> String {
    let raw = tm.kaala();
    // translate_or_transliterate(text, ISO, source=DEVANAGARI) goes
    // through custom_transliteration.tr (titled=True): protect '~'
    // as '##~##', transliterate, C/c -> Ch/ch, title-case, cleanup.
    // For DEVA->ISO sanscript's togglers are no-ops, so the '##~##'
    // protection markers survive into the output (golden-verified);
    // for HK->ISO they drop the markers (translit wrapper handles).
    let protected = raw.replace('~', "##~##");
    let t = if raw.chars().any(|c| ('\u{900}'..='\u{97f}').contains(&c)) {
        crate::translit::deva_to_iso(&protected)
    } else {
        crate::translit::hk_to_iso(&protected)
    };
    let t = t.replace('C', "Ch").replace('c', "ch");
    python_title(&t).replace('ṉ', "n")
}

/// AngaType.VARA.names_dict[ISO] is 1-based (index 0 = None);
/// names_dev::VARA_NAMES_ISO is 0-based without the None slot.
fn vara_name_iso(index_1based: i32) -> String {
    if index_1based == 0 {
        return "None".to_string();
    }
    let idx = (index_1based - 1).clamp(0, 6) as usize;
    names_dev::VARA_NAMES_ISO[idx].to_string()
}

/// Port of rules/summary.get_timing_summary.
pub fn get_timing_summary(rule: &Rule) -> String {
    let Some(tm) = &rule.timing else {
        return String::new();
    };
    let month_type = tm.month_type.as_deref().unwrap_or("");
    if (month_type == "julian" || month_type == "gregorian") && tm.year_start.is_some() {
        let mut blurb = format!(
            "Event occured on {:04}-{:02}-{:02} ({}). ",
            tm.year_start.unwrap(),
            tm.month_number.as_ref().and_then(|m| m.single()).unwrap_or(0),
            tm.anga_number.unwrap_or(0),
            month_type
        );
        if let Some(jh) = &tm.julian_handling {
            blurb.push_str(&format!("Julian date was {} in this reckoning. ", jh));
        }
        return blurb;
    }
    let mut month = String::new();
    let mut angam = String::new();
    if tm.month_type.is_some() {
        let mt_display = month_type.replace("_month", "").replace('_', " ");
        month = format!(" of {} ({}) month", get_month_name_en_iso(tm), mt_display);
        if tm.month_number.as_ref().and_then(|m| m.single()) == Some(0) {
            if matches!(tm.anga_type.as_deref(), Some("yoga") | Some("nakshatra")) {
                month = String::new();
                angam = "every occurrence of ".to_string();
            }
        }
    }
    if let Some(at) = tm.anga_type.as_deref() {
        if matches!(at, "tithi" | "yoga" | "nakshatra") {
            angam = format!("Observed on {angam}{} {}", anga_name_iso(at, tm.anga_number.unwrap_or(0)), at);
        } else if at == "day" {
            angam = format!("Observed on {angam}day {}", tm.anga_number.unwrap_or(0));
        }
        if let Some(v) = &tm.vaara {
            if let Ok(vi) = crate::festival::resolve_vaara_index(v) {
                angam.push_str(&format!(" falling on {}", vara_name_iso(vi)));
            }
        }
    } else if let Some(v) = &tm.vaara {
        if let Ok(vi) = crate::festival::resolve_vaara_index(v) {
            angam = format!("Observed on {}", vara_name_iso(vi));
        }
    }
    let mut blurb = format!("{angam}{month}");
    if !blurb.is_empty() {
        let kaala_str = if month_type != "gregorian" && month_type != "julian" {
            format!(" ({}/{})", kaala_iso(tm), tm.priority())
        } else {
            String::new()
        };
        blurb.push_str(&format!("{kaala_str}. "));
        if let Some(nir) = &tm.nirnaya {
            blurb = format!(
                "Primary day: {}The day is decided by the `{}` nirNaya, which may move it (see below). ",
                blurb.replace("Observed on ", ""),
                nir
            );
        }
    }
    if let Some(ys) = tm.year_start {
        let era = tm.year_start_era.as_deref().unwrap_or("");
        let mut era_cap = era.chars().take(1).collect::<String>().to_uppercase();
        era_cap.push_str(&era[era.len().min(1)..]);
        blurb.push_str(&format!("The event occurred in {} ({} era).  \n", ys, era_cap));
    }
    blurb
}

pub fn get_references_md(rule: &Rule) -> String {
    let mut out = String::new();
    if rule.references_primary.is_some() || rule.references_secondary.is_some() {
        out.push_str("- References\n");
        if let Some(refs) = &rule.references_primary {
            for r in refs {
                out.push_str(&format!("  - {}\n", transliterate_quoted_text_iso(r)));
            }
        } else if let Some(refs) = &rule.references_secondary {
            for r in refs {
                out.push_str(&format!("  - {}\n", transliterate_quoted_text_iso(r)));
            }
        }
    }
    out
}

fn get_english_description(rule: &Rule) -> String {
    match rule.description.get("en") {
        Some(text) => transliterate_backticked_terms(text),
        None => String::new(),
    }
}

/// get_description_str_with_shlokas(include_shlokas, rule, script=DEVA).
pub fn get_description_str_with_shlokas(include_shlokas: bool, rule: &Rule) -> String {
    let mut descriptions: Vec<(String, String)> = Vec::new();
    for (lang, text) in &rule.description {
        if lang == "en" {
            descriptions.push((lang.clone(), get_english_description(rule)));
        } else {
            descriptions.push((lang.clone(), text.clone()));
        }
    }
    let prio = |lang: &str| match lang {
        "en" => 0,
        "sa" => 1,
        "ta" => 2,
        "kn" => 3,
        _ => 99,
    };
    descriptions.sort_by_key(|(l, _)| prio(l));
    let mut s = descriptions
        .iter()
        .map(|(_, t)| t.trim().to_string())
        .collect::<Vec<_>>()
        .join("\n\n");
    if include_shlokas {
        if let Some(sh) = &rule.shlokas {
            s.push_str("\n\n");
            s.push_str(&sh.trim().replace('\n', "  \n"));
            s.push_str("\n\n");
        }
    }
    s
}

const ADYATITHI_SITE_URL: &str = "https://jyotisham.github.io/adyatithi";

fn url_quote(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        let c = b as char;
        let safe = c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~' | '+' | '/');
        if safe {
            out.push(c);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out.replace("%7E", "~")
}

/// HinduCalendarEvent.get_url: for adyatithi repos the site URL is
/// ADYATITHI_SITE_URL + "/" + (repo subpath + repo-relative path),
/// which equals the rules-data-root-relative path (our path_rel).
pub fn get_url(rule: &Rule) -> String {
    let site_base = ADYATITHI_SITE_URL.to_string();
    let rel_path = &rule.path_rel;
    let stripped = rel_path
        .strip_suffix(".md")
        .or_else(|| rel_path.strip_suffix(".toml"))
        .unwrap_or(rel_path)
        .trim_start_matches('/');
    let hugo_rel: String = stripped
        .chars()
        .filter(|c| !matches!(c, '(' | ')' | '[' | ']' | '★' | '–' | '—'))
        .collect();
    let encoded = url_quote(&hugo_rel);
    format!("{}/{}/", site_base.trim_end_matches('/'), encoded)
}

/// Port of summary.describe_fest (is_brief=False path used by
/// get_description_string; include_url has no effect there either).
#[allow(clippy::too_many_arguments)]
pub fn describe_fest(
    rule: &Rule,
    include_images: bool,
    include_shlokas: bool,
    truncate: bool,
    header_md: &str,
) -> String {
    let blurb = get_timing_summary(rule);
    let description_string_raw = get_description_str_with_shlokas(include_shlokas, rule);
    let description_string = shift_heading_levels_pub(&description_string_raw, header_md);
    let mut final_string = format!("{blurb}\n\n{description_string}");
    if include_images {
        if let Some(image) = &rule.image {
            final_string.push_str(&format!(
                "![]({image})\n\n"
            ));
            // Python: '![](https://github.com/jyotisham/adyatithi/blob/content/images/%s)\n\n' % rule.image
            let img = format!(
                "![](https://github.com/jyotisham/adyatithi/blob/content/images/{image})\n\n"
            );
            final_string = final_string.replace(&format!("![]({image})\n\n"), &img);
        }
    }
    let url = get_url(rule);
    if truncate && final_string.chars().count() > 450 {
        final_string = format!(
            "\n\n{header_md} Details\n- [Adyatithi page]({url})\n- Tags: {}\n\n",
            rule.tags.join(" ")
        );
    }
    let ref_list = get_references_md(rule);
    final_string.push_str(&format!(
        "\n\n{header_md} Details\n{ref_list}- [Adyatithi page]({url})\n- Tags: {}\n\n",
        rule.tags.join(" ")
    ));
    final_string
}

fn shift_heading_levels_pub(content: &str, header_md: &str) -> String {
    let shifted = crate::festival::shift_heading_levels(content, header_md.matches('#').count() as i32 - 2);
    shifted.trim_start().to_string()
}

/// HinduCalendarEvent.get_description_string(script=DEVA, ...):
/// include_images=False in all writer paths.
pub fn get_description_string(
    rule: &Rule,
    include_shlokas: bool,
    truncate: bool,
    header_md: &str,
) -> String {
    describe_fest(rule, false, include_shlokas, truncate, header_md)
}

/// HinduCalendarEvent.get_description_dict(script=DEVA).
pub fn get_description_dict(rule: &Rule) -> DescDict {
    DescDict {
        blurb: get_timing_summary(rule),
        detailed: get_description_str_with_shlokas(false, rule),
        image: rule.image.clone().unwrap_or_default(),
        references: get_references_md(rule),
        url: get_url(rule),
        shlokas: rule
            .shlokas
            .as_ref()
            .map(|s| s.replace('\n', "  \n"))
            .unwrap_or_default(),
    }
}

/// template_description.render_template: substitute {field} in the
/// rule's en description ({{ }} escapes honored; unknown fields are
/// left literal — Python raises KeyError, nobody should rely on it).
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

pub struct DescCtx<'a> {
    pub rules_by_id: &'a HashMap<String, &'a Rule>,
    pub tz: &'a crate::day_details::TzCtx,
}

fn py_capitalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut first = true;
    for c in s.chars() {
        if first {
            out.extend(c.to_uppercase());
            first = false;
        } else {
            out.extend(c.to_lowercase());
        }
    }
    out
}

fn hk_of_dev(dev: &str) -> String {
    crate::translit::deva_to_hkd(dev)
}

fn nakshatra_hk(index_1based: i32) -> String {
    let idx = (index_1based.rem_euclid(27) + 1) as usize;
    hk_of_dev(names_dev::NAKSHATRA_NAMES_DEV[idx])
}

fn rashi_hk(index_1based: i32) -> String {
    let idx = ((index_1based - 1).rem_euclid(12) + 1) as usize;
    hk_of_dev(names_dev::RASHI_NAMES_DEV[idx])
}

/// Body -> lowercase key used in names_dev::GRAHA_NAMES_DEV.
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

fn graha_hk_of_body_str(body: &str) -> &'static str {
    match body {
        "sun" => "sUryaH",
        "moon" => "candraH",
        "venus" => "zukraH",
        "mercury" => "budhaH",
        "mars" => "aGgArakaH",
        "saturn" => "zaniH",
        "jupiter" => "guruH",
        "rahu" => "rAhuH",
        "ketu" => "kEtuH",
        _ => "",
    }
}

fn dict_of(rule: &Rule) -> DescDict {
    get_description_dict(rule)
}

fn rule_dict(ctx: &DescCtx, rule_id: &str) -> Option<DescDict> {
    ctx.rules_by_id.get(rule_id).map(|r| dict_of(r))
}

/// Join URLs with first-occurrence dedup (Python dict.fromkeys order).
fn join_urls(urls: &[&str]) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for u in urls {
        if !u.is_empty() && !seen.contains(u) {
            seen.push(u);
        }
    }
    seen.join(" ")
}

// --- eclipses ---------------------------------------------------------------

const NODE_NAMES_EN: [(&str, &str); 2] = [
    ("rAhumukhagrast", "Rahu node (mukha/ascending)"),
    ("rAhupucchagrast", "Rahu node (puccha/descending)"),
];

const SHANTI_NAKSHATRA_OFFSETS: [i32; 5] = [-1, 0, 1, 9, 18];
const RASHI_PHALA: [(&str, [i32; 4]); 3] = [
    ("more_ashubha", [1, 2, 6, 10]),
    ("ashubha", [5, 7, 9, 12]),
    ("shubha", [3, 4, 8, 11]),
];

const REFERENCE_NOTE: &str = "- References\n  - Food-restriction timing and graha-shanti nakshatra/rashi lists follow this pancAnga's \"General notes for all grahanas\" instructions.\n";

fn shanti_fields(nakshatra_index: i32, rashi_index: i32) -> Vec<(&'static str, String)> {
    let nak_names: Vec<String> = SHANTI_NAKSHATRA_OFFSETS
        .iter()
        .map(|o| nakshatra_hk(nakshatra_index + o))
        .collect();
    let mut fields = vec![
        ("shanti_nakshatra", nak_names[0..3].join("/")),
        ("anujanma_nakshatra", nak_names[3].clone()),
        ("trijanma_nakshatra", nak_names[4].clone()),
    ];
    for (cat, positions) in RASHI_PHALA {
        let names: Vec<String> = positions
            .iter()
            .map(|pos| rashi_hk(rashi_index + pos - 1))
            .collect();
        fields.push((
            match cat {
                "more_ashubha" => "rashi_more_ashubha",
                "ashubha" => "rashi_ashubha",
                _ => "rashi_shubha",
            },
            names.join(", "),
        ));
    }
    fields
}

fn suffix_clause(suff: &str, rise: &str, set_: &str) -> String {
    match suff {
        "Odaya" => format!("The eclipse is already in progress at {rise} (grastodaya). "),
        "Astamana" => format!("The eclipse is still in progress at {set_} (grastAstamana). "),
        _ => String::new(),
    }
}

fn eclipse_description(
    is_solar: bool,
    grasta: &str,
    suff: &str,
    is_cudamani: bool,
    magnitude: f64,
    retflag: i32,
    jd_contact_start: f64,
    jd_contact_end: f64,
    nakshatra_index: i32,
    rashi_index: i32,
    niyama_start_jd: Option<f64>,
    ctx: &DescCtx,
) -> DescDict {
    let node_en = NODE_NAMES_EN
        .iter()
        .find(|(k, _)| *k == grasta)
        .map(|(_, v)| *v)
        .unwrap_or("");
    let (ecl_type, parimana, blurb, mut fields): (String, f64, String, Vec<(&'static str, String)>) =
        if is_solar {
            let t = if retflag & crate::ephemeris::ECL_ANNULAR_TOTAL != 0 {
                "annular-total (hybrid)"
            } else if retflag & crate::ephemeris::ECL_TOTAL != 0 {
                "total"
            } else if retflag & crate::ephemeris::ECL_ANNULAR != 0 {
                "annular"
            } else if retflag & crate::ephemeris::ECL_PARTIAL != 0 {
                "partial"
            } else {
                "eclipse"
            };
            let parimana = magnitude * 12.0;
            let blurb = format!(
                "{} solar eclipse (parimāṇa ≈{:.1} of 12 aṅgulas), Sun at the {}. ",
                py_capitalize(t),
                parimana,
                node_en
            );
            let niyama_start = niyama_start_jd.unwrap_or(jd_contact_start - 12.0 / 24.0);
            let niyama_text = format!(
                "{}►{}",
                ctx.tz.hhmm(niyama_start),
                ctx.tz.hhmm(jd_contact_end)
            );
            let fields = vec![
                ("suffix_clause", suffix_clause(suff, "sunrise", "sunset")),
                ("magnitude_pct", format!("{:.0}", magnitude * 100.0)),
                ("parimana_angula", format!("{:.1}", parimana)),
                ("niyama_text", niyama_text),
                ("niyama_yaamas", "4".to_string()),
                (
                    "cudamani_clause",
                    if is_cudamani {
                        "Falling on a Sunday, this is an especially auspicious `cUDAmaNi` (crest-jewel) eclipse. ".to_string()
                    } else {
                        String::new()
                    },
                ),
            ];
            (t.to_string(), parimana, blurb, fields)
        } else {
            let t = if retflag & crate::ephemeris::ECL_TOTAL != 0 {
                "total"
            } else if retflag & crate::ephemeris::ECL_PARTIAL != 0 {
                "partial"
            } else if retflag & crate::ephemeris::ECL_PENUMBRAL != 0 {
                "penumbral"
            } else {
                "eclipse"
            };
            let parimana = magnitude.min(1.0) * 12.0;
            let blurb = format!(
                "{} lunar eclipse (parimāṇa ≈{:.1} of 12 aṅgulas), Moon at the {}. ",
                py_capitalize(t),
                parimana,
                node_en
            );
            let niyama_start = niyama_start_jd.unwrap_or(jd_contact_start - 9.0 / 24.0);
            let niyama_text = format!(
                "{}►{}",
                ctx.tz.hhmm(niyama_start),
                ctx.tz.hhmm(jd_contact_end)
            );
            let fields = vec![
                ("suffix_clause", suffix_clause(suff, "moonrise", "moonset")),
                ("magnitude", format!("{:.2}", magnitude)),
                ("parimana_angula", format!("{:.1}", parimana)),
                ("niyama_text", niyama_text),
                ("niyama_yaamas", "3".to_string()),
                (
                    "cudamani_clause",
                    if is_cudamani {
                        "Falling on a Monday, this is an especially auspicious `cUDAmaNi` (crest-jewel) eclipse. ".to_string()
                    } else {
                        String::new()
                    },
                ),
            ];
            (t.to_string(), parimana, blurb, fields)
        };
    let _ = ecl_type;
    fields.extend(shanti_fields(nakshatra_index, rashi_index));
    let general_note = rule_dict(ctx, "grahaNa-sAmAnya-niyamAH")
        .map(|d| d.detailed.trim().to_string())
        .unwrap_or_default();
    fields.push(("general_note", general_note));
    let template_id = if is_solar {
        "sUrya-grahaNa-varNanam"
    } else {
        "candra-grahaNa-varNanam"
    };
    let detailed = render_template(ctx.rules_by_id.get(template_id).copied(), &fields)
        .trim()
        .to_string();
    DescDict {
        blurb,
        detailed,
        image: String::new(),
        references: REFERENCE_NOTE.to_string(),
        url: String::new(),
        shlokas: String::new(),
    }
}

// --- graha-yuddha -----------------------------------------------------------

const YUDDHA_PAIR_NOTE_JUPITER_SATURN: &str = "`bRhaspati` and `zanaizcara` (along with `budha`) are counted among the `paura` grahas (representing city-dwellers) in Brihat Samhita ch. 17; a yuddha between two `paura` grahas is said to indicate conflict between city-dwellers and their ruler. Classical commentary on this specific pair further associates `zanaizcara` prevailing with difficulties for brAhmaNas, and `bRhaspati` prevailing with difficulties for regions/groups with a large number of women -- though, as with any graha-yuddha, this is only ashubha-phala for a particular section of society, not a universal ill effect.";

fn graha_position_text(graha_hk: &str, d: &GrahaDetailExtra) -> String {
    let lat_dir = if d.latitude < 0.0 { "S" } else { "N" };
    let motion = if d.speed < 0.0 {
        "vakra (retrograde)"
    } else {
        "Rju (direct)"
    };
    format!(
        "`{}` at `{}`-{} `{}` (latitude {} {}, {}, magnitude {:+.2}, elongation {} {})",
        graha_hk,
        nakshatra_hk(d.nakshatra_index),
        d.pada,
        rashi_hk(d.rashi_index),
        format_dms(d.latitude),
        lat_dir,
        motion,
        d.magnitude,
        format_dms(d.elongation),
        d.elong_dir
    )
}

fn yuddha_description(
    graha1: &str,
    graha2: &str,
    winner: &str,
    loser: &str,
    separation: f64,
    disc_separation: f64,
    d1: &GrahaDetailExtra,
    d2: &GrahaDetailExtra,
    ctx: &DescCtx,
) -> DescDict {
    let pair_note = {
        let mut pair = [graha1, graha2];
        pair.sort();
        if pair == ["jupiter", "saturn"] {
            YUDDHA_PAIR_NOTE_JUPITER_SATURN
        } else {
            ""
        }
    };
    let general = rule_dict(ctx, "graha-yuddha-sAmAnya-niyamAH");
    let (general_note, shlokas) = match &general {
        Some(g) => (g.detailed.trim().to_string(), g.shlokas.clone()),
        None => (String::new(), String::new()),
    };
    // Python: lat_dir from sign; signed compare flips south latitudes
    // (compares absolute latitudes) -- replicated literally.
    let signed = |d: &GrahaDetailExtra| -> f64 {
        if d.latitude < 0.0 {
            -d.latitude
        } else {
            d.latitude
        }
    };
    let (lat1, lat2) = (signed(d1), signed(d2));
    let north_hk: Option<&str> = if lat1 > lat2 {
        Some(graha_hk_of_body_str(graha1))
    } else if lat2 > lat1 {
        Some(graha_hk_of_body_str(graha2))
    } else {
        None
    };
    let is_true_yuddha = disc_separation < 0.0;
    let (label, article, gloss) = if is_true_yuddha {
        ("yuddha", "a", "the discs actually overlap")
    } else {
        (
            "amshu-vimarda",
            "an",
            "a collision of rays -- the discs themselves do not touch",
        )
    };
    let disc_sep_text = if is_true_yuddha {
        format!("overlapping by {}", format_dms(disc_separation))
    } else {
        format!("{} apart, disc-to-disc", format_dms(disc_separation))
    };
    let blurb = format!(
        "Graha-yuddha ({}) between `{}` and `{}` in `{}` `{}`, center-to-center separation {}.",
        label,
        graha_hk_of_body_str(graha1),
        graha_hk_of_body_str(graha2),
        nakshatra_hk(d1.nakshatra_index),
        rashi_hk(d1.rashi_index),
        format_dms(separation)
    );
    let mut detailed: Vec<String> = vec![
        format!(
            "This is {} {} ({}): center-to-center separation {}, {}.",
            article,
            label,
            gloss,
            format_dms(separation),
            disc_sep_text
        ),
        format!(
            "{}. {}.",
            graha_position_text(graha_hk_of_body_str(graha1), d1),
            graha_position_text(graha_hk_of_body_str(graha2), d2)
        ),
    ];
    let north_text = match north_hk {
        Some(h) => format!(
            "`{}` is towards the north (traditionally said to prevail)",
            h
        ),
        None => "the two are at essentially the same latitude, with neither clearly to the north of the other".to_string(),
    };
    detailed.push(format!(
        "Classical texts weigh both the northern position and the greater apparent brightness/nearness in deciding the victor (jayI) of a yuddha; here {}, while by brightness/nearness (the larger apparent diameter) `{}` is taken as jayI over `{}`.",
        north_text,
        graha_hk_of_body_str(winner),
        graha_hk_of_body_str(loser)
    ));
    if !pair_note.is_empty() {
        detailed.push(pair_note.to_string());
    }
    if !general_note.is_empty() {
        detailed.push(general_note);
    }
    DescDict {
        blurb,
        detailed: detailed.join(" "),
        image: String::new(),
        references: String::new(),
        url: String::new(),
        shlokas,
    }
}

// --- pushkara ---------------------------------------------------------------

fn pushkara_description(
    rashi_index: i32,
    role: &str,
    stage: &str,
    ctx: &DescCtx,
) -> DescDict {
    let river_dev = names_dev::PUSHKARA_NAMES_DEV[(rashi_index.rem_euclid(12) + 1) as usize];
    let river_hk = hk_of_dev(river_dev);
    let rashi_hk = rashi_hk(rashi_index);
    let general = rule_dict(ctx, "puSkara-sAmAnya-niyamAH");
    let (general_note, shlokas, references, general_url) = match &general {
        Some(g) => (
            g.detailed.clone(),
            g.shlokas.clone(),
            g.references.clone(),
            g.url.clone(),
        ),
        None => (String::new(), String::new(), String::new(), String::new()),
    };
    let legend_rule_id = format!("{}-puSkara-viSeSaH", river_hk.replace('/', "__"));
    let legend_dict = rule_dict(ctx, &legend_rule_id);
    let legend = legend_dict
        .as_ref()
        .map(|d| d.detailed.trim().to_string())
        .unwrap_or_default();
    let legend_url = legend_dict.as_ref().map(|d| d.url.as_str()).unwrap_or("");
    let url = join_urls(&[legend_url, &general_url]);
    let (stage_note_unused, closing) = if role == "Adya" {
        let _ = stage;
        (
            if stage == "ArambhaH" { "begins" } else { "ends its first 12 days" },
            format!(
                "Following Guru's transition into `{}`, `puSkararAja` takes up residence in the `{}` river.",
                rashi_hk, river_hk
            ),
        )
    } else {
        (
            if stage == "ArambhaH" {
                "begins its closing 12 days"
            } else {
                "ends"
            },
            format!(
                "As Guru is about to leave `{}`, `puSkararAja`'s residence in the `{}` river draws to a close.",
                rashi_hk, river_hk
            ),
        )
    };
    let _ = stage_note_unused;
    let mut parts: Vec<String> = vec![if general_note.is_empty() {
        closing
    } else {
        format!("{}\n{}", general_note, closing)
    }];
    if !legend.is_empty() {
        parts.push(legend);
    }
    DescDict {
        blurb: String::new(),
        detailed: parts.join("\n\n"),
        image: String::new(),
        references,
        url,
        shlokas,
    }
}

// --- maudhya family ---------------------------------------------------------

fn maudhya_family_fields(
    graha_body: &str,
    jd: f64,
    d: &GrahaDetailExtra,
    ctx: &DescCtx,
) -> Vec<(&'static str, String)> {
    let lat_dir = if d.latitude < 0.0 { "S" } else { "N" };
    let (motion_sa, motion_en) = if d.speed < 0.0 {
        ("vakra", "retrograde")
    } else {
        ("Rju", "direct")
    };
    vec![
        ("graha", graha_hk_of_body_str(graha_body).to_string()),
        ("date", ctx.tz.local_datetime_str(jd)),
        ("nakshatra", nakshatra_hk(d.nakshatra_index)),
        ("pada", d.pada.to_string()),
        ("rashi", rashi_hk(d.rashi_index)),
        ("latitude", format_dms(d.latitude)),
        ("lat_dir", lat_dir.to_string()),
        ("motion_sa", motion_sa.to_string()),
        ("motion_en", motion_en.to_string()),
        ("magnitude", format!("{:+.2}", d.magnitude)),
        ("elongation", format_dms(d.elongation)),
        ("elong_dir", d.elong_dir.clone()),
    ]
}

fn maudhya_description(extra: &EclipticExtra, jd: f64, ctx: &DescCtx) -> Option<DescDict> {
    let EclipticExtra::Maudhya {
        kind,
        graha,
        direction_sa,
        days,
        detail,
    } = extra
    else {
        return None;
    };
    let rule_id = match kind.as_str() {
        "astamaya" => "graha-mauDhya-astamayaH",
        "udaya" => "graha-mauDhya-udayaH",
        "vardhakya-prArambha" => "graha-vArdhakya-prArambhaH",
        "vardhakya-samApanam" => "graha-vArdhakya-samApanam",
        "balya-prArambha" => "graha-bAlya-prArambhaH",
        "balya-samApanam" => "graha-bAlya-samApanam",
        _ => return None,
    };
    let rule = ctx.rules_by_id.get(rule_id).copied()?;
    let mut fields = maudhya_family_fields(graha, jd, detail, ctx);
    if let Some(dir) = direction_sa {
        fields.push(("direction_sa", dir.clone()));
        fields.push((
            "direction_en",
            match dir.as_str() {
                "prAk" => "east".to_string(),
                "pratyak" => "west".to_string(),
                other => other.to_string(),
            },
        ));
    }
    // Python also passes motion (HK word) as a field alias in some
    // templates via the shared fields dict ('motion' key): provide it.
    let motion_sa = if detail.speed < 0.0 { "vakra" } else { "Rju" };
    fields.push(("motion", motion_sa.to_string()));
    if let Some(days) = days {
        fields.push(("days", days.to_string()));
    }
    let detailed = render_template(Some(rule), &fields);
    if detailed.is_empty() {
        return None;
    }
    Some(DescDict {
        blurb: String::new(),
        detailed,
        image: String::new(),
        references: String::new(),
        url: String::new(),
        shlokas: String::new(),
    })
}

// --- ekadashi ---------------------------------------------------------------

fn ekadashi_base_from(month_index: f64, krishna: bool) -> String {
    let table: &[&str] = if krishna {
        names_dev::KRISHNA_EKADASHI_NAMES_DEV
    } else {
        names_dev::SHUKLA_EKADASHI_NAMES_DEV
    };
    let idx = if month_index == month_index.trunc() {
        month_index as i32
    } else {
        13
    };
    format!("{}-EkAdazI", hk_of_dev(table[idx.rem_euclid(14) as usize]))
}

fn chandra_masa_hk_no_visarga(month: f64) -> String {
    let full = if month == month.trunc() {
        hk_of_dev(names_dev::CHANDRA_MASA_NAMES_DEV[(month as i32).rem_euclid(13) as usize])
    } else {
        format!(
            "adhika-{}",
            hk_of_dev(names_dev::CHANDRA_MASA_NAMES_DEV[((month as i32) + 1).rem_euclid(13) as usize])
        )
    };
    full.strip_suffix('H').map(str::to_string).unwrap_or(full)
}

/// Matches ^(sarva|smArta|vaiSNava)-(.+)-EkAdazI(_\((gRhastha|sannyasta)\))?$
/// returning (variant, base_without_suffix, suffix_label).
fn parse_ekadashi_name(fest_id: &str) -> Option<(String, String, Option<String>)> {
    let (variant, rest) = fest_id.split_once('-')?;
    if !matches!(variant, "sarva" | "smArta" | "vaiSNava") {
        return None;
    }
    let (base_full, suffix) = if let Some(stripped) = rest.strip_suffix("_(gRhastha)") {
        (stripped, Some("gRhastha".to_string()))
    } else if let Some(stripped) = rest.strip_suffix("_(sannyasta)") {
        (stripped, Some("sannyasta".to_string()))
    } else if let Some(stripped) = rest.strip_suffix(" (gRhastha)") {
        (stripped, Some("gRhastha".to_string()))
    } else if let Some(stripped) = rest.strip_suffix(" (sannyasta)") {
        (stripped, Some("sannyasta".to_string()))
    } else {
        (rest, None)
    };
    let base = base_full.strip_suffix("-EkAdazI")?;
    Some((variant.to_string(), base.to_string(), suffix))
}

fn ekadashi_description(
    fest_id: &str,
    day: &crate::daily::DailyPanchaanga,
    ctx: &DescCtx,
) -> Option<DescDict> {
    let (_variant, base, _suffix) = parse_ekadashi_name(fest_id)?;
    let month_index = day.lunar_month_index;
    let mut paksha: Option<&str> = None;
    for candidate in ["shukla", "krishna"] {
        let expected = ekadashi_base_from(month_index, candidate == "krishna");
        if expected == format!("{base}-EkAdazI") {
            paksha = Some(candidate);
            break;
        }
    }
    let paksha = paksha?;
    let ekad_base = format!("{base}-EkAdazI");
    let legend_dict = rule_dict(ctx, &ekad_base);
    let general_dict = rule_dict(ctx, "EkAdazI-sAmAnya-niyamAH");
    let pick = |f: &dyn Fn(&DescDict) -> &String| -> String {
        legend_dict
            .as_ref()
            .map(|d| f(d).clone())
            .filter(|s| !s.is_empty())
            .or_else(|| general_dict.as_ref().map(|d| f(d).clone()))
            .unwrap_or_default()
    };
    let shlokas = pick(&|d| &d.shlokas);
    let references = pick(&|d| &d.references);
    let url = join_urls(&[
        legend_dict.as_ref().map(|d| d.url.as_str()).unwrap_or(""),
        general_dict.as_ref().map(|d| d.url.as_str()).unwrap_or(""),
    ]);
    let legend = legend_dict
        .as_ref()
        .map(|d| d.detailed.trim().to_string())
        .unwrap_or_default();
    let general_note = general_dict
        .as_ref()
        .map(|d| d.detailed.trim().to_string())
        .unwrap_or_default();
    let month_sa = chandra_masa_hk_no_visarga(month_index);
    let paksha_en = if paksha == "shukla" { "Shukla" } else { "Krishna" };
    let opening = format!(
        "The {}-paksha Ekadashi of `{}` month is known as `{}`.",
        paksha_en, month_sa, ekad_base
    );
    let first_para = if legend.is_empty() {
        opening
    } else {
        format!("{} {}", opening, legend)
    };
    let mut parts = vec![first_para];
    if !general_note.is_empty() {
        parts.push(general_note);
    }
    Some(DescDict {
        blurb: String::new(),
        detailed: parts.join("\n\n"),
        image: String::new(),
        references,
        url,
        shlokas,
    })
}

// --- adhyayana --------------------------------------------------------------

const CLUSTER_BOILERPLATE_IDS: [(&str, &str); 8] = [
    ("ayana_vishu", "anadhyAyaH-ayana-viSu-sAmAnya-niyamAH"),
    ("nitya_tithi", "anadhyAyaH-nitya-tithi-sAmAnya-niyamAH"),
    ("utsarga", "anadhyAyaH-utsarga-sAmAnya-niyamAH"),
    ("aSTakA", "anadhyAyaH-aSTakA-sAmAnya-niyamAH"),
    ("shakradhvaja", "anadhyAyaH-zakradhvaja-sAmAnya-niyamAH"),
    ("caturmasya_prathama", "anadhyAyaH-cAturmAsya-prathamA-sAmAnya-niyamAH"),
    ("caturmasya_dvitiya", "anadhyAyaH-cAturmAsya-dvitIyA-sAmAnya-niyamAH"),
    ("caturmasya_tritiya", "anadhyAyaH-cAturmAsya-tRtIyA-sAmAnya-niyamAH"),
];

fn nitya_tithi_label(anga_number: i64) -> Option<&'static str> {
    Some(match anga_number {
        1 | 16 => "prathamA",
        8 | 23 => "aSTamI",
        14 | 29 => "caturdazI",
        15 => "pUrNimA",
        30 => "amAvAsyA",
        _ => return None,
    })
}

fn adhyayana_classify(rule: &Rule) -> Option<(&'static str, Option<&'static str>)> {
    let timing = rule.timing.as_ref()?;
    if let Some(anchor) = timing.anchor_festival_id.as_deref() {
        if anchor.starts_with("manvAdiH") {
            return Some(("ayana_vishu", Some("manvAdi")));
        }
        if anchor.ends_with("yugAdiH") {
            return Some(("ayana_vishu", Some("yugAdi")));
        }
        if anchor == "dakSiNAyana-puNyakAlaH" {
            return Some(("ayana_vishu", Some("dakSiNAyana")));
        }
        if anchor == "uttarAyaNa-puNyakAlaH" {
            return Some(("ayana_vishu", Some("uttarAyaNa")));
        }
        if anchor == "viSu-puNyakAlaH" {
            return Some(("ayana_vishu", Some("viSu")));
        }
        if anchor == "cAturmAsyavrata-samApanam" {
            return Some(("ayana_vishu", Some("viSNu-prabOdhOtsava")));
        }
        if anchor == "zAkavrata-ArambhaH" {
            return Some(("ayana_vishu", Some("viSNuzayanOtsava")));
        }
        if matches!(
            anchor,
            "taittirIya-utsargaH_paurNamAsyAm"
                | "RgvEda-upAkarma"
                | "sAmavEda-upAkarma"
                | "yajurvEda-upAkarma"
        ) {
            return Some(("utsarga", None));
        }
        if anchor.ends_with("aSTakA-zrAddham") {
            return Some(("aSTakA", None));
        }
        if matches!(anchor, "zakradhvajapAtaH" | "zakradhvajotthApanam") {
            return Some(("shakradhvaja", None));
        }
        if anchor.starts_with("cAturmAsya-dvitIyA") {
            return Some(match timing.offset {
                Some(-1) => ("caturmasya_prathama", None),
                Some(0) => ("caturmasya_dvitiya", None),
                Some(1) => ("caturmasya_tritiya", None),
                _ => return None,
            });
        }
        return None;
    }
    if timing.anga_type.as_deref() == Some("tithi") {
        if let Some(n) = timing.anga_number {
            if let Some(label) = nitya_tithi_label(n) {
                return Some(("nitya_tithi", Some(label)));
            }
        }
    }
    None
}

fn adhyayana_description(fest_id: &str, ctx: &DescCtx) -> Option<DescDict> {
    if !fest_id.contains("anadhyAyaH") {
        return None;
    }
    let rule = ctx.rules_by_id.get(fest_id).copied()?;
    let (cluster, label) = adhyayana_classify(rule)?;
    let boilerplate_id = CLUSTER_BOILERPLATE_IDS
        .iter()
        .find(|(k, _)| *k == cluster)
        .map(|(_, v)| *v)?;
    let general_dict = rule_dict(ctx, boilerplate_id);
    let own_dict = dict_of(rule);
    let shlokas = if !own_dict.shlokas.is_empty() {
        own_dict.shlokas.clone()
    } else {
        general_dict.as_ref().map(|d| d.shlokas.clone()).unwrap_or_default()
    };
    let references = if !own_dict.references.is_empty() {
        own_dict.references.clone()
    } else {
        general_dict.as_ref().map(|d| d.references.clone()).unwrap_or_default()
    };
    let url = join_urls(&[
        &own_dict.url,
        general_dict.as_ref().map(|d| d.url.as_str()).unwrap_or(""),
    ]);
    let legend = own_dict.detailed.trim().to_string();
    let general_note = general_dict
        .as_ref()
        .map(|d| d.detailed.trim().to_string())
        .unwrap_or_default();
    let detailed = if let Some(label) = label {
        let mut parts = vec![format!("Anadhyayana on account of `{}`.", label)];
        if !general_note.is_empty() {
            parts.push(general_note);
        }
        if !legend.is_empty() {
            parts.push(legend);
        }
        parts.join(" ")
    } else {
        general_note
    };
    Some(DescDict {
        blurb: own_dict.blurb.clone(),
        detailed,
        image: String::new(),
        references,
        url,
        shlokas,
    })
}

// --- precomputed-description dispatch ---------------------------------------

pub fn precomputed_description(
    fest_id: &str,
    inst_jd_start: Option<f64>,
    inst_jd_end: Option<f64>,
    extra: Option<&EclipticExtra>,
    day: &crate::daily::DailyPanchaanga,
    ctx: &DescCtx,
) -> Option<DescDict> {
    match extra {
        Some(EclipticExtra::SolarEclipse {
            grasta,
            suff,
            is_cudamani,
            magnitude,
            retflag,
            jd_contact_start,
            jd_contact_end,
            nakshatra_index,
            rashi_index,
            niyama_start_jd,
            ..
        }) => Some(eclipse_description(
            true,
            grasta,
            suff,
            *is_cudamani,
            *magnitude,
            *retflag,
            *jd_contact_start,
            *jd_contact_end,
            *nakshatra_index,
            *rashi_index,
            *niyama_start_jd,
            ctx,
        )),
        Some(EclipticExtra::LunarEclipse {
            grasta,
            suff,
            is_cudamani,
            magnitude,
            retflag,
            jd_contact_start,
            jd_contact_end,
            nakshatra_index,
            rashi_index,
            niyama_start_jd,
            ..
        }) => Some(eclipse_description(
            false,
            grasta,
            suff,
            *is_cudamani,
            *magnitude,
            *retflag,
            *jd_contact_start,
            *jd_contact_end,
            *nakshatra_index,
            *rashi_index,
            *niyama_start_jd,
            ctx,
        )),
        Some(EclipticExtra::GrahaYuddha {
            graha1,
            graha2,
            winner,
            loser,
            separation,
            disc_separation,
            details,
        }) => {
            let d1 = details.iter().find(|d| &d.body == graha1).unwrap_or(&details[0]);
            let d2 = details.iter().find(|d| &d.body == graha2).unwrap_or(&details[1]);
            Some(yuddha_description(
                graha1, graha2, winner, loser, *separation, *disc_separation, d1, d2, ctx,
            ))
        }
        Some(EclipticExtra::Maudhya { kind, .. }) => {
            // Python computes the fields at the event instant: t_start
            // (jd_start) for astamaya/vardhakya/balya boundaries stored
            // as starts, t_end (jd_end) for udaya.
            let event_jd = if kind == "udaya" {
                inst_jd_end.or(inst_jd_start)
            } else {
                inst_jd_start
            };
            maudhya_description(extra.unwrap(), event_jd.unwrap_or(0.0), ctx)
        }
        Some(EclipticExtra::Pushkara {
            rashi_index,
            role,
            stage,
        }) => Some(pushkara_description(*rashi_index, role, stage, ctx)),
        Some(EclipticExtra::Transition { .. }) => None,
        None => ekadashi_description(fest_id, day, ctx)
            .or_else(|| adhyayana_description(fest_id, ctx)),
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
