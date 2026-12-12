+++
title = "Panchanga (JavaScript)"
description = "Generate a panchāṅga calendar entirely in your browser — no server. Pick a preset city, use your device location, or save your own; download the result as an .ics calendar."
+++

<style>
#pp-app .pp-controls {
  display: flex;
  flex-wrap: wrap;
  gap: 0.6rem 1rem;
  align-items: center;
  margin-bottom: 0.9rem;
  font-size: 0.95rem;
}
</style>

Generate a panchāṅga for any place and date range, computed
entirely on this device by a small pure-JavaScript engine
(low-precision ephemeris, ~1–2 arcmin for the Moon — sunrise/sunset
and tithi boundaries can differ by a few minutes from the
research-grade DE441 tables). Use a preset city, your device's
GPS location, or save your own coordinates. Download the result
as an `.ics` calendar you can import into any calendar app.

<div id="pp-app">
  <noscript><p>This page needs JavaScript (the calendar is computed locally in your browser).</p></noscript>
</div>

<script src="../js/panchanga.js"></script>
<script src="../js/panchanga-app.js"></script>
