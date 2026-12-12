//! Integration tests against reference values computed by the Python
//! jyotisha implementation (astropy DE430 tier / Swiss-validated
//! formulae).  Ephemeris tests need a grahachAra packed kernel: found via
//! $JYOTISHAR_KERNEL or the default cache locations; skipped if absent
//! (CI downloads the release asset into the default location).

use jyotishar::daily::DailyPanchaanga;
use jyotishar::ephemeris::{Body, Ephemeris};
use jyotishar::kernel::{default_kernel_path, PackedKernel};
use jyotishar::time::*;
use jyotishar::zodiac::Ayanamsha;

fn open_eph() -> Option<Ephemeris> {
    let path = default_kernel_path()?;
    match PackedKernel::open(&path) {
        Ok(k) => Some(Ephemeris::new(k)),
        Err(_) => None,
    }
}

#[test]
fn gregorian_roundtrip() {
    assert_eq!(gregorian_to_jd(2000, 1, 1, 12.0), 2451545.0);
    for (y, m, d, h) in [(2019, 1, 1, 6.5), (500, 3, 14, 0.0), (2026, 12, 21, 18.25), (1900, 2, 28, 23.0)] {
        let jd = gregorian_to_jd(y, m, d, h);
        let (y2, m2, d2, h2) = jd_to_gregorian(jd);
        assert_eq!((y, m, d), (y2, m2, d2));
        assert!((h - h2).abs() < 1e-6, "{h} vs {h2}");
    }
}

#[test]
fn formula_values() {
    // Same formulae as the Python backend: exact to floating point.
    assert!((gmst_deg(2458484.5) - 100.36053074290976).abs() < 1e-9);
    assert!((lahiri_ayanamsa(2458484.5) - 24.122518475748837).abs() < 1e-9);
    assert!((mean_obliquity_deg(2458484.5) - 23.43682040599105).abs() < 1e-9);
}

#[test]
fn ephemeris_reference_values() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    let jd = 2458484.5;
    // Python (astropy DE430 tier) reference longitudes at this JD.
    // Tolerance 0.01 deg (36 arcsec) covers this port's approximate
    // precession/nutation rotation; tighten as the rotation improves.
    let refs = [
        (Body::Sun, 280.256571313385),
        (Body::Moon, 222.3700999745698),
        (Body::Mars, 359.93472927399563),
        (Body::Jupiter, 251.76932079460096),
        (Body::Saturn, 281.3767387694251),
    ];
    for (body, expected) in refs {
        let lon = eph.longitude(body, jd).unwrap();
        let diff = (lon - expected).abs();
        let diff = diff.min(360.0 - diff);
        assert!(diff < 0.01, "{body:?} lon {lon} vs ref {expected} (diff {diff} deg)");
    }
    let spica = eph.spica_longitude(jd);
    assert!((spica - 204.10097026642046).abs() < 0.01, "spica {spica}");
    let node = moon_mean_node_longitude(jd);
    assert!((node - 117.56777491605192).abs() < 0.005, "mean node {node}");
}

#[test]
fn daily_chennai_2019_01_01() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    let day = DailyPanchaanga::new(
        &eph,
        13.09,
        80.27,
        5.5,
        (2019, 1, 1),
        Ayanamsha::ChitraAt180,
        None,
    )
    .unwrap();
    assert!((day.jd_sunrise - 2458484.5450240234).abs() < 1e-4, "sunrise {}", day.jd_sunrise);
    assert!((day.jd_sunset - 2458485.013667146).abs() < 1e-4, "sunset {}", day.jd_sunset);
    assert_eq!(day.sunrise_day_angas.tithis.first().map(|s| s.index), Some(26));
    assert_eq!(day.sunrise_day_angas.nakshatras.first().map(|s| s.index), Some(15));
    let tithi26_end = day.sunrise_day_angas.tithis[0].jd_end.unwrap();
    assert!(
        (tithi26_end - 2458485.3323796126).abs() < 1e-3,
        "tithi 26 end {tithi26_end}"
    );
}
