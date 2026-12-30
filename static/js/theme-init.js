/* Pre-paint appearance bootstrap (externalized so CSP script-src needs no
   'unsafe-inline'). Loaded synchronously in <head> before CSS is applied to the
   body so dark mode never flashes the light palette. */
(function () {
  var stored = null;
  try { stored = localStorage.getItem('zola-theme-appearance'); } catch (e) {}
  var value = stored === 'light' || stored === 'dark' ? stored : 'auto';
  var prefersDark = window.matchMedia('(prefers-color-scheme: dark)').matches;
  var dark = value === 'dark' || (value === 'auto' && prefersDark);
  if (dark) document.documentElement.classList.add('dark');
  document.documentElement.style.colorScheme = dark ? 'dark' : 'light';
  var themeColor = document.querySelector('meta[data-theme-color]');
  if (themeColor) themeColor.setAttribute('content', dark ? '#000000' : '#ffffff');
})();
