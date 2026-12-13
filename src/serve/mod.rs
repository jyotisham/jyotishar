//! JSON-lines serve protocol: a long-lived process that Python (or any
//! other client) drives as a fast computation backend.
//!
//! One JSON object per line on stdin, one JSON object per line on stdout.
//! Kernel is loaded once at startup.  Requests:
//!
//!   {"op":"daily","date":"2019-01-01","lat":13.09,"lon":80.27,
//!    "tz_offset":5.5,"ayanamsha":"chitra","lunar":"amaanta"}
//!     -> {"ok":true,"day":{...}}   (single day, no previous-day context)
//!
//!   {"op":"range","start":"2019-01-01","end":"2019-03-31", ...geo...,
//!    "rules_dir":"<adyatithi data dir>","festivals":true,
//!    "seed_festivals":{"2019-03-04":["mahAzivarAtriH"]},
//!    "festivals_solar":true}   (also run the Solar assigner; vaara runs
//!                              whenever festivals:true, solar on top of it)
//!     -> {"ok":true,"days":[...],"festivals":{"2019-01-01":{"id":[s,e]}}}
//!     Range runs the two prior-padding days Python uses, chains each
//!     day off its predecessor, and (if requested) runs the ported
//!     Vaara festival assigner.  `seed_festivals` pre-populates the
//!     collection (e.g. with mahAzivarAtriH dates from the not-yet-ported
//!     tithi assigner) before the vaara assigner runs.
//!
//! Ephemeris ops (the jyotisha ephemeris.py surface):
//!   {"op":"ecliptic","body":"moon","jd":...,"topo":[lon,lat,alt]|null}
//!     -> {"ok":true,"result":[lon_deg,lat_deg,dist_km]}
//!        (or "bodies":[...] -> {"results":{body:[...]}} in one round-trip)
//!   {"op":"equatorial","body":...,"jd":...,"topo":...} -> {"result":[ra,dec]}
//!   {"op":"altaz","body":...,"jd":...,"lon":...,"lat":...,"alt":0}
//!     -> {"result":[alt_deg,az_deg]}
//!   {"op":"rise"|"set","body":...,"jd_start":...,"lon":...,"lat":...}
//!     -> {"result":[jd,az_deg]}  (jd 0.0 if none within 3 days)
//!   {"op":"ascendant","jd":...,"lat":...,"lon":...} -> {"result":lon_deg}
//!   {"op":"phenomena","body":...,"jd":...,"topo":...}
//!     -> {"result":[elongation_deg,diameter_deg,magnitude]}
//!   {"op":"solar_eclipse"|"lunar_eclipse","jd_start":...,"lon":...,
//!    "lat":...,"alt":0,"max_search_days":1830}
//!     -> {"result":{...EclipseInfo fields...}|null}
//!
//! Errors: {"ok":false,"error":"..."} (process stays alive).
//! ayanamsha: "chitra" (default) | "lahiri" | "ashvini" | "none"
//! lunar:     "amaanta" (default) | "purnimanta" | "full_moon"
//!             ("solstice" is recognised but not yet ported -> error)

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

/// Process-level caches: rule loading parses ~1754 TOML files and
/// must not repeat on every range request in a long-lived serve.
static RULES_CACHE: OnceLock<Mutex<HashMap<(String, bool), Arc<Vec<festival::Rule>>>>> =
    OnceLock::new();
static NAMES_CACHE: OnceLock<Mutex<HashMap<String, Arc<HashSet<String>>>>> = OnceLock::new();

pub(crate) fn load_rules_cached(dirs: &[String], julian_to_gregorian: bool) -> Result<Arc<Vec<festival::Rule>>, String> {
    let key = (dirs.join("|"), julian_to_gregorian);
    let cache = RULES_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap().get(&key) {
        return Ok(hit.clone());
    }
    let loaded = Arc::new(festival::load_rules(dirs, julian_to_gregorian)?);
    cache.lock().unwrap().insert(key, loaded.clone());
    Ok(loaded)
}

pub(crate) fn load_rule_names_cached(dirs: &[String]) -> Arc<HashSet<String>> {
    let key = dirs.join("|");
    let cache = NAMES_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap().get(&key) {
        return hit.clone();
    }
    let mut names = HashSet::new();
    for d in dirs {
        names.extend(festival::load_rule_names(Path::new(d)));
    }
    let loaded = Arc::new(names);
    cache.lock().unwrap().insert(key, loaded.clone());
    loaded
}

use daily_ops::{handle_daily, handle_range};
use ephemeris_ops::{
    handle_altaz, handle_ascendant, handle_eclipse, handle_ecliptic,
    handle_equatorial, handle_phenomena, handle_rise_set, handle_star,
};

pub mod daily_ops;
pub mod ephemeris_ops;

pub fn handle_request(eph: &Ephemeris, line: &str) -> Value {
    let req: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return json!({"ok": false, "error": format!("bad JSON: {e}")}),
    };
    let Some(req) = req.as_object() else {
        return json!({"ok": false, "error": "request must be a JSON object"});
    };
    let result = match req.get("op").and_then(|v| v.as_str()).unwrap_or("") {
        "daily" => handle_daily(eph, req),
        "range" => handle_range(eph, req),
        "ecliptic" => handle_ecliptic(eph, req),
        "equatorial" => handle_equatorial(eph, req),
        "altaz" => handle_altaz(eph, req),
        "rise" => handle_rise_set(eph, req, true),
        "set" => handle_rise_set(eph, req, false),
        "ascendant" => handle_ascendant(req),
        "phenomena" => handle_phenomena(eph, req),
        "star" => handle_star(eph, req),
        "solar_eclipse" => handle_eclipse(eph, req, true),
        "lunar_eclipse" => handle_eclipse(eph, req, false),
        "ping" => return json!({"ok": true, "pong": true}),
        other => Err(format!(
            "unknown op {other:?} (want daily|range|ecliptic|equatorial|altaz|rise|set|ascendant|phenomena|star|solar_eclipse|lunar_eclipse|ping)"
        )),
    };
    match result {
        Ok(v) => v,
        Err(e) => json!({"ok": false, "error": e}),
    }
}

/// Run the serve loop until stdin closes.  Kernel is opened once.
pub fn run_serve(kernel_path: Option<&Path>) -> Result<(), String> {
    let kernel = match kernel_path {
        Some(p) => PackedKernel::open(p)?,
        None => match crate::kernel::default_kernel_path() {
            Some(p) => PackedKernel::open(&p)?,
            None => {
                return Err(
                    "no kernel found: pass --kernel or set JYOTISHAR_KERNEL".to_string()
                )
            }
        },
    };
    let eph = Ephemeris::new(kernel);
    let stdin = std::io::stdin();
    let mut stdout = std::io::BufWriter::new(std::io::stdout().lock());
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let resp = handle_request(&eph, &line);
        writeln!(stdout, "{resp}").map_err(|e| e.to_string())?;
        stdout.flush().map_err(|e| e.to_string())?;
    }
    Ok(())
}
