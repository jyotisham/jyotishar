//! Body positions of date, observer geometry, rise/set.
//!
//! Longitudes/latitudes are ecliptic of date (tropical), matching the
//! Python jyotisha backend (astropy GeocentricTrueEcliptic / Swiss
//! calc_ut conventions) to within a few arcsec for modern dates: the
//! J2000-equatorial -> ecliptic-of-date rotation here uses general
//! precession in longitude (Lieske) + principal nutation terms and a
//! mean-obliquity tilt correction, rather than a full ERFA
//! precession-nutation matrix.

use crate::kernel::PackedKernel;
use crate::time::*;

pub const EPS_J2000_DEG: f64 = 23.43929111111111;
const C_KM_S: f64 = 299792.458;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Body {
    Sun,
    Moon,
    Mercury,
    Venus,
    Mars,
    Jupiter,
    Saturn,
    Rahu,
    Ketu,
}

impl Body {
    pub fn kernel_name(&self) -> Option<&'static str> {
        Some(match self {
            Body::Sun => "sun",
            Body::Moon => "moon",
            Body::Mercury => "mercury",
            Body::Venus => "venus",
            Body::Mars => "mars",
            Body::Jupiter => "jupiter",
            Body::Saturn => "saturn",
            Body::Rahu | Body::Ketu => return None,
        })
    }
    pub fn all_grahas() -> [Body; 9] {
        [
            Body::Sun,
            Body::Moon,
            Body::Mercury,
            Body::Venus,
            Body::Mars,
            Body::Jupiter,
            Body::Saturn,
            Body::Rahu,
            Body::Ketu,
        ]
    }
}

/// TT - UTC in seconds (leap-second table from 1972; Morrison-Stephenson
/// parabola before that).  Accuracy: exact (to the second) after 1972;
/// minutes-level in deep antiquity (documented limitation of this port).
pub fn delta_t_seconds(jd_utc: f64) -> f64 {
    // (effective-from Gregorian date, TT-UTC seconds after that date)
    const LEAPS: &[(i64, i64, i64, f64)] = &[
        (2017, 1, 1, 69.184),
        (2015, 7, 1, 68.184),
        (2012, 7, 1, 67.184),
        (2009, 1, 1, 66.184),
        (2006, 1, 1, 65.184),
        (1999, 1, 1, 63.184),
        (1997, 7, 1, 62.184),
        (1994, 7, 1, 61.184),
        (1993, 7, 1, 60.184),
        (1992, 7, 1, 59.184),
        (1990, 1, 1, 58.184),
        (1988, 1, 1, 56.184),
        (1983, 7, 1, 54.184),
        (1982, 7, 1, 53.184),
        (1981, 7, 1, 52.184),
        (1980, 1, 1, 51.184),
        (1973, 1, 1, 44.184),
        (1972, 7, 1, 42.184),
    ];
    for &(y, m, d, off) in LEAPS {
        if jd_utc >= gregorian_to_jd(y, m, d, 0.0) {
            return off;
        }
    }
    let (year, _, _, hour) = jd_to_gregorian(jd_utc);
    let y_frac = year as f64 + (hour - 12.0) / 8766.0;
    let u = (y_frac - 1820.0) / 100.0;
    -20.0 + 32.0 * u * u
}

pub fn utc_jd_to_tdb_jd(jd_utc: f64) -> f64 {
    jd_utc + delta_t_seconds(jd_utc) / 86400.0
}

