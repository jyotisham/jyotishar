//! Rule/Timing types and TOML/Markdown rule loading.
//! Port of temporal/festival/rules (__init__ + md_io) and
//! rules/summary.py heading-shift helper.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use crate::daily::{interval_part, DailyPanchaanga};
use crate::ephemeris::{Body, Ephemeris};
use crate::time::gregorian_to_jd;
use crate::zodiac::{
    graha_rashi, AngaSpanFinder, AngaType, Ayanamsha, NakshatraDivision, KARANA, NAKSHATRA,
    RASHI, SOLAR_NAKSH_PADA, TITHI, YOGA, YOGA_PADA,
};

use crate::daily::SOLAR_NAKSH;

use super::common::*;
use super::rule_lookup::*;
use super::tithi::*;
use super::vaara::*;
use super::solar::*;
use super::ecliptic::*;
use super::nirnaya::*;
use super::relative::*;

// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum IntOrList {
    Single(i64),
    List(Vec<i64>),
}

impl IntOrList {
    pub fn vec(&self) -> Vec<i64> {
        match self {
            IntOrList::Single(v) => vec![*v],
            IntOrList::List(v) => v.clone(),
        }
    }
    pub fn single(&self) -> Option<i64> {
        match self {
            IntOrList::Single(v) => Some(*v),
            IntOrList::List(v) => v.first().copied(),
        }
    }
    pub fn contains(&self, x: i64) -> bool {
        self.vec().contains(&x)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AngaNumVal {
    Int(i64),
    Str(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AngaSpec {
    pub anga_type: String,
    pub numbers: Vec<AngaNumVal>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VaaraVal {
    Index(i32),
    Name(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Timing {
    pub month_type: Option<String>,
    pub month_number: Option<IntOrList>,
    pub adhika_maasa_handling: Option<String>,
    pub anga_type: Option<String>,
    pub anga_number: Option<i64>,
    pub kaala: Option<String>,
    pub priority: Option<String>,
    pub year_start: Option<i64>,
    pub year_start_era: Option<String>,
    pub anchor_festival_id: Option<String>,
    pub offset: Option<i64>,
    pub intersection_groups: Option<Vec<Vec<AngaSpec>>>,
    pub window: Option<String>,
    pub vaara: Option<VaaraVal>,
    pub angas: Option<Vec<AngaSpec>>,
    pub nirnaya: Option<String>,
    pub nirnaya_options: Option<toml::Value>,
    pub julian_handling: Option<String>,
}

impl Timing {
    pub fn kaala(&self) -> &str {
        self.kaala.as_deref().unwrap_or("सूर्योदयः")
    }
    pub fn priority(&self) -> &str {
        self.priority.as_deref().unwrap_or("puurvaviddha")
    }
    pub fn window(&self) -> &str {
        self.window.as_deref().unwrap_or("full_period")
    }
    pub fn adhika_handling(&self) -> Option<&str> {
        if self.month_type.as_deref() == Some("lunar_month") {
            Some(
                self.adhika_maasa_handling
                    .as_deref()
                    .unwrap_or("nija_only"),
            )
        } else {
            self.adhika_maasa_handling.as_deref()
        }
    }
    pub fn is_lunar(&self) -> bool {
        self.month_type.as_deref() == Some("lunar_month")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub id: String,
    pub timing: Option<Timing>,
    /// `[names]` lang -> [roman/devanagari name strings] as in the
    /// rule file (None when the file has no names table).
    pub names: Option<std::collections::BTreeMap<String, Vec<String>>>,
    /// Description texts by language (frontmatter `[description]`
    /// overridden/extended by `## Description (lang)` body sections).
    pub description: std::collections::BTreeMap<String, String>,
    pub shlokas: Option<String>,
    pub references_primary: Option<Vec<String>>,
    pub references_secondary: Option<Vec<String>>,
    pub tags: Vec<String>,
    pub image: Option<String>,
    /// Path relative to the repo (rules) root, '/' separators.
    pub path_rel: String,
    /// Repo name (rules-dir basename) for URL construction.
    pub repo_name: String,
    /// Julian-handling applied at load ("converted to Gregorian" etc.).
    pub julian_handling: Option<String>,
}

pub fn shift_heading_levels(content: &str, delta: i32) -> String {
    let mut out = String::with_capacity(content.len());
    let mut in_fence = false;
    for line in content.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if !in_fence && trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|c| *c == '#').count();
            let rest = &trimmed[level..];
            if rest.starts_with(' ') || rest.is_empty() {
                let new_level = (level as i32 + delta).clamp(1, 6);
                out.push_str(&"#".repeat(new_level as usize));
                out.push_str(rest);
                continue;
            }
        }
        out.push_str(line);
    }
    out
}

pub(crate) fn unmarkdownify_linebreaks(text: &str) -> String {
    text.replace("\r\n", "\n")
        .trim()
        .split('\n')
        .map(|l| l.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn parse_bullet_list(text: &str) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    for line in text.replace("\r\n", "\n").split('\n') {
        let stripped = line.trim();
        if stripped.is_empty() {
            continue;
        }
        let is_bullet = (stripped.starts_with("- ") || stripped.starts_with("* "))
            && stripped.len() > 2;
        if is_bullet {
            items.push(stripped[2..].trim().to_string());
        } else if let Some(last) = items.last_mut() {
            last.push('\n');
            last.push_str(stripped);
        } else {
            items.push(stripped.to_string());
        }
    }
    items
}

/// Parse `## Section` body sections from a festival .md body (after
/// frontmatter), returning (title, body) pairs in order.
pub(crate) fn split_h2_sections(body: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut current: Option<(String, String)> = None;
    for line in body.split_inclusive('\n') {
        let t = line.trim_end_matches(['\n', '\r']);
        if t.starts_with("## ") && !t.starts_with("###") {
            if let Some((title, text)) = current.take() {
                sections.push((title, text));
            }
            current = Some((t[3..].trim().trim_end_matches('#').trim().to_string(), String::new()));
        } else if let Some((_, text)) = current.as_mut() {
            text.push_str(line);
        }
    }
    if let Some((title, text)) = current {
        sections.push((title, text));
    }
    sections
}

/// `vaara` name/index resolution (rules.VAARA_NAME_TO_INDEX), 1=Sunday.
pub fn resolve_vaara_index(v: &VaaraVal) -> Result<i32, String> {
    Ok(match v {
        VaaraVal::Index(i) => *i,
        VaaraVal::Name(s) => {
            let key = s.trim().to_lowercase();
            match key.as_str() {
                "bhanu" => 1,
                "indu" | "soma" => 2,
                "bhauma" | "maggala" | "mangala" => 3,
                "budha" | "saumya" => 4,
                "guru" => 5,
                "bhrgu" | "bhrigu" | "zukra" | "shukra" => 6,
                "zani" | "shani" | "sthira" => 7,
                _ => return Err(format!("unrecognized vaara name {s:?}")),
            }
        }
    })
}

pub(crate) fn toml_str<'a>(t: &'a toml::map::Map<String, toml::Value>, k: &str) -> Option<String> {
    t.get(k).and_then(|v| v.as_str()).map(|s| s.to_string())
}

pub(crate) fn toml_int_or_list(v: &toml::Value) -> Option<IntOrList> {
    if let Some(i) = v.as_integer() {
        Some(IntOrList::Single(i))
    } else if let Some(a) = v.as_array() {
        let mut out = Vec::new();
        for x in a {
            out.push(x.as_integer()?);
        }
        Some(IntOrList::List(out))
    } else {
        None
    }
}

pub(crate) fn parse_anga_specs(arr: &[toml::Value]) -> Vec<AngaSpec> {
    let mut out = Vec::new();
    for item in arr {
        let Some(t) = item.as_table() else { continue };
        let Some(anga_type) = toml_str(t, "anga_type") else {
            continue;
        };
        let mut numbers = Vec::new();
        if let Some(n) = t.get("anga_number") {
            match n {
                toml::Value::Integer(i) => numbers.push(AngaNumVal::Int(*i)),
                toml::Value::String(s) => numbers.push(AngaNumVal::Str(s.clone())),
                toml::Value::Array(a) => {
                    for x in a {
                        match x {
                            toml::Value::Integer(i) => numbers.push(AngaNumVal::Int(*i)),
                            toml::Value::String(s) => numbers.push(AngaNumVal::Str(s.clone())),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        out.push(AngaSpec { anga_type, numbers });
    }
    out
}

pub(crate) fn parse_timing(v: &toml::Value) -> Option<Timing> {
    let t = v.as_table()?;
    let intersection_groups = t.get("intersection_groups").and_then(|g| g.as_array()).map(|groups| {
        groups
            .iter()
            .filter_map(|g| g.as_table())
            .map(|gt| {
                gt.get("angas")
                    .and_then(|a| a.as_array())
                    .map(|a| parse_anga_specs(a))
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
    });
    let angas = t
        .get("angas")
        .and_then(|a| a.as_array())
        .map(|a| parse_anga_specs(a));
    let vaara = t.get("vaara").map(|v| match v {
        toml::Value::Integer(i) => VaaraVal::Index(*i as i32),
        toml::Value::String(s) => VaaraVal::Name(s.clone()),
        _ => VaaraVal::Name(String::new()),
    });
    Some(Timing {
        month_type: toml_str(t, "month_type"),
        month_number: t.get("month_number").and_then(toml_int_or_list),
        adhika_maasa_handling: toml_str(t, "adhika_maasa_handling"),
        anga_type: toml_str(t, "anga_type"),
        anga_number: t.get("anga_number").and_then(|v| v.as_integer()),
        kaala: toml_str(t, "kaala"),
        priority: toml_str(t, "priority"),
        year_start: t.get("year_start").and_then(|v| v.as_integer()),
        year_start_era: toml_str(t, "year_start_era"),
        anchor_festival_id: toml_str(t, "anchor_festival_id"),
        offset: t.get("offset").and_then(|v| v.as_integer()),
        intersection_groups,
        window: toml_str(t, "window"),
        vaara,
        angas,
        nirnaya: toml_str(t, "nirnaya"),
        nirnaya_options: t.get("nirnaya_options").cloned(),
        julian_handling: toml_str(t, "julian_handling"),
    })
}

pub(crate) fn collect_files(dir: &Path, ext: &str, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, ext, out);
        } else if path.extension().map_or(false, |e| e == ext) {
            out.push(path);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_event_value(
    v: &toml::Value,
    julian_to_gregorian: bool,
    body: Option<&str>,
    path_rel: &str,
    repo_name: &str,
) -> Option<Rule> {
    let t = v.as_table()?;
    if t.get("jsonClass").and_then(|x| x.as_str()) != Some("HinduCalendarEvent") {
        return None;
    }
    let id = toml_str(t, "id")?;
    let names = t.get("names").and_then(|n| n.as_table()).map(|nt| {
        let mut out = std::collections::BTreeMap::new();
        for (lang, v) in nt {
            if let Some(arr) = v.as_array() {
                out.insert(
                    lang.clone(),
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect(),
                );
            }
        }
        out
    });
    let mut timing = t.get("timing").and_then(parse_timing);
    let mut julian_handling_applied: Option<String> = None;
    if let Some(tm) = timing.as_mut() {
        if tm.month_type.as_deref() == Some("julian") {
            julian_handling_applied = Some(
                if julian_to_gregorian {
                    "converted to Gregorian"
                } else {
                    "treated as Gregorian"
                }
                .to_string(),
            );
            if julian_to_gregorian {
                if let (Some(y), Some(m), Some(d)) = (
                    tm.year_start,
                    tm.month_number.as_ref().and_then(|mm| mm.single()),
                    tm.anga_number,
                ) {
                    let (_gy, gm, gd) = julian_calendar_to_gregorian(y, m, d);
                    tm.month_number = Some(IntOrList::Single(gm));
                    tm.anga_number = Some(gd);
                    tm.month_type = Some("gregorian".to_string());
                }
            } else {
                tm.month_type = Some("gregorian".to_string());
            }
            tm.julian_handling = julian_handling_applied.clone();
        }
    }
    // Content fields (frontmatter first, body sections override).
    let mut description: std::collections::BTreeMap<String, String> = Default::default();
    if let Some(dt) = t.get("description").and_then(|x| x.as_table()) {
        for (lang, val) in dt {
            if let Some(s) = val.as_str() {
                description.insert(lang.clone(), s.to_string());
            }
        }
    }
    let mut shlokas = toml_str(t, "shlokas");
    let mut references_primary = t
        .get("references_primary")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect::<Vec<_>>()
        });
    let mut references_secondary = t
        .get("references_secondary")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect::<Vec<_>>()
        });
    let tags = t
        .get("tags")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let image = toml_str(t, "image");
    if let Some(body_text) = body {
        for (heading, section_body) in split_h2_sections(body_text) {
            let lower = heading.to_lowercase();
            if lower == "timing" || lower == "comments" {
                continue;
            }
            if lower.starts_with("description") {
                // Heading like "Description (en)".
                if let Some(open) = heading.find('(') {
                    if let Some(close) = heading.find(')') {
                        if close > open + 1 {
                            let lang = heading[open + 1..close].trim().to_string();
                            let unfolded = shift_heading_levels(section_body.trim(), -1);
                            let unfolded = unfolded.trim();
                            if !unfolded.is_empty() {
                                description.insert(lang, unfolded.to_string());
                            }
                        }
                    }
                }
                continue;
            }
            if lower == "shlokas" {
                let parsed = unmarkdownify_linebreaks(&section_body);
                if !parsed.is_empty() {
                    shlokas = Some(parsed);
                }
                continue;
            }
            if lower == "references" {
                // Subsections ### Primary / ### Secondary.
                let mut subs: Vec<(String, String)> = Vec::new();
                let mut cur: Option<(String, String)> = None;
                let mut has_subs = false;
                for line in section_body.split_inclusive('\n') {
                    let lt = line.trim_end_matches(['\n', '\r']);
                    if lt.starts_with("### ") {
                        has_subs = true;
                        if let Some((t2, b2)) = cur.take() {
                            subs.push((t2, b2));
                        }
                        cur = Some((lt[4..].trim().to_string(), String::new()));
                    } else if let Some((_, text)) = cur.as_mut() {
                        text.push_str(line);
                    }
                }
                if let Some((t2, b2)) = cur.take() {
                    subs.push((t2, b2));
                }
                if has_subs {
                    for (title, sub_body) in subs {
                        let items = parse_bullet_list(&sub_body);
                        if items.is_empty() {
                            continue;
                        }
                        match title.to_lowercase().as_str() {
                            "primary" => references_primary = Some(items),
                            "secondary" => references_secondary = Some(items),
                            _ => {}
                        }
                    }
                } else {
                    let items = parse_bullet_list(&section_body);
                    if !items.is_empty() {
                        references_primary = Some(items);
                    }
                }
            }
        }
    }
    Some(Rule {
        id,
        timing,
        names,
        description,
        shlokas,
        references_primary,
        references_secondary,
        tags,
        image,
        path_rel: path_rel.to_string(),
        repo_name: repo_name.to_string(),
        julian_handling: julian_handling_applied,
    })
}

pub(crate) fn stem_of(p: &std::path::Path) -> std::path::PathBuf {
    p.with_extension("")
}

/// Load festival rules from adyatithi-style directories (Python
/// `get_festival_rules_map` per repo, unioned with later dirs winning
/// on duplicate ids, as `RulesCollection.name_to_rule.update` does).
/// `.md` files (TOML `+++` frontmatter, jsonClass filter) win over
/// same-stem `.toml` files.  With `julian_to_gregorian`, julian
/// month-day rules are converted (month_number/anga_number become the
/// Gregorian month/day of that Julian-calendar date in year_start).
pub fn load_rules(dirs: &[String], julian_to_gregorian: bool) -> Result<Vec<Rule>, String> {
    load_rules_filtered(dirs, julian_to_gregorian, &[], &[])
}

/// Like load_rules, but skips files whose path contains any of
/// `exclude_path_substrs` (used for the tropical-ayanAdi/viSuvAdi
/// repo pair, which duplicate rule ids across the two repos, and
/// for computation-system repo exclusions: filtering must happen
/// before id dedup, at load time).
pub fn load_rules_filtered(
    dirs: &[String],
    julian_to_gregorian: bool,
    exclude_path_substrs: &[String],
    include_path_substrs: &[String],
) -> Result<Vec<Rule>, String> {
    let mut rules: Vec<Rule> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    let mut insert = |rule: Rule, rules: &mut Vec<Rule>| {
        if let Some(&i) = positions.get(&rule.id) {
            rules[i] = rule;
        } else {
            positions.insert(rule.id.clone(), rules.len());
            rules.push(rule);
        }
    };
    for dir in dirs {
        let base = Path::new(dir);
        let mut md_files = Vec::new();
        collect_files(base, "md", &mut md_files);
        md_files.sort();
        let mut loaded_stems: HashSet<std::path::PathBuf> = HashSet::new();
        for path in &md_files {
            if exclude_path_substrs
                .iter()
                .any(|excl| path.to_string_lossy().contains(excl.as_str()))
            {
                continue;
            }
            if !include_path_substrs.is_empty()
                && !include_path_substrs
                    .iter()
                    .any(|incl| path.to_string_lossy().contains(incl.as_str()))
            {
                continue;
            }
            let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if fname == "_index.md" || fname == "README.md" {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(path) else {
                continue;
            };
            let Some(front) = extract_frontmatter(&text) else {
                continue;
            };
            let Ok(value) = front.parse::<toml::Value>() else {
                continue;
            };
            let body_text = extract_body(&text).unwrap_or("");
            let rel = path
                .strip_prefix(base)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| path.to_string_lossy().to_string());
            let repo_name = base
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if let Some(rule) = parse_event_value(&value, julian_to_gregorian, Some(body_text), &rel, &repo_name) {
                insert(rule, &mut rules);
                loaded_stems.insert(stem_of(path));
            }
        }
        let mut toml_files = Vec::new();
        collect_files(base, "toml", &mut toml_files);
        toml_files.sort();
        for path in &toml_files {
            if loaded_stems.contains(&stem_of(path)) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(path) else {
                continue;
            };
            let Ok(value) = text.parse::<toml::Value>() else {
                continue;
            };
            let rel = path
                .strip_prefix(base)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| path.to_string_lossy().to_string());
            let repo_name = base
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if let Some(rule) = parse_event_value(&value, julian_to_gregorian, None, &rel, &repo_name) {
                insert(rule, &mut rules);
            }
        }
    }
    Ok(rules)
}

pub(crate) fn extract_body(text: &str) -> Option<&str> {
    let rest = text
        .strip_prefix("+++\r\n")
        .or_else(|| text.strip_prefix("+++\n"))?;
    let end = rest.find("\n+++")?;
    let after = &rest[end + 4..];
    Some(after.strip_prefix('\n').unwrap_or(after))
}

pub(crate) fn extract_frontmatter(text: &str) -> Option<String> {
    let rest = text
        .strip_prefix("+++\r\n")
        .or_else(|| text.strip_prefix("+++\n"))?;
    let end = rest.find("\n+++")?;
    Some(rest[..end].to_string())
}

/// Proleptic Julian-calendar date -> JDN (Richards/F&F forms; anchored
/// at Julian -4712-01-01 = JDN 0 and Julian 2000-01-01 = JDN 2451558).
pub(crate) fn julian_jdn(y: i64, m: i64, d: i64) -> i64 {
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = y_adj.div_euclid(4);
    let yoe = y_adj - era * 4;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + doy;
    era * 1461 + doe + 1721118
}

pub fn julian_calendar_to_gregorian(y: i64, m: i64, d: i64) -> (i64, i64, i64) {
    let jdn = julian_jdn(y, m, d);
    let (gy, gm, gd, _) = crate::time::jd_to_gregorian(jdn as f64);
    (gy, gm, gd)
}

