//! Dynamic (precomputed) festival descriptions: eclipse,
//! graha-yuddha, pushkara, ekadashi, adhyayana, maudhya
//! family. Port of the *_description.py modules and the
//! applier upgrade passes.

use std::collections::{BTreeMap, HashMap};

use crate::festival::{clean_id, CivilDate, EclipticExtra, GrahaDetailExtra, Rule, Timing, VaaraVal};
use crate::names_dev;
use crate::translit;

use super::summary::get_description_dict;
use super::{format_dms, render_template, DescCtx, DescDict};
use crate::daily::DailyPanchaanga;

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