/// Rotate an equatorial J2000 vector to ecliptic-of-date cartesian.
pub fn equatorial_j2000_to_ecliptic_of_date(v: [f64; 3], jd: f64) -> [f64; 3] {
    // 1. Equatorial J2000 -> ecliptic J2000: rotation about x by -eps0 in
    //    (y' = cos*y + sin*z; z' = -sin*y + cos*z) convention (matches
    //    Python backend's equatorial->ecliptic rotation).
    let eps0 = EPS_J2000_DEG.to_radians();
    let x1 = v[0];
    let y1 = eps0.cos() * v[1] + eps0.sin() * v[2];
    let z1 = -eps0.sin() * v[1] + eps0.cos() * v[2];
    // 2. Tilt by mean-obliquity change since J2000 (rotation about x by
    //    -(eps_mean - eps0) in the same convention: y' = cos*d*y + sin*d*z
    //    with d = eps_mean - eps0... see module docs; sign validated
    //    against Python reference values in tests).
    let tilt = (mean_obliquity_deg(jd) - EPS_J2000_DEG).to_radians();
    let y2 = tilt.cos() * y1 + tilt.sin() * z1;
    let z2 = -tilt.sin() * y1 + tilt.cos() * z1;
    // 3. General precession + nutation in longitude (rotation about z).
    let psi = (general_precession_deg(jd) + nutation_longitude_deg(jd)).to_radians();
    let x3 = psi.cos() * x1 - psi.sin() * y2;
    let y3 = psi.sin() * x1 + psi.cos() * y2;
    [x3, y3, z2]
}

/// Rotate ecliptic-of-date cartesian to equatorial-of-date (mean) cartesian.
pub fn ecliptic_of_date_to_equatorial(v: [f64; 3], jd: f64) -> [f64; 3] {
    let eps = mean_obliquity_deg(jd).to_radians();
    [
        v[0],
        eps.cos() * v[1] - eps.sin() * v[2],
        eps.sin() * v[1] + eps.cos() * v[2],
    ]
}

pub fn cartesian_to_lon_lat_dist(v: [f64; 3]) -> (f64, f64, f64) {
    let dist = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let lon = degnorm(v[1].atan2(v[0]).to_degrees());
    let lat = (v[2] / dist).asin().to_degrees();
    (lon, lat, dist)
}

/// Observer geocentric position (km) in ecliptic-of-date coordinates.
/// Port of the Python backend's observer_offset_ecliptic_km (WGS84).
pub fn observer_offset_ecliptic_km(jd: f64, lon_deg: f64, lat_deg: f64, alt_m: f64) -> [f64; 3] {
    let (lat_gc, radius) = geocentric_lat_radius_km(lat_deg, alt_m);
    let theta = lst_deg(jd, lon_deg).to_radians();
    let phi = lat_gc.to_radians();
    let x_eq = radius * phi.cos() * theta.cos();
    let y_eq = radius * phi.cos() * theta.sin();
    let z_eq = radius * phi.sin();
    let eps = mean_obliquity_deg(jd).to_radians();
    [
        x_eq,
        eps.cos() * y_eq + eps.sin() * z_eq,
        -eps.sin() * y_eq + eps.cos() * z_eq,
    ]
}

fn geocentric_lat_radius_km(lat_deg: f64, alt_m: f64) -> (f64, f64) {
    const A: f64 = 6378.137;
    const F: f64 = 1.0 / 298.257223563;
    let phi = lat_deg.to_radians();
    let e2 = F * (2.0 - F);
    let sin_phi = phi.sin();
    let n = A / (1.0 - e2 * sin_phi * sin_phi).sqrt();
    let alt_km = alt_m / 1000.0;
    let p = (n + alt_km) * phi.cos();
    let z = (n * (1.0 - e2) + alt_km) * sin_phi;
    (z.atan2(p).to_degrees(), p.hypot(z))
}

pub struct Ephemeris {
    kernel: PackedKernel,
}

impl Ephemeris {
    pub fn new(kernel: PackedKernel) -> Self {
        Self { kernel }
    }

    pub fn open_default() -> Result<Self, String> {
        let path = crate::kernel::default_kernel_path()
            .ok_or("no packed kernel found (set JYOTISHAR_KERNEL or install ~/.cache/jyotisha/de441_helio_packed.npz via grahachAra)")?;
        Ok(Self {
            kernel: PackedKernel::open(&path)?,
        })
    }

