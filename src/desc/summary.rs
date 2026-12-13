//! Rule description rendering: timing summaries, describe_fest,
//! references, Adyatithi URLs. Port of
//! temporal/festival/rules/summary.py.

use std::collections::{BTreeMap, HashMap};

use crate::festival::{clean_id, CivilDate, EclipticExtra, GrahaDetailExtra, Rule, Timing, VaaraVal};
use crate::names_dev;
use crate::translit;

use super::{python_title, DescDict};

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

