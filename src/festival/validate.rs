//! Validation of adyatithi-style festival rule trees and
//! `mahApuruSha/xatra-later` invariants (Rust equivalent of Python
//! `md_io.validate_festival_tree` and `test_xatra_later_references_and_paths`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::rules::parse_event_value;

const ALLOWED_ENGLISH_INDEX_TITLES: &[&str] = &[
    "+Eclipses",
    "+computation systems",
    "+day",
    "+description only",
    "+general",
    "+general-indic-non-tropical",
    "+general-indic-tropical",
    "+gregorian",
    "+images",
    "+intersections",
    "+jagadgurus",
    "+julian",
    "+lunar month",
    "+luno-tropical",
    "+misc",
    "+misc combinations",
    "+misc data",
    "+misc-fauna",
    "+misc-flora",
    "+monthly",
    "+period names",
    "+references",
    "+relative event",
    "+sci-tech",
    "+sidereal solar month",
    "+solar month",
    "+temples",
    "+time focus",
    "+tropical",
];

const ALLOWED_EVENT_SECTIONS: &[&str] = &["Timing", "Shlokas", "References", "Comments"];
const ALLOWED_REF_SUBSECTIONS: &[&str] = &["Primary", "Secondary"];

#[derive(Debug, Clone)]
pub struct ValidateOptions {
    /// Minimum expected number of non-`_index.md` files under
    /// `mahApuruSha/xatra-later` when that directory is checked
    /// (default: `Some(354)`).
    pub xatra_later_min: Option<usize>,
    /// Error if `<rules-dir>/mahApuruSha/xatra-later` does not exist.
    pub require_xatra_later: bool,
}

impl Default for ValidateOptions {
    fn default() -> Self {
        Self {
            xatra_later_min: Some(354),
            require_xatra_later: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ValidateReport {
    pub total_md_files: usize,
    pub xatra_later_events: usize,
    pub issues: Vec<String>,
}

fn has_devanagari(s: &str) -> bool {
    s.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c))
}

fn is_valid_desc_heading(heading: &str) -> bool {
    let Some(rest) = heading.strip_prefix("Description (") else {
        return false;
    };
    let Some(lang) = rest.strip_suffix(')') else {
        return false;
    };
    (2..=3).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_lowercase())
}

fn split_frontmatter_and_body(raw: &str) -> Option<(String, String)> {
    let norm = raw.replace("\r\n", "\n");
    let rest = norm.strip_prefix("+++\n")?;
    let end = if rest.starts_with("+++") {
        0
    } else {
        let pos = rest.find("\n+++")?;
        pos + 1
    };
    let fm = rest[..end].trim_end_matches('\n').to_string();
    let after = &rest[end + 3..];
    let body = after.strip_prefix('\n').unwrap_or(after).to_string();
    Some((fm, body))
}

fn split_preamble_and_h2(body: &str) -> (String, Vec<(String, String)>) {
    let mut preamble = String::new();
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut current: Option<(String, String)> = None;
    for line in body.split_inclusive('\n') {
        let t = line.trim_end_matches(['\n', '\r']);
        if let Some(rest) = t.strip_prefix("## ") {
            if !t.starts_with("###") {
                if let Some((title, text)) = current.take() {
                    sections.push((title, text));
                }
                let normalized = rest.trim().trim_end_matches('#').trim().to_string();
                current = Some((normalized, String::new()));
                continue;
            }
        }
        if let Some((_, text)) = current.as_mut() {
            text.push_str(line);
        } else {
            preamble.push_str(line);
        }
    }
    if let Some((title, text)) = current {
        sections.push((title, text));
    }
    (preamble, sections)
}

fn extract_h3_titles(section_body: &str) -> Vec<String> {
    let mut titles = Vec::new();
    for line in section_body.lines() {
        if let Some(rest) = line.strip_prefix("### ") {
            if !line.starts_with("####") {
                titles.push(rest.trim().trim_end_matches('#').trim().to_string());
            }
        }
    }
    titles
}