    /// Apparent geocentric ecliptic-of-date cartesian (km), geocentric
    /// (topo=None) or topocentric from topo=(lon_east, lat_geodetic, alt_m).
    /// Rahu/Ketu are directions (mean node) scaled to the Moon's distance
    /// and are not parallax-shifted (matching the Python backend).
    pub fn ecliptic_cartesian(
        &self,
        body: Body,
        jd_utc: f64,
        topo: Option<(f64, f64, f64)>,
    ) -> Result<[f64; 3], String> {
        if body == Body::Rahu || body == Body::Ketu {
            let mut lon = moon_mean_node_longitude(jd_utc);
            if body == Body::Ketu {
                lon = degnorm(lon + 180.0);
            }
            let tdb = utc_jd_to_tdb_jd(jd_utc);
            let md = norm3(self.kernel.geocentric_apparent_equatorial_km("moon", tdb)?);
            let r = lon.to_radians();
            return Ok([md * r.cos(), md * r.sin(), 0.0]);
        }
        let name = body.kernel_name().unwrap();
        let tdb = utc_jd_to_tdb_jd(jd_utc);
        let eq = self.kernel.geocentric_apparent_equatorial_km(name, tdb)?;
        let mut cart = equatorial_j2000_to_ecliptic_of_date(eq, jd_utc);
        if let Some((lon_e, lat_e, alt_m)) = topo {
            let obs = observer_offset_ecliptic_km(jd_utc, lon_e, lat_e, alt_m);
            cart = [cart[0] - obs[0], cart[1] - obs[1], cart[2] - obs[2]];
        }
        Ok(cart)
    }

    pub fn ecliptic_lon_lat_dist(
        &self,
        body: Body,
        jd_utc: f64,
        topo: Option<(f64, f64, f64)>,
    ) -> Result<(f64, f64, f64), String> {
        if body == Body::Rahu || body == Body::Ketu {
            let mut lon = moon_mean_node_longitude(jd_utc);
            if body == Body::Ketu {
                lon = degnorm(lon + 180.0);
            }
            let tdb = utc_jd_to_tdb_jd(jd_utc);
            let md = norm3(self.kernel.geocentric_apparent_equatorial_km("moon", tdb)?);
            return Ok((lon, 0.0, md));
        }
        let cart = self.ecliptic_cartesian(body, jd_utc, topo)?;
        Ok(cartesian_to_lon_lat_dist(cart))
    }

    pub fn longitude(&self, body: Body, jd_utc: f64) -> Result<f64, String> {
        Ok(self.ecliptic_lon_lat_dist(body, jd_utc, None)?.0)
    }

    /// Sidereal longitude (ayanamsha-corrected) helper is in zodiac.rs;
    /// here: tropical longitude of date.
    pub fn altitude_azimuth(
        &self,
        body: Body,
        jd_utc: f64,
        lon_deg: f64,
        lat_deg: f64,
        alt_m: f64,
    ) -> Result<(f64, f64), String> {
        let cart = self.ecliptic_cartesian(body, jd_utc, Some((lon_deg, lat_deg, alt_m)))?;
        let eq = ecliptic_of_date_to_equatorial(cart, jd_utc);
        let dist = norm3(eq);
        if dist == 0.0 {
            return Ok((0.0, 0.0));
        }
        let ra = eq[1].atan2(eq[0]);
        let ha = lst_deg(jd_utc, lon_deg).to_radians() - ra;
        let dec = (eq[2] / dist).asin();
        let phi = lat_deg.to_radians();
        let sin_alt = dec.sin() * phi.sin() + dec.cos() * phi.cos() * ha.cos();
        let alt = sin_alt.clamp(-1.0, 1.0).asin();
        let north = dec.sin() * phi.cos() - dec.cos() * ha.cos() * phi.sin();
        let east = -dec.cos() * ha.sin();
        let az = degnorm(east.atan2(north).to_degrees());
        Ok((alt.to_degrees(), az))
    }

    fn altitude(&self, body: Body, jd: f64, lon: f64, lat: f64, alt_m: f64) -> f64 {
        self.altitude_azimuth(body, jd, lon, lat, alt_m)
            .map(|(a, _)| a)
            .unwrap_or(0.0)
    }

