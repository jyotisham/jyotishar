//! Calendar, sidereal time, obliquity, nutation and node formulae.
//! Julian days are UTC throughout (matching the Python jyotisha backend).

pub const J2000_JD: f64 = 2451545.0;

pub fn degnorm(deg: f64) -> f64 {
    deg.rem_euclid(360.0)
}

pub fn wrap180(deg: f64) -> f64 {
    (deg + 180.0).rem_euclid(360.0) - 180.0
}

/// Julian day (UT) of a proleptic Gregorian date/time (Fliegel-Van Flandern).
pub fn gregorian_to_jd(year: i64, month: i64, day: i64, hour: f64) -> f64 {
    let a = (14 - month).div_euclid(12);
    let y = year + 4800 - a;
    let m = month + 12 * a - 3;
    let jdn = day + (153 * m + 2) / 5 + 365 * y + y / 4 - y / 100 + y / 400 - 32045;
    jdn as f64 - 0.5 + hour / 24.0
}

/// Gregorian (year, month, day, fractional hour of day) for a Julian day.
/// Inverse of gregorian_to_jd (Fliegel-Van Flandern).
pub fn jd_to_gregorian(jd: f64) -> (i64, i64, i64, f64) {
    let jdn = (jd + 0.5).floor() as i64;
    let hour = (jd + 0.5 - jdn as f64) * 24.0;
    let l = jdn + 68569;
    let n = (4 * l) / 146097;
    let l = l - (146097 * n + 3) / 4;
    let i = (4000 * (l + 1)) / 1461001;
    let l = l - (1461 * i) / 4 + 31;
    let j = (80 * l) / 2447;
    let day = l - (2447 * j) / 80;
    let l = j / 11;
    let month = j + 2 - 12 * l;
    let year = 100 * (n - 49) + i + l;
    (year, month, day, hour)
}

/// Greenwich mean sidereal time in degrees (Meeus polynomial; accurate
/// to a few arcseconds, matching the Python backend).
pub fn gmst_deg(jd: f64) -> f64 {
    let t = (jd - J2000_JD) / 36525.0;
    degnorm(280.46061837 + 360.98564736629 * (jd - J2000_JD) + 0.000387933 * t * t - t * t * t / 38710000.0)
}

/// Local mean sidereal time in degrees for an east longitude.
pub fn lst_deg(jd: f64, longitude_deg: f64) -> f64 {
    degnorm(gmst_deg(jd) + longitude_deg)
}

/// Mean obliquity of the ecliptic in degrees (IAU 1976 polynomial).
pub fn mean_obliquity_deg(jd: f64) -> f64 {
    let t = (jd - J2000_JD) / 36525.0;
    (84381.448 - 46.8150 * t - 0.00059 * t * t + 0.001813 * t * t * t) / 3600.0
}

/// General precession in longitude since J2000, degrees (Lieske).
pub fn general_precession_deg(jd: f64) -> f64 {
    let t = (jd - J2000_JD) / 36525.0;
    (5029.0966 * t + 1.11113 * t * t - 0.000185 * t * t * t) / 3600.0
}

fn mean_longitudes_deg(jd: f64) -> (f64, f64, f64) {
    // (mean longitude Sun, mean longitude Moon, mean node Omega), degrees.
    let t = (jd - J2000_JD) / 36525.0;
    let l_sun = degnorm(280.46646 + 36000.76983 * t + 0.0003032 * t * t);
    let l_moon = degnorm(218.31645 + 481267.8813 * t - 0.00178 * t * t);
    let omega = degnorm(125.04452 - 1934.13626 * t);
    (l_sun, l_moon, omega)
}

/// Nutation in longitude, degrees (principal terms of the IAU 2000A
/// series; residual ~0.5 arcsec).  Used for the mean node and for
/// referring ecliptic longitudes to the true equinox of date.
pub fn nutation_longitude_deg(jd: f64) -> f64 {
    let (l_sun, l_moon, omega) = mean_longitudes_deg(jd);
    let sin = |d: f64| d.to_radians().sin();
    let arcsec = -17.20 * sin(omega)
        - 1.32 * sin(2.0 * l_sun)
        - 0.23 * sin(2.0 * l_moon)
        - 0.21 * sin(2.0 * omega)
        + 0.14 * sin(2.0 * l_moon - 2.0 * omega);
    arcsec / 3600.0
}

/// Moon's mean ascending node longitude of date, degrees (Meeus/Simon
/// polynomial + nutation), matching the Python backend's
/// moon_mean_node_longitude to ~1 arcsec.
pub fn moon_mean_node_longitude(jd: f64) -> f64 {
    let t = (jd - J2000_JD) / 36525.0;
    let omega = 125.0445479 - 1934.1362891 * t + 0.0020754 * t * t + t * t * t / 46744131.0;
    degnorm(omega + nutation_longitude_deg(jd))
}

/// Weekday of a civil date: 0=Sunday .. 6=Saturday (Python
/// Date.get_weekday() convention: isoweekday() % 7).
pub fn weekday_from_civil(year: i64, month: i64, day: i64) -> i32 {
    let jdn = gregorian_to_jd(year, month, day, 12.0) as i64;
    ((jdn + 1).rem_euclid(7)) as i32
}

/// Lahiri ayanamsha, degrees (calibrated at J2000 against Swiss
/// Ephemeris SIDM_LAHIRI; same formula as the Python backend).
pub fn lahiri_ayanamsa(jd: f64) -> f64 {
    23.857092353708822 + general_precession_deg(jd)
}
