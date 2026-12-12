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
        jyotishar::daily::LunarAssigner::AmaantaNewMoon,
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
    // Lunar month (amaanta) and tithi index at sunrise (Python reference).
    assert_eq!(day.lunar_month_index, 9.0);
    assert_eq!(day.lunar_tithi_index, 26);
    // Lagna and hora (Python reference values).
    assert_eq!(day.lagna_data[0].0, 9);
    assert!((day.lagna_data[0].1 - 2458484.584657482).abs() < 1e-3);
    assert_eq!(day.hora_data[0].1, jyotishar::Body::Mars);
    assert!((day.hora_data[0].2 - 2458484.5834454033).abs() < 1e-3);
}

#[test]
fn lunar_month_systems() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    use jyotishar::daily::LunarAssigner;
    for (assigner, expected_month) in [
        (LunarAssigner::AmaantaNewMoon, 9.0),
        (LunarAssigner::PurnimantaNewMoon, 10.0),
        (LunarAssigner::FullMoonSidereal, 10.0),
    ] {
        let day = DailyPanchaanga::new(
            &eph,
            13.09,
            80.27,
            5.5,
            (2019, 1, 1),
            Ayanamsha::ChitraAt180,
            assigner,
            None,
        )
        .unwrap();
        assert_eq!(day.lunar_month_index, expected_month, "{assigner:?}");
    }
}

#[test]
fn phenomena_reference_values() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    // Python get_phenomena reference at JD 2458484.5 (geocentric).
    let resp = jyotishar::serve::handle_request(
        &eph,
        "{\"op\":\"phenomena\",\"body\":\"mars\",\"jd\":2458484.5}",
    );
    assert_eq!(resp["ok"], true, "{resp}");
    let (elong, diam, mag) = (
        resp["result"][0].as_f64().unwrap(),
        resp["result"][1].as_f64().unwrap(),
        resp["result"][2].as_f64().unwrap(),
    );
    assert!((elong - 79.678301).abs() < 1e-3, "elong {elong}");
    assert!((diam - 0.002059).abs() < 1e-5, "diam {diam}");
    assert!((mag - 0.434094).abs() < 1e-3, "mag {mag}");
    // Saturn exercises the ring-beta magnitude term.
    let resp = jyotishar::serve::handle_request(
        &eph,
        "{\"op\":\"phenomena\",\"body\":\"saturn\",\"jd\":2458484.5}",
    );
    let mag = resp["result"][2].as_f64().unwrap();
    assert!((mag - 0.410053).abs() < 1e-3, "saturn mag {mag}");
}

#[test]
fn eclipse_reference_values() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    // 2019-12-26 annular eclipse, partial from Chennai (Swiss refs:
    // greatest 2458843.669966606, magnitude 0.888957).
    let info = eph.next_solar_eclipse(2458830.0, 80.27, 13.08, 0.0, 1830.0).unwrap().unwrap();
    assert_eq!(info.eclipse_type, "partial");
    assert!((info.greatest_jd - 2458843.669966606).abs() < 1e-4, "greatest {}", info.greatest_jd);
    assert!((info.magnitude - 0.888957).abs() < 0.002, "mag {}", info.magnitude);
    assert!(info.first_contact_jd < info.greatest_jd && info.greatest_jd < info.fourth_contact_jd);
    // 2019-07-16 partial lunar eclipse (greatest 2458681.3963153576,
    // magnitude 0.653662); the 2019-01-21 total eclipse is below the
    // horizon in Chennai and must be skipped.
    let info = eph.next_lunar_eclipse(2458490.0, 80.27, 13.08, 0.0, 1830.0).unwrap().unwrap();
    assert_eq!(info.eclipse_type, "partial");
    assert!((info.greatest_jd - 2458681.3963153576).abs() < 1e-4, "greatest {}", info.greatest_jd);
    assert!((info.magnitude - 0.653662).abs() < 0.002, "mag {}", info.magnitude);
    assert!(info.penumbral_start_jd < info.first_contact_jd);
    assert!(info.fourth_contact_jd < info.penumbral_end_jd);
}