    /// Next rise (rising=true) or set at/after jd_start; (0.0, 0.0) if
    /// none within 3 days (mirroring swisseph rise_trans returning 0).
    pub fn find_rise_set(
        &self,
        body: Body,
        jd_start: f64,
        lon_deg: f64,
        lat_deg: f64,
        alt_m: f64,
        rising: bool,
    ) -> Result<(f64, f64), String> {
        let step = 0.02;
        let jd_limit = jd_start + 3.0;
        let mut jd_prev = jd_start;
        let mut alt_prev = self.altitude(body, jd_prev, lon_deg, lat_deg, alt_m);
        let mut jd = jd_start;
        while jd < jd_limit {
            let jd_next = (jd + step).min(jd_limit);
            let alt_next = self.altitude(body, jd_next, lon_deg, lat_deg, alt_m);
            let crossed_up = alt_prev < 0.0 && alt_next >= 0.0;
            let crossed_down = alt_prev > 0.0 && alt_next <= 0.0;
            if (rising && crossed_up) || (!rising && crossed_down) {
                let mut lo = jd;
                let mut hi = jd_next;
                let mut flo = self.altitude(body, lo, lon_deg, lat_deg, alt_m);
                for _ in 0..80 {
                    let mid = 0.5 * (lo + hi);
                    let fm = self.altitude(body, mid, lon_deg, lat_deg, alt_m);
                    if (flo < 0.0) == (fm < 0.0) {
                        lo = mid;
                        flo = fm;
                    } else {
                        hi = mid;
                    }
                    if hi - lo < 1e-10 {
                        break;
                    }
                }
                let jd_cross = 0.5 * (lo + hi);
                let az = self.altitude_azimuth(body, jd_cross, lon_deg, lat_deg, alt_m)?.1;
                return Ok((jd_cross, az));
            }
            jd_prev = jd_next;
            alt_prev = alt_next;
            jd = jd_next;
            let _ = jd_prev;
        }
        Ok((0.0, 0.0))
    }

    pub fn find_rise(
        &self,
        body: Body,
        jd_start: f64,
        lon_deg: f64,
        lat_deg: f64,
        alt_m: f64,
    ) -> Result<(f64, f64), String> {
        self.find_rise_set(body, jd_start, lon_deg, lat_deg, alt_m, true)
    }

    pub fn find_set(
        &self,
        body: Body,
        jd_start: f64,
        lon_deg: f64,
        lat_deg: f64,
        alt_m: f64,
    ) -> Result<(f64, f64), String> {
        self.find_rise_set(body, jd_start, lon_deg, lat_deg, alt_m, false)
    }

    /// Tropical ecliptic longitude of Spica (J2000 Hipparcos astrometry +
    /// proper motion, rotated to ecliptic of date).  Only Spica is needed
    /// (for the Chitra-180 ayanamsha).
    pub fn spica_longitude(&self, jd_utc: f64) -> f64 {
        // RA 13h25m11.57937s, Dec -11deg09'40.7501",
        // pmRA*cosDec -42.35 mas/yr, pmDec -30.67 mas/yr.
        let ra0: f64 = 15.0 * (13.0 + 25.0 / 60.0 + 11.57937 / 3600.0);
        let dec0: f64 = -(11.0 + 9.0 / 60.0 + 40.7501 / 3600.0);
        let dt_years = (jd_utc - J2000_JD) / 365.25;
        let ra = ra0 + (-42.35 / dec0.to_radians().cos()) * dt_years / 3.6e6;
        let dec = dec0 + (-30.67) * dt_years / 3.6e6;
        let (ra_r, dec_r) = (ra.to_radians(), dec.to_radians());
        let v = [dec_r.cos() * ra_r.cos(), dec_r.cos() * ra_r.sin(), dec_r.sin()];
        let ecl = equatorial_j2000_to_ecliptic_of_date(v, jd_utc);
        degnorm(ecl[1].atan2(ecl[0]).to_degrees())
    }

