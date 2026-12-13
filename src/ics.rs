//! ICS calendar writer: port of writer/ics/{__init__,day_details,
//! festival_event,util}.py. Emits the same properties/events as
//! Python's icalendar-based writer (modulo DTSTAMP/SEQUENCE values,
//! which are wall-clock dependent in both).

use crate::daily::DailyPanchaanga;
use crate::day_details::day_instances_for_date;
use crate::tz::TzCtx;
use crate::desc::{self, DescCtx};
use crate::ephemeris::Ephemeris;
use crate::festival::{CivilDate, EclipticExtra, FestivalCollection};
use crate::table;

pub struct IcsMeta {
    pub tz_name: String,
    /// DTSTAMP value ("YYYYMMDDTHHMMSS") stamped on every event.
    pub dtstamp: String,
    /// Calendar SEQUENCE value (IST now as YYYYMMDDHHMMSS int).
    pub sequence: String,
}

fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            _ => out.push(c),
        }
    }
    out
}

/// Fold a content line at 75 octets (CRLF + space continuations),
/// never splitting a multi-byte UTF-8 character.
fn fold_line(line: &str) -> String {
    if line.len() <= 75 {
        return line.to_string();
    }
    let mut out = String::new();
    let mut current_len = 0usize;
    for c in line.chars() {
        let clen = c.len_utf8();
        if current_len + clen > 75 {
            out.push_str("\r\n ");
            current_len = 1;
        }
        out.push(c);
        current_len += clen;
    }
    out
}

fn property(name: &str, value: &str, out: &mut String) {
    out.push_str(&fold_line(&format!("{}:{}", name, value)));
    out.push_str("\r\n");
}

fn property_params(name: &str, params: &str, value: &str, out: &mut String) {
    out.push_str(&fold_line(&format!("{};{}:{}", name, params, value)));
    out.push_str("\r\n");
}

fn alarm_block(description: &str, out: &mut String) {
    out.push_str("BEGIN:VALARM\r\n");
    property("ACTION", "DISPLAY", out);
    property("DESCRIPTION", &escape_text(description), out);
    property("TRIGGER", "-PT4H", out);
    out.push_str("END:VALARM\r\n");
}

fn event_begin(out: &mut String) {
    out.push_str("BEGIN:VEVENT\r\n");
}

fn event_end(out: &mut String) {
    out.push_str("END:VEVENT\r\n");
}

struct FestEventInput {
    fest_id: String,
    jd_start: f64,
    jd_end: f64,
    extra: Option<EclipticExtra>,
    ordinal: Option<i64>,
}

fn festival_event(
    ev: &FestEventInput,
    day: &DailyPanchaanga,
    ctx: &DescCtx,
    meta: &IcsMeta,
    all_day: bool,
) -> String {
    let mut name = table::festival_name_text(&ev.fest_id, ev.extra.as_ref(), ctx.rules_by_id)
        .replace('~', " ");
    if let Some(o) = ev.ordinal {
        name.push_str(&format!(" #{}", table::devanagari_digits(&o.to_string())));
    }
    let desc = desc::get_description(
        &ev.fest_id,
        Some(ev.jd_start),
        Some(ev.jd_end),
        ev.extra.as_ref(),
        day,
        ctx,
        true,
        "##",
    );
    let description = desc.trim().replace('\n', "<br/>");
    let show = desc::show_interval(&ev.fest_id, Some(ev.jd_start), Some(ev.jd_end));
    let use_date = all_day || !show;
    let mut out = String::new();
    event_begin(&mut out);
    property("SUMMARY", &escape_text(&name), &mut out);
    if use_date {
        property_params(
            "DTSTART",
            "VALUE=DATE",
            &ctx.tz.local_date_yyyymmdd(ev.jd_start),
            &mut out,
        );
        property_params(
            "DTEND",
            "VALUE=DATE",
            &ctx.tz.local_date_yyyymmdd(ev.jd_end),
            &mut out,
        );
    } else {
        property_tzid("DTSTART", &ctx.tz.local_ics_datetime(ev.jd_start), meta, &mut out);
        property_tzid("DTEND", &ctx.tz.local_ics_datetime(ev.jd_end), meta, &mut out);
    }
    property("DTSTAMP", &format!("{}Z", meta.dtstamp), &mut out);
    let uid = format!(
        "{}_{}",
        name.replace(' ', ""),
        ctx.tz.local_isoformat_aware(ev.jd_start)
    );
    property("UID", &escape_text(&uid), &mut out);
    property("DESCRIPTION", &escape_text(&description), &mut out);
    if use_date {
        property("TRANSP", "TRANSPARENT", &mut out);
        property("X-MICROSOFT-CDO-ALLDAYEVENT", "TRUE", &mut out);
        property("X-MICROSOFT-CDO-BUSYSTATUS", "FREE", &mut out);
    }
    alarm_block(&format!("Reminder: {}", name), &mut out);
    event_end(&mut out);
    out
}