/// Solar festival assigner parity (IDs/dates exact; sidereal-crossing
/// intervals within ~0.006 d, the Rust rotation's nutation-free
/// ayanāṁśa offset vs Python's astropy tier).  Chennai 2019 Q1 subset
/// of the Python SolarFestivalAssigner-alone reference.
#[test]
fn solar_festivals_chennai_2019_q1() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    let rules_dir = std::env::var("JYOTISHAR_RULES_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|_| {
            let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../jyotisha/jyotisha/panchaanga/temporal/festival/data");
            if p.is_dir() {
                Ok(p)
            } else {
                Err(std::env::VarError::NotPresent)
            }
        });
    let Ok(rules_dir) = rules_dir else {
        eprintln!("skipping: no festival rules dir found");
        return;
    };
    let req = format!(
        "{{\"op\":\"range\",\"start\":\"2019-01-01\",\"end\":\"2019-03-31\",\
         \"lat\":13.09,\"lon\":80.27,\"tz_offset\":5.5,\"ayanamsha\":\"chitra\",\
         \"lunar\":\"amaanta\",\"festivals\":false,\"festivals_solar\":true,\
         \"rules_dir\":{:?}}}",
        rules_dir.to_string_lossy().into_owned()
    );
    let resp = jyotishar::serve::handle_request(&eph, &req);
    assert_eq!(resp["ok"], true, "serve range failed: {resp}");
    let festivals = resp["festivals"].as_object().expect("festivals object");
    let expected: [(&str, &[&str]); 5] = [
        ("2019-01-14", &["dhanurmAsa-uSaHkAla-pUjA-samApanam"]),
        (
            "2019-01-15",
            &["makara-saGkramaNa-puNyakAlaH", "saGkramaNa-dina-pUrvAhNa-puNyakAlaH"],
        ),
        ("2019-02-04", &["mahOdaya-puNyakAlaH"]),
        (
            "2019-02-13",
            &[
                "kumbha-ravi-saGkramaNa-viSNupadI-puNyakAlaH",
                "saGkramaNa-dina-pUrvAhNa-puNyakAlaH",
            ],
        ),
        (
            "2019-03-15",
            &[
                "kAraDaiyAn2_nOn2bu",
                "mIna-ravi-saGkramaNa-SaDazIti-puNyakAlaH",
                "ravi-saGkramaNa-puNyakAlaH",
                "saGkramaNa-dina-pUrvAhNa-puNyakAlaH",
            ],
        ),
    ];
    assert_eq!(festivals.len(), expected.len(), "festivals: {festivals:?}");
    for (date, ids) in expected {
        let day = festivals[date].as_object().unwrap_or_else(|| panic!("missing {date}"));
        let mut got: Vec<&str> = day.keys().map(|s| s.as_str()).collect();
        got.sort_unstable();
        let mut want: Vec<&str> = ids.to_vec();
        want.sort_unstable();
        assert_eq!(got, want, "{date}");
    }
    // One interval with the looser sidereal tolerance (see doc above):
    // kumbha puṇyakāla ends at transition + 16 nāḍikā.
    let end = festivals["2019-02-13"]["kumbha-ravi-saGkramaNa-viSNupadI-puNyakAlaH"][1]
        .as_f64()
        .unwrap();
    assert!((end - 2458527.891642813).abs() < 0.01, "kumbha end {end}");
}