    /// Phenomena (elongation_deg, diameter_deg, magnitude), port of
    /// Python's get_phenomena (Mallama & Hilton 2018 magnitudes, as in
    /// Swiss pheno_ut).  Rahu/Ketu have no magnitude formula -> error,
    /// as in Python (_magnitude raises ValueError).
    pub fn phenomena(
        &self,
        body: Body,
        jd_utc: f64,
        topo: Option<(f64, f64, f64)>,
    ) -> Result<(f64, f64, f64), String> {
        let b = self.ecliptic_cartesian(body, jd_utc, topo)?;
        let s = self.ecliptic_cartesian(Body::Sun, jd_utc, topo)?;
        let dist_body = norm3(b);
        let dist_sun = norm3(s);
        let cos_elong = (b[0] * s[0] + b[1] * s[1] + b[2] * s[2]) / (dist_body * dist_sun);
        let elongation = cos_elong.clamp(-1.0, 1.0).acos().to_degrees();
        let radius = body_radius_km(body).ok_or("no radius for body")?;
        let diameter = (2.0 * (radius / dist_body)).asin().to_degrees();
        let magnitude = self.magnitude(body, jd_utc, topo, &b, &s)?;
        Ok((elongation, diameter, magnitude))
    }

    fn phase_angle_deg(
        &self,
        b: [f64; 3],
        s: [f64; 3],
    ) -> f64 {
        let to_sun = [s[0] - b[0], s[1] - b[1], s[2] - b[2]];
        let to_obs = [-b[0], -b[1], -b[2]];
        let ns = norm3(to_sun);
        let no = norm3(to_obs);
        let cosang =
            (to_sun[0] * to_obs[0] + to_sun[1] * to_obs[1] + to_sun[2] * to_obs[2]) / (ns * no);
        cosang.clamp(-1.0, 1.0).acos().to_degrees()
    }

    fn magnitude(
        &self,
        body: Body,
        jd_utc: f64,
        topo: Option<(f64, f64, f64)>,
        b: &[f64; 3],
        s: &[f64; 3],
    ) -> Result<f64, String> {
        if body == Body::Sun {
            return Ok(-26.74);
        }
        const AU_KM: f64 = 149597870.7;
        let r_au = norm3([s[0] - b[0], s[1] - b[1], s[2] - b[2]]) / AU_KM;
        let delta_au = norm3(*b) / AU_KM;
        let x = 5.0 * (r_au * delta_au).log10();
        let a = self.phase_angle_deg(*b, *s);
        Ok(match body {
            Body::Mercury => {
                x - 0.613 + 6.3280e-2 * a - 1.6336e-3 * a.powi(2) + 3.3644e-5 * a.powi(3)
                    - 3.4265e-7 * a.powi(4) + 1.6893e-9 * a.powi(5) - 3.0334e-12 * a.powi(6)
            }
            Body::Venus => {
                if a <= 163.7 {
                    x - 4.384 - 1.044e-3 * a + 3.687e-4 * a.powi(2) - 2.814e-6 * a.powi(3)
                        + 8.938e-9 * a.powi(4)
                } else {
                    x + 236.05828 - 2.81914 * a + 8.39034e-3 * a.powi(2)
                }
            }
            Body::Mars => {
                if a <= 50.0 {
                    x - 1.601 + 2.267e-2 * a - 1.302e-4 * a.powi(2)
                } else {
                    x - 0.367 - 0.02573 * a + 3.445e-4 * a.powi(2)
                }
            }
            Body::Jupiter => {
                if a <= 12.0 {
                    x - 9.395 - 3.7e-4 * a + 6.16e-4 * a.powi(2)
                } else {
                    let q = a / 180.0;
                    x - 9.428
                        - 2.5 * (1.0 - 1.507 * q - 0.363 * q.powi(2) - 0.062 * q.powi(3)
                            + 2.809 * q.powi(4) - 1.876 * q.powi(5))
                        .log10()
                }
            }
            Body::Saturn => {
                let beta = self.saturn_ring_beta_deg(jd_utc, topo)?;
                let sin_beta = beta.to_radians().sin();
                x - 8.914 - 1.825 * sin_beta + 0.026 * a - 0.378 * sin_beta * (-2.25 * a).exp()
            }
            Body::Moon => -12.73 + 0.026 * a + 4e-5 * a * a,
            _ => return Err(format!("no magnitude formula for {body:?}")),
        })
    }

