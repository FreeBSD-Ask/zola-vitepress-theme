/* Pagefind search dialog, ported from the reference site's search plugin. The
 * markup lives in templates/partials/search-modal.html, the stylesheet in
 * sass/vendor/_search.scss (lifted from the site's CSS bundle). */
(function () {
  'use strict';

  var modal = document.getElementById('VPSearchModal');
  var input = document.getElementById('VPSearchInput');
  if (!modal || !input) return;

  var emptyText = modal.getAttribute('data-search-empty-text') || 'No results found.';
  var loadingText = modal.getAttribute('data-search-loading-text') || 'Searching…';
  var indexMissingText = modal.getAttribute('data-search-index-missing-text') || 'The search index has not been built yet. Run zola build and pagefind_extended --site public first.';
  var headingTemplate = modal.getAttribute('data-search-heading') || 'Total: {{searchResult}} search results.';
  var pagefindPath = modal.getAttribute('data-search-pagefind') || '/pagefind/pagefind.js';

  var list = modal.querySelector('[data-search-list]');
  var sizer = modal.querySelector('[command-list-sizer]');
  var layout = document.querySelector('.Layout');
  var emptyBox = modal.querySelector('[data-search-empty]');
  var groupBox = modal.querySelector('[data-search-group]');
  var headingBox = modal.querySelector('[data-search-heading]');
  var itemsBox = modal.querySelector('[data-search-items]');
  var footer = modal.querySelector('[data-search-footer]');
  var clearBtn = modal.querySelector('[data-search-clear]');
  var detailBtn = modal.querySelector('[data-search-detail]');
  var dialog = modal.querySelector('[data-search-dialog]');
  var mask = modal.querySelector('[data-search-mask]');

  var pagefind = null;
  var pagefindLoading = null;
  var results = [];
  var totalMatches = 0;
  var active = -1;
  // Monotonic request generation: ignores stale async results even when the
  // user types back to an earlier string ("ab" -> "abc" -> "ab").
  var searchSeq = 0;
  var timer = null;
  var composing = false;
  var detail = false;
  try { detail = localStorage.getItem('pagefind-search-showDetail') === 'true'; } catch (e) {}

  /* Pagefind returns every matching page, and each page's data() fetches a
     fragment. A common term like "FreeBSD" matches thousands of pages in the
     aggregate site, so loading them all is slow and any single failed request
     would reject the whole batch and leave the dialog empty. Fetch only the
     first RESULT_PAGE_LIMIT pages and ignore individual failures.

     Each result costs one fragment request, so this cap is also the request
     budget: 50 matched "freebsd" meant 50 fragments / ~280 KB and took 4-11 s
     to paint. 15 keeps the palette responsive and still fills the visible
     list (the dialog scrolls well before that); deepen it later if needed. */
  var RESULT_PAGE_LIMIT = 15;

  /* Chinese, Japanese, Korean and Thai have no word delimiters, and Pagefind
     matches the query's segments with AND semantics. A query like 文件系统
     therefore matches every page containing 文件 and 系统, which on a large
     documentation site is most of the corpus, and long pages with many
     headings outrank the section that actually discusses the phrase. For these
     queries we fetch a deeper candidate set, then re-rank by exact phrase and
     by title/heading hits, with a penalty for long pages. */
  var CJK_CANDIDATE_LIMIT = 25;
  var CJK_QUERY_RE = /[\u0E00-\u0E7F\u3040-\u30FF\u3400-\u4DBF\u4E00-\u9FFF\uAC00-\uD7AF\uF900-\uFAFF]/;
  var META_PAGE_RE = /(^|\/)(agents|changelog|readme|contributing|security|code_of_conduct|license)(\.md)?(\/|$)/i;

  var segmenter = null;
  var pageLang = document.documentElement.lang || undefined;
  try {
    if (window.Intl && Intl.Segmenter) segmenter = new Intl.Segmenter(pageLang, { granularity: 'word' });
  } catch (e) { /* optional */ }

  /* Segment only languages that have no word delimiters. Intl.Segmenter's
     word granularity also splits Latin queries on punctuation
     (getting-started → getting - started, C++ → C + +), which changes
     Pagefind's tokens and breaks hyphenated/punctuated queries. Spaced
     languages are passed through unchanged, as the comment always claimed. */
  function optimizeQuery(text) {
    if (!segmenter || !isCjkQuery(text)) return text;
    var words = [];
    var iter = segmenter.segment(text);
    for (var item of iter) words.push(item.segment);
    return words.join(' ').replace(/\s+/g, ' ').trim() || text;
  }

  // Tokens for excerpt verification must come from the raw query: the
  // segmented form for CJK inserts separators that never appear in a page's
  // highlighted text, and Latin queries must keep hyphenated words intact.
  function queryTokens(text) {
    return text.toLowerCase().split(/\s+/).filter(function (token) {
      return token.length > 0;
    });
  }

  function commonPrefixLength(a, b) {
    var max = Math.min(a.length, b.length);
    var i = 0;
    while (i < max && a.charCodeAt(i) === b.charCodeAt(i)) i++;
    return i;
  }

  /* Pagefind 在零结果时会把查询词截短再搜一遍（zzzz → zz），于是
     “zzzz”会召回一批只含 ZZ 或 ti3zz4 的页面。这里用高亮片段核对
     查询词：高亮词与某个查询词至少共享 3 个字符（查询词更短时要求
     整词相同）才保留。freebs → FreeBSD、connected → Connect 这类
     正常的前缀与词干命中不受影响；标题命中没有高亮片段，无法判断，
     照旧保留。 */
  // Excerpts are HTML: entities like &amp; or &#39; would otherwise survive
  // into the comparison and make a perfectly relevant hit look unrelated.
  var entityDecoder = null;
  function decodeEntities(text) {
    if (text.indexOf('&') === -1) return text;
    if (!entityDecoder) entityDecoder = document.createElement('textarea');
    entityDecoder.innerHTML = text;
    return entityDecoder.value;
  }

  function hasRelevantMark(data, tokens) {
    var marks = [];
    function collect(html) {
      if (!html) return;
      var re = /<mark>([\s\S]*?)<\/mark>/gi;
      var match;
      while ((match = re.exec(html))) {
        var text = decodeEntities(match[1].replace(/<[^>]*>/g, '')).trim().toLowerCase();
        if (text) marks.push(text);
      }
    }
    collect(data.excerpt);
    (data.sub_results || []).forEach(function (sub) { collect(sub.excerpt); });
    if (!marks.length) return true;
    return marks.some(function (mark) {
      return tokens.some(function (token) {
        return commonPrefixLength(mark, token) >= Math.min(3, token.length);
      });
    });
  }

  function isCjkQuery(text) {
    return CJK_QUERY_RE.test(text);
  }

  /* Pagefind's own tokens are not available on the client, so compare the
     raw query against each candidate's plain text. Whitespace is removed so
     that "安装 FreeBSD" matches "安装FreeBSD" as well as "安装 FreeBSD". */
  function compactText(value) {
    return String(value || '').replace(/\s+/g, '').toLowerCase();
  }

  function countOccurrences(haystack, needle) {
    if (!haystack || !needle) return 0;
    var count = 0;
    var index = 0;
    while ((index = haystack.indexOf(needle, index)) !== -1) {
      count++;
      index += needle.length;
    }
    return count;
  }

  /* Pagefind ranks pages, not sections, and gives every heading a boost. A
     long status report with dozens of headings therefore outranks the one
     page that is actually about the query. This score keeps Pagefind's order
     as a prior, then rewards the exact phrase in the title, headings and body
     and penalises long pages and repository meta files. */
  function cjkScore(data, rank, text) {
    var needle = compactText(text);
    var content = compactText((data.content || data.raw_content || data.plain_excerpt || data.excerpt || '').replace(/<[^>]*>/g, ''));
    var title = compactText(data.meta && data.meta.title);
    var headings = (data.anchors || []).map(function (anchor) {
      return compactText(anchor.text);
    }).join('');
    var bodyCount = countOccurrences(content, needle);
    var titleHit = needle && title.indexOf(needle) !== -1;
    var headingHit = needle && headings.indexOf(needle) !== -1;
    var score = (CJK_CANDIDATE_LIMIT - rank) * 1.5;
    if (titleHit) score += 120;
    if (headingHit) score += 40;
    score += Math.min(bodyCount, 20) * 3;
    score -= Math.log(Math.max(data.word_count || 10, 10)) / Math.LN10 * 15;
    if (!bodyCount && !titleHit && !headingHit) score -= 80;
    if (META_PAGE_RE.test(data.url || '') || /\.md$/i.test(title)) score -= 150;
    return score;
  }

  /* Port of formatPagefindResult() from the plugin's search.ts: keep the
     highest-weighted sub-result of each page, build its heading trail from the
     anchors and use the excerpt as the description. */
  function decodeBase64AndDeserialize(value) {
    if (!value) return {};
    try {
      var binary = atob(value);
      if (typeof TextDecoder === 'function') {
        var bytes = new Uint8Array(binary.length);
        for (var i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
        return JSON.parse(new TextDecoder('utf-8').decode(bytes));
      }
      return JSON.parse(decodeURIComponent(escape(binary)));
    } catch (e) {
      return {};
    }
  }

  function parseSubResult(sub, anchors, result) {
    var route = (sub && sub.url) || result.url;
    var description = (sub && sub.excerpt) || result.excerpt;
    var locationsAnchors = (anchors || []).filter(function (anchor) {
      if (!sub || !sub.anchor) return false;
      try {
        return anchor.location <= sub.anchor.location && anchor.element <= sub.anchor.element;
      } catch (e) {
        return false;
      }
    });
    locationsAnchors.reverse();
    var seen = {};
    var filtered = [];
    locationsAnchors.forEach(function (anchor) {
      if (seen[anchor.element]) return;
      seen[anchor.element] = true;
      filtered.unshift(anchor);
    });
    var title = filtered.length
      ? filtered.map(function (t) { return t.text.trim(); }).filter(Boolean).join(' > ')
      : result.meta.title;
    // Copy before deleting: `result.meta` belongs to Pagefind's cached fragment.
    var meta = Object.assign({}, result.meta || {});
    var extra = decodeBase64AndDeserialize(meta.base64);
    delete meta.base64;
    return {
      route: route,
      meta: Object.assign({}, meta, extra, { title: title, description: description })
    };
  }

  function formatPagefindResult(result, count, matchQuery) {
    var subResults = result.sub_results || [];
    var anchors = result.anchors || [];
    var needle = matchQuery ? compactText(matchQuery) : '';
    if (needle) {
      // Show the section that contains the phrase the reader typed, not just
      // the highest-weighted section of the page.
      var matching = subResults.find(function (sub) {
        var excerptText = String(sub.plain_excerpt || sub.excerpt || '').replace(/<[^>]*>/g, '');
        return compactText(excerptText).indexOf(needle) !== -1;
      });
      if (matching) return [parseSubResult(matching, anchors, result)];
    }
    var weighted = (result.weighted_locations || []).slice().sort(function (a, b) {
      if (b.weight === a.weight) return a.location - b.location;
      return b.weight - a.weight;
    });
    var picked = [];
    for (var i = 0; i < weighted.length && picked.length < count; i++) {
      var location = weighted[i].location;
      var candidates = subResults.filter(function (sub) {
        var locations = sub.locations || [];
        if (typeof locations[0] !== 'number') return false;
        var max = locations.length === 1 ? Number.POSITIVE_INFINITY : locations[locations.length - 1];
        return locations[0] <= location && location <= max;
      });
      var best = null;
      candidates.forEach(function (sub) {
        if (!best || (sub.locations || []).length > (best.locations || []).length) best = sub;
      });
      if (best) picked.push(best);
    }
    picked.sort(function (a, b) {
      var minA = (a.locations || [])[0];
      var minB = (b.locations || [])[0];
      if (minA == null || minB == null) return 0;
      return minA - minB;
    });
    // A page can match while none of its weighted locations falls inside a
    // sub-result range; keep it with the leading sub-results instead of
    // dropping the hit.
    if (!picked.length) picked = subResults.slice(0, count);
    var seenTitles = {};
    return picked.map(function (sub) { return parseSubResult(sub, anchors, result); }).filter(function (item) {
      if (seenTitles[item.meta.title]) return false;
      seenTitles[item.meta.title] = true;
      return true;
    });
  }

  function escapeHtml(value) {
    return String(value || '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  /* Pagefind's excerpt is HTML with <mark> tags. Walk the parsed tree and
     rebuild only escaped text plus attribute-free <mark> wrappers instead of
     serialising the DOM back through innerHTML: an unexpected index value must
     not be able to inject elements or event handlers (including mutation-XSS
     forms that survive a parse/serialise round trip). */
  function sanitizeExcerpt(value) {
    var template = document.createElement('template');
    template.innerHTML = String(value || '');
    var out = '';
    function walk(node, inMark) {
      if (node.nodeType === 3) {
        var text = escapeHtml(node.nodeValue);
        out += inMark ? '<mark>' + text + '</mark>' : text;
        return;
      }
      if (node.nodeType !== 1 && node.nodeType !== 11) return;
      var mark = inMark || (node.nodeType === 1 && node.tagName === 'MARK');
      for (var child = node.firstChild; child; child = child.nextSibling) {
        walk(child, mark);
      }
    }
    walk(template.content, false);
    return out;
  }

  function safeRoute(value) {
    if (typeof value !== 'string') return '';
    try {
      var url = new URL(value, location.href);
      if (url.origin !== location.origin) return '';
      return url.pathname + url.search + url.hash;
    } catch (e) {
      return '';
    }
  }

  function loadPagefind() {
    if (pagefind) return Promise.resolve(pagefind);
    if (pagefindLoading) return pagefindLoading;
    pagefindLoading = import(pagefindPath).then(function (module) {
      var ready = typeof module.init === 'function'
        ? module.init().then(function () { return module; })
        : Promise.resolve(module);
      // Only cache the module once init() succeeded: assigning it before init
      // left a broken module in `pagefind` after a transient wasm/index
      // failure, so every later call returned the uninitialised object.
      return ready.then(function (initialized) {
        pagefind = initialized;
        return initialized;
      });
    }).catch(function (error) {
      pagefindLoading = null;
      throw error;
    });
    return pagefindLoading;
  }

  function setEmpty(message) {
    results = [];
    active = -1;
    emptyBox.textContent = message;
    emptyBox.hidden = false;
    // Announce busy state so the first query, which still has to fetch the
    // index and result fragments, reads as "working" instead of "no results".
    emptyBox.setAttribute('aria-busy', message === loadingText ? 'true' : 'false');
    emptyBox.classList.toggle('is-loading', message === loadingText);
    groupBox.hidden = true;
    footer.hidden = true;
    clearBtn.disabled = !input.value;
    // 没有结果时不要留一个空的 listbox：role 需要 option 子项，空列表会让
    // 屏幕阅读器与 axe 都报“缺少必需子元素”。只在 render() 注入结果后
    // 才把列表暴露成 listbox。
    if (list) list.removeAttribute('role');
    input.setAttribute('aria-expanded', 'false');
    input.removeAttribute('aria-activedescendant');
  }

  function render() {
    if (!results.length) {
      setEmpty(emptyText);
  // <dialog> 的 Esc 会触发原生 close 事件；同步到 close() 以恢复滚动锁与 inert。
  modal.addEventListener('close', function () { if (!modal.hidden) return; close(); });
      return;
    }
    emptyBox.hidden = true;
    // Clear the busy flag left by setEmpty(loadingText); otherwise the hidden
    // status box keeps announcing "searching" after results are on screen.
    emptyBox.setAttribute('aria-busy', 'false');
    emptyBox.classList.remove('is-loading');
    groupBox.hidden = false;
    footer.hidden = false;
    if (list) list.setAttribute('role', 'listbox');
    input.setAttribute('aria-expanded', 'true');
    var shownTotal = Math.max(totalMatches, results.length);
    headingBox.textContent = headingTemplate.replace('{{searchResult}}', String(shownTotal));
    var html = '';
    results.forEach(function (item, index) {
      var title = escapeHtml(item.meta.title || '');
      var description = sanitizeExcerpt(item.meta.description || '');
      var href = safeRoute(item.route) || '#';
      html += '<a command-item role="option" id="vp-search-option-' + index + '" aria-selected="' + (index === active) + '" aria-disabled="false" command-item-key="' + index + '" tabindex="-1" href="' + escapeHtml(href) + '" data-value="' + escapeHtml(item.route) + '" data-index="' + index + '">';
      html += '<div class="link"><div class="title"><span class="headings"><i class="prefix"># </i>' + title + '</span></div>';
      if (description) html += '<div class="des">' + description + '</div>';
      html += '</div></a>';
    });
    itemsBox.innerHTML = html;
    if (list) list.scrollTop = 0;
    Array.prototype.forEach.call(itemsBox.querySelectorAll('[command-item]'), function (el) {
      el.addEventListener('mouseenter', function () { setActive(Number(el.getAttribute('data-index'))); });
      el.addEventListener('click', function (event) {
        // Keep Ctrl/Cmd/Shift/middle-click as native new-tab/new-window opens;
        // a plain click closes the dialog and navigates in place.
        if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) return;
        event.preventDefault();
        var target = safeRoute(el.getAttribute('data-value'));
        close();
        if (target && target !== location.pathname) location.href = target;
      });
    });
    if (active >= 0) setActive(active, false);
  }

  function setActive(index, scroll) {
    if (index < 0 || index >= results.length) return;
    active = index;
    Array.prototype.forEach.call(itemsBox.querySelectorAll('[command-item]'), function (el, i) {
      el.setAttribute('aria-selected', String(i === index));
    });
    var current = itemsBox.querySelector('[command-item][aria-selected="true"]');
    if (!current) return;
    // The focus stays in the combobox input; aria-activedescendant tells
    // assistive technology which option the arrow keys moved to.
    if (current.id) input.setAttribute('aria-activedescendant', current.id);
    if (!list) return;
    if (scroll === false) return;
    // Only scroll when the item is actually outside the scroll container.
    // An unconditional scrollIntoView also scrolls the "N results" heading
    // out of view on the first render.
    var listRect = list.getBoundingClientRect();
    var itemRect = current.getBoundingClientRect();
    if (itemRect.top < listRect.top || itemRect.bottom > listRect.bottom) {
      current.scrollIntoView({ block: 'nearest' });
    }
  }

  function search(text) {
    var seq = ++searchSeq;
    if (!text.trim()) {
      totalMatches = 0;
      setEmpty(emptyText);
      return;
    }
    var tokens = queryTokens(text);
    var cjk = isCjkQuery(text);
    // Show progress immediately: the first query has to fetch the wasm index
    // and one fragment per result, which took several seconds on a cold cache.
    setEmpty(loadingText);
    // Debounce is owned solely by scheduleSearch(). Calling Pagefind's
    // debouncedSearch on top of it added a second 300ms sleep and returned null
    // on preemption, which our next stage mistook for an empty result set.
    loadPagefind().then(function (module) {
      return module.search(optimizeQuery(text));
    }).then(function (response) {
      if (seq !== searchSeq || !response) return null;
      if (!response.results || !response.results.length) {
        totalMatches = 0;
        return [];
      }
      totalMatches = response.results.length;
      var limit = cjk ? CJK_CANDIDATE_LIMIT : RESULT_PAGE_LIMIT;
      return Promise.allSettled(response.results.slice(0, limit).map(function (item, index) {
        return item.data().then(function (data) {
          if (cjk) return { data: data, score: cjkScore(data, index, text) };
          if (!hasRelevantMark(data, tokens)) return null;
          return { formatted: formatPagefindResult(data, 1) };
        });
      }));
    }).then(function (settled) {
      if (seq !== searchSeq || settled === null) return;
      if (cjk) {
        results = settled.reduce(function (all, outcome) {
          if (outcome.status === 'fulfilled' && outcome.value && outcome.value.data) all.push(outcome.value);
          return all;
        }, []).sort(function (a, b) {
          return b.score - a.score;
        }).slice(0, RESULT_PAGE_LIMIT).reduce(function (all, item) {
          return all.concat(formatPagefindResult(item.data, 1, text));
        }, []);
      } else {
        results = settled.reduce(function (all, outcome) {
          if (outcome.status !== 'fulfilled' || !outcome.value) return all;
          return all.concat(outcome.value.formatted);
        }, []);
      }
      active = results.length ? 0 : -1;
      render();
    }).catch(function () {
      if (seq !== searchSeq) return;
      setEmpty(indexMissingText);
    });
  }

  function applyDetail() {
    dialog.classList.toggle('detail-list', detail);
    detailBtn.classList.toggle('active', detail);
    detailBtn.setAttribute('aria-pressed', String(detail));
  }

  var lastFocus = null;
  var previousOverflow = null;
  var holdsScrollLock = false;

  function lockScroll() {
    if (window.__zolaScrollLock) {
      window.__zolaScrollLock.lock();
    } else {
      if (previousOverflow === null) previousOverflow = document.body.style.overflow;
      document.body.style.overflow = 'hidden';
    }
    holdsScrollLock = true;
  }

  function unlockScroll() {
    if (!holdsScrollLock) return;
    holdsScrollLock = false;
    if (window.__zolaScrollLock) {
      window.__zolaScrollLock.unlock();
    } else {
      document.body.style.overflow = previousOverflow || '';
      previousOverflow = null;
    }
  }

  function clearQueryParam() {
    try {
      if (!window.history || typeof history.replaceState !== 'function') return;
      var url = new URL(location.href);
      if (!url.searchParams.has('q')) return;
      url.searchParams.delete('q');
      history.replaceState(history.state, '', url.pathname + url.search + url.hash);
    } catch (e) {}
  }

  function open() {
    if (modal.open || !modal.hidden) return;
    lastFocus = document.activeElement;
    // Lock the scroll before mutating the DOM: lockBody reads innerWidth and
    // clientWidth to detect a classic scrollbar. Reading layout after
    // unhiding the dialog and setting `inert` on the layout container forced a
    // full-document style recalc (~66 ms in the 2026-12-22 CPU profile).
    // <dialog> 由浏览器提供模态语义（焦点陷阱、Esc、inert 背景）；
    // 这里仍保留计数滚动锁与 layout.inert，保证与其它弹层一致。
    lockScroll();
    if (typeof modal.showModal === 'function') modal.showModal();
    else modal.hidden = false;
    // aria-modal 承诺背景不可操作；inert 一并移除 Tab 顺序与屏幕阅读器
    // 对正文的访问，关闭后恢复。
    if (layout) layout.inert = true;
    applyDetail();
    input.focus({ preventScroll: true });
    if (!input.value) setEmpty(emptyText);
    loadPagefind().catch(function () {
      if (!modal.open && modal.hidden) return;
      setEmpty(indexMissingText);
    });
  }

  function close() {
    if (!modal.open && modal.hidden) return;
    clearTimeout(timer);
    searchSeq++;
    if (typeof modal.close === 'function' && modal.open) modal.close();
    else modal.hidden = true;
    if (layout) layout.inert = false;
    unlockScroll();
    input.blur();
    input.setAttribute('aria-expanded', 'false');
    input.removeAttribute('aria-activedescendant');
    clearQueryParam();
    if (lastFocus && typeof lastFocus.focus === 'function') lastFocus.focus();
  }

  // Keep Tab inside the dialog: it is aria-modal, so focus must not wander
  // into the (now inert) page behind it.
  modal.addEventListener('keydown', function (event) {
    if (event.key !== 'Tab' || (!modal.open && modal.hidden)) return;
    var focusable = modal.querySelectorAll('input, button:not([disabled]), a[href]:not([tabindex="-1"]), [tabindex]:not([tabindex="-1"])');
    var visible = Array.prototype.filter.call(focusable, function (el) {
      return el.offsetParent !== null;
    });
    if (!visible.length) return;
    var first = visible[0];
    var last = visible[visible.length - 1];
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  });

  if (sizer && list) {
    var observer = new ResizeObserver(function () {
      list.style.setProperty('--command-list-height', sizer.offsetHeight.toFixed(1) + 'px');
    });
    observer.observe(sizer);
  }

  function prefetchPagefind() {
    // Loading the module (not the index) on hover/focus trims the first open.
    loadPagefind().catch(function () {});
  }

  Array.prototype.forEach.call(document.querySelectorAll('[data-search-open]'), function (btn) {
    btn.addEventListener('click', open);
    btn.addEventListener('pointerenter', prefetchPagefind, { once: true });
    btn.addEventListener('focus', prefetchPagefind, { once: true });
    btn.addEventListener('keydown', function (event) {
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        open();
      }
    });
  });
  Array.prototype.forEach.call(modal.querySelectorAll('[data-search-close]'), function (btn) {
    btn.addEventListener('click', close);
  });

  /* On phones the panel is a full-width sheet pinned under the header, so a
     tap on its blank space (not on a control) should dismiss it; scrolling the
     result list must not. The same gesture closes the dialog on wider screens
     through the mask click below. */
  var narrowDialog = window.matchMedia('(max-width: 767px)');

  function isInteractive(node) {
    while (node && node !== modal) {
      if (node.nodeType === 1) {
        var tag = node.tagName;
        if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'BUTTON' || tag === 'A') return true;
        if (node.hasAttribute('command-item')) return true;
      }
      node = node.parentNode;
    }
    return false;
  }

  var pointerStart = null;
  modal.addEventListener('pointerdown', function (event) {
    pointerStart = { target: event.target, x: event.clientX, y: event.clientY };
  });
  modal.addEventListener('click', function (event) {
    var start = pointerStart;
    pointerStart = null;
    if (!modal.open && modal.hidden) return;
    if (isInteractive(event.target) || (start && isInteractive(start.target))) return;
    if (start) {
      var dx = event.clientX - start.x;
      var dy = event.clientY - start.y;
      if (dx * dx + dy * dy > 100) return;
    }
    if (narrowDialog.matches || event.target === mask) close();
  });

  function scheduleSearch() {
    clearTimeout(timer);
    // Show progress as soon as the user types, not 120 ms later when the
    // debounce fires: that gap still painted "空空如也", which reads as
    // "no results" for a query that is simply still loading.
    if (input.value.trim()) setEmpty(loadingText);
    else setEmpty(emptyText);
    timer = setTimeout(function () { search(input.value); }, 120);
  }

  input.addEventListener('input', function () {
    clearBtn.disabled = !input.value;
    // IME composition (pinyin, kana, hangul) fires input for every keystroke.
    // Searching those intermediate strings wastes fragment requests and can
    // flash unrelated Latin results; wait for compositionend instead.
    if (composing) return;
    scheduleSearch();
  });

  input.addEventListener('compositionstart', function () {
    composing = true;
    clearTimeout(timer);
  });

  input.addEventListener('compositionend', function () {
    composing = false;
    scheduleSearch();
  });

  clearBtn.addEventListener('click', function () {
    clearTimeout(timer);
    searchSeq++;
    totalMatches = 0;
    input.value = '';
    clearBtn.disabled = true;
    clearQueryParam();
    input.focus();
    setEmpty(emptyText);
  });

  detailBtn.addEventListener('click', function () {
    detail = !detail;
    try { localStorage.setItem('pagefind-search-showDetail', String(detail)); } catch (e) {}
    applyDetail();
  });

  // Each result item's own click handler closes the dialog; the old
  // container-level listener called close() a second time on every click.
  // close() is also guarded, so stray callers are harmless.

  document.addEventListener('keydown', function (event) {
    // IME candidates use Enter/Arrow/Escape while composition is active;
    // handling them as search-result navigation would confirm/cancel the
    // candidate and jump to a result at the same time.
    if (event.isComposing || event.keyCode === 229) return;
    var key = event.key;
    if ((event.ctrlKey || event.metaKey) && (key === 'k' || key === 'K')) {
      event.preventDefault();
      if (modal.open || !modal.hidden) close();
      else open();
      return;
    }
    if (!modal.open && modal.hidden) return;
    if (key === 'Escape') {
      close();
      return;
    }
    // 结果导航只在焦点位于搜索输入框时接管：弹窗内的按钮与链接（详细列表、
    // 关闭、Pagefind 署名）获得焦点时，Enter 必须激活它们本身，方向键也应
    // 保留原生的滚动行为。
    if (event.target !== input) return;
    if (key === 'ArrowDown') {
      event.preventDefault();
      setActive(Math.min(active + 1, results.length - 1));
    } else if (key === 'ArrowUp') {
      event.preventDefault();
      setActive(Math.max(active - 1, 0));
    } else if (key === 'Enter') {
      event.preventDefault();
      var current = itemsBox.querySelector('[command-item][aria-selected="true"]');
      if (current) current.click();
    }
  });

  setEmpty(emptyText);

  // JSON-LD 的 SearchAction 与外部链接用 ?q= 打开站内搜索：自动弹出搜索框、
  // 填入查询并开始搜索。
  var initialQuery = '';
  try {
    initialQuery = new URLSearchParams(window.location.search).get('q') || '';
  } catch (e) {}
  if (initialQuery.trim()) {
    open();
    input.value = initialQuery;
    clearBtn.disabled = false;
    scheduleSearch();
  }
})();
