/* External Google Analytics initialization (CSP-friendly: no inline script).
   Reads the measurement ID from <meta name="google-analytics-id"> and queues into
   dataLayer; loading via defer before or after async gtag.js is safe because
   gtag.js drains the queued dataLayer array on startup. */
(function () {
  var meta = document.querySelector('meta[name="google-analytics-id"]');
  var id = meta ? meta.getAttribute('content') : '';
  if (!id) return;
  window.dataLayer = window.dataLayer || [];
  function gtag() { window.dataLayer.push(arguments); }
  window.gtag = window.gtag || gtag;
  gtag('js', new Date());
  gtag('config', id);
})();
