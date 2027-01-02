/*
 * panchanga-app.js — UI for the pure-JS panchāṅga generation page.
 * Requires panchanga.js (PanchangaJS global) loaded before this file.
 */
(function () {
'use strict';
var P = window.PanchangaJS;
var root = document.getElementById('pp-app');
if (!P || !root) return;

var PRESETS = [
  { name: 'Chennai', lat: 13.09, lon: 80.27, tz: 5.5 },
  { name: 'sahakAra nagar, bengaLUru', lat: 13.04, lon: 77.60, tz: 5.5 },
  { name: 'Ujjain', lat: 23.18, lon: 75.78, tz: 5.5 },
  { name: 'Delhi', lat: 28.61, lon: 77.21, tz: 5.5 },
  { name: 'Mysore', lat: 12.30, lon: 76.62, tz: 5.5 },
  { name: 'Pune', lat: 18.52, lon: 73.86, tz: 5.5 },
  { name: 'Hampi', lat: 15.33, lon: 76.46, tz: 5.5 },
  { name: 'Dallas', lat: 32.78, lon: -96.80, tz: -6 },
];
var STORE_KEY = 'jyotishar-saved-locations-v1';

function loadSaved() {
  try { return JSON.parse(localStorage.getItem(STORE_KEY) || '[]'); }
  catch (e) { return []; }
}
function saveLocations(list) {
  try { localStorage.setItem(STORE_KEY, JSON.stringify(list)); } catch (e) {}
}
function pad2(n) { return (n < 10 ? '0' : '') + n; }
function isoDate(d) { return d.year + '-' + pad2(d.month) + '-' + pad2(d.day); }
function parseDateInput(s) {
  var p = s.split('-').map(Number);
  return { year: p[0], month: p[1], day: p[2] };
}
function todayCivil() {
  var n = new Date();
  return { year: n.getFullYear(), month: n.getMonth() + 1, day: n.getDate() };
}
function fmtTime(jd, tz) {
  if (jd === null || jd === undefined) return '-';
  var g = P.jdToGregorian(jd + tz / 24);
  var hh = Math.floor(g.hour);
  var mm = Math.floor((g.hour - hh) * 60);
  return pad2(hh) + ':' + pad2(mm);
}

root.innerHTML = '' +
  '<div class="pp-controls">' +
  '  <label>Location ' +
  '    <select id="pp-preset"></select>' +
  '  </label>' +
  '  <button type="button" id="pp-geo">Use my location</button>' +
  '  <label>Lat <input id="pp-lat" type="number" step="0.01" style="width:6em"></label>' +
  '  <label>Lon <input id="pp-lon" type="number" step="0.01" style="width:6em"></label>' +
  '  <label>TZ offset (h) <input id="pp-tz" type="number" step="0.25" style="width:5em"></label>' +
  '  <label>Name <input id="pp-name" type="text" style="width:9em" placeholder="custom"></label>' +
  '  <button type="button" id="pp-save">Save location</button>' +
  '  <span id="pp-saved"></span>' +
  '</div>' +
  '<div class="pp-controls">' +
  '  <label>From <input id="pp-from" type="date"></label>' +
  '  <label>To <input id="pp-to" type="date"></label>' +
  '  <button type="button" id="pp-gen">Generate</button>' +
  '  <button type="button" id="pp-ics" disabled>Download .ics</button>' +
  '</div>' +
  '<p id="pp-status" role="status"></p>' +
  '<div id="pp-out" style="overflow-x:auto"></div>' +
  '<p><small>Computed entirely in your browser by a low-precision ' +
  'ephemeris (~1–2 arcmin for the Moon). For research-grade ' +
  'accuracy (DE441), use the pre-generated tables in the ' +
  '<a href="../lookup/">Calendar Lookup</a>.</small></p>';

var presetSel = root.querySelector('#pp-preset');
var latIn = root.querySelector('#pp-lat'), lonIn = root.querySelector('#pp-lon'),
    tzIn = root.querySelector('#pp-tz'), nameIn = root.querySelector('#pp-name');
var fromIn = root.querySelector('#pp-from'), toIn = root.querySelector('#pp-to');
var statusEl = root.querySelector('#pp-status');
var outEl = root.querySelector('#pp-out');
var icsBtn = root.querySelector('#pp-ics');
var lastDays = null, lastTzid = null;

function fillPresets() {
  presetSel.innerHTML = '';
  PRESETS.concat(loadSaved()).forEach(function (loc, i) {
    var opt = document.createElement('option');
    opt.value = i;
    opt.textContent = loc.name;
    presetSel.appendChild(opt);
  });
}
function applyLocation(loc) {
  latIn.value = loc.lat; lonIn.value = loc.lon; tzIn.value = loc.tz;
  nameIn.value = loc.name || '';
}
function currentLocation() {
  return {
    name: nameIn.value || 'custom',
    lat: parseFloat(latIn.value), lon: parseFloat(lonIn.value),
    tz: parseFloat(tzIn.value),
  };
}
presetSel.addEventListener('change', function () {
  var all = PRESETS.concat(loadSaved());
  applyLocation(all[Number(presetSel.value)]);
});
root.querySelector('#pp-save').addEventListener('click', function () {
  var loc = currentLocation();
  if (isNaN(loc.lat) || isNaN(loc.lon) || isNaN(loc.tz)) {
    statusEl.textContent = 'Enter lat/lon/TZ offset first.';
    return;
  }
  var list = loadSaved();
  list.push(loc);
  saveLocations(list);
  fillPresets();
  statusEl.textContent = 'Saved location: ' + loc.name;
});
root.querySelector('#pp-geo').addEventListener('click', function () {
  if (!navigator.geolocation) {
    statusEl.textContent = 'Geolocation is not available in this browser.';
    return;
  }
  statusEl.textContent = 'Locating…';
  navigator.geolocation.getCurrentPosition(function (pos) {
    var tz = -new Date().getTimezoneOffset() / 60;
    var loc = { name: 'My location', lat: +pos.coords.latitude.toFixed(4), lon: +pos.coords.longitude.toFixed(4), tz: tz };
    applyLocation(loc);
    statusEl.textContent = 'Using device location ' + loc.lat + ', ' + loc.lon + ' (TZ ' + tz + 'h).';
    generate();
  }, function (err) {
    statusEl.textContent = 'Could not get location: ' + err.message;
  }, { timeout: 15000 });
});

var WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
function generate() {
  var loc = currentLocation();
  if (isNaN(loc.lat) || isNaN(loc.lon) || isNaN(loc.tz)) {
    statusEl.textContent = 'Enter a location (preset, GPS, or lat/lon/TZ).';
    return;
  }
  var from = parseDateInput(fromIn.value), to = parseDateInput(toIn.value);
  var spanDays = Math.round(P.gregorianToJd(to.year, to.month, to.day, 12) -
                            P.gregorianToJd(from.year, from.month, from.day, 12));
  if (spanDays < 0 || spanDays > 366) {
    statusEl.textContent = 'Choose a range of at most 366 days.';
    return;
  }
  var days = [];
  var cur = from;
  for (var i = 0; i <= spanDays; i++) {
    days.push(P.dailyPanchaanga(cur, loc.lat, loc.lon, loc.tz));
    cur = P.addDaysCivil(cur.year, cur.month, cur.day, 1);
  }
  lastDays = days;
  lastTzid = loc.name;
  var html = '<table><thead><tr>' +
    '<th>Date</th><th>Weekday</th><th>Tithi</th><th>Nakṣatra</th><th>Yoga</th><th>Karana</th>' +
    '<th>Lunar month</th><th>Sunrise</th><th>Sunset</th><th>Moonrise</th><th>Moonset</th>' +
    '</tr></thead><tbody>';
  days.forEach(function (d) {
    var monthStr = d.lunarMonth === null ? '-'
      : (P.CHANDRA_MASA_HK[Math.floor(d.lunarMonth)] || '') + (d.lunarMonth % 1 ? ' (adhika)' : '');
    html += '<tr><td>' + isoDate(d.date) + '</td><td>' + WEEKDAYS[d.weekday] + '</td>' +
      '<td>' + P.tithiName(d.tithiAtSunrise) + '</td>' +
      '<td>' + (P.NAKSHATRA_HK[d.nakshatraAtSunrise] || '-') + '</td>' +
      '<td>' + (d.yogaAtSunrise || '-') + '</td><td>' + (d.karanaAtSunrise || '-') + '</td>' +
      '<td>' + monthStr + ' (' + d.lunarMonth + ')</td>' +
      '<td>' + d.sunriseLocal + '</td><td>' + d.sunsetLocal + '</td>' +
      '<td>' + (d.moonriseLocal || '-') + '</td><td>' + (d.moonsetLocal || '-') + '</td></tr>';
  });
  html += '</tbody></table>';
  outEl.innerHTML = html;
  icsBtn.disabled = false;
  statusEl.textContent = 'Generated ' + days.length + ' day(s) for ' + loc.name +
    ' (' + loc.lat + ', ' + loc.lon + ', UTC' + (loc.tz >= 0 ? '+' : '') + loc.tz + ').';
}
root.querySelector('#pp-gen').addEventListener('click', generate);
icsBtn.addEventListener('click', function () {
  if (!lastDays) return;
  var ics = P.buildICS(lastDays, null);
  var blob = new Blob([ics], { type: 'text/calendar;charset=utf-8' });
  var a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = 'panchanga-' + isoDate(lastDays[0].date) + '-' + isoDate(lastDays[lastDays.length - 1].date) + '.ics';
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(function () { URL.revokeObjectURL(a.href); }, 5000);
});

fillPresets();
applyLocation(PRESETS[0]);
var t = todayCivil();
fromIn.value = isoDate(t);
var t30 = P.addDaysCivil(t.year, t.month, t.day, 30);
toIn.value = isoDate(t30);
generate();
})();