fn extract_markdown_link_urls(text: &str) -> Vec<String> {
    // Matches `[label](https://...)` allowing one balanced `(...)` inside the URL.
    let mut urls = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(close_br) = text[i + 1..].find(']') {
                let after_br = i + 1 + close_br + 1;
                if text.as_bytes().get(after_br) == Some(&b'(') {
                    let url_start = after_br + 1;
                    let tail = &text[url_start..];
                    if tail.starts_with("http://") || tail.starts_with("https://") {
                        let mut depth = 1i32;
                        let mut end = None;
                        for (off, ch) in tail.char_indices() {
                            if ch.is_whitespace() {
                                break;
                            }
                            if ch == '(' {
                                depth += 1;
                            } else if ch == ')' {
                                depth -= 1;
                                if depth == 0 {
                                    end = Some(off);
                                    break;
                                }
                            }
                        }
                        if let Some(end_off) = end {
                            urls.push(tail[..end_off].to_string());
                            i = url_start + end_off + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += text[i..].chars().next().map_or(1, |c| c.len_utf8());
    }
    urls
}

fn is_hidden_rel(rel: &Path) -> bool {
    rel.components().any(|c| {
        c.as_os_str()
            .to_str()
            .is_some_and(|s| s.starts_with('.'))
    })
}

fn collect_tree(root: &Path, dirs: &mut Vec<PathBuf>, md_files: &mut Vec<PathBuf>) {
    fn walk(root: &Path, dir: &Path, dirs: &mut Vec<PathBuf>, md_files: &mut Vec<PathBuf>) {
        if dir != root {
            if let Ok(rel) = dir.strip_prefix(root) {
                if is_hidden_rel(rel) {
                    return;
                }
            }
        }
        dirs.push(dir.to_path_buf());
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        children.sort();
        for path in children {
            if path.is_dir() {
                walk(root, &path, dirs, md_files);
            } else if path.extension().is_some_and(|e| e == "md") {
                if let Ok(rel) = path.strip_prefix(root) {
                    if !is_hidden_rel(rel) {
                        md_files.push(path);
                    }
                }
            }
        }
    }
    walk(root, root, dirs, md_files);
    dirs.sort();
    md_files.sort();
}

fn validate_single_md(path: &Path, rel: &str) -> Vec<String> {
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => return vec![format!("{rel}: failed to read: {e}")],
    };
    let Some((fm_str, body)) = split_frontmatter_and_body(&raw) else {
        return vec![format!("{rel}: missing +++ TOML frontmatter")];
    };
    let fm_val: toml::Value = match fm_str.parse() {
        Ok(v) => v,
        Err(e) => return vec![format!("{rel}: invalid TOML frontmatter: {e}")],
    };
    let Some(fm) = fm_val.as_table() else {
        return vec![format!("{rel}: TOML frontmatter must be a table")];
    };

    let mut issues = Vec::new();
    let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if fname == "_index.md" {
        let title = fm.get("title").and_then(|v| v.as_str());
        match title {
            Some(t) if t.starts_with('+') => {
                let is_digits = t.len() > 1 && t[1..].chars().all(|c| c.is_ascii_digit());
                let is_offset = t.starts_with("+offset ");
                let is_whitelisted = ALLOWED_ENGLISH_INDEX_TITLES.contains(&t);
                if !is_digits && !is_offset && !is_whitelisted && !has_devanagari(t) {
                    issues.push(format!(
                        "{rel}: _index.md title {t:?} must contain Devanagari or be a whitelisted English label"
                    ));
                }
            }
            _ => {
                issues.push(format!(
                    "{rel}: _index.md title must start with '+', got {:?}",
                    fm.get("title")
                ));
            }
        }
        return issues;
    }

    if fm.get("jsonClass").and_then(|v| v.as_str()) != Some("HinduCalendarEvent") {
        return issues;
    }

    match fm.get("id").and_then(|v| v.as_str()) {
        Some(eid) if !eid.is_empty() && !eid.contains('/') && !eid.chars().any(char::is_whitespace) => {}
        _ => issues.push(format!("{rel}: invalid event id {:?}", fm.get("id"))),
    }

    match fm.get("title").and_then(|v| v.as_str()) {
        Some(t) if has_devanagari(t) => {}
        _ => issues.push(format!(
            "{rel}: event title {:?} must contain Devanagari",
            fm.get("title")
        )),
    }

    let (preamble, sections) = split_preamble_and_h2(&body);
    if !preamble.trim().is_empty() {
        let snippet: String = preamble.trim().chars().take(60).collect();
        issues.push(format!(
            "{rel}: unexpected preamble before first H2 heading: {snippet:?}"
        ));
    }

    for (heading, sec_body) in &sections {
        if ALLOWED_EVENT_SECTIONS.contains(&heading.as_str()) {
            if heading == "References" {
                for sub_title in extract_h3_titles(sec_body) {
                    if !ALLOWED_REF_SUBSECTIONS.contains(&sub_title.as_str()) {
                        issues.push(format!(
                            "{rel}: unexpected References subsection {sub_title:?}"
                        ));
                    }
                }
            }
            continue;
        }
        if is_valid_desc_heading(heading) {
            continue;
        }
        issues.push(format!("{rel}: unexpected H2 section {heading:?}"));
    }

    issues
}

fn validate_xatra_later_dir(xatra_dir: &Path, min_events: Option<usize>) -> (usize, Vec<String>) {
    let mut dirs = Vec::new();
    let mut md_files = Vec::new();
    collect_tree(xatra_dir, &mut dirs, &mut md_files);
    let event_files: Vec<PathBuf> = md_files
        .into_iter()
        .filter(|p| p.file_name().and_then(|s| s.to_str()) != Some("_index.md"))
        .collect();

    let mut issues = Vec::new();
    if let Some(min) = min_events {
        if event_files.len() < min {
            issues.push(format!(
                "mahApuruSha/xatra-later: expected at least {min} events, found {}",
                event_files.len()
            ));
        }
    }

    let mut seen_ids: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in &event_files {
        let rel = path
            .strip_prefix(xatra_dir)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.to_string_lossy().to_string());
        let raw = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                issues.push(format!("xatra-later/{rel}: failed to read: {e}"));
                continue;
            }
        };
        let Some((fm_str, body)) = split_frontmatter_and_body(&raw) else {
            issues.push(format!("xatra-later/{rel}: missing +++ frontmatter"));
            continue;
        };
        let fm_val: toml::Value = match fm_str.parse() {
            Ok(v) => v,
            Err(e) => {
                issues.push(format!("xatra-later/{rel}: failed to parse TOML: {e}"));
                continue;
            }
        };
        let Some(rule) = parse_event_value(&fm_val, false, Some(&body), &rel, "xatra-later") else {
            issues.push(format!(
                "xatra-later/{rel}: failed to parse HinduCalendarEvent"
            ));
            continue;
        };

        seen_ids.entry(rule.id.clone()).or_default().push(rel.clone());

        let refs_primary = rule.references_primary.unwrap_or_default();
        let refs_secondary = rule.references_secondary.unwrap_or_default();
        if refs_primary.is_empty() && refs_secondary.is_empty() {
            issues.push(format!("xatra-later/{rel}: missing ## References"));
        }

        match fm_val.get("timing").and_then(|v| v.as_table()) {
            Some(tm) => {
                let mtype = tm.get("month_type").and_then(|v| v.as_str()).unwrap_or("");
                let atype = tm.get("anga_type").and_then(|v| v.as_str()).unwrap_or("");
                let mnum = tm.get("month_number").and_then(|v| v.as_integer());
                let anum = tm.get("anga_number").and_then(|v| v.as_integer());
                match (mnum, anum) {
                    (Some(m), Some(a)) => {
                        let expected = format!("{mtype}/{atype}/{m:02}/{a:02}/{}.md", rule.id);
                        if rel != expected {
                            issues.push(format!(
                                "xatra-later/{rel}: path != timing (expected {expected})"
                            ));
                        }
                    }
                    _ => {
                        issues.push(format!(
                            "xatra-later/{rel}: missing month_number or anga_number in [timing]"
                        ));
                    }
                }
            }
            None => {
                issues.push(format!("xatra-later/{rel}: missing [timing]"));
            }
        }

        for item in refs_primary.into_iter().chain(refs_secondary.into_iter()) {
            if item.matches('`').count() % 2 != 0 {
                let snip: String = item.chars().take(80).collect();
                issues.push(format!(
                    "xatra-later/{rel}: unbalanced backticks in reference: {snip:?}"
                ));
            }
            for url in extract_markdown_link_urls(&item) {
                if url.contains("vertexaisearch")
                    || url.contains("twitter.com")
                    || url.contains("x.com")
                {
                    issues.push(format!(
                        "xatra-later/{rel}: disallowed URL in reference: {url}"
                    ));
                }
            }
        }
    }

    for (eid, rels) in seen_ids {
        if rels.len() > 1 {
            issues.push(format!("xatra-later: duplicate id {eid:?} in {rels:?}"));
        }
    }

    (event_files.len(), issues)
}

