/*
 * panchanga.js — pure-JavaScript panchāṅga engine (no dependencies).
 *
 * Low-precision ephemeris (Paul Schlyter's classical elements +
 * major Moon perturbations; ~1–2 arcmin for the Moon, fraction of
 * an arcmin for the Sun near the present epoch, degrading slowly
 * away from it).  This is the in-browser / in-app engine behind the
 * jyotishar calendar page; for research-grade accuracy use the
 * jyotisha/jyotishar (DE441) computations instead.
 *
 * Conventions match jyotisha: JD are UTC, longitudes are tropical
 * ecliptic of date unless suffixed Sid, ayanāṁśa is Lahiri.
 */
(function (global) {
'use strict';

var D2R = Math.PI / 180, R2D = 180 / Math.PI;
function degnorm(x) { x = x % 360; return x < 0 ? x + 360 : x; }
function sinD(x) { return Math.sin(x * D2R); }
function cosD(x) { return Math.cos(x * D2R); }
function wrap180(x) { return degnorm(x + 180) - 180; }
function clamp(x, lo, hi) { return Math.max(lo, Math.min(hi, x)); }

/* --- calendar <-> JD (Richards' algorithms, floor division) --- */
function gregorianToJd(y, m, d, hour) {
  hour = hour || 0;
  var a = Math.floor((14 - m) / 12);
  var y2 = y + 4800 - a;
  var m2 = m + 12 * a - 3;
  var jdn = d + Math.floor((153 * m2 + 2) / 5) + 365 * y2 +
    Math.floor(y2 / 4) - Math.floor(y2 / 100) + Math.floor(y2 / 400) - 32045;
  return jdn - 0.5 + hour / 24;
}
function jdToGregorian(jd) {
  var jdn = Math.floor(jd + 0.5);
  var a = jdn + 32044;
  var b = Math.floor((4 * a + 3) / 146097);
  var c = a - Math.floor(146097 * b / 4);
  var dd = Math.floor((4 * c + 3) / 1461);
  var e = c - Math.floor(1461 * dd / 4);
  var mm = Math.floor((5 * e + 2) / 153);
  var day = e - Math.floor((153 * mm + 2) / 5) + 1;
  var month = mm + 3 - 12 * Math.floor(mm / 10);
  var year = 100 * b + dd - 4800 + Math.floor(mm / 10);
  var hour = ((jd + 0.5) % 1) * 24;
  return { year: year, month: month, day: day, hour: hour };
}
function weekdayOfCivil(y, m, d) {
  var jdn = Math.floor(gregorianToJd(y, m, d, 12));
  return ((jdn + 1) % 7 + 7) % 7; // 0=Sunday
}
function addDaysCivil(y, m, d, n) {
  var g = jdToGregorian(gregorianToJd(y, m, d, 12) + n);
  return { year: g.year, month: g.month, day: g.day };
}

/* --- ayanāṁśa (Lahiri; same polynomial as jyotisha's backend) --- */
function lahiriAyanamsa(jd) {
  var t = (jd - 2451545.0) / 36525.0;
  var psi = 5029.0966 * t + 1.11113 * t * t - 0.000185 * t * t * t;
  return 23.857092353708822 + psi / 3600;
}

/* --- low-precision ephemeris (Schlyter) --- */
function dayNumber(jd) { return jd - 2451543.5; } // since 2000 Jan 0.0 UT
function obliquity(jd) { return 23.4393 - 3.563e-7 * dayNumber(jd); }

function sunElements(jd) {
  var d = dayNumber(jd);
  return {
    w: degnorm(282.9404 + 4.70935e-5 * d),
    e: 0.016709 - 1.151e-9 * d,
    M: degnorm(356.0470 + 0.9856002585 * d),
  };
}
function moonElements(jd) {
  var d = dayNumber(jd);
  return {
    N: degnorm(125.1228 - 0.0529538083 * d),
    i: 5.1454,
    w: degnorm(318.0634 + 0.1643573223 * d),
    a: 60.2666,
    e: 0.054900,
    M: degnorm(115.3654 + 13.0649929509 * d),
  };
}

function keplerE(Mdeg, e) {
  var M = Mdeg * D2R;
  var E = M + e * Math.sin(M) * (1 + e * Math.cos(M));
  for (var k = 0; k < 3; k++) {
    E = E - (E - e * Math.sin(E) - M) / (1 - e * Math.cos(E));
  }
  return E * R2D;
}

function eclipticToRaDec(lonDeg, latDeg, jd) {
  var ecl = obliquity(jd) * D2R;
  var x = cosD(lonDeg) * cosD(latDeg);
  var y = sinD(lonDeg) * cosD(latDeg);
  var z = sinD(latDeg);
  var ye = y * Math.cos(ecl) - z * Math.sin(ecl);
  var ze = y * Math.sin(ecl) + z * Math.cos(ecl);
  return {
    ra: degnorm(Math.atan2(ye, x) * R2D),
    dec: Math.atan2(ze, Math.sqrt(x * x + ye * ye)) * R2D,
  };
}

function sunPosition(jd) {
  var el = sunElements(jd);
  var E = keplerE(el.M, el.e);
  var xv = cosD(E) - el.e;
  var yv = Math.sqrt(1 - el.e * el.e) * sinD(E);
  var v = Math.atan2(yv, xv) * R2D;
  var r = Math.sqrt(xv * xv + yv * yv);
  var lon = degnorm(v + el.w);
  var rd = eclipticToRaDec(lon, 0, jd);
  return { lon: lon, lat: 0, r: r, ra: rd.ra, dec: rd.dec, M: el.M, w: el.w };
}

function moonPosition(jd) {
  var el = moonElements(jd);
  var E = keplerE(el.M, el.e);
  var xv = el.a * (cosD(E) - el.e);
  var yv = el.a * (Math.sqrt(1 - el.e * el.e) * sinD(E));
  var v = Math.atan2(yv, xv) * R2D;
  var r = Math.sqrt(xv * xv + yv * yv);
  var xh = r * (cosD(el.N) * cosD(v + el.w) - sinD(el.N) * sinD(v + el.w) * cosD(el.i));
  var yh = r * (sinD(el.N) * cosD(v + el.w) + cosD(el.N) * sinD(v + el.w) * cosD(el.i));
  var zh = r * (sinD(v + el.w) * sinD(el.i));
  var lon = degnorm(Math.atan2(yh, xh) * R2D);
  var lat = Math.atan2(zh, Math.sqrt(xh * xh + yh * yh)) * R2D;
  // Major perturbations (Schlyter §9).
  var se = sunElements(jd);
  var Ms = se.M, Mm = el.M, Nm = el.N;
  var Ls = Ms + se.w;
  var Lm = Mm + el.w + Nm;
  var D = Lm - Ls, F = Lm - Nm;
  lon += -1.274 * sinD(Mm - 2 * D) + 0.658 * sinD(2 * D) - 0.186 * sinD(Ms)
    - 0.059 * sinD(2 * Mm - 2 * D) - 0.057 * sinD(Mm - 2 * D + Ms)
    + 0.053 * sinD(Mm + 2 * D) + 0.046 * sinD(2 * D - Ms)
    + 0.041 * sinD(Mm - Ms) - 0.035 * sinD(D) - 0.031 * sinD(Mm + Ms)
    - 0.015 * sinD(2 * F - 2 * D) + 0.011 * sinD(Mm - 4 * D);
  lat += -0.173 * sinD(F - 2 * D) - 0.055 * sinD(Mm - F - 2 * D)
    - 0.046 * sinD(Mm + F - 2 * D) + 0.033 * sinD(F + 2 * D)
    + 0.017 * sinD(2 * Mm + F);
  r += -0.58 * cosD(Mm - 2 * D) - 0.46 * cosD(2 * D);
  lon = degnorm(lon);
  var rd = eclipticToRaDec(lon, lat, jd);
  return { lon: lon, lat: lat, r: r, ra: rd.ra, dec: rd.dec };
}

function gmstDeg(jd) {
  var se = sunElements(jd);
  var Ls = se.M + se.w;
  var utHours = ((jd + 0.5) % 1 + 1) % 1 * 24;
  return degnorm(Ls + 180 + utHours * 15);
}

function altitudeDeg(pos, jd, latDeg, lonEastDeg) {
  var lst = degnorm(gmstDeg(jd) + lonEastDeg);
  var ha = wrap180(lst - pos.ra) * D2R;
  var dec = pos.dec * D2R, lat = latDeg * D2R;
  var sinAlt = Math.sin(dec) * Math.sin(lat) + Math.cos(dec) * Math.cos(lat) * Math.cos(ha);
  return Math.asin(clamp(sinAlt, -1, 1)) * R2D;
}

function bisect(f, lo, hi) {
  var flo = f(lo);
  for (var k = 0; k < 80; k++) {
    if (hi - lo < 1e-10) break;
    var mid = 0.5 * (lo + hi);
    var fm = f(mid);
    if (fm === 0) return mid;
    if ((flo < 0) === (fm < 0)) { lo = mid; flo = fm; } else { hi = mid; }
  }
  return 0.5 * (lo + hi);
}

function findCrossing(kind, jdStart, latDeg, lonEastDeg, rising) {
  var posOf = kind === 'sun' ? sunPosition : moonPosition;
  var alt = function (jd) { return altitudeDeg(posOf(jd), jd, latDeg, lonEastDeg); };
  var step = 0.02, jdPrev = jdStart, altPrev = alt(jdPrev), jd = jdStart;
  while (jd < jdStart + 3) {
    var jdNext = Math.min(jd + step, jdStart + 3);
    var altNext = alt(jdNext);
    var crossed = rising ? (altPrev < 0 && altNext >= 0) : (altPrev > 0 && altNext <= 0);
    if (crossed) return bisect(alt, jd, jdNext);
    jdPrev = jdNext; altPrev = altNext; jd = jdNext;
  }
  return null;
}

function elongDeg(jd) {
  return degnorm(moonPosition(jd).lon - sunPosition(jd).lon);
}
function siderealLon(kind, jd) {
  var pos = kind === 'sun' ? sunPosition(jd) : moonPosition(jd);
  return degnorm(pos.lon - lahiriAyanamsa(jd));
}

/* Find next crossing where floatAngle crosses a multiple of arc
 * (forward), scanning from jdStart. */
function nextCrossing(floatAngleFn, jdStart, arc) {
  var step = 0.05, jd = jdStart;
  var f0 = floatAngleFn(jd);
  var div0 = Math.floor(f0 / arc);
  while (true) {
    var jdNext = jd + step;
    var f1 = floatAngleFn(jdNext);
    if (Math.floor(f1 / arc) !== div0) {
      var target = (div0 + 1) * arc;
      return bisect(function (x) { return floatAngleFn(x) - target; }, jd, jdNext);
    }
    jd = jdNext; f0 = f1; div0 = Math.floor(f1 / arc);
    if (jd > jdStart + 40) return null;
  }
}

/* Spans of an anga (by float angle in degrees, arc per anga) over
 * [jdStart, jdEnd): [{index, end}] index is 1-based anga index. */
function angaSpans(floatAngleFn, arc, numAngas, jdStart, jdEnd) {
  var spans = [];
  var f0 = floatAngleFn(jdStart);
  var idx = Math.floor(f0 / arc) % numAngas;
  if (idx < 0) idx += numAngas;
  var curIdx = idx + 1;
  var jd = jdStart;
  while (true) {
    var end = nextCrossing(function (x) { return floatAngleFn(x); }, jd, arc);
    if (end === null || end > jdEnd) {
      spans.push({ index: curIdx, end: end !== null && end <= jdEnd ? end : null });
      break;
    }
    spans.push({ index: curIdx, end: end });
    curIdx = curIdx % numAngas + 1;
    jd = end + 1e-9;
  }
  return spans;
}

function lunarMonthAmaanta(jdSunrise) {
  // Previous new moon (elongation wraps 360->0) at/before jdSunrise.
  function prevNewMoon(fromJd) {
    var jd = fromJd, e = elongDeg(jd);
    for (var k = 0; k < 200; k++) {
      var jd2 = jd - 0.25, e2 = elongDeg(jd2);
      if (e2 > e + 180) { // wrapped backward across 0: crossing in (jd2, jd]
        return bisect(function (x) { return wrap180(elongDeg(x)); }, jd2, jd);
      }
      jd = jd2; e = e2;
    }
    return null;
  }
  var nmPrev = prevNewMoon(jdSunrise);
  if (nmPrev === null) return null;
  // Next new moon (the amāvāsyā ending the current lunation): scan
  // forward for the elongation wrap.
  function nextNewMoon(fromJd) {
    var jd = fromJd, e = elongDeg(jd);
    for (var k = 0; k < 200; k++) {
      var jd2 = jd + 0.25, e2 = elongDeg(jd2);
      if (e2 < e - 180) {
        return bisect(function (x) { return wrap180(elongDeg(x)); }, jd, jd2);
      }
      jd = jd2; e = e2;
    }
    return null;
  }
  var nmNext = nextNewMoon(jdSunrise);
  if (nmNext === null) return null;
  var rashiNext = Math.floor(siderealLon('sun', nmNext) / 30) % 12;
  var month = rashiNext + 1; // amānta month named by ending amāvāsyā's rāśi
  var rashiPrev = Math.floor(siderealLon('sun', nmPrev) / 30);
  var adhika = rashiPrev === Math.floor(siderealLon('sun', nmNext) / 30);
  return adhika ? month + 0.5 : month;
}

var SAMVATSARA_HK = [
  '', 'prabhavaH', 'vibhavaH', 'zuklaH', 'pramOdaH', 'prajApatiH', 'aGgirAH',
  'zrImukhaH', 'bhAvaH', 'yuvA', 'dhAtA', 'IzvaraH', 'bahudhAnyaH', 'pramAthI',
  'vikramaH', 'vRSaH', 'citrabhAnuH', 'subhAnuH', 'tAraNaH', 'pArthivaH',
  'vyayaH', 'sarvajit', 'sarvadhArI', 'virOdhI', 'vikRtiH', 'kharaH',
  'nandanaH', 'vijayaH', 'jayaH', 'manmathaH', 'durmukhaH', 'hEmalambaH',
  'vilambaH', 'vikArI', 'zArvarI', 'plavaH', 'zubhakRt', 'zObhanaH',
  'krOdhI', 'vizvAvasuH', 'parAbhavaH', 'plavaGgaH', 'kIlakaH', 'saumyaH',
  'sAdhAraNaH', 'virOdhikRt', 'paritApI', 'pramAdI', 'AnandaH', 'rAkSasaH',
  'nalaH', 'piGgalaH', 'kAlayuktiH', 'siddhArthI', 'raudraH', 'durmatiH',
  'dundubhiH', 'rudhirOdgaraH', 'raktAkSaH', 'krOdhanaH', 'kSayaH',
];
var CHANDRA_MASA_HK = [
  '', 'caitra', 'vaizAkha', 'jyaiSTha', 'ASADha', 'zrAvaNa', 'bhAdrapada',
  'Azvayuja', 'kArttika', 'mArgazIrSa', 'pauSa', 'mAgha', 'phAlguna',
];
var NAKSHATRA_HK = [
  '', 'azvinI', 'apabharaNI', 'kRttikA', 'rOhiNI', 'mRgazIrSam', 'ArdrA',
  'punarvasuH', 'puSyaH', 'AzrESA', 'maghA', 'pUrvaphalgunI',
  'uttaraphalgunI', 'hastaH', 'citrA', 'svAtI', 'vizAkhA', 'anUrAdhA',
  'jyESThA', 'mUlA', 'pUrvASADhA', 'uttarASADhA', 'zravaNaH', 'zraviSThA',
  'zatabhiSak', 'pUrvaprOSThapadA', 'uttaraprOSThapadA', 'rEvatI',
];
var RASHI_HK = [
  '', 'meSa', 'vRSabha', 'mithuna', 'karkaTa', 'siMha', 'kanyA', 'tulA',
  'vRzcika', 'dhanus', 'makara', 'kumbha', 'mIna',
];

function fmtJdLocal(jd, tzOffsetHours) {
  var g = jdToGregorian(jd + tzOffsetHours / 24);
  var hh = Math.floor(g.hour), mm = Math.floor((g.hour - hh) * 60);
  var ss = Math.floor(((g.hour - hh) * 60 - mm) * 60);
  function p2(n) { return (n < 10 ? '0' : '') + n; }
  return p2(hh) + ':' + p2(mm) + ':' + p2(ss);
}

function dailyPanchaanga(civil, lat, lon, tzOffsetHours) {
  var jdDayStart = gregorianToJd(civil.year, civil.month, civil.day, 0) - tzOffsetHours / 24;
  var jdSunrise = findCrossing('sun', jdDayStart - 0.1, lat, lon, true);
  var jdSunset = findCrossing('sun', jdSunrise, lat, lon, false);
  var jdNextSunrise = findCrossing('sun', jdSunset, lat, lon, true);
  var jdPrevSunset = findCrossing('sun', jdSunrise - 1.2, lat, lon, false);
  if (jdPrevSunset !== null && jdPrevSunset >= jdSunrise) {
    jdPrevSunset = findCrossing('sun', jdPrevSunset - 1.2, lat, lon, false);
  }
  var elongFn = function (jd) { return elongDeg(jd); };
  var moonSidFn = function (jd) { return siderealLon('moon', jd); };
  var sunSidFn = function (jd) { return siderealLon('sun', jd); };
  var sumSidFn = function (jd) { return degnorm(siderealLon('sun', jd) + siderealLon('moon', jd)); };
  var arc = 360 / 27;
  var tithis = angaSpans(elongFn, 12, 30, jdSunrise, jdNextSunrise || jdSunrise + 1);
  var nakshatras = angaSpans(moonSidFn, arc, 27, jdSunrise, jdNextSunrise || jdSunrise + 1);
  var yogas = angaSpans(sumSidFn, arc, 27, jdSunrise, jdNextSunrise || jdSunrise + 1);
  var karanas = angaSpans(elongFn, 6, 60, jdSunrise, jdNextSunrise || jdSunrise + 1);
  var tithiIdx = tithis.length ? tithis[0].index : null;
  var month = lunarMonthAmaanta(jdSunrise);
  // Solar (sidereal) month/day at sunset.
  var sunSidSunset = siderealLon('sun', jdSunset);
  var solarMonth = Math.floor(sunSidSunset / 30) + 1;
  var solarDay = null;
  // Count sunsets since the rāśi transition (scan back <= 32d).
  var trans = nextCrossingPrevSun(jdSunset, solarMonth);
  if (trans !== null) {
    var count = 0, jd = trans;
    while (jd < jdSunset + 1 / 48) {
      var s = findCrossing('sun', jd + 1e-6, lat, lon, false);
      if (s === null) break;
      if (s <= jdSunset + 1 / 48) count++;
      jd = s + 1 / 48;
      if (count > 40) break;
    }
    solarDay = count;
  }
  function nextCrossingPrevSun(jd, month1) {
    // Last crossing of sun sidereal longitude through (month1-1)*30.
    var target = (month1 - 1) * 30;
    var step = 0.5, cur = jd;
    var fPrev = wrap180(siderealLon('sun', cur) - target);
    while (jd - cur < 40) {
      var nxt = cur - step;
      var f = wrap180(siderealLon('sun', nxt) - target);
      if (f < 0 && fPrev >= 0) {
        return bisect(function (x) { return wrap180(siderealLon('sun', x) - target); }, nxt, cur);
      }
      cur = nxt; fPrev = f;
    }
    return null;
  }
  var moonrise = findCrossing('moon', jdDayStart - 0.1, lat, lon, true);
  var moonset = findCrossing('moon', jdDayStart - 0.1, lat, lon, false);
  // Samvatsara (lunar): offset from 1987 (1988 if month>=7 and civil month<=5).
  var monthInt = month === null ? null : Math.floor(month);
  var offset;
  if (month === null) offset = null;
  else if (monthInt >= 7 && civil.month <= 5) offset = ((civil.year - 1988) % 60 + 60) % 60;
  else offset = ((civil.year - 1987) % 60 + 60) % 60;
  return {
    date: civil,
    weekday: weekdayOfCivil(civil.year, civil.month, civil.day),
    jdSunrise: jdSunrise, jdSunset: jdSunset, jdNextSunrise: jdNextSunrise,
    jdPrevSunset: jdPrevSunset,
    sunriseLocal: fmtJdLocal(jdSunrise, tzOffsetHours),
    sunsetLocal: fmtJdLocal(jdSunset, tzOffsetHours),
    moonriseLocal: moonrise !== null ? fmtJdLocal(moonrise, tzOffsetHours) : null,
    moonsetLocal: moonset !== null ? fmtJdLocal(moonset, tzOffsetHours) : null,
    tithis: tithis, nakshatras: nakshatras, yogas: yogas, karanas: karanas,
    tithiAtSunrise: tithiIdx,
    nakshatraAtSunrise: nakshatras.length ? nakshatras[0].index : null,
    yogaAtSunrise: yogas.length ? yogas[0].index : null,
    karanaAtSunrise: karanas.length ? karanas[0].index : null,
    lunarMonth: month,
    solarMonth: solarMonth, solarDay: solarDay,
    samvatsara: offset !== null ? SAMVATSARA_HK[offset + 1] : null,
  };
}

function tithiName(idx) {
  if (idx === null) return '';
  var paksha = idx <= 15 ? 'zukla' : 'kRSNa';
  var n = idx <= 15 ? idx : idx - 15;
  return paksha + ' ' + n;
}

function icsEscape(s) {
  return String(s).replace(/\\/g, '\\\\').replace(/;/g, '\\;').replace(/,/g, '\\,').replace(/\n/g, '\\n');
}
function icsFold(line) {
  // Fold at 75 octets (approximate for multibyte text: fold by chars).
  var out = [], cur = line;
  while (cur.length > 75) {
    out.push(cur.slice(0, 75));
    cur = ' ' + cur.slice(75);
  }
  out.push(cur);
  return out.join('\r\n');
}
function icsDateStamp(jd) {
  var g = jdToGregorian(jd);
  function p2(n) { return (n < 10 ? '0' : '') + n; }
  var hh = Math.floor(g.hour), mm = Math.floor((g.hour - hh) * 60), ss = Math.floor(((g.hour - hh) * 60 - mm) * 60);
  return g.year + p2(g.month) + p2(g.day) + 'T' + p2(hh) + p2(mm) + p2(ss) + 'Z';
}

/* Build an ICS string for a list of daily panchanga results.
 * One all-day event per day (VALUE=DATE) with a text summary. */
function buildICS(days, tzid, prodid) {
  var lines = ['BEGIN:VCALENDAR', 'PRODID:' + (prodid || '-//jyotishar JS//panchanga//'), 'VERSION:2.0'];
  if (tzid) lines.push('X-WR-TIMEZONE:' + tzid);
  var nowJd = gregorianToJd(new Date().getUTCFullYear(), new Date().getUTCMonth() + 1, new Date().getUTCDate(), new Date().getUTCHours() + new Date().getUTCMinutes() / 60);
  var stamp = icsDateStamp(nowJd);
  days.forEach(function (d, i) {
    function p2(n) { return (n < 10 ? '0' : '') + n; }
    var ymd = d.date.year + p2(d.date.month) + p2(d.date.day);
    var next = addDaysCivil(d.date.year, d.date.month, d.date.day, 1);
    var ymdNext = next.year + p2(next.month) + p2(next.day);
    var monthName = d.lunarMonth !== null ? (CHANDRA_MASA_HK[Math.floor(d.lunarMonth)] + (d.lunarMonth % 1 ? ' (adhika)' : '')) : '?';
    var summary = monthName + ' ' + tithiName(d.tithiAtSunrise) +
      ' · ' + (NAKSHATRA_HK[d.nakshatraAtSunrise] || '') +
      ' · sunrise ' + d.sunriseLocal + ' sunset ' + d.sunsetLocal;
    var desc = [
      'tithi: ' + tithiName(d.tithiAtSunrise),
      'nakshatra: ' + (NAKSHATRA_HK[d.nakshatraAtSunrise] || ''),
      'yoga: ' + (d.yogaAtSunrise || ''),
      'karana: ' + (d.karanaAtSunrise || ''),
      'sunrise: ' + d.sunriseLocal, 'sunset: ' + d.sunsetLocal,
      'moonrise: ' + (d.moonriseLocal || '-'), 'moonset: ' + (d.moonsetLocal || '-'),
      'lunar month: ' + monthName + ' (' + d.lunarMonth + ')',
      'solar: ' + (RASHI_HK[d.solarMonth] || '') + ' ' + (d.solarDay || ''),
      'samvatsara: ' + (d.samvatsara || ''),
    ].join('\n');
    lines.push('BEGIN:VEVENT');
    lines.push('UID:jyotishar-js-' + i + '-' + ymd + '@jyotisham.github.io');
    lines.push('DTSTAMP:' + stamp);
    lines.push('DTSTART;VALUE=DATE:' + ymd);
    lines.push('DTEND;VALUE=DATE:' + ymdNext);
    lines.push(icsFold('SUMMARY:' + icsEscape(summary)));
    lines.push(icsFold('DESCRIPTION:' + icsEscape(desc)));
    lines.push('END:VEVENT');
  });
  lines.push('END:VCALENDAR');
  return lines.join('\r\n') + '\r\n';
}

var API = {
  degnorm: degnorm,
  gregorianToJd: gregorianToJd,
  jdToGregorian: jdToGregorian,
  weekdayOfCivil: weekdayOfCivil,
  addDaysCivil: addDaysCivil,
  lahiriAyanamsa: lahiriAyanamsa,
  sunPosition: sunPosition,
  moonPosition: moonPosition,
  gmstDeg: gmstDeg,
  elongDeg: elongDeg,
  siderealLon: siderealLon,
  dailyPanchaanga: dailyPanchaanga,
  lunarMonthAmaanta: lunarMonthAmaanta,
  buildICS: buildICS,
  tithiName: tithiName,
  CHANDRA_MASA_HK: CHANDRA_MASA_HK,
  NAKSHATRA_HK: NAKSHATRA_HK,
  RASHI_HK: RASHI_HK,
  SAMVATSARA_HK: SAMVATSARA_HK,
};

if (typeof module !== 'undefined' && module.exports) {
  module.exports = API;
}
global.PanchangaJS = API;
})(typeof window !== 'undefined' ? window : globalThis);