/// SolsticePostDark10 (kauṇḍinyāyana) lunar months vs Python
/// (Chennai; standalone days unless chained below).
#[test]
fn solstice_lunar_months() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    use jyotishar::daily::LunarAssigner;
    let month_of = |date: (i64, i64, i64), previous: Option<&DailyPanchaanga>| {
        DailyPanchaanga::new(
            &eph,
            13.09,
            80.27,
            5.5,
            date,
            Ayanamsha::ChitraAt180,
            LunarAssigner::SolsticePostDark10,
            previous,
        )
        .unwrap()
        .lunar_month_index
    };
    for (date, expected) in [
        ((2019, 12, 1), 10.5),
        ((2020, 3, 20), 1.0),
        ((2020, 6, 21), 4.0),
        ((2020, 12, 15), 11.0),
        ((2020, 12, 16), 11.0),
        ((2021, 7, 11), 6.0),
        ((2022, 12, 21), 10.5),
        ((2024, 3, 11), 2.0),
    ] {
        assert_eq!(month_of(date, None), expected, "{date:?}");
    }
    // Chained pair: 2024-03-10 -> 1.0, then 03-11 -> 2.0 via previous.
    let mar10 = DailyPanchaanga::new(
        &eph,
        13.09,
        80.27,
        5.5,
        (2024, 3, 10),
        Ayanamsha::ChitraAt180,
        LunarAssigner::SolsticePostDark10,
        None,
    )
    .unwrap();
    assert_eq!(mar10.lunar_month_index, 1.0);
    assert_eq!(month_of((2024, 3, 11), Some(&mar10)), 2.0);
}

/// Rule-lookup engine parity spot checks (full-year 2019 Chennai
/// verified value-for-value during development: 1672/1672 instances):
/// the transit-prev-month bucket (tai_kiruttikai lands 2019-02-13,
/// not 01-17) and per-span attributed-month buckets
/// (mAgha-mAsa-samApanam on 03-06, not the 02-04 amāvāsyā).
#[test]
fn rule_lookup_chennai_2019_q1() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    let rules_dir = std::env::var("JYOTISHAR_RULES_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|_| {
            let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../jyotisha/jyotisha/panchaanga/temporal/festival/data");
            if p.is_dir() {
                Ok(p)
            } else {
                Err(std::env::VarError::NotPresent)
            }
        });
    let Ok(rules_dir) = rules_dir else {
        eprintln!("skipping: no festival rules dir found");
        return;
    };
    let req = format!(
        "{{\"op\":\"range\",\"start\":\"2019-01-01\",\"end\":\"2019-03-31\",\
         \"lat\":13.09,\"lon\":80.27,\"tz_offset\":5.5,\"ayanamsha\":\"chitra\",\
         \"lunar\":\"amaanta\",\"festivals_rule_lookup\":true,\
         \"rules_dir\":{:?}}}",
        rules_dir.to_string_lossy().into_owned()
    );
    let resp = jyotishar::serve::handle_request(&eph, &req);
    assert_eq!(resp["ok"], true, "serve range failed: {resp}");
    let festivals = resp["festivals"].as_object().expect("festivals object");
    let total: usize = festivals.values().map(|d| d.as_object().map_or(0, |m| m.len())).sum();
    // 364 (not the full-year subset's 366): with 32d posterior the
    // replace-previous pass sees April occurrences, exactly as
    // Python's truncated Q1 panchaanga does.
    assert_eq!(total, 364, "Q1 instance count");
    assert!(festivals["2019-02-13"].get("tai_kiruttikai").is_some());
    assert!(festivals["2019-01-17"].get("tai_kiruttikai").is_none());
    assert!(festivals["2019-03-06"].get("mAgha-mAsa-samApanam").is_some());
    assert!(festivals["2019-02-04"].get("mAgha-mAsa-samApanam").is_none());
}