fn property_tzid(name: &str, value: &str, meta: &IcsMeta, out: &mut String) {
    if meta.tz_name.is_empty() {
        property(name, value, out);
    } else {
        property_params(name, &format!("TZID={}", meta.tz_name), value, out);
    }
}

fn day_summary_event(
    day: &DailyPanchaanga,
    eph: &Ephemeris,
    ctx: &DescCtx,
    meta: &IcsMeta,
) -> String {
    let (title, details) = crate::day_details::day_summary(day, eph, ctx.tz, "##", false);
    let mut out = String::new();
    event_begin(&mut out);
    property("SUMMARY", &escape_text(&title), &mut out);
    property_tzid(
        "DTSTART",
        &ctx.tz.local_ics_datetime(day.jd_sunrise),
        meta,
        &mut out,
    );
    property_tzid(
        "DTEND",
        &ctx.tz.local_ics_datetime(day.jd_next_sunrise),
        meta,
        &mut out,
    );
    property("DTSTAMP", &format!("{}Z", meta.dtstamp), &mut out);
    let uid = format!(
        "{}_day_summary",
        ctx.tz.local_date_yyyymmdd(day.jd_sunrise)
    );
    property("UID", &escape_text(&uid), &mut out);
    property("DESCRIPTION", &escape_text(&details), &mut out);
    property("TRANSP", "TRANSPARENT", &mut out);
    property("X-MICROSOFT-CDO-ALLDAYEVENT", "TRUE", &mut out);
    property("X-MICROSOFT-CDO-BUSYSTATUS", "FREE", &mut out);
    alarm_block("Reminder", &mut out);
    event_end(&mut out);
    out
}

const SAMAPANAM_REPLACEMENTS: [(&str, &str); 11] = [
    ("samApanam", ""),
    ("rAtra-", "rAtraH"),
    ("nakSatra-", "nakSatram"),
    ("pakSa-", "pakSaH"),
    ("puSkara-", "puSkaram"),
    ("dIpa-", "dIpaH"),
    ("pArAyaNa-", "pArAyaNam"),
    ("mAsa-", "mAsaH"),
    ("snAna-", "snAnam"),
    ("tsava-", "tsavaH"),
    ("vrata-", "vratam"),
];

/// Port of festival_event.get_full_festival_instance + add_festival_events
/// for one day: returns the full-span event (if a samApanam with a found
/// ArambhaH) followed by the instance's own event.
fn festival_events_for_instance(
    fest_id: &str,
    jd_start: Option<f64>,
    jd_end: Option<f64>,
    extra: &Option<EclipticExtra>,
    ordinal: Option<i64>,
    day_index: usize,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &FestivalCollection,
    day: &DailyPanchaanga,
    ctx: &DescCtx,
    meta: &IcsMeta,
) -> Vec<String> {
    let mut events = Vec::new();
    // set_interval defaults.
    let orig_none = jd_start.is_none() && jd_end.is_none();
    let length = match (jd_start, jd_end) {
        (Some(s), Some(e)) => e - s,
        _ => 0.0,
    };
    let mut all_day = orig_none || length > 0.75;
    let s = jd_start.unwrap_or(day.julian_day_start);
    let e = jd_end.unwrap_or(day.julian_day_start + 1.0);
    let _ = &mut all_day;

    if fest_id.contains("samApanam") {
        if let Some(full) = full_festival_instance(
            fest_id,
            s,
            extra,
            ordinal,
            day_index,
            dailies,
            dates,
            collection,
        ) {
            events.push(festival_event(&full, day, ctx, meta, true));
        }
    }
    events.push(festival_event(
        &FestEventInput {
            fest_id: fest_id.to_string(),
            jd_start: s,
            jd_end: e,
            extra: extra.clone(),
            ordinal,
        },
        day,
        ctx,
        meta,
        all_day,
    ));
    events
}