pub fn validate_rules_tree(root: &Path, opts: &ValidateOptions) -> ValidateReport {
    let mut dirs = Vec::new();
    let mut md_files = Vec::new();
    collect_tree(root, &mut dirs, &mut md_files);

    let mut issues = Vec::new();
    for d in &dirs {
        if !d.join("_index.md").is_file() {
            let rel = if d == root {
                ".".to_string()
            } else {
                d.strip_prefix(root)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| d.to_string_lossy().to_string())
            };
            issues.push(format!("{rel}: missing _index.md"));
        }
    }

    for p in &md_files {
        let rel = p
            .strip_prefix(root)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| p.to_string_lossy().to_string());
        issues.extend(validate_single_md(p, &rel));
    }

    let xatra_dir = root.join("mahApuruSha").join("xatra-later");
    let xatra_later_events = if xatra_dir.is_dir() {
        let (count, xissues) = validate_xatra_later_dir(&xatra_dir, opts.xatra_later_min);
        issues.extend(xissues);
        count
    } else if opts.require_xatra_later {
        issues.push(format!(
            "missing xatra-later directory: {}",
            xatra_dir.display()
        ));
        0
    } else {
        0
    };

    ValidateReport {
        total_md_files: md_files.len(),
        xatra_later_events,
        issues,
    }
}

