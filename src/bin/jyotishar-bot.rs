//! jyotishar-bot: daily panchanga messages for Telegram/Discord.
//!
//! Rust port of jyotisha's bot package (jyotisha/bot): computes the
//! target day via the library (generation::compute_year), renders
//! the day summary + per-festival markdown with desc/day_details,
//! and posts them (Telegram: pre-utsava message + one message per
//! festival, truncated to 4096 chars; Discord: a single 2000-char
//! message). Sends via the Telegram/Discord HTTP APIs through curl
//! subprocesses (no extra HTTP-stack dependencies).
//!
//! Usage:
//!   jyotishar-bot --city "Chennai" --system amaanta
//!     [--date YYYY-MM-DD] [--next-day] [--dry-run]
//!     [--telegram-channel-id ID --telegram-token TOKEN]
//!     [--discord-channel-id ID --discord-token TOKEN]
//!     --rules-dir DIR [--kernel PATH]

use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jyotishar::day_details::{day_instances_for_date, day_summary, festivals_md_for_date};
use jyotishar::desc::{self, DescCtx};
use jyotishar::festival::{self, CivilDate};
use jyotishar::generation::{compute_year, setup_gen, GenArgs};
use jyotishar::tz::TzCtx;
use jyotishar::zodiac::Ayanamsha;

const SITE_BASE: &str = "https://jyotisham.github.io/jyotishar";

fn short_id(system: &str, ayanamsha: Ayanamsha) -> &'static str {
    match (system, ayanamsha) {
        ("amaanta" | "purnimanta", Ayanamsha::ChitraAt180) => "(चि॰)",
        ("kaundinyayana", Ayanamsha::ChitraAt180) => "(उकौ॰)",
        _ => "",
    }
}

fn city_slug(name: &str) -> String {
    // Python: regex.sub("[^a-zA-Z]+", "-", city.name)
    let mut out = String::new();
    let mut in_run = false;
    for c in name.chars() {
        if c.is_ascii_alphabetic() {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('-');
            in_run = true;
        }
    }
    out
}

fn truncate_message(md: &str, max_length: usize, fallback_url: Option<&str>) -> String {
    if md.chars().count() >= max_length - 50 {
        let truncation_message = match fallback_url {
            Some(url) => format!(
                "\n\n Message truncated. Please visit {} for full details.",
                url
            ),
            None => "\n\n Message truncated. Please visit URL at top for full details."
                .to_string(),
        };
        let cut = max_length
            .saturating_sub(truncation_message.chars().count())
            .saturating_sub(10);
        let head: String = md.chars().take(cut).collect();
        format!("{}{}", head, truncation_message)
    } else {
        md.to_string()
    }
}