fn full_festival_instance(
    fest_id: &str,
    inst_jd_start: f64,
    extra: &Option<EclipticExtra>,
    ordinal: Option<i64>,
    day_index: usize,
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    collection: &FestivalCollection,
) -> Option<FestEventInput> {
    let pos = fest_id.find("samApanam")?;
    let stext_start = format!("{}ArambhaH", &fest_id[..pos]);
    let has_on_day = |idx: usize| -> bool {
        collection
            .instances_by_date
            .get(&dates[idx])
            .map(|m| m.contains_key(&stext_start))
            .unwrap_or(false)
    };
    let mut start_d: Option<usize> = None;
    let mut check_d = day_index;
    while check_d > 1 {
        check_d -= 1;
        if has_on_day(check_d) {
            start_d = Some(check_d);
            break;
        }
    }
    if start_d.is_none() {
        let mut check_d = day_index;
        'outer: while check_d > 1 {
            check_d -= 1;
            if let Some(day_map) = collection.instances_by_date.get(&dates[check_d]) {
                for key in day_map.keys() {
                    if key.starts_with(&stext_start) {
                        start_d = Some(check_d);
                        break 'outer;
                    }
                }
            }
        }
    }
    let start_d = start_d?;
    let mut new_fest_id = fest_id.to_string();
    for (orig, repl) in SAMAPANAM_REPLACEMENTS {
        new_fest_id = new_fest_id.replace(orig, repl);
    }
    Some(FestEventInput {
        fest_id: new_fest_id,
        jd_start: dailies[start_d].julian_day_start,
        jd_end: inst_jd_start + 1.0,
        extra: extra.clone(),
        ordinal,
    })
}

/// Full calendar for the core days (mirrors ics.compute_calendar).
pub fn compute_calendar(
    dailies: &[DailyPanchaanga],
    dates: &[CivilDate],
    core_start: usize,
    core_end: usize,
    collection: &FestivalCollection,
    eph: &Ephemeris,
    ctx: &DescCtx,
    meta: &IcsMeta,
) -> String {
    let mut out = String::new();
    out.push_str("BEGIN:VCALENDAR\r\n");
    property("VERSION", "2.0", &mut out);
    property("PRODID", "-//ICS writer//github.com/jyotisha//", &mut out);
    property("SEQUENCE", &meta.sequence, &mut out);
    out.push_str("BEGIN:VTIMEZONE\r\n");
    property("TZID", &meta.tz_name, &mut out);
    out.push_str("BEGIN:STANDARD\r\n");
    property("DTSTART", "19700101T000000", &mut out);
    out.push_str("END:STANDARD\r\n");
    out.push_str("END:VTIMEZONE\r\n");
    for day_index in core_start..core_end.min(dailies.len()) {
        let day = &dailies[day_index];
        out.push_str(&day_summary_event(day, eph, ctx, meta));
        let mut instances = day_instances_for_date(dates[day_index], collection);
        instances.sort_by(|a, b| a.0.cmp(&b.0));
        for (fid, js, je, extra, ordinal) in &instances {
            for ev in festival_events_for_instance(
                fid,
                *js,
                *je,
                extra,
                *ordinal,
                day_index,
                dailies,
                dates,
                collection,
                day,
                ctx,
                meta,
            ) {
                out.push_str(&ev);
            }
        }
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

pub fn now_dtstamp_and_sequence(tz: &TzCtx) -> (String, String) {
    // Wall-clock now (UTC) via system time; sequence in IST (UTC+5:30)
    // like ist_timezone.current_time_as_int().
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs() as i64;
    let utc_jd = 2440587.5 + secs as f64 / 86400.0;
    let dtstamp = tz.local_ics_datetime(utc_jd);
    let ist_jd = utc_jd + 5.5 / 24.0;
    let (y, m, d, hour) = crate::time::jd_to_gregorian(ist_jd);
    let hh = hour.floor() as i64;
    let mm = ((hour - hh as f64) * 60.0).floor() as i64;
    let ss = (((hour - hh as f64) * 60.0 - mm as f64) * 60.0).floor() as i64;
    let sequence = format!(
        "{:04}{:02}{:02}{:02}{:02}{:02}",
        y, m, d, hh, mm, ss
    );
    (dtstamp, sequence)
}
