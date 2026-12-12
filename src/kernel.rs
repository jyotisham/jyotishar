//! Reader/evaluator for grahachAra packed heliocentric/geocentric
//! ephemeris kernels (.npz), a Rust port of
//! `grahachara.kernels.PackedHelioKernel` (jyotisham/grahachAra).
//!
//! Stored series: Earth and Mercury..Saturn heliocentric (wrt the Sun),
//! Moon geocentric (wrt Earth), each as Chebyshev segments on the source
//! kernel's record grids, coefficients quantized to km quanta and packed
//! at variable integer widths.  Evaluation applies light-time and
//! first-order stellar aberration, matching astropy's `get_body`
//! apparent convention to a few arcsec (see ephemeris.rs rotation).

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde_json::Value;

use crate::time::J2000_JD;

const C_KM_S: f64 = 299792.458;

#[derive(Debug, Clone)]
struct ColumnMeta {
    name: String,
    degree: usize,
    component: usize,
}

#[derive(Debug, Clone)]
struct Segment {
    body: String,
    init: f64,
    intlen: f64,
    degree: usize,
    n_records: usize,
    quantum_km: f64,
    start_jd: f64,
    end_jd: f64,
    columns: Vec<ColumnMeta>,
}

pub struct PackedKernel {
    segments: HashMap<String, Vec<Segment>>,
    zip_path: std::path::PathBuf,
    col_cache: RefCell<HashMap<String, (Vec<u8>, usize)>>,
}

/// Parse one .npy entry: returns (descr, payload bytes).
fn read_npy(data: &[u8]) -> Result<(String, &[u8]), String> {
    if data.len() < 10 || &data[0..6] != b"\x93NUMPY" {
        return Err("not a .npy entry".to_string());
    }
    let version = data[6];
    let (header_len, header_start) = if version == 1 {
        (
            u16::from_le_bytes([data[8], data[9]]) as usize,
            10usize,
        )
    } else if version == 2 {
        (
            u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize,
            12usize,
        )
    } else {
        return Err(format!("unsupported .npy version {version}"));
    };
    let header = std::str::from_utf8(&data[header_start..header_start + header_len])
        .map_err(|e| e.to_string())?;
    // header looks like: {'descr': '<i2', 'fortran_order': False, 'shape': (123,), }
    let descr = header
        .split("'descr': '")
        .nth(1)
        .and_then(|s| s.split('\'').next())
        .ok_or("npy header missing descr")?
        .to_string();
    Ok((descr, &data[header_start + header_len..]))
}

fn decode_unicode_array(payload: &[u8], descr: &str) -> Result<String, String> {
    // descr like "<U1234": fixed-width UCS4 (UTF-32LE) codepoints.
    let nchars: usize = descr.trim_start_matches('<').trim_start_matches('U')
        .parse().map_err(|_| format!("bad unicode descr {descr}"))?;
    let mut units = Vec::with_capacity(payload.len() / 4);
    for chunk in payload.chunks_exact(4) {
        let cp = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if cp == 0 {
            break;
        }
        units.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
    }
    let _ = nchars;
    Ok(units.into_iter().collect())
}

fn decode_meta(payload: &[u8], descr: &str) -> Result<String, String> {
    if descr.starts_with("<U") {
        decode_unicode_array(payload, descr)
    } else {
        Err(format!("unsupported meta descr {descr}"))
    }
}

