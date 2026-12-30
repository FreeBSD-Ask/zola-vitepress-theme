/* External MathJax configuration (CSP-friendly: no inline script). Must load
   before js/mathjax/tex-svg.js; both use defer so document order is kept. */
(function () {
  var meta = document.querySelector('meta[name="mathjax-fonts-path"]');
  var fontsBase = meta ? meta.getAttribute('content') : 'js/mathjax/fonts';
  window.MathJax = {
    loader: {
      load: ['a11y/semantic-enrich'],
      paths: { fonts: fontsBase }
    },
    tex: {
      inlineMath: [['$', '$'], ['\\(', '\\)']],
      displayMath: [['$$', '$$'], ['\\[', '\\]']],
      processEscapes: true
    },
    options: {
      skipHtmlTags: ['script', 'noscript', 'style', 'textarea', 'pre', 'code', 'annotation', 'annotation-xml'],
      enableEnrichment: true,
      enableSpeech: false,
      enableBraille: false,
      menuOptions: { settings: { enrich: false, speech: false, braille: false } }
    },
    svg: { fontCache: 'global' }
  };
})();