/// Tithi assigner spot checks vs Python (full-year 2019 Chennai
/// verified: 245/245 adds, 13/13 deletions).  Seeds mirror the
/// Python pipeline state at the tithi stage (rule-lookup sidereal
/// amāvāsyā dates + ecliptic candra-darzanam dates).
#[test]
fn tithi_festivals_chennai_2019_q1() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    let rules_dir = std::env::var("JYOTISHAR_RULES_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|_| {
            let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../jyotisha/jyotisha/panchaanga/temporal/festival/data");
            if p.is_dir() {
                Ok(p)
            } else {
                Err(std::env::VarError::NotPresent)
            }
        });
    let Ok(rules_dir) = rules_dir else {
        eprintln!("skipping: no festival rules dir found");
        return;
    };
    let req = format!(
        "{{\"op\":\"range\",\"start\":\"2019-01-01\",\"end\":\"2019-03-31\",\
         \"lat\":13.09,\"lon\":80.27,\"tz_offset\":5.5,\"ayanamsha\":\"chitra\",\
         \"lunar\":\"amaanta\",\"festivals_tithi\":true,\
         \"rules_dir\":{:?},\
         \"seed_festivals\":{{\"2019-01-05\":[\"sidereal_solar_month_amAvAsyA\"],\
         \"2019-02-04\":[\"sidereal_solar_month_amAvAsyA\"],\
         \"2019-03-06\":[\"sidereal_solar_month_amAvAsyA\"],\
         \"2019-01-07\":[\"candra-darzanam\"],\"2019-02-06\":[\"candra-darzanam\"],\
         \"2019-03-08\":[\"candra-darzanam\"]}}}}",
        rules_dir.to_string_lossy().into_owned()
    );
    let resp = jyotishar::serve::handle_request(&eph, &req);
    assert_eq!(resp["ok"], true, "serve range failed: {resp}");
    let festivals = resp["festivals"].as_object().expect("festivals object");
    let deleted: Vec<(String, String)> = resp["deleted_festivals"]
        .as_array()
        .expect("deleted_festivals array")
        .iter()
        .map(|x| (x[0].as_str().unwrap().to_string(), x[1].as_str().unwrap().to_string()))
        .collect();
    for d in ["2019-01-05", "2019-02-04", "2019-03-06"] {
        assert!(
            deleted.contains(&(d.to_string(), "sidereal_solar_month_amAvAsyA".to_string())),
            "seed {d} not deleted: {deleted:?}"
        );
    }
    assert!(festivals["2019-01-05"].get("sarva-mArgazIrSa-amAvAsyA").is_some());
    assert!(festivals["2019-02-04"]
        .get("sarva-mauni_(pauSa__makara)_amAvAsyA_(alabhyam–puSkalA)")
        .is_some());
    assert!(festivals["2019-02-04"].get("sOmavatI_amAvAsyA").is_some());
    assert!(festivals["2019-01-01"].get("sarva-saphalA-EkAdazI").is_some());
    assert!(festivals["2019-01-02"].get("harivAsaraH").is_some());
    assert!(festivals["2019-01-12"].get("SaSThI-vratam").is_some());
}

/// Ecliptic assigner spot checks vs Python (full-year 2019 Chennai
/// verified during development: all 139 core + 15 out-of-range
/// instances present; transit instants within ~0.14 d).
#[test]
fn ecliptic_festivals_chennai_2019() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    let rules_dir = std::env::var("JYOTISHAR_RULES_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|_| {
            let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../jyotisha/jyotisha/panchaanga/temporal/festival/data");
            if p.is_dir() {
                Ok(p)
            } else {
                Err(std::env::VarError::NotPresent)
            }
        });
    let Ok(rules_dir) = rules_dir else {
        eprintln!("skipping: no festival rules dir found");
        return;
    };
    let req = format!(
        "{{\"op\":\"range\",\"start\":\"2019-06-01\",\"end\":\"2019-12-31\",\
         \"lat\":13.09,\"lon\":80.27,\"tz_offset\":5.5,\"ayanamsha\":\"chitra\",\
         \"lunar\":\"amaanta\",\"festivals_ecliptic\":true,\
         \"festivals_ecliptic_post_clear\":true,\
         \"rules_dir\":{:?}}}",
        rules_dir.to_string_lossy().into_owned()
    );
    let resp = jyotishar::serve::handle_request(&eph, &req);
    assert_eq!(resp["ok"], true, "serve range failed: {resp}");
    let festivals = resp["festivals"].as_object().expect("festivals object");
    // 2019-12-26 annular eclipse, partial from Chennai.
    let ecl = &festivals["2019-12-26"]["sUrya-grahaNam~(rAhupucchagrasta)"];
    assert_eq!(ecl["extra"]["kind"], "solar_eclipse");
    assert_eq!(ecl["extra"]["eclipse_type"], "partial");
    assert!((ecl["extra"]["greatest_jd"].as_f64().unwrap() - 2458843.669966606).abs() < 1e-3);
    // 2019-06-18 Mercury-Mars yuddha (golden-file name).
    assert!(festivals["2019-06-18"]
        .get("graha-yuddhaH~(★budhaH-aGgArakaH,~punarvasuH~mithunam)")
        .is_some());
    // Tropical sankranti punyakaala on 2019-12-22 (uttarāyaṇa).
    assert!(festivals["2019-12-22"].get("uttarAyaNa-puNyakAlaH").is_some());
}