impl PackedKernel {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        let meta_bytes = {
            let mut entry = archive
                .by_name("meta.npy")
                .map_err(|e| format!("meta.npy in {}: {e}", path.display()))?;
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf).map_err(|e| e.to_string())?;
            buf
        };
        let (descr, payload) = read_npy(&meta_bytes)?;
        let meta_str = decode_meta(payload, &descr)?;
        let meta: Value = serde_json::from_str(&meta_str).map_err(|e| e.to_string())?;
        if meta.get("format").and_then(|f| f.as_str()) != Some("helio_geo_packed_v1") {
            return Err(format!(
                "{} is not a helio_geo_packed_v1 kernel (format: {:?}); build one with grahachAra's build_helio_packed_ephemeris",
                path.display(),
                meta.get("format")
            ));
        }
        let mut segments: HashMap<String, Vec<Segment>> = HashMap::new();
        for seg in meta["segments"].as_array().ok_or("meta.segments missing")? {
            let columns = seg["columns"]
                .as_array()
                .ok_or("segment columns missing")?
                .iter()
                .map(|c| ColumnMeta {
                    name: c["name"].as_str().unwrap_or_default().to_string(),
                    degree: c["degree"].as_u64().unwrap_or(0) as usize,
                    component: c["component"].as_u64().unwrap_or(0) as usize,
                })
                .collect();
            let segment = Segment {
                body: seg["body"].as_str().unwrap_or_default().to_string(),
                init: seg["init"].as_f64().unwrap_or(0.0),
                intlen: seg["intlen"].as_f64().unwrap_or(0.0),
                degree: seg["degree"].as_u64().unwrap_or(0) as usize,
                n_records: seg["n_records"].as_u64().unwrap_or(0) as usize,
                quantum_km: seg["quantum_km"].as_f64().unwrap_or(0.0),
                start_jd: seg["start_jd"].as_f64().unwrap_or(0.0),
                end_jd: seg["end_jd"].as_f64().unwrap_or(0.0),
                columns,
            };
            segments.entry(segment.body.clone()).or_default().push(segment);
        }
        for lst in segments.values_mut() {
            lst.sort_by(|a, b| a.start_jd.partial_cmp(&b.start_jd).unwrap());
        }
        Ok(Self {
            segments,
            zip_path: path.to_path_buf(),
            col_cache: RefCell::new(HashMap::new()),
        })
    }

    fn load_column(&self, col: &ColumnMeta) -> Result<(), String> {
        let file = File::open(&self.zip_path).map_err(|e| e.to_string())?;
        let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        let entry_name = format!("{}.npy", col.name);
        let mut entry = archive
            .by_name(&entry_name)
            .map_err(|e| format!("{entry_name}: {e}"))?;
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        let (descr, payload) = read_npy(&buf)?;
        let width = descr_width(&descr)?;
        self.col_cache
            .borrow_mut()
            .insert(col.name.clone(), (payload.to_vec(), width));
        Ok(())
    }

    fn eval_segment(&self, seg: &Segment, tdb: f64) -> Result<[f64; 3], String> {
        for col in &seg.columns {
            if !self.col_cache.borrow().contains_key(&col.name) {
                self.load_column(col)?;
            }
        }
        let mut index = ((tdb - J2000_JD) * 86400.0 - seg.init) / seg.intlen;
        let mut offset = index.fract() * seg.intlen;
        if offset < 0.0 {
            let f = ((tdb - J2000_JD) * 86400.0 - seg.init) / seg.intlen;
            index = f.floor();
            offset = ((tdb - J2000_JD) * 86400.0 - seg.init) - index * seg.intlen;
        }
        let mut idx = index as i64;
        if idx < 0 || idx > seg.n_records as i64 {
            return Err(format!("JD outside packed segment {}", seg.body));
        }
        if idx == seg.n_records as i64 {
            idx -= 1;
            offset += seg.intlen;
        }
        let idx = idx as usize;
        // Assemble coefficients (degree+1, 3), lowest degree first as stored.
        let mut coeffs = vec![[0.0f64; 3]; seg.degree + 1];
        {
            let cache = self.col_cache.borrow();
            for col in &seg.columns {
                let (raw, width) = cache.get(&col.name).unwrap();
                coeffs[col.degree][col.component] =
                    decode_int_at(raw, *width, idx) as f64 * seg.quantum_km;
            }
        }
        // Clenshaw evaluation, highest degree first.
        let s = 2.0 * offset / seg.intlen - 1.0;
        let s2 = 2.0 * s;
        let mut w0 = [0.0f64; 3];
        let mut w1 = [0.0f64; 3];
        let mut it = coeffs.iter().rev();
        let _ = it.next(); // highest-degree coefficient handled in final combination below
        // Standard Clenshaw recurrence over degrees high->low:
        // coeffs_rev[k] corresponds to degree (degree-k).
        let rev: Vec<[f64; 3]> = coeffs.iter().rev().cloned().collect();
        for coefficient in &rev[..rev.len().saturating_sub(1)] {
            let w2 = w1;
            w1 = w0;
            for c in 0..3 {
                w0[c] = coefficient[c] + (s2 * w1[c] - w2[c]);
            }
        }
        let mut out = [0.0f64; 3];
        for c in 0..3 {
            out[c] = rev[rev.len() - 1][c] + (s * w0[c] - w1[c]);
        }
        Ok(out)
    }

    fn eval_body(&self, body: &str, tdb: f64) -> Result<[f64; 3], String> {
        let segs = self
            .segments
            .get(body)
            .ok_or_else(|| format!("no packed segment for body {body}"))?;
        for seg in segs {
            if tdb >= seg.start_jd && tdb <= seg.end_jd {
                return self.eval_segment(seg, tdb);
            }
        }
        Err(format!("JD outside packed segments for {body}"))
    }

    /// Stored heliocentric series (Earth/planets); for Moon, geocentric + Earth heliocentric.
    pub fn heliocentric_km(&self, body: &str, tdb: f64) -> Result<[f64; 3], String> {
        if body == "moon" {
            let g = self.eval_body("moon", tdb)?;
            let e = self.eval_body("earth", tdb)?;
            return Ok([g[0] + e[0], g[1] + e[1], g[2] + e[2]]);
        }
        self.eval_body(body, tdb)
    }

    /// Geometric (same-time) geocentric equatorial J2000, km.
    pub fn geocentric_km(&self, body: &str, tdb: f64) -> Result<[f64; 3], String> {
        if body == "sun" {
            let e = self.eval_body("earth", tdb)?;
            return Ok([-e[0], -e[1], -e[2]]);
        }
        if body == "moon" {
            return self.eval_body("moon", tdb);
        }
        let b = self.eval_body(body, tdb)?;
        let e = self.eval_body("earth", tdb)?;
        Ok([b[0] - e[0], b[1] - e[1], b[2] - e[2]])
    }

    /// Apparent (light-time + first-order aberration) geocentric
    /// equatorial J2000, km.  Port of grahachara's
    /// PackedHelioKernel.geocentric_apparent_equatorial_km (Sun's
    /// barycentric-motion terms neglected, <0.01 arcsec).
    pub fn geocentric_apparent_equatorial_km(
        &self,
        body: &str,
        tdb: f64,
    ) -> Result<[f64; 3], String> {
        let earth_t = self.eval_body("earth", tdb)?;
        let dt_days = 0.5 / 86400.0;
        let e_p = self.eval_body("earth", tdb + dt_days)?;
        let e_m = self.eval_body("earth", tdb - dt_days)?;
        let earth_vel = [e_p[0] - e_m[0], e_p[1] - e_m[1], e_p[2] - e_m[2]]; // km in 1.0 s
        let geo_ret = if body == "sun" {
            [-earth_t[0], -earth_t[1], -earth_t[2]]
        } else if body == "moon" {
            let g = self.geocentric_km("moon", tdb)?;
            let dist = norm3(g);
            let lt_sec = dist / C_KM_S;
            let gm = self.eval_body("moon", tdb - lt_sec / 86400.0)?;
            [
                gm[0] - earth_vel[0] * lt_sec,
                gm[1] - earth_vel[1] * lt_sec,
                gm[2] - earth_vel[2] * lt_sec,
            ]
        } else {
            let g = self.geocentric_km(body, tdb)?;
            let dist = norm3(g);
            let lt_sec = dist / C_KM_S;
            let b_ret = self.eval_body(body, tdb - lt_sec / 86400.0)?;
            [b_ret[0] - earth_t[0], b_ret[1] - earth_t[1], b_ret[2] - earth_t[2]]
        };
        Ok(apparent(geo_ret, earth_vel))
    }
}

fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn apparent(geo_ret: [f64; 3], earth_vel: [f64; 3]) -> [f64; 3] {
    let dist = norm3(geo_ret);
    let unit = [geo_ret[0] / dist, geo_ret[1] / dist, geo_ret[2] / dist];
    let beta = [
        earth_vel[0] / C_KM_S,
        earth_vel[1] / C_KM_S,
        earth_vel[2] / C_KM_S,
    ];
    let dot = unit[0] * beta[0] + unit[1] * beta[1] + unit[2] * beta[2];
    let mut app = [
        unit[0] + beta[0] - dot * unit[0],
        unit[1] + beta[1] - dot * unit[1],
        unit[2] + beta[2] - dot * unit[2],
    ];
    let n = norm3(app);
    for c in app.iter_mut() {
        *c = *c / n * dist;
    }
    app
}

fn descr_width(descr: &str) -> Result<usize, String> {
    let d = descr.trim_start_matches('<').trim_start_matches('|');
    match d {
        "i1" => Ok(1),
        "i2" => Ok(2),
        "i4" => Ok(4),
        "i8" => Ok(8),
        _ => Err(format!("unsupported npy descr {descr}")),
    }
}

fn decode_int_at(raw: &[u8], width: usize, idx: usize) -> i64 {
    let s = &raw[idx * width..(idx + 1) * width];
    match width {
        1 => s[0] as i8 as i64,
        2 => i16::from_le_bytes([s[0], s[1]]) as i64,
        4 => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as i64,
        _ => i64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]),
    }
}

/// Default kernel search locations (same convention as jyotisha's backend).
pub fn default_kernel_path() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("JYOTISHAR_KERNEL") {
        let pb = std::path::PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    let home = std::env::var_os("HOME")?;
    for cand in [
        ".cache/jyotisha/de441_helio_packed.npz",
        "Documents/jyotisha/de441_helio_packed.npz",
    ] {
        let pb = std::path::PathBuf::from(&home).join(cand);
        if pb.is_file() {
            return Some(pb);
        }
    }
    None
}