    fn saturn_ring_beta_deg(
        &self,
        jd_utc: f64,
        topo: Option<(f64, f64, f64)>,
    ) -> Result<f64, String> {
        // Saturn's north pole in ICRF equatorial coordinates (unit vector).
        const SATURN_POLE_EQ_J2000: [f64; 3] = [0.08547883, 0.07323576, 0.99364475];
        let sat = self.ecliptic_cartesian(Body::Saturn, jd_utc, None)?;
        let sun = self.ecliptic_cartesian(Body::Sun, jd_utc, None)?;
        let obs = match topo {
            Some((lon_e, lat_e, alt_m)) => observer_offset_ecliptic_km(jd_utc, lon_e, lat_e, alt_m),
            None => [0.0, 0.0, 0.0],
        };
        let planetocentric_lat = |from_saturn: [f64; 3]| -> f64 {
            let eq = ecliptic_of_date_dir_to_equatorial_j2000(from_saturn, jd_utc);
            let n = norm3(eq);
            let sin_beta = (SATURN_POLE_EQ_J2000[0] * eq[0]
                + SATURN_POLE_EQ_J2000[1] * eq[1]
                + SATURN_POLE_EQ_J2000[2] * eq[2])
                / n;
            sin_beta.clamp(-1.0, 1.0).asin().to_degrees()
        };
        let to_obs = [obs[0] - sat[0], obs[1] - sat[1], obs[2] - sat[2]];
        let to_sun = [sun[0] - sat[0], sun[1] - sat[1], sun[2] - sat[2]];
        Ok((planetocentric_lat(to_obs).abs() + planetocentric_lat(to_sun).abs()) / 2.0)
    }
}

/// Volumetric-mean body radii (km), same table as Python's
/// BODY_RADIUS_KM.
pub fn body_radius_km(body: Body) -> Option<f64> {
    Some(match body {
        Body::Sun => 695700.0,
        Body::Moon => 1737.4,
        Body::Mercury => 2439.4,
        Body::Venus => 6051.8,
        Body::Mars => 3389.5,
        Body::Jupiter => 69911.0,
        Body::Saturn => 58232.0,
        Body::Rahu | Body::Ketu => return None,
    })
}

fn general_precession_deg(jd: f64) -> f64 {
    // Lieske general precession in longitude since J2000, degrees.
    let t = (jd - J2000_JD) / 36525.0;
    (5029.0966 * t + 1.11113 * t * t - 0.000185 * t.powi(3)) / 3600.0
}

fn ecliptic_of_date_dir_to_equatorial_j2000(vec: [f64; 3], jd: f64) -> [f64; 3] {
    let psi = general_precession_deg(jd).to_radians();
    let (x, y, z) = (vec[0], vec[1], vec[2]);
    let x1 = psi.cos() * x + psi.sin() * y;
    let y1 = -psi.sin() * x + psi.cos() * y;
    let eps = EPS_J2000_DEG.to_radians();
    [
        x1,
        eps.cos() * y1 - eps.sin() * z,
        eps.sin() * y1 + eps.cos() * z,
    ]
}

pub fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// Ascendant (lagna) tropical longitude, port of the Python backend's
/// ascendant formula (agrees with Swiss houses_ex to ~20 arcsec).
pub fn ascendant_longitude(jd: f64, latitude_deg: f64, longitude_deg: f64) -> f64 {
    let theta = lst_deg(jd, longitude_deg).to_radians();
    let eps = mean_obliquity_deg(jd).to_radians();
    let phi = latitude_deg.to_radians();
    let lam = theta.cos().atan2(-theta.sin() * eps.cos() - phi.tan() * eps.sin());
    degnorm(lam.to_degrees())
}

pub fn equatorial_ra_dec_from_ecliptic_lon_lat(
    lon_deg: f64,
    lat_deg: f64,
    jd: f64,
) -> (f64, f64) {
    let lon = lon_deg.to_radians();
    let lat = lat_deg.to_radians();
    let v = [
        lat.cos() * lon.cos(),
        lat.cos() * lon.sin(),
        lat.sin(),
    ];
    let eq = ecliptic_of_date_to_equatorial(v, jd);
    (
        degnorm(eq[1].atan2(eq[0]).to_degrees()),
        (eq[2] / norm3(eq)).asin().to_degrees(),
    )
}

#[allow(dead_code)]
fn _unused(_c: f64) {
    let _ = C_KM_S;
}