fn find_adyatithi_url(md: &str) -> Option<String> {
    let needle = "https://jyotisham.github.io/adyatithi/";
    let pos = md.find(needle)?;
    let rest = &md[pos..];
    let end = rest
        .find(|c: char| c.is_whitespace() || c == ')')
        .unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

fn curl_post_json(
    url: &str,
    auth_header: Option<&str>,
    body: &serde_json::Value,
) -> Result<String, String> {
    let payload = serde_json::to_string(body).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("curl");
    cmd.args(["-s", "-X", "POST", url, "-H", "Content-Type: application/json"]);
    if let Some(auth) = auth_header {
        cmd.args(["-H", auth]);
    }
    cmd.args(["--data-binary", "@-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("spawn curl: {e}"))?;
    child
        .stdin
        .as_mut()
        .ok_or("curl stdin")?
        .write_all(payload.as_bytes())
        .map_err(|e| e.to_string())?;
    let out = child
        .wait_with_output()
        .map_err(|e| format!("run curl: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn send_telegram(token: &str, channel_id: &str, messages: &[String]) -> Result<(), String> {
    let chat_id = if channel_id.starts_with('-') {
        channel_id.to_string()
    } else {
        format!("-{}", channel_id)
    };
    let url = format!("https://api.telegram.org/bot{}/sendMessage", token);
    for (i, md) in messages.iter().enumerate() {
        let body = serde_json::json!({"chat_id": chat_id, "text": md});
        let resp = curl_post_json(&url, None, &body)?;
        println!("telegram msg {} resp: {}", i, &resp[..resp.len().min(200)]);
        if i + 1 < messages.len() {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    Ok(())
}

fn send_discord(token: &str, channel_id: &str, md: &str) -> Result<(), String> {
    let url = format!("https://discord.com/api/v10/channels/{}/messages", channel_id);
    let auth = format!("Authorization: Bot {}", token);
    let body = serde_json::json!({"content": md});
    let resp = curl_post_json(&url, Some(&auth), &body)?;
    println!("discord resp: {}", &resp[..resp.len().min(200)]);
    Ok(())
}

struct BotArgs {
    city: String,
    system: String,
    ayanamsha: Ayanamsha,
    date: Option<CivilDate>,
    next_day: bool,
    dry_run: bool,
    telegram_channel_id: Option<String>,
    discord_channel_id: Option<String>,
    telegram_token: Option<String>,
    discord_token: Option<String>,
    rules_dir: String,
    kernel_path: Option<String>,
    aparaahna_as_second_half: bool,
    prefer_eight: bool,
    julian_as_gregorian: bool,
}

fn parse_args(args: &[String]) -> Result<BotArgs, String> {
    let mut a = BotArgs {
        city: "sahakAra nagar, bengaLUru".to_string(),
        system: "amaanta".to_string(),
        ayanamsha: Ayanamsha::ChitraAt180,
        date: None,
        next_day: false,
        dry_run: false,
        telegram_channel_id: None,
        discord_channel_id: None,
        telegram_token: None,
        discord_token: None,
        rules_dir: String::new(),
        kernel_path: None,
        aparaahna_as_second_half: false,
        prefer_eight: false,
        julian_as_gregorian: false,
    };
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let val = |i: usize| -> Result<String, String> {
            args.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag {
            "--city" => { a.city = val(i)?; i += 2; }
            "--system" => { a.system = val(i)?; i += 2; }
            "--ayanamsha" => {
                a.ayanamsha = match val(i)?.as_str() {
                    "lahiri" | "rashtriya" => Ayanamsha::RashtriyaPanchangaTracking,
                    "chitra" => Ayanamsha::ChitraAt180,
                    other => return Err(format!("unknown ayanamsha {other:?}")),
                };
                i += 2;
            }
            "--date" => {
                let s = val(i)?;
                let parts: Vec<&str> = s.split('-').collect();
                if parts.len() != 3 {
                    return Err(format!("bad --date {s:?}"));
                }
                a.date = Some((
                    parts[0].parse().map_err(|_| "bad year")?,
                    parts[1].parse().map_err(|_| "bad month")?,
                    parts[2].parse().map_err(|_| "bad day")?,
                ));
                i += 2;
            }
            "--next-day" => { a.next_day = true; i += 1; }
            "--dry-run" => { a.dry_run = true; i += 1; }
            "--telegram-channel-id" => { a.telegram_channel_id = Some(val(i)?); i += 2; }
            "--discord-channel-id" => { a.discord_channel_id = Some(val(i)?); i += 2; }
            "--telegram-token" => { a.telegram_token = Some(val(i)?); i += 2; }
            "--discord-token" => { a.discord_token = Some(val(i)?); i += 2; }
            "--rules-dir" => { a.rules_dir = val(i)?; i += 2; }
            "--kernel" => { a.kernel_path = Some(val(i)?); i += 2; }
            "--aparaahna-as-second-half" => { a.aparaahna_as_second_half = true; i += 1; }
            "--prefer-eight-fold-day-division" => { a.prefer_eight = true; i += 1; }
            "--julian-handling" => { a.julian_as_gregorian = val(i)? == "as_gregorian"; i += 2; }
            other => return Err(format!("unknown flag {other}")),
        }
    }
    if a.rules_dir.is_empty() {
        return Err("missing --rules-dir".to_string());
    }
    Ok(a)
}

fn run(args: &[String]) -> Result<(), String> {
    let a = parse_args(args)?;
    // Resolve the city first (for its timezone / today's date).
    let cities = jyotishar::generation::load_cities();
    let city_info = cities
        .iter()
        .find(|c| c.name == a.city)
        .ok_or_else(|| format!("city {:?} not found in places DB", a.city))?;
    let tz = TzCtx::new(&city_info.tz_name, None);
    let target_date: CivilDate = match a.date {
        Some(d) => {
            if a.next_day {
                festival::date_add_days(d, 1)
            } else {
                d
            }
        }
        None => {
            let now_jd = 2440587.5
                + SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs_f64()
                    / 86400.0;
            let (today, _) = tz.local_components(now_jd);
            if a.next_day {
                festival::date_add_days(today, 1)
            } else {
                today
            }
        }
    };
    let year = target_date.0;
    let date_str = format!(
        "{:04}-{:02}-{:02}",
        target_date.0, target_date.1, target_date.2
    );

    let gen_args = GenArgs {
        city_name: Some(a.city.clone()),
        lat_override: None,
        lon_override: None,
        tz_name_override: None,
        tz_offset_override: None,
        system_name: a.system.clone(),
        ayanamsha: a.ayanamsha,
        start_year: year,
        end_year: year,
        output_dir: String::new(),
        no_fests: false,
        overwrite: true,
        kernel_path: a.kernel_path.clone(),
        rules_dirs: vec![a.rules_dir.clone()],
        tropical_month_start: "mAdhava_at_equinox".to_string(),
        aparaahna_as_second_half: a.aparaahna_as_second_half,
        prefer_eight: a.prefer_eight,
        julian_as_gregorian: a.julian_as_gregorian,
        exclude_repo_substrs: Vec::new(),
        include_repo_substrs: Vec::new(),
        exclude_fest_id_patterns: Vec::new(),
    };
    let setup = setup_gen(&gen_args)?;
    let yc = compute_year(&setup, &gen_args, year)?;
    let idx = yc
        .dates
        .iter()
        .position(|d| *d == target_date)
        .ok_or_else(|| format!("date {date_str} not in computed year {year}"))?;
    let day = &yc.dailies[idx];

    let rules_by_id_ref: HashMap<String, &jyotishar::festival::Rule> =
        setup.rules.iter().map(|r| (r.id.clone(), r)).collect();
    let desc_ctx = DescCtx {
        rules_by_id: &rules_by_id_ref,
        tz: &tz,
    };
    let short = short_id(&a.system, a.ayanamsha);
    let viewer_url = format!(
        "{}/day-details/?city={}&system={}&date={}",
        SITE_BASE,
        city_slug(&a.city),
        setup.system_str,
        date_str
    );
    let (title, details) = day_summary(day, &setup.eph, &tz, "####", true);

    // Telegram messages (Python get_panchaanga_messages).
    let pre_utsava = format!(
        "{}\n\n### {}\n{}\n#### {}\n{}",
        viewer_url, date_str, short, title, details
    );
    let mut telegram_messages = vec![truncate_message(&pre_utsava, 4096, None)];
    let mut instances = day_instances_for_date(target_date, &yc.collection);
    instances.sort_by(|x, y| x.0.cmp(&y.0));
    for (fid, js, je, extra, ordinal) in &instances {
        let md = desc::md_code(fid, *js, *je, extra.as_ref(), *ordinal, day, &desc_ctx, "#####");
        let fallback = find_adyatithi_url(&md).unwrap_or_else(|| viewer_url.clone());
        telegram_messages.push(truncate_message(&md, 4096, Some(&fallback)));
    }

    // Discord single message (Python get_panchaanga_md).
    let mut discord_md = format!("### {}\n{}\n#### {}\n{}", date_str, short, title, details);
    let festival_md = festivals_md_for_date(target_date, day, &yc.collection, &desc_ctx);
    if !festival_md.is_empty() {
        discord_md.push_str(&format!("\n#### उत्सवाः\n{}", festival_md));
    }
    let discord_md = truncate_message(
        &format!("{}\n\n{}", viewer_url, discord_md),
        2000,
        None,
    );

    if a.dry_run {
        for (i, m) in telegram_messages.iter().enumerate() {
            println!("===== telegram message {} =====\n{}", i, m);
        }
        println!("===== discord message =====\n{}", discord_md);
        return Ok(());
    }
    if let (Some(token), Some(channel)) = (&a.telegram_token, &a.telegram_channel_id) {
        send_telegram(token, channel, &telegram_messages)?;
    } else {
        println!("telegram: skipped (missing --telegram-token/--telegram-channel-id)");
    }
    if let (Some(token), Some(channel)) = (&a.discord_token, &a.discord_channel_id) {
        send_discord(token, channel, &discord_md)?;
    } else {
        println!("discord: skipped (missing --discord-token/--discord-channel-id)");
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("jyotishar-bot failed: {e}");
            ExitCode::from(1)
        }
    }
}