/// Nirnaya (upākārma) spot checks vs Python (full-year 2019 Chennai
/// verified via the Python shell: all five upākārma dates and the two
/// ~zAntipUrvakam companions match).  No eclipse seeds here — none of
/// the August 2019 candidates is eclipse-flawed.
#[test]
fn nirnaya_upakarma_chennai_2019() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    let rules_dir = std::env::var("JYOTISHAR_RULES_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|_| {
            let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../jyotisha/jyotisha/panchaanga/temporal/festival/data");
            if p.is_dir() {
                Ok(p)
            } else {
                Err(std::env::VarError::NotPresent)
            }
        });
    let Ok(rules_dir) = rules_dir else {
        eprintln!("skipping: no festival rules dir found");
        return;
    };
    let req = format!(
        "{{\"op\":\"range\",\"start\":\"2019-08-01\",\"end\":\"2019-09-30\",\
         \"lat\":13.09,\"lon\":80.27,\"tz_offset\":5.5,\"ayanamsha\":\"chitra\",\
         \"lunar\":\"amaanta\",\"festivals_nirnaya\":true,\
         \"rules_dir\":{:?}}}",
        rules_dir.to_string_lossy().into_owned()
    );
    let resp = jyotishar::serve::handle_request(&eph, &req);
    assert_eq!(resp["ok"], true, "serve range failed: {resp}");
    let festivals = resp["festivals"].as_object().expect("festivals object");
    assert!(festivals["2019-08-15"].get("RgvEda-upAkarma").is_some());
    assert!(festivals["2019-08-15"].get("yajurvEda-upAkarma").is_some());
    assert!(festivals["2019-08-15"]
        .get("yajurvEda-upAkarma~zAntipUrvakam")
        .is_some());
    assert!(festivals["2019-08-05"].get("zukla-yajurvEda-upAkarma").is_some());
    assert!(festivals["2019-09-01"].get("sAmavEda-upAkarma").is_some());
}

#[test]
fn table_conversion_anchors() {
    use jyotishar::table::*;
    // convertdate anchors (TSV spec §3).
    let jd = |y, m, d| gregorian_to_jd(y, m, d, 0.0);
    assert_eq!(islamic_from_jd(jd(2026, 4, 14)), (1447, 10, 26));
    assert_eq!(islamic_from_jd(jd(622, 7, 19)), (1, 1, 1));
    assert_eq!(julian_from_jd(jd(2026, 4, 14)), (2026, 4, 1));
    assert_eq!(julian_from_jd(jd(1582, 10, 15)), (1582, 10, 5));
    assert_eq!(julian_from_jd(jd(2000, 1, 1)), (1999, 12, 19));
    assert_eq!(indian_civil_from_jd(jd(2026, 4, 14)), (1948, 1, 24));
    assert_eq!(indian_civil_from_jd(jd(2024, 2, 29)), (1945, 12, 10));
    assert_eq!(indian_civil_from_jd(jd(2000, 1, 1)), (1921, 10, 11));
    // Bārhaspatya anchors (jyotisha_tests test_barhaspatya).
    assert_eq!(barhaspatya_index(233, "surya"), 58);
    assert_eq!(barhaspatya_index(230, "arya"), 55);
    assert_eq!(barhaspatya_index(1436, "surya_bija"), 15);
    assert_eq!(barhaspatya_index(1778, "auto"), 1);
    assert_eq!(barhaspatya_kshaya_expunged(1778), Some(2));
    assert_eq!(barhaspatya_index(1779, "auto"), 3);
    assert_eq!(barhaspatya_index(1893, "surya_bija"), 58);
    assert_eq!(barhaspatya_index(1948, "arya"), 54);
    assert_eq!(barhaspatya_index(1948, "surya_bija"), 53);
    // Hour formats.
    assert_eq!(hour_to_string(0.0, HourFmt::Bang), "00:00");
    assert_eq!(hour_to_string(6.5, HourFmt::Bang), "06:30");
    assert_eq!(hour_to_string(24.5, HourFmt::Bang), "24:30!");
    assert_eq!(hour_to_string(24.5, HourFmt::Plain), "00:30*");
}

