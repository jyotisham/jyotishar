//! Ephemeris one-shot ops for the serve protocol (positions,
//! rise/set, phenomena, eclipses, stars, ascendant).

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Map, Value};

use crate::daily::{DailyPanchaanga, LunarAssigner};
use crate::ephemeris::{ascendant_longitude, equatorial_ra_dec_from_ecliptic_lon_lat, Body, Ephemeris};
use crate::festival::{self, CivilDate, FestivalCollection, FestivalInstance};
use crate::kernel::PackedKernel;
use crate::zodiac::{AngaSpan, Ayanamsha};


pub(crate) fn body_name(b: Body) -> &'static str {
    match b {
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

pub(crate) fn parse_body(name: &str) -> Result<Body, String> {
    Ok(match name.to_ascii_lowercase().as_str() {
        "sun" => Body::Sun,
        "moon" => Body::Moon,
        "mercury" => Body::Mercury,
        "venus" => Body::Venus,
        "mars" => Body::Mars,
        "jupiter" => Body::Jupiter,
        "saturn" => Body::Saturn,
        "rahu" => Body::Rahu,
        "ketu" => Body::Ketu,
        other => return Err(format!("unknown body {other:?}")),
    })
}

fn req_f64(req: &Map<String, Value>, key: &str) -> Result<f64, String> {
    req.get(key)
        .and_then(|v| v.as_f64())
        .ok_or_else(|| format!("missing numeric field {key:?}"))
}

fn req_body(req: &Map<String, Value>) -> Result<Body, String> {
    let name = req.get("body").and_then(|v| v.as_str()).unwrap_or("");
    parse_body(name)
}

pub(crate) fn parse_topo(req: &Map<String, Value>) -> Option<(f64, f64, f64)> {
    // topo: [lon_deg, lat_deg, alt_m] (jyotisha's convention) or null.
    let arr = req.get("topo").and_then(|v| v.as_array())?;
    Some((
        arr.first().and_then(|v| v.as_f64())?,
        arr.get(1).and_then(|v| v.as_f64())?,
        arr.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0),
    ))
}

pub(crate) fn handle_ecliptic(eph: &Ephemeris, req: &Map<String, Value>) -> Result<Value, String> {
    let jd = req_f64(req, "jd")?;
    let topo = parse_topo(req);
    let one = |body: Body| -> Result<Value, String> {
        let (lon, lat, dist) = eph.ecliptic_lon_lat_dist(body, jd, topo)?;
        Ok(json!([lon, lat, dist]))
    };
    if let Some(bodies) = req.get("bodies").and_then(|v| v.as_array()) {
        let mut out = Map::new();
        for b in bodies {
            let name = b.as_str().unwrap_or("");
            let body = parse_body(name)?;
            out.insert(body_name(body).to_string(), one(body)?);
        }
        return Ok(json!({"ok": true, "results": out}));
    }
    let body = req_body(req)?;
    Ok(json!({"ok": true, "result": one(body)?}))
}

pub(crate) fn handle_equatorial(eph: &Ephemeris, req: &Map<String, Value>) -> Result<Value, String> {
    let jd = req_f64(req, "jd")?;
    let body = req_body(req)?;
    let (lon, lat, _) = eph.ecliptic_lon_lat_dist(body, jd, parse_topo(req))?;
    let (ra, dec) = equatorial_ra_dec_from_ecliptic_lon_lat(lon, lat, jd);
    Ok(json!({"ok": true, "result": [ra, dec]}))
}

pub(crate) fn handle_altaz(eph: &Ephemeris, req: &Map<String, Value>) -> Result<Value, String> {
    let jd = req_f64(req, "jd")?;
    let body = req_body(req)?;
    let (alt, az) = eph.altitude_azimuth(
        body,
        jd,
        req_f64(req, "lon")?,
        req_f64(req, "lat")?,
        req.get("alt").and_then(|v| v.as_f64()).unwrap_or(0.0),
    )?;
    Ok(json!({"ok": true, "result": [alt, az]}))
}

pub(crate) fn handle_rise_set(eph: &Ephemeris, req: &Map<String, Value>, rising: bool) -> Result<Value, String> {
    let body = req_body(req)?;
    let f: fn(&Ephemeris, Body, f64, f64, f64, f64) -> Result<(f64, f64), String> =
        if rising { Ephemeris::find_rise } else { Ephemeris::find_set };
    let (jd, az) = f(
        eph,
        body,
        req_f64(req, "jd_start")?,
        req_f64(req, "lon")?,
        req_f64(req, "lat")?,
        req.get("alt").and_then(|v| v.as_f64()).unwrap_or(0.0),
    )?;
    Ok(json!({"ok": true, "result": [jd, az]}))
}

pub(crate) fn handle_phenomena(eph: &Ephemeris, req: &Map<String, Value>) -> Result<Value, String> {
    let jd = req_f64(req, "jd")?;
    let body = req_body(req)?;
    let (elong, diam, mag) = eph.phenomena(body, jd, parse_topo(req))?;
    Ok(json!({"ok": true, "result": [elong, diam, mag]}))
}

pub(crate) fn eclipse_json(info: &crate::ephemeris::EclipseInfo) -> Value {
    json!({
        "greatest_jd": info.greatest_jd,
        "first_contact_jd": info.first_contact_jd,
        "second_contact_jd": info.second_contact_jd,
        "third_contact_jd": info.third_contact_jd,
        "fourth_contact_jd": info.fourth_contact_jd,
        "penumbral_start_jd": info.penumbral_start_jd,
        "penumbral_end_jd": info.penumbral_end_jd,
        "magnitude": info.magnitude,
        "retflag": info.retflag,
        "eclipse_type": info.eclipse_type,
    })
}

pub(crate) fn handle_eclipse(eph: &Ephemeris, req: &Map<String, Value>, solar: bool) -> Result<Value, String> {
    let jd_start = req_f64(req, "jd_start")?;
    let lon = req_f64(req, "lon")?;
    let lat = req_f64(req, "lat")?;
    let alt = req.get("alt").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let max_days = req
        .get("max_search_days")
        .and_then(|v| v.as_f64())
        .unwrap_or(5.0 * 366.0);
    let info = if solar {
        eph.next_solar_eclipse(jd_start, lon, lat, alt, max_days)?
    } else {
        eph.next_lunar_eclipse(jd_start, lon, lat, alt, max_days)?
    };
    Ok(json!({"ok": true, "result": info.as_ref().map(eclipse_json)}))
}

pub(crate) fn handle_star(eph: &Ephemeris, req: &Map<String, Value>) -> Result<Value, String> {
    // Only Spica is catalogued (Python's _STAR_CATALOG has no others).
    let star = req.get("star").and_then(|v| v.as_str()).unwrap_or("");
    if star != "spica" {
        return Err(format!("unknown star {star:?} (only \"spica\" is supported)"));
    }
    let lon = eph.spica_longitude(req_f64(req, "jd")?);
    Ok(json!({"ok": true, "result": lon}))
}

pub(crate) fn handle_ascendant(req: &Map<String, Value>) -> Result<Value, String> {
    let lon = ascendant_longitude(req_f64(req, "jd")?, req_f64(req, "lat")?, req_f64(req, "lon")?);
    Ok(json!({"ok": true, "result": lon}))
}

pub(crate) fn opt_jd(v: Option<f64>) -> Value {
    match v {
        Some(x) => json!(x),
        None => Value::Null,
    }
}
