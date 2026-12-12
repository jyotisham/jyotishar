# jyotishar

Pañcāṅga (Vedic calendar) computations in Rust — a port of
[jyotisha](https://github.com/jyotisham/jyotisha) (Python), aimed at
running fast everywhere: native desktop/server binaries, WebAssembly in
the browser, and (via UniFFI bindings, planned) Android/iOS apps.

## Status (v0.1.0)

Ported and tested against the Python implementation:

- **Ephemeris**: grahachAra packed-kernel reader (heliocentric
  planets/Earth + geocentric Moon, Chebyshev evaluation with light-time
  and aberration), ecliptic-of-date longitudes/latitudes, topocentric
  positions, rise/set with azimuth, Spica longitude, mean node,
  Lahiri ayanāmśa.
- **Zodiac**: ayanāmśas (Chitra-180, Lahiri, tropical), anga types
  (tithi, nakṣatra, yoga, karaṇa, rāśi, graha-rāśi), anga spans via
  bracketing + bisection (port of Python's `AngaSpanFinder`).
- **Daily core**: sunrise/sunset/next-sunrise, graha rise/set times,
  sunrise-day anga spans, solar date at sunset.
- **Lunar months**: amānta/pūrṇimānta/full-moon assigners (multi-lunar-
  phase adhika logic) and the solstice (kauṇḍinyāyana) assigner.
- **Lagna/hora & day-length periods**: lagna spans, 24 horas,
  eight-fold (rāhukāla/yama/gulika…) and fifteen-fold
  (muhūrta/durmuhurta/sandhyā…) divisions.
- **Eclipses & phenomena**: solar/lunar eclipse search (contacts,
  visibility, shadow radii) and elongation/diameter/magnitude
  (Mallama–Hilton), validated against Swiss references.
- **Festivals**: festival collection model + full TOML rule loading
  from adyatithi data, the generic anga-intersection machinery, and
  faithful ports of every assigner in Python's pipeline: RuleLookup
  (month-day/month-anga with all three priorities, intersection
  groups, vaara-conditioned, month-transition — 1672/1672 instances
  exact for Chennai 2019), Ecliptic (eclipses, graha-yuddha,
  transits/pushkara, candra-darśanam, post-clear
  māudhya/bālya/vārdhakya), Nirnaya (upākārma with flaw chaining),
  Tithi (all methods incl. ekādaśī patterns — 245/245 adds), Solar
  and Vaara.  Description-bearing instances (eclipses, yuddhas,
  ekādaśī, pushkara, māudhya templates) are rebuilt Python-side from
  Rust extras.  Relative festivals, festival numbers and cleanups
  remain in Python by design (they need the merged collection).
  Full-pipeline Chennai Q1 2019 with the Python shell: identical
  festival sets to pure Python, ~2× faster.
- **CLI**: `jyotishar daily YYYY-MM-DD --lat … --lon … --tz-offset …`
- **Serve protocol**: `jyotishar serve` speaks JSON-lines on
  stdin/stdout (`daily`, `range`, `ecliptic`, `equatorial`, `altaz`,
  `rise`, `set`, `ascendant`, `phenomena`, `solar_eclipse`,
  `lunar_eclipse`, `ping`). Python jyotisha delegates to it
  when `JYOTISHA_USE_RUST=1` (ephemeris searches, eclipses, and every
  festival assigner; pure-Python fallbacks otherwise) — see
  `jyotisha/rust_client.py`.

Not yet ported (roadmap): pāñca-pakṣi, TeX/MD/ICS writers,
transliteration, WASM/UniFFI packaging, nutation in the
ecliptic-of-date rotation (sidereal-crossing times currently within
~0.006 d of the astropy tier).

## Building and running

```bash
# Needs a packed kernel: build one with grahachAra (see below), or download
# the DE441 packed release asset into ~/.cache/jyotisha/.
cargo build --release
./target/release/jyotishar daily 2019-01-01 --lat 13.09 --lon 80.27 --tz-offset 5.5
# or drive it as a long-lived backend process (JSON-lines):
printf '%s\n' '{"op":"ping"}' | ./target/release/jyotishar serve
```

Kernel lookup order: `--kernel PATH`, `$JYOTISHAR_KERNEL`,
`~/.cache/jyotisha/de441_helio_packed.npz`,
`~/Documents/jyotisha/de441_helio_packed.npz`.

Build a kernel with the companion package:

```bash
pip install git+https://github.com/jyotisham/grahachAra
grahachara-fetch-de441 --packed-helio   # or download the release asset
```

## Tests

```bash
cargo test
```

Unit tests run anywhere; ephemeris integration tests compare against
Python-computed reference values and are skipped when no kernel is found.

## License

MIT. Ephemeris computed from JPL DE-series data via grahachAra packed
kernels (U.S. Government works, downloaded at build/use time; no kernel
data is stored in this repository).