pub fn run_validate_rules(args: &[String]) -> Result<(), String> {
    let mut rules_dir: Option<String> = None;
    let mut opts = ValidateOptions::default();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--rules-dir" => {
                rules_dir = Some(args.get(i + 1).cloned().ok_or("--rules-dir needs value")?);
                i += 2;
            }
            "--xatra-later-min" => {
                let s = args.get(i + 1).ok_or("--xatra-later-min needs value")?;
                let n: usize = s.parse().map_err(|_| format!("bad integer {s:?}"))?;
                opts.xatra_later_min = Some(n);
                i += 2;
            }
            "--require-xatra-later" => {
                opts.require_xatra_later = true;
                i += 1;
            }
            other => return Err(format!("unknown flag {other}")),
        }
    }

    let dir_str = rules_dir.ok_or(
        "usage: jyotishar validate-rules --rules-dir DIR [--xatra-later-min N] [--require-xatra-later]",
    )?;
    let root = Path::new(&dir_str);
    if !root.is_dir() {
        return Err(format!("rules directory does not exist: {dir_str}"));
    }

    let report = validate_rules_tree(root, &opts);
    if report.issues.is_empty() {
        println!(
            "OK: validated {} Markdown files ({} xatra-later events)",
            report.total_md_files, report.xatra_later_events
        );
        Ok(())
    } else {
        for issue in report.issues.iter().take(40) {
            eprintln!(" - {issue}");
        }
        Err(format!(
            "validation failed with {} issue(s) across {} Markdown files",
            report.issues.len(),
            report.total_md_files
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "jyotishar_validate_{}_{}_{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn catches_structure_and_xatra_later_violations() {
        let root = temp_dir("bad");
        std::fs::write(root.join("_index.md"), "+++\ntitle = \"+अद्यतिथिः\"\n+++\n").unwrap();

        let hybrid = root.join("hybrid");
        std::fs::create_dir_all(&hybrid).unwrap();
        std::fs::write(hybrid.join("_index.md"), "+++\ntitle = \"+special-tithis\"\n+++\n")
            .unwrap();
        std::fs::write(
            hybrid.join("bad.md"),
            "+++\ntitle = \"bad-id\"\nid = \"bad-id\"\njsonClass = \"HinduCalendarEvent\"\n+++\n\nStray preamble.\n\n## Description\nUn-tagged language.\n",
        )
        .unwrap();

        // Missing _index.md and bad xatra-later event
        let xdir = root
            .join("mahApuruSha")
            .join("xatra-later")
            .join("gregorian")
            .join("day")
            .join("01")
            .join("05");
        std::fs::create_dir_all(&xdir).unwrap();
        std::fs::write(
            xdir.join("ev-1.md"),
            "+++\ntitle = \"परीक्षा\"\nid = \"ev-1\"\njsonClass = \"HinduCalendarEvent\"\n\n[timing]\nmonth_type = \"gregorian\"\nanga_type = \"day\"\nmonth_number = 1\nanga_number = 6\n+++\n\n## Timing\nEvent occured on 2000-01-06.\n\n## References\n### Primary\n- [Tweet](https://x.com/foo/status/1)\n",
        )
        .unwrap();

        let opts = ValidateOptions {
            xatra_later_min: Some(2),
            require_xatra_later: true,
        };
        let report = validate_rules_tree(&root, &opts);
        let joined = report.issues.join("\n");
        assert!(joined.contains("hybrid/_index.md"), "{joined}");
        assert!(joined.contains("event title"), "{joined}");
        assert!(joined.contains("unexpected preamble"), "{joined}");
        assert!(joined.contains("unexpected H2 section"), "{joined}");
        assert!(joined.contains("missing _index.md"), "{joined}");
        assert!(joined.contains("expected at least 2 events"), "{joined}");
        assert!(joined.contains("path != timing"), "{joined}");
        assert!(joined.contains("disallowed URL"), "{joined}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn passes_valid_tree_and_xatra_later() {
        let root = temp_dir("good");
        for (rel, title) in [
            ("", "+अद्यतिथिः"),
            ("mahApuruSha", "+महापुरुषः"),
            ("mahApuruSha/xatra-later", "+क्षत्र-later"),
            ("mahApuruSha/xatra-later/gregorian", "+gregorian"),
            ("mahApuruSha/xatra-later/gregorian/day", "+day"),
            ("mahApuruSha/xatra-later/gregorian/day/08", "+08"),
            ("mahApuruSha/xatra-later/gregorian/day/08/14", "+14"),
        ] {
            let d = if rel.is_empty() {
                root.clone()
            } else {
                root.join(rel)
            };
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("_index.md"), format!("+++\ntitle = \"{title}\"\n+++\n"))
                .unwrap();
        }
        let ev = root.join("mahApuruSha/xatra-later/gregorian/day/08/14/sarthala-hatyA.md");
        std::fs::write(
            ev,
            "+++\ntitle = \"सर्थल-हत्या\"\nid = \"sarthala-hatyA\"\njsonClass = \"HinduCalendarEvent\"\n\n[timing]\nmonth_type = \"gregorian\"\nanga_type = \"day\"\nmonth_number = 8\nanga_number = 14\nyear_start = 1993\nyear_start_era = \"gregorian\"\njsonClass = \"HinduCalendarEventTiming\"\n\n[names]\nsa = [ \"सर्थल-हत्या\",]\n+++\n\n## Timing\nEvent occured on 1993-08-14 (gregorian).\n\n## Description (en)\nTest.\n\n## References\n### Primary\n- [The Indian Express](https://indianexpress.com/example)\n",
        )
        .unwrap();

        let opts = ValidateOptions {
            xatra_later_min: Some(1),
            require_xatra_later: true,
        };
        let report = validate_rules_tree(&root, &opts);
        assert!(report.issues.is_empty(), "unexpected issues: {:?}", report.issues);
        assert_eq!(report.xatra_later_events, 1);

        let _ = std::fs::remove_dir_all(&root);
    }
}