/// Vaara festival assigner parity with Python's VaraFestivalAssigner
/// (Chennai, amaanta, 2019 Q1; reference generated by running the
/// Python assigner alone).  Needs a packed kernel and the jyotisha
/// festival-data directory ($JYOTISHAR_RULES_DIR, else the sibling
/// jyotisha checkout); skipped when either is absent.
#[test]
fn vaara_festivals_chennai_2019_q1() {
    let Some(eph) = open_eph() else {
        eprintln!("skipping: no packed kernel found");
        return;
    };
    let rules_dir = std::env::var("JYOTISHAR_RULES_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|_| {
            let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../jyotisha/jyotisha/panchaanga/temporal/festival/data");
            if p.is_dir() {
                Ok(p)
            } else {
                Err(std::env::VarError::NotPresent)
            }
        });
    let Ok(rules_dir) = rules_dir else {
        eprintln!("skipping: no festival rules dir found");
        return;
    };
    let req = format!(
        "{{\"op\":\"range\",\"start\":\"2019-01-01\",\"end\":\"2019-03-31\",\
         \"lat\":13.09,\"lon\":80.27,\"tz_offset\":5.5,\"ayanamsha\":\"chitra\",\
         \"lunar\":\"amaanta\",\"festivals\":true,\"rules_dir\":{:?}}}",
        rules_dir.to_string_lossy().into_owned()
    );
    let resp = jyotishar::serve::handle_request(&eph, &req);
    assert_eq!(resp["ok"], true, "serve range failed: {resp}");
    // (date, festival id, jd_start, jd_end) -- Python reference values.
    let expected: [(&str, &str, Option<f64>, Option<f64>); 9] = [
        ("2019-01-02", "budhAnurAdhA-yOgaH", Some(2458485.671775589), None),
        ("2019-01-07", "sOmazravaNa-yOgaH", Some(2458491.1275304933), None),
        ("2019-01-15", "bhaumAzvinI-yOgaH", None, Some(2458498.850017876)),
        ("2019-01-30", "budhAnurAdhA-yOgaH", None, Some(2458513.9641277823)),
        ("2019-02-04", "sOmazravaNa-yOgaH", None, None),
        (
            "2019-02-13",
            "budhASTamI",
            Some(2458527.5457932907),
            Some(2458528.5455468604),
        ),
        ("2019-02-17", "ravipuSya-yOgaH", Some(2458531.968363532), None),
        ("2019-03-04", "sOmazravaNa-yOgaH", None, Some(2458546.77670832)),
        ("2019-03-17", "ravipuSya-yOgaH", None, None),
    ];
    let festivals = resp["festivals"].as_object().expect("festivals object");
    assert_eq!(festivals.len(), expected.len(), "festivals: {festivals:?}");
    for (date, fid, exp_start, exp_end) in expected {
        let got = festivals[date][fid]
            .as_array()
            .unwrap_or_else(|| panic!("missing {fid} on {date}: {festivals:?}"));
        for (label, got_v, exp_v) in [("start", &got[0], exp_start), ("end", &got[1], exp_end)] {
            match (got_v.as_f64(), exp_v) {
                (None, None) => {}
                (Some(g), Some(e)) => assert!(
                    (g - e).abs() < 1e-3,
                    "{date} {fid} {label}: {g} vs ref {e}"
                ),
                _ => panic!("{date} {fid} {label}: got {got_v:?}, ref {exp_v:?}"),
            }
        }
    }
}
