/* zola-vitepress-theme interactions.
 *
 * Everything the reference site hydrates client-side, as plain ES2020 with no
 * build step: appearance switch, mobile nav screen, sidebar drawer, flyouts,
 * the nav-bar overflow engine, the outline scroll spy, code-block copy
 * buttons, last-updated formatting, image captions and zoom. The
 * server-rendered markup is complete; this file only adds state and behaviour.
 */
(function () {
  'use strict';

  var root = document.documentElement;
  var themeColorMeta = document.querySelector('meta[data-theme-color]');
  var APPEARANCE_KEY = 'zola-theme-appearance';
  var BREAKPOINT_MD = '(min-width: 48rem)';   /* sidebar / nav menu */
  var BREAKPOINT_LG = '(min-width: 60rem)';   /* xl outline aside  */
  var BREAKPOINT_XL = '(min-width: 80rem)';   /* outline visible   */

  function mq(query) {
    return window.matchMedia(query);
  }

  function each(list, fn) {
    Array.prototype.forEach.call(list, fn);
  }

  /* ------------------------------------------------------------------------
   * Transition replay
   * --------------------------------------------------------------------- */

  // Only the element that carries the enter/leave classes decides when the
  // transition is over. Walking its subtree used to call getComputedStyle on
  // up to 80 nodes per open/close, which forced a full style recalculation
  // just to read durations the root already reports.
  function longestTransition(el) {
    var max = 0;
    var cs = getComputedStyle(el);
    var durations = (cs.transitionDuration || '0s').split(',');
    var delays = (cs.transitionDelay || '0s').split(',');
    for (var i = 0; i < durations.length; i++) {
      var d = parseFloat(durations[i]) * (durations[i].indexOf('ms') > -1 ? 1 : 1000);
      var delay = parseFloat(delays[Math.min(i, delays.length - 1)] || '0') * ((delays[Math.min(i, delays.length - 1)] || '').indexOf('ms') > -1 ? 1 : 1000);
      if (d + delay > max) max = d + delay;
    }
    return max;
  }

  function transition(el, name, show) {
    clearTimeout(el.__themeTransition);
    // A reversed transition must not leave the previous enter/leave classes
    // behind: the pending cleanup timer is cancelled below, so clear both
    // sides before starting the new one.
    el.classList.remove(
      name + '-enter-from', name + '-enter-active',
      name + '-leave-from', name + '-leave-active', name + '-leave-to'
    );
    if (show) {
      el.hidden = false;
      el.classList.add(name + '-enter-from', name + '-enter-active');
      void el.offsetWidth;
      el.classList.remove(name + '-enter-from');
      el.__themeTransition = setTimeout(function () {
        el.classList.remove(name + '-enter-active');
      }, longestTransition(el) || 250);
    } else {
      el.classList.add(name + '-leave-active');
      void el.offsetWidth;
      el.classList.add(name + '-leave-to');
      el.__themeTransition = setTimeout(function () {
        el.hidden = true;
        el.classList.remove(name + '-leave-active', name + '-leave-to');
      }, longestTransition(el) || 250);
    }
  }

  /* ------------------------------------------------------------------------
   * Body scroll lock (ported from the reference site)
   * --------------------------------------------------------------------- */

  var overflowLocks = 0;
  var initialOverflow;
  var initialGutter;

  function lockBody() {
    if (++overflowLocks > 1) return;
    var html = root;
    var scrollbarTakesSpace = window.innerWidth > html.clientWidth;
    if (scrollbarTakesSpace && !getComputedStyle(html).scrollbarGutter.includes('stable') && CSS.supports('scrollbar-gutter', 'stable')) {
      initialGutter = html.style.scrollbarGutter;
      html.style.scrollbarGutter = 'stable';
    }
    initialOverflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
  }

  function unlockBody() {
    if (overflowLocks <= 0) return;
    if (--overflowLocks > 0) return;
    document.body.style.overflow = initialOverflow || '';
    if (initialGutter !== undefined) {
      root.style.scrollbarGutter = initialGutter;
      initialGutter = undefined;
    }
    initialOverflow = undefined;
  }

  // search.js is a separate file and used to save/restore body.style.overflow
  // on its own. That clobbered the drawer's lock: opening the search dialog
  // on top of an open sidebar, then closing both, left the page with
  // overflow:hidden. Both scripts now share this counted lock.
  window.__zolaScrollLock = { lock: lockBody, unlock: unlockBody };

  function focusableIn(container) {
    if (!container) return [];
    return Array.prototype.filter.call(
      container.querySelectorAll('a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'),
      function (el) {
        return el.offsetParent !== null || el.getClientRects().length > 0;
      }
    );
  }

  function focusFirst(container) {
    var items = focusableIn(container);
    if (items.length) items[0].focus();
  }

  function trapFocus(container, event) {
    if (event.key !== 'Tab') return;
    var items = focusableIn(container);
    if (!items.length) return;
    var first = items[0];
    var last = items[items.length - 1];
    if (event.shiftKey && (document.activeElement === first || !container.contains(document.activeElement))) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && (document.activeElement === last || !container.contains(document.activeElement))) {
      event.preventDefault();
      first.focus();
    }
  }

  function isVisibleElement(el) {
    return !!(el && el.getClientRects().length && getComputedStyle(el).visibility !== 'hidden');
  }

  // 屏幕阅读器播报区：复制成功等非焦点状态变化写进 aria-live，避免只改按钮
  // 文字时读屏没有任何反馈。
  var liveRegion = null;
  function announce(message) {
    if (!message) return;
    if (!liveRegion) {
      liveRegion = document.createElement('span');
      liveRegion.className = 'visually-hidden';
      liveRegion.setAttribute('role', 'status');
      liveRegion.setAttribute('aria-live', 'polite');
      liveRegion.setAttribute('aria-atomic', 'true');
      document.body.appendChild(liveRegion);
    }
    liveRegion.textContent = message;
  }

  /* ------------------------------------------------------------------------
   * 外观（浅色 / 跟随系统 / 深色）
   *
   * 存储值只认 light、auto、dark，其余一律按 auto 处理，与 base.html 内联脚本
   * 的规则相同。auto 跟随 prefers-color-scheme，并在系统主题变化时实时更新；
   * 显式选择的 light / dark 不受系统影响。
   * --------------------------------------------------------------------- */

  var systemDark = mq('(prefers-color-scheme: dark)');
  var appearanceTriggers = document.querySelectorAll('[data-appearance-toggle]');
  var appearanceOptions = document.querySelectorAll('[data-appearance-option]');
  var currentAppearance = 'auto';

  function optionLabel(value) {
    var option = document.querySelector('[data-appearance-option="' + value + '"]');
    return option ? option.textContent.trim() : '';
  }

  var appearanceLabels = {
    light: optionLabel('light'),
    auto: optionLabel('auto'),
    dark: optionLabel('dark')
  };
  // 触发按钮的名字由控件名与当前模式拼成，如“主题：跟随系统”。
  // 分隔符由 `appearance_label_separator` 主题选项（经 data 属性）提供，
  // 不再按语言代码猜全角或半角标点。
  var appearanceSeparator = root.getAttribute('data-appearance-separator');
  if (appearanceSeparator === null) appearanceSeparator = ': ';

  function storedAppearance() {
    try {
      var value = localStorage.getItem(APPEARANCE_KEY);
      return value === 'light' || value === 'dark' ? value : 'auto';
    } catch (e) {
      return 'auto';
    }
  }

  function isDark(value) {
    return value === 'dark' || (value === 'auto' && systemDark.matches);
  }

  // 开关滑块显示的是生效的主题（日或月）；模式本身写在按钮的名字里，
  // 并在菜单项、分段按钮上以 aria-checked 标出。
  function renderAppearance() {
    var state = appearanceLabels[currentAppearance] || '';
    each(appearanceTriggers, function (button) {
      var label = button.getAttribute('data-appearance-label');
      var name = label ? (state ? label + appearanceSeparator + state : label) : state;
      if (name) {
        button.setAttribute('aria-label', name);
        button.setAttribute('title', name);
      }
    });
    each(appearanceOptions, function (option) {
      var checked = option.getAttribute('data-appearance-option') === currentAppearance;
      option.setAttribute('aria-checked', String(checked));
      // 分段按钮（role="radio"）是漫游 Tab 位：只有当前项留在 Tab 序列里
      if (option.getAttribute('role') === 'radio') option.tabIndex = checked ? 0 : -1;
    });
  }

  function applyAppearance(value) {
    currentAppearance = value;
    var dark = isDark(value);
    root.classList.toggle('dark', dark);
    root.style.colorScheme = dark ? 'dark' : 'light';
    if (themeColorMeta) themeColorMeta.setAttribute('content', dark ? '#000000' : '#ffffff');
    renderAppearance();
  }

  function setAppearance(value) {
    try { localStorage.setItem(APPEARANCE_KEY, value); } catch (e) {}
    applyAppearance(value);
  }

  // base.html 的内联脚本已在首次绘制前应用过存储值；这里重新读一次，让各个
  // 控件与之一致，其间系统主题若已变化也一并跟上。
  applyAppearance(storedAppearance());

  if (systemDark.addEventListener) {
    systemDark.addEventListener('change', function () {
      // 只有跟随系统时才跟着变，显式选择不受影响
      if (storedAppearance() === 'auto') applyAppearance('auto');
    });
  }

  /* ------------------------------------------------------------------------
   * Nav bar: `top` state, mobile screen, inert background, scroll lock
   * --------------------------------------------------------------------- */

  var navBar = document.querySelector('[data-nav-bar]');
  var navScreen = document.getElementById('VPNavScreen');
  var navToggle = document.querySelector('[data-nav-toggle]');
  var screenOpen = false;

  function setScrollState() {
    if (navBar) navBar.classList.toggle('top', window.scrollY <= 0);
  }
  window.addEventListener('scroll', setScrollState, { passive: true });
  // The server renders the bar with `top`; reading scrollY here would force a
  // synchronous layout of the whole nav before first paint. Scroll events
  // (including the one fired after scroll restoration) keep the state in sync.

  var inertTargets = document.querySelectorAll('.VPSkipLink, .VPLocalNav, .VPSidebar, .VPContent, .VPBackdrop');
  // The mobile screen covers the viewport, but its header row still holds the
  // logo, search, appearance and social links. Inert those too while it is
  // open; the hamburger itself stays usable so the same button can close it.
  var navBarInertTargets = navBar ? Array.prototype.slice.call(navBar.querySelectorAll(
    '.VPNavBarTitle, .blog-search, .VPNavBarMenu, .VPNavBarTranslations, .VPNavBarAppearance, .VPNavBarSocialLinks, .VPNavBarExtra, .VPNavBarSections'
  )) : [];

  function setInert(on) {
    each(inertTargets, function (el) {
      if (on) el.setAttribute('inert', '');
      else el.removeAttribute('inert');
    });
    each(navBarInertTargets, function (el) {
      if (on) el.setAttribute('inert', '');
      else el.removeAttribute('inert');
    });
  }

  function setScreen(open) {
    if (!navScreen || !navToggle) return;
    if (open === screenOpen) return;
    screenOpen = open;
    navToggle.classList.toggle('active', open);
    navToggle.setAttribute('aria-expanded', String(open));
    if (navBar) navBar.classList.toggle('screen-open', open);
    setInert(open);
    if (open) {
      lockBody();
      if (typeof navScreen.showModal === 'function' && !navScreen.open) navScreen.showModal();
      transition(navScreen, 'fade', true);
      // Focus moves into the modal screen; the hamburger is still reached by
      // Escape (which closes and returns focus to it).
      requestAnimationFrame(function () { focusFirst(navScreen); });
    } else {
      unlockBody();
      transition(navScreen, 'fade', false);
      if (typeof navScreen.close === 'function' && navScreen.open) navScreen.close();
      if (navScreen.contains(document.activeElement) && navToggle) navToggle.focus();
    }
  }

  if (navToggle && navScreen) {
    // <dialog> 的 Esc 触发原生 close 事件；同步状态，避免 screenOpen 与 DOM 不一致。
    navScreen.addEventListener('close', function () { if (screenOpen) setScreen(false); });
    navToggle.addEventListener('click', function () { setScreen(!screenOpen); });
    navScreen.addEventListener('keydown', function (event) {
      if (!screenOpen) return;
      trapFocus(navScreen, event);
    });
    // The screen fills the viewport, so the only way back used to be the
    // hamburger. Treat a tap on blank screen space as a dismissal, while
    // leaving controls (links, buttons, inputs, the appearance switch) alone.
    // A pointer that moved means the user was scrolling the screen, not
    // tapping it; ignore that click.
    var screenTap = null;
    navScreen.addEventListener('pointerdown', function (event) {
      screenTap = { x: event.clientX, y: event.clientY };
    });
    navScreen.addEventListener('click', function (event) {
      if (event.target.closest('a')) {
        setScreen(false);
        return;
      }
      if (event.target.closest('button, input, select, textarea, label, [role="button"], .VPSwitch')) return;
      if (screenTap && Math.hypot(event.clientX - screenTap.x, event.clientY - screenTap.y) > 10) return;
      setScreen(false);
    });
    // Anything outside the screen (the rest of the nav bar, the inert page)
    // also dismisses it. The toggle is handled by its own listener.
    document.addEventListener('click', function (event) {
      if (!screenOpen) return;
      if (navScreen.contains(event.target) || (navToggle && navToggle.contains(event.target))) return;
      setScreen(false);
    });
    mq(BREAKPOINT_MD).addEventListener('change', function (event) {
      if (event.matches) setScreen(false);
    });
  }

  /* Language accordion inside the nav screen. */
  var screenLangs = document.querySelector('[data-translations-screen]');
  if (screenLangs) {
    var screenLangButton = screenLangs.querySelector('[data-translations-screen-toggle]');
    var screenLangList = screenLangs.querySelector('.list');
    if (screenLangButton && screenLangList) {
      screenLangButton.addEventListener('click', function () {
        var open = screenLangList.hidden;
        screenLangList.hidden = !open;
        screenLangs.classList.toggle('open', open);
        screenLangButton.setAttribute('aria-expanded', String(open));
      });
      screenLangList.addEventListener('click', function (event) {
        if (event.target.closest('a')) setScreen(false);
      });
    }
  }

  /* Nav groups inside the mobile screen (VPNavScreenMenuGroup). */
  each(document.querySelectorAll('[data-nav-screen-group]'), function (group) {
    var groupButton = group.querySelector(':scope > .button');
    var groupItems = group.querySelector(':scope > .items');
    if (!groupButton || !groupItems) return;
    groupButton.addEventListener('click', function () {
      var open = groupItems.hidden;
      groupItems.hidden = !open;
      group.classList.toggle('open', open);
      groupButton.setAttribute('aria-expanded', String(open));
    });
  });

  /* ------------------------------------------------------------------------
   * Sidebar drawer
   * --------------------------------------------------------------------- */

  var sidebar = document.querySelector('[data-sidebar]');
  var backdrop = document.querySelector('.VPBackdrop');
  var sidebarToggles = document.querySelectorAll('[data-sidebar-toggle]');
  var sidebarOpen = false;
  var backdropShown = false;
  var sidebarOpener = null;
  var sidebarInertTargets = ['.VPNavBar', '.VPContent', '.VPLocalNav', '.VPFooter', '.VPSkipLink']
    .map(function (selector) { return document.querySelector(selector); })
    .filter(Boolean);

  function setSidebarInert(on) {
    sidebarInertTargets.forEach(function (target) { target.inert = on; });
  }

  function setSidebar(open) {
    if (!sidebar || open === sidebarOpen) return;
    sidebarOpen = open;
    sidebar.classList.toggle('open', open);
    each(sidebarToggles, function (btn) { btn.setAttribute('aria-expanded', String(open)); });
    if (backdrop) {
      if (open && !backdropShown) {
        backdropShown = true;
        transition(backdrop, 'fade', true);
      } else if (!open && backdropShown) {
        backdropShown = false;
        transition(backdrop, 'fade', false);
      }
    }
    if (open) {
      sidebarOpener = document.activeElement;
      setSidebarInert(true);
      lockBody();
      requestAnimationFrame(function () { focusFirst(sidebar); });
    } else {
      setSidebarInert(false);
      unlockBody();
      var focusInside = sidebar && (sidebar.contains(document.activeElement) || !document.activeElement || document.activeElement === document.body);
      if (focusInside && sidebarOpener && document.contains(sidebarOpener)) sidebarOpener.focus();
      sidebarOpener = null;
    }
  }

  if (sidebar) {
    sidebar.addEventListener('keydown', function (event) {
      if (!sidebarOpen) return;
      trapFocus(sidebar, event);
    });
  }

  each(sidebarToggles, function (btn) {
    btn.addEventListener('click', function () { setSidebar(!sidebarOpen); });
  });
  if (backdrop) {
    backdrop.addEventListener('click', function () { setSidebar(false); });
  }
  mq(BREAKPOINT_LG).addEventListener('change', function (event) {
    if (event.matches) setSidebar(false);
  });

  /* 分类行溢出时显示两端的滚动按钮，并按滚动位置切换箭头。 */
  each(document.querySelectorAll('[data-section-nav]'), function (bar) {
    var list = bar.querySelector('.list');
    var buttons = bar.querySelectorAll('[data-section-scroll]');
    if (!list || !buttons.length) return;
    var frame = 0;
    function update() {
      frame = 0;
      var max = list.scrollWidth - list.clientWidth;
      var scrollable = max > 1;
      bar.classList.toggle('is-scrollable', scrollable);
      if (!scrollable) return;
      bar.classList.toggle('at-start', list.scrollLeft <= 1);
      bar.classList.toggle('at-end', list.scrollLeft >= max - 1);
    }
    function schedule() {
      if (!frame) frame = requestAnimationFrame(update);
    }
    each(buttons, function (button) {
      button.addEventListener('click', function () {
        var forward = button.getAttribute('data-section-scroll') === 'next';
        list.scrollBy({ left: (forward ? 1 : -1) * Math.max(96, list.clientWidth * 0.7), behavior: 'smooth' });
      });
    });
    list.addEventListener('scroll', schedule, { passive: true });
    window.addEventListener('resize', schedule);
    schedule();
  });

  /* Sidebar item collapse / active trail. */
  each(document.querySelectorAll('.VPSidebarItem.collapsible > .item'), function (item) {
    var box = item.parentElement;
    var caret = item.querySelector(':scope > .caret');
    function toggle(event) {
      if (event && event.target.closest('a')) return;
      var collapsed = box.classList.toggle('collapsed');
      if (caret) caret.setAttribute('aria-expanded', String(!collapsed));
    }
    if (caret) {
      caret.addEventListener('click', function (event) {
        event.preventDefault();
        event.stopPropagation();
        toggle();
      });
    }
    if (!box.classList.contains('is-link')) item.addEventListener('click', toggle);
  });

  requestAnimationFrame(function () {
    requestAnimationFrame(function () {
      each(document.querySelectorAll('.no-transition'), function (el) { el.classList.remove('no-transition'); });
    });
  });

  /* ------------------------------------------------------------------------
   * Escape handling (screen, sidebar, outline, flyouts)
   * --------------------------------------------------------------------- */

  function closeOutline() {
    setOutline(false);
  }

  // Layered dismissal: while the search dialog is open, Escape closes only the
  // topmost layer (handled by search.js). Screen, sidebar, outline and flyouts
  // stay as they are underneath and close on the next Escape.
  function searchDialogOpen() {
    var modal = document.getElementById('VPSearchModal');
    return !!(modal && (modal.open || !modal.hidden));
  }

  document.addEventListener('keydown', function (event) {
    if (event.key !== 'Escape' || searchDialogOpen()) return;
    if (screenOpen) {
      setScreen(false);
      if (navToggle) navToggle.focus();
    }
    if (sidebarOpen) setSidebar(false);
    closeOutline();
  });

  /* ------------------------------------------------------------------------
   * Local nav outline: desktop dropdown / mobile right-hand sheet
   * --------------------------------------------------------------------- */

  var outlineToggles = document.querySelectorAll('[data-outline-toggle]');
  var outlinePanel = document.getElementById('vp-local-outline');
  var outlineBackdrop = document.querySelector('[data-outline-backdrop]');
  var outlineOpen = false;
  var outlineLocked = false;
  var outlineOpener = null;
  // The panel is marked aria-modal; make the rest of the shell inert while it
  // is open so Tab and screen readers cannot wander behind it. The panel lives
  // inside .VPLocalNav, so that element (and its toggle) stays active.
  var outlineInertTargets = ['.VPNavBar', '.VPContent', '.VPSidebar', '.VPFooter', '.VPSkipLink', '.VPLocalNav > .container > .menu']
    .map(function (selector) { return document.querySelector(selector); })
    .filter(Boolean);

  function setOutlineInert(open) {
    outlineInertTargets.forEach(function (target) {
      target.inert = open;
    });
  }

  function setOutline(open) {
    if (!outlinePanel || open === outlineOpen) return;
    outlineOpen = open;
    var localNav = outlinePanel.closest('.VPLocalNav');
    if (localNav) localNav.classList.toggle('outline-open', open);
    if (open) {
      outlineOpener = document.activeElement;
      setOutlineInert(true);
      var dropdown = outlinePanel.closest('.VPLocalNavOutlineDropdown');
      if (dropdown) dropdown.style.setProperty('--vp-vh', window.innerHeight + 'px');
      transition(outlinePanel, 'flyout', true);
      if (outlineBackdrop) outlineBackdrop.hidden = false;
      // 抽屉形态才需要锁住正文；桌面的小下拉不锁。
      if (!mq(BREAKPOINT_XL).matches) {
        lockBody();
        outlineLocked = true;
      }
      if (typeof updateOutline === 'function') updateOutline();
      var closeButton = outlinePanel.querySelector('[data-outline-close]');
      if (closeButton) closeButton.focus();
    } else {
      transition(outlinePanel, 'flyout', false);
      if (outlineBackdrop) outlineBackdrop.hidden = true;
      setOutlineInert(false);
      if (outlineLocked) {
        unlockBody();
        outlineLocked = false;
      }
      if (outlineOpener && document.contains(outlineOpener)) outlineOpener.focus();
      outlineOpener = null;
    }
    each(outlineToggles, function (button) {
      button.classList.toggle('open', open);
      button.setAttribute('aria-expanded', String(open));
    });
  }

  if (outlineToggles.length && outlinePanel) {
    each(outlineToggles, function (button) {
      button.addEventListener('click', function (event) {
        event.stopPropagation();
        setOutline(!outlineOpen);
      });
    });
    document.addEventListener('click', function (event) {
      if (!outlineOpen) return;
      if (outlinePanel.contains(event.target)) return;
      if (event.target instanceof Element && event.target.closest('[data-outline-toggle]')) return;
      closeOutline();
    });
    outlinePanel.addEventListener('keydown', function (event) {
      if (!outlineOpen) return;
      trapFocus(outlinePanel, event);
    });
    outlinePanel.addEventListener('click', function (event) {
      if (event.target.closest('[data-outline-close]')) {
        closeOutline();
        return;
      }
      if (event.target.closest('a')) closeOutline();
    });
    if (outlineBackdrop) {
      outlineBackdrop.addEventListener('click', function () {
        closeOutline();
      });
    }
    // ≥80rem 时 `.VPLocalNav` 整体隐藏；若抽屉还开着就加宽窗口，关闭按钮、
    // 遮罩与面板都不可见，正文会一直处于 inert + 滚动锁死。这里随断点复位。
    mq(BREAKPOINT_XL).addEventListener('change', function (event) {
      if (event.matches && outlineOpen) setOutline(false);
    });
  }

  each(document.querySelectorAll('[data-return-top]'), function (el) {
    el.addEventListener('click', function (event) {
      event.preventDefault();
      window.scrollTo({ top: 0, behavior: 'smooth' });
    });
  });

  /* ------------------------------------------------------------------------
   * Flyouts (VPFlyout: nav language switch, the `⋯` menu and the appearance
   * trigger)
   * --------------------------------------------------------------------- */

  each(document.querySelectorAll('.VPFlyout'), function (flyout) {
    var button = flyout.querySelector(':scope > .button');
    var menu = flyout.querySelector(':scope > .menu');
    if (!button || !menu) return;
    var openedByHover = false;

    function open() {
      button.setAttribute('aria-expanded', 'true');
    }
    function close() {
      button.setAttribute('aria-expanded', 'false');
      openedByHover = false;
    }

    button.addEventListener('pointerenter', function (event) {
      if (event.pointerType !== 'mouse' || button.getAttribute('aria-expanded') === 'true') return;
      open();
      openedByHover = true;
    });
    function leave(event) {
      if (event.pointerType !== 'mouse') return;
      var to = event.relatedTarget;
      if (to && (button.contains(to) || menu.contains(to))) return;
      close();
    }
    button.addEventListener('pointerleave', leave);
    menu.addEventListener('pointerleave', leave);
    button.addEventListener('click', function (event) {
      event.stopPropagation();
      if (button.getAttribute('aria-expanded') === 'true' && openedByHover) {
        openedByHover = false;
        return;
      }
      openedByHover = false;
      if (button.getAttribute('aria-expanded') === 'true') close();
      else open();
    });
    document.addEventListener('pointerdown', function (event) {
      if (button.getAttribute('aria-expanded') === 'true' && !flyout.contains(event.target)) close();
    });
    document.addEventListener('keydown', function (event) {
      if (event.key !== 'Escape' || searchDialogOpen() || button.getAttribute('aria-expanded') !== 'true') return;
      var restoreFocus = flyout.contains(document.activeElement);
      close();
      if (restoreFocus) button.focus();
    });
    menu.addEventListener('click', function (event) {
      if (event.target.closest('a')) close();
    });
    // 与上游 useFlyout({ onBlur: close }) 对齐：Tab/Shift+Tab 把焦点移出触发
    // 按钮与面板后收起菜单，避免菜单悬浮在页面内容之上。
    flyout.addEventListener('focusout', function (event) {
      if (button.getAttribute('aria-expanded') !== 'true') return;
      if (!flyout.contains(event.relatedTarget)) close();
    });
  });

  /* ------------------------------------------------------------------------
   * 第二行分类下拉在窄屏的定位
   *
   * 窄屏的分类行要横向滚动，`overflow-x: auto` 同时裁掉纵向溢出的绝对定位
   * 面板，所以样式表把它改成 fixed 通栏面板。顶栏在 60rem 以下不吸顶，
   * `top: 109px` 只在页面顶部正确；展开时按分类行的实际底边重算一次，
   * 页面滚动过也能贴住按钮。
   * --------------------------------------------------------------------- */

  each(document.querySelectorAll('.VPNavBarSections .VPFlyout'), function (flyout) {
    var button = flyout.querySelector(':scope > .button');
    var menu = flyout.querySelector(':scope > .menu');
    if (!button || !menu) return;
    function place() {
      if (window.matchMedia('(min-width: 48rem)').matches) {
        menu.style.removeProperty('top');
        return;
      }
      var bottom = flyout.getBoundingClientRect().bottom;
      menu.style.top = Math.max(0, Math.round(bottom)) + 'px';
    }
    button.addEventListener('pointerenter', place);
    button.addEventListener('focus', place);
    button.addEventListener('click', place);
  });

  /* ------------------------------------------------------------------------
   * 外观菜单与分段按钮
   *
   * 触发按钮与面板是上面那段弹出层逻辑处理的 VPFlyout，悬停、点击、Escape 与
   * 点击外部收起都已经生效，这里不再重复。补的是 menubutton 的键盘约定
   * （WAI-ARIA APG）：键盘展开后焦点落在当前项，方向键在各项间移动，Enter 或
   * 空格选中焦点所在项，Tab 离开时收起，收起后焦点回到触发按钮。
   *
   * 本段必须排在上面那段 VPFlyout 循环之后：触发按钮的 click 监听依赖那边的
   * 监听先执行，读到 aria-expanded 的最新值再决定是否移动焦点。
   * --------------------------------------------------------------------- */

  function focusedIndex(list) {
    var index = -1;
    each(list, function (el, i) {
      if (el === document.activeElement) index = i;
    });
    return index;
  }

  each(document.querySelectorAll('[data-appearance-menu]'), function (flyout) {
    var button = flyout.querySelector(':scope > .button');
    var menu = flyout.querySelector(':scope > .menu');
    var items = menu ? menu.querySelectorAll('[data-appearance-option]') : [];
    if (!button || !items.length) return;

    function isOpen() {
      return button.getAttribute('aria-expanded') === 'true';
    }

    function checkedIndex() {
      var index = 0;
      each(items, function (item, i) {
        if (item.getAttribute('aria-checked') === 'true') index = i;
      });
      return index;
    }

    function moveTo(index) {
      items[(index + items.length) % items.length].focus();
    }

    button.addEventListener('click', function (event) {
      // 键盘触发的 click（Enter、空格）没有坐标：菜单展开后把焦点交给当前项。
      // 鼠标点开时焦点留在按钮上，按方向键再进入菜单。
      if (event.detail === 0 && isOpen()) moveTo(checkedIndex());
    });

    button.addEventListener('keydown', function (event) {
      if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
      // 方向键在按钮上直接展开菜单：向下进入当前项，向上进入最后一项
      event.preventDefault();
      button.setAttribute('aria-expanded', 'true');
      moveTo(event.key === 'ArrowDown' ? checkedIndex() : items.length - 1);
    });

    menu.addEventListener('keydown', function (event) {
      var index = focusedIndex(items);
      var target = null;
      if (event.key === 'ArrowDown') target = index < 0 ? 0 : index + 1;
      else if (event.key === 'ArrowUp') target = index < 0 ? items.length - 1 : index - 1;
      else if (event.key === 'Home') target = 0;
      else if (event.key === 'End') target = items.length - 1;
      if (target === null) return;
      event.preventDefault();
      moveTo(target);
    });

    // Tab 离开按钮与面板时收起菜单（菜单项不在 Tab 序列里）
    flyout.addEventListener('focusout', function (event) {
      if (!flyout.contains(event.relatedTarget)) button.setAttribute('aria-expanded', 'false');
    });

    // 悬停展开的面板在指针移出时由上面的通用逻辑收起；若此时焦点还在菜单项
    // 上，随 visibility 隐藏的项会丢焦点，把它交还触发按钮。
    flyout.addEventListener('pointerleave', function () {
      if (!isOpen() && menu.contains(document.activeElement)) button.focus();
    });

    each(items, function (item) {
      item.addEventListener('click', function () {
        setAppearance(item.getAttribute('data-appearance-option'));
        // 选完收起菜单，焦点回到触发按钮
        button.setAttribute('aria-expanded', 'false');
        button.focus();
      });
    });
  });

  // 导航屏幕里的分段按钮（radiogroup）：方向键在选项间移动并直接切换，当前项
  // 独占 Tab 位，与原生单选按钮的键盘行为一致。
  each(document.querySelectorAll('[data-appearance-group]'), function (group) {
    var radios = group.querySelectorAll('[data-appearance-option]');
    if (!radios.length) return;

    group.addEventListener('keydown', function (event) {
      var index = focusedIndex(radios);
      // 焦点不在任何一项上时，以当前项为起点
      if (index < 0) {
        each(radios, function (radio, i) {
          if (radio.getAttribute('aria-checked') === 'true') index = i;
        });
      }
      // 从右到左书写的页面里，左右方向键的含义对调
      var rtl = root.dir === 'rtl';
      var forward = event.key === 'ArrowDown' || event.key === (rtl ? 'ArrowLeft' : 'ArrowRight');
      var backward = event.key === 'ArrowUp' || event.key === (rtl ? 'ArrowRight' : 'ArrowLeft');
      var target = null;
      if (forward) target = index + 1;
      else if (backward) target = index - 1;
      else if (event.key === 'Home') target = 0;
      else if (event.key === 'End') target = radios.length - 1;
      if (target === null) return;
      event.preventDefault();
      var radio = radios[(target + radios.length) % radios.length];
      radio.focus();
      setAppearance(radio.getAttribute('data-appearance-option'));
    });

    each(radios, function (radio) {
      radio.addEventListener('click', function () {
        setAppearance(radio.getAttribute('data-appearance-option'));
      });
    });
  });

  /* ------------------------------------------------------------------------
   * Nav-bar priority+ overflow (port of composables/nav-overflow.ts)
   *
   * Collapse order under space pressure: translations → menu items
   * right-to-left. The appearance switch and social links (RSS among them)
   * are fixed bar utilities: their widths count as fixed occupancy and they
   * never move into the `⋯` flyout. Collapsed units stay mounted but hidden
   * (visibility: hidden + absolute), so their natural widths stay measurable.
   * --------------------------------------------------------------------- */

  var navContent = document.querySelector('[data-nav-content]');
  var navExtra = document.querySelector('[data-nav-extra]');
  if (navContent && navExtra) {
    var navMenu = navContent.querySelector('.VPNavBarMenu');
    var navItems = Array.prototype.slice.call(navContent.querySelectorAll('[data-nav-item]'));
    var clusterEls = {
      translations: navContent.querySelector('[data-nav-cluster="translations"]'),
      appearance: navContent.querySelector('[data-nav-cluster="appearance"]'),
      socialLinks: navContent.querySelector('[data-nav-cluster="socialLinks"]')
    };
    // Only the language switch may collapse; appearance and social links are
    // pinned to the bar.
    var COLLAPSIBLE_CLUSTERS = ['translations'];
    var PINNED_CLUSTERS = ['appearance', 'socialLinks'];
    var SLACK = 24;
    var EXTRA_WIDTH_ESTIMATE = 48;

    var extraToggle = navExtra.querySelector('[data-nav-extra-toggle]');
    var extraMenu = navExtra.querySelector('[data-nav-extra-menu]');
    var overflowItems = navContent.ownerDocument.querySelector('[data-nav-overflow-items]');
    var overflowItemEls = Array.prototype.slice.call(navExtra.querySelectorAll('[data-overflow-index]'));
    var overflowTranslations = navExtra.querySelector('[data-nav-overflow-translations]');
    var extraWidth = EXTRA_WIDTH_ESTIMATE;

    function allVisible() {
      return { visibleItemCount: Infinity, translations: true };
    }

    function computeNavFit(input) {
      var itemsTotal = input.itemWidths.reduce(function (sum, w) { return sum + w; }, 0);
      var translationsWidth = input.translations || 0;
      if (itemsTotal + translationsWidth <= input.available) return allVisible();
      var budget = input.available - input.extraWidth;
      if (itemsTotal > budget) {
        var used = 0;
        var visibleItemCount = 0;
        for (var i = 0; i < input.itemWidths.length; i++) {
          if (used + input.itemWidths[i] > budget) break;
          used += input.itemWidths[i];
          visibleItemCount++;
        }
        // Once menu items overflow, the language switch joins them.
        return { visibleItemCount: visibleItemCount, translations: input.translations == null };
      }
      return { visibleItemCount: Infinity, translations: itemsTotal + translationsWidth <= budget };
    }

    function applyNavFit(result) {
      var anything = result.visibleItemCount !== Infinity || !result.translations;
      navItems.forEach(function (el, index) {
        el.classList.toggle('collapsed', index >= result.visibleItemCount);
      });
      if (clusterEls.translations) clusterEls.translations.classList.toggle('collapsed', !result.translations);
      var firstOverflow = result.visibleItemCount === Infinity ? navItems.length : result.visibleItemCount;
      overflowItemEls.forEach(function (el, index) {
        el.hidden = index < firstOverflow;
      });
      if (overflowItems) overflowItems.hidden = firstOverflow >= navItems.length;
      if (overflowTranslations) overflowTranslations.hidden = result.translations || !clusterEls.translations;
      navExtra.hidden = !anything;
    }

    function measure(el) {
      return Math.max(el.offsetWidth, el.scrollWidth);
    }

    function updateNavOverflow() {
      if (!mq(BREAKPOINT_MD).matches) {
        applyNavFit(allVisible());
        return;
      }
      if (navExtra.offsetWidth > 0) extraWidth = navExtra.offsetWidth;
      var fixed = 0;
      var gapCount = 0;
      Array.prototype.forEach.call(navContent.children, function (child) {
        if (child.hidden || getComputedStyle(child).display === 'none') return;
        gapCount += 1;
        if (child === navMenu || child === navExtra) return;
        for (var unit in clusterEls) {
          if (clusterEls[unit] === child) return;
        }
        // The site's search box carries a left margin so its visible edge lines
        // up with the H1. The upstream engine only measures offsetWidth, which
        // would leave that margin out of the budget and let the menu overflow
        // into the search field; include the horizontal margins.
        var style = getComputedStyle(child);
        var basis = style.flexBasis && style.flexBasis.slice(-2) === 'px' ? parseFloat(style.flexBasis) : 0;
        var grows = (parseFloat(style.flexGrow) || 0) > 0;
        // A growing child (the search box) reports its current grown width in
        // offsetWidth; budget against its flex-basis instead so hiding a menu
        // item does not look like it frees less space than it really does.
        var width = grows && basis > 0 ? basis : child.offsetWidth;
        fixed += width +
          (parseFloat(style.marginLeft) || 0) +
          (parseFloat(style.marginRight) || 0);
      });
      // The bar lays its visible flex children out with a column gap; the
      // upstream engine only adds widths and margins, so count the gaps too.
      var contentStyle = getComputedStyle(navContent);
      var contentGap = parseFloat(contentStyle.columnGap) || parseFloat(contentStyle.gap) || 0;
      if (gapCount > 1) fixed += contentGap * (gapCount - 1);
      // Pinned clusters never collapse, so subtract their natural widths
      // (and margins, if any) from the space the menu and language switch can use.
      PINNED_CLUSTERS.forEach(function (unit) {
        var el = clusterEls[unit];
        if (!el) return;
        var style = getComputedStyle(el);
        fixed += measure(el) +
          (parseFloat(style.marginLeft) || 0) +
          (parseFloat(style.marginRight) || 0);
      });
      // Menu items are separated by the list's gap as well; the upstream
      // engine measured only each item's own width.
      var listGap = 0;
      if (navMenu) {
        var list = navMenu.querySelector('.list');
        if (list) {
          var listStyle = getComputedStyle(list);
          listGap = parseFloat(listStyle.columnGap) || parseFloat(listStyle.gap) || 0;
        }
      }
      var itemWidths = navItems.map(function (el, index) {
        return measure(el) + (index > 0 ? listGap : 0);
      });
      applyNavFit(computeNavFit({
        itemWidths: itemWidths,
        translations: clusterEls.translations ? measure(clusterEls.translations) : null,
        available: navContent.clientWidth - fixed - SLACK,
        extraWidth: extraWidth
      }));
    }

    var navOverflowScheduled = false;
    function scheduleNavOverflow() {
      if (navOverflowScheduled) return;
      navOverflowScheduled = true;
      requestAnimationFrame(function () {
        navOverflowScheduled = false;
        updateNavOverflow();
      });
    }

    window.addEventListener('resize', scheduleNavOverflow);
    // Observe only the container width. Observing the items and clusters made
    // applyNavFit's own class/hidden changes feed back into another measurement
    // (a full style+layout pass each time); item widths only change with the
    // container, fonts or a breakpoint, all handled here.
    if (typeof ResizeObserver === 'function') {
      var navObserverFirst = true;
      var navObserver = new ResizeObserver(function () {
        // The initial callback fires right after observe(); the synchronous
        // measurement below already covers that layout.
        if (navObserverFirst) { navObserverFirst = false; return; }
        scheduleNavOverflow();
      });
      navObserver.observe(navContent);
    }
    mq(BREAKPOINT_MD).addEventListener('change', scheduleNavOverflow);
    if (document.fonts && document.fonts.ready) {
      document.fonts.ready.then(scheduleNavOverflow).catch(function () {});
    }
    updateNavOverflow();
  }

  /* ------------------------------------------------------------------------
   * Outline scroll spy (port of composables/outline.ts useActiveAnchor)
   * --------------------------------------------------------------------- */

  // 桌面右侧栏与移动端抽屉共用同一份目录链接；两边都要跟随滚动高亮。
  var outlineLinks = Array.prototype.slice.call(document.querySelectorAll('.outline-link'));
  var marker = document.querySelector('.VPDocAside .outline-marker');
  var activeOutlineLinks = [];
  var ignoreScrollOnce = false;

  function absoluteTop(element) {
    var top = 0;
    while (element && element !== document.body) {
      if (!element) return NaN;
      top += element.offsetTop;
      element = element.offsetParent;
    }
    return element ? top : NaN;
  }

  // 标题位置缓存：滚动时只做一次数组比较，不再每 100ms 查询 DOM、读
  // offsetTop 与 computed style。布局变化（窗口缩放、图片/题注插入、字体
  // 载入）时置空，下一次滚动重新测量。
  var outlineCache = null;

  // One heading is only a candidate if the rendered outline actually has a
  // link for it. With a restricted outline_level (e.g. only h2 or [2, 3]) the
  // old code still activated excluded h3–h6 headings, which pointed at no
  // link and cleared every visible highlight.
  function outlineLinkForId(id) {
    for (var i = 0; i < outlineLinks.length; i++) {
      var href = outlineLinks[i].getAttribute('href') || '';
      if (href === '#' + id) return outlineLinks[i];
      if (href.charAt(0) === '#') {
        var decoded = href.slice(1);
        try { decoded = decodeURIComponent(decoded); } catch (e) { /* keep raw */ }
        if (decoded === id) return outlineLinks[i];
      }
    }
    return null;
  }

  function outlineHeadings() {
    if (outlineCache) return outlineCache;
    outlineCache = Array.prototype.slice.call(document.querySelectorAll('.VPDoc h1[id], .VPDoc h2[id], .VPDoc h3[id], .VPDoc h4[id], .VPDoc h5[id], .VPDoc h6[id]'))
      .filter(function (el) { return el.id && el.hasChildNodes() && outlineLinkForId(el.id); })
      .map(function (el) {
        return {
          link: '#' + el.id,
          top: absoluteTop(el),
          scrollMarginTop: parseFloat(getComputedStyle(el).scrollMarginTop) || 0
        };
      })
      .filter(function (item) { return !isNaN(item.top); })
      .sort(function (a, b) { return a.top - b.top; });
    return outlineCache;
  }

  var outlineReschedule = null;

  function invalidateOutline() {
    outlineCache = null;
    // Clearing the cache without re-running the spy left the highlight stale
    // until the next scroll event, which may never come (lazy images, font
    // swap, caption wrapping can all move headings after load).
    if (outlineReschedule) outlineReschedule();
  }

  function activateOutlineLink(hash) {
    var matched = [];
    if (hash != null) {
      var id = hash.replace(/^#/, '');
      try { id = decodeURIComponent(id); } catch (e) { /* keep the raw fragment */ }
      for (var i = 0; i < outlineLinks.length; i++) {
        var href = outlineLinks[i].getAttribute('href') || '';
        var sameHash = href === '#' + id;
        if (!sameHash && href.charAt(0) === '#') {
          var decoded = href.slice(1);
          try { decoded = decodeURIComponent(decoded); } catch (e2) { /* keep the raw fragment */ }
          sameHash = decoded === id;
        }
        if (sameHash) matched.push(outlineLinks[i]);
      }
    }
    var same = matched.length === activeOutlineLinks.length;
    for (var j = 0; same && j < matched.length; j++) {
      if (matched[j] !== activeOutlineLinks[j]) same = false;
    }
    if (same) return;
    each(activeOutlineLinks, function (link) { link.classList.remove('active'); });
    activeOutlineLinks = matched;
    each(activeOutlineLinks, function (link) { link.classList.add('active'); });

    var asideLink = null;
    var panelLink = null;
    for (var k = 0; k < activeOutlineLinks.length; k++) {
      if (!isVisibleElement(activeOutlineLinks[k])) continue;
      if (!asideLink && activeOutlineLinks[k].closest('.VPDocAside')) asideLink = activeOutlineLinks[k];
      if (!panelLink && activeOutlineLinks[k].closest('.VPLocalNavOutlineDropdown')) panelLink = activeOutlineLinks[k];
    }
    if (marker) {
      if (asideLink) {
        var parentTop = asideLink.offsetParent ? asideLink.offsetParent.offsetTop : 0;
        marker.style.top = (asideLink.offsetTop + parentTop + (asideLink.offsetHeight - marker.offsetHeight) / 2) + 'px';
        marker.style.opacity = '1';
      } else {
        marker.style.top = '';
        marker.style.opacity = '0';
      }
    }
    var scrollTarget = asideLink || (outlineOpen ? panelLink : null);
    if (scrollTarget) scrollTarget.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }

  function updateOutline() {
    if (!outlineLinks.length) return;
    if (ignoreScrollOnce) {
      ignoreScrollOnce = false;
      return;
    }
    var scrollY = window.scrollY;
    // At the top of the page nothing can be active. Return before reading
    // innerHeight/offsetHeight or measuring headings: those reads force a
    // synchronous layout during load, which browsers report as a reflow
    // warning (and the startup frame otherwise pays for a full layout).
    if (scrollY < 1) { activateOutlineLink(null); return; }
    var innerHeight = window.innerHeight;
    var offsetHeight = document.body.offsetHeight;
    var isBottom = scrollY + innerHeight - offsetHeight >= 0;
    var headings = outlineHeadings();
    if (!headings.length) { activateOutlineLink(null); return; }
    if (isBottom) { activateOutlineLink(headings[headings.length - 1].link); return; }
    var active = null;
    for (var i = 0; i < headings.length; i++) {
      if (headings[i].top > scrollY + headings[i].scrollMarginTop + 4) break;
      active = headings[i].link;
    }
    activateOutlineLink(active);
  }

  if (outlineLinks.length) {
    var outlineTimer = null;
    function scheduleOutline() {
      if (outlineTimer) return;
      outlineTimer = window.setTimeout(function () {
        outlineTimer = null;
        updateOutline();
      }, 100);
    }
    outlineReschedule = scheduleOutline;
    window.addEventListener('scroll', scheduleOutline, { passive: true });
    var aside = document.querySelector('.VPDocAside');
    if (aside) {
      aside.addEventListener('click', function (event) {
        if (!mq(BREAKPOINT_XL).matches) return;
        var link = event.target instanceof Element ? event.target.closest('a') : null;
        if (link && link.hash) {
          ignoreScrollOnce = true;
          activateOutlineLink(link.hash);
        }
      });
    }
    requestAnimationFrame(updateOutline);

    // 布局一变，缓存的标题坐标就作废：窗口缩放、图片与题注插入（撑高正文）、
    // 字体载入都会改变 offsetTop。
    window.addEventListener('resize', invalidateOutline);
    window.addEventListener('load', invalidateOutline);
    if (document.fonts && document.fonts.ready) {
      document.fonts.ready.then(invalidateOutline).catch(function () {});
    }
    var outlineDoc = document.querySelector('.VPDoc');
    if (outlineDoc && window.ResizeObserver) {
      new ResizeObserver(invalidateOutline).observe(outlineDoc);
    }
  }

  /* ------------------------------------------------------------------------
   * Last updated
   * --------------------------------------------------------------------- */

  var lastUpdatedEls = document.querySelectorAll('time[data-last-updated]');
  if (lastUpdatedEls.length) {
    // The theme passes Intl date/time styles and an optional forced locale via
    // data attributes; the browser locale is only the fallback.
    var pageLang = root.lang || 'en';
    each(lastUpdatedEls, function (el) {
      var date = new Date(el.getAttribute('datetime'));
      if (isNaN(date.getTime())) return;
      var formatLang = el.getAttribute('data-locale') || navigator.language || pageLang;
      var dateStyle = el.getAttribute('data-date-style') || 'full';
      var timeStyle = el.getAttribute('data-time-style') || 'full';
      // `relative` 不按日期排印，改成“5 个月前”这类相对时间；原日期留在 title
      // 里，悬停仍能看到准确时间。
      if (dateStyle === 'relative') {
        var diff = date.getTime() - Date.now();
        var units = [['year', 31536e6], ['month', 2592e6], ['week', 6048e5], ['day', 864e5], ['hour', 36e5], ['minute', 6e4]];
        var relative = '';
        try {
          var relativeFormat = new Intl.RelativeTimeFormat(formatLang, { numeric: 'auto' });
          for (var i = 0; i < units.length; i++) {
            var amount = diff / units[i][1];
            if (Math.abs(amount) >= 1) {
              relative = relativeFormat.format(Math.round(amount), units[i][0]);
              break;
            }
          }
          if (!relative) relative = relativeFormat.format(0, 'day');
          el.title = new Intl.DateTimeFormat(formatLang, { dateStyle: 'long' }).format(date);
        } catch (e) {
          // 不支持 RelativeTimeFormat 时保留服务端给出的绝对时间
        }
        if (relative) el.textContent = relative;
        if (formatLang !== pageLang) el.setAttribute('lang', formatLang);
        return;
      }
      var options = {};
      if (dateStyle && dateStyle !== 'none') options.dateStyle = dateStyle;
      if (timeStyle && timeStyle !== 'none') options.timeStyle = timeStyle;
      var formatter;
      try {
        formatter = new Intl.DateTimeFormat(formatLang, options);
      } catch (e) {
        try { formatter = new Intl.DateTimeFormat(formatLang, { dateStyle: 'full', timeStyle: 'full' }); } catch (e2) { /* keep server value */ }
      }
      if (!formatter) return;
      el.textContent = formatter.format(date);
      if (formatLang !== pageLang) el.setAttribute('lang', formatLang);
    });
  }

  /* ------------------------------------------------------------------------
   * Search hotkey label ("⌘ K" on Apple platforms, "Ctrl K" elsewhere)
   * --------------------------------------------------------------------- */

  // navigator.platform 已弃用；优先用 userAgentData.platform，Safari/Firefox
  // 没有该字段时回退到 platform，最后兜底 userAgent。
  var platformHint = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || navigator.userAgent || '';
  var metaKeyLabel = /Mac|iPhone|iPod|iPad/i.test(platformHint) ? '⌘' : 'Ctrl';
  each(document.querySelectorAll('[data-meta-key]'), function (el) {
    el.textContent = metaKeyLabel + ' K ';
    // The shortcut hint is visible text inside the search button, so the
    // accessible name has to contain it (WCAG 2.5.3). Narrow screens hide the
    // label but keep the name, which is what screen readers announce.
    var button = el.closest('[data-search-open]');
    if (!button) return;
    var tip = button.querySelector('.search-tip');
    var name = (tip ? tip.textContent : '').replace(/\s+/g, ' ').trim();
    var hint = el.textContent.replace(/\s+/g, ' ').trim();
    button.setAttribute('aria-label', (name + ' ' + hint).trim() || name);
  });

  /* ------------------------------------------------------------------------
   * Code blocks: copy button and alias label
   *
   * Zola renders `pre.giallo > code > span.giallo-l`; vp-doc.css expects the
   * reference theme's wrapper around it, which sass/_zola.scss emulates. The
   * copy button is the only element the reference theme injects, and `label=`
   * fence metadata (written by the GitBook converter) wins over the
   * grammar-name fallback.
   * --------------------------------------------------------------------- */

  var LANG_LABELS = {
    shellscript: 'sh',
    shellsession: 'console',
    viml: 'vim',
    plain: 'text',
    markdown: 'md',
    javascript: 'js',
    typescript: 'ts',
    yaml: 'yaml',
    powershell: 'powershell'
  };
  var copyLabel = root.getAttribute('data-copy-code-label') || 'Copy code';
  var copiedLabel = root.getAttribute('data-copied-label') || 'Copied';

  // The language tag and the copy button live inside the block's horizontal
  // scroll container, so scrolling the code drags them away from the border.
  // Publish the offset; the stylesheet translates both back (sass/_zola.scss).
  each(document.querySelectorAll('.vp-doc pre.giallo'), function (pre) {
    if (pre.hasAttribute('data-scroll-sync')) return;
    pre.setAttribute('data-scroll-sync', '');
    var sync = function () {
      pre.style.setProperty('--giallo-scroll-x', pre.scrollLeft + 'px');
    };
    pre.addEventListener('scroll', sync, { passive: true });
    sync();
  });

  if (root.getAttribute('data-copy-code') !== 'false') {
    each(document.querySelectorAll('.vp-doc pre.giallo'), function (pre) {
      var code = pre.querySelector(':scope > code');
      if (!code) return;
      var grammar = pre.getAttribute('data-lang') || '';
      if (!pre.hasAttribute('data-label') && LANG_LABELS[grammar]) {
        pre.setAttribute('data-label', LANG_LABELS[grammar]);
      }
      if (pre.querySelector(':scope > button.copy')) return;
      var copy = document.createElement('button');
      copy.type = 'button';
      copy.className = 'copy';
      copy.title = copyLabel;
      copy.textContent = copyLabel;
      copy.setAttribute('data-copied', copiedLabel);
      copy.setAttribute('aria-label', copyLabel);
      pre.appendChild(copy);
      copy.addEventListener('click', function () {
        var clone = code.cloneNode(true);
        each(clone.querySelectorAll('.giallo-ln'), function (ln) { ln.remove(); });
        var text = clone.textContent;
        var resetTimer = null;
        var announceCopy = function () {
          clearTimeout(resetTimer);
          copy.classList.add('copied');
          copy.textContent = copiedLabel;
          announce(copiedLabel);
          resetTimer = setTimeout(function () {
            copy.classList.remove('copied');
            copy.textContent = copyLabel;
          }, 1500);
        };
        var legacyCopy = function () {
          var area = document.createElement('textarea');
          area.value = text;
          area.setAttribute('readonly', '');
          area.style.position = 'fixed';
          area.style.opacity = '0';
          document.body.appendChild(area);
          area.select();
          var ok = false;
          try { ok = document.execCommand('copy'); } catch (e) { ok = false; }
          document.body.removeChild(area);
          // Removing the focused textarea drops focus on the floor; hand it
          // back to the button that was clicked.
          if (copy.focus) copy.focus();
          return ok;
        };
        if (navigator.clipboard && navigator.clipboard.writeText) {
          // Only claim success after the write resolves; a rejected permission
          // (insecure context, denied clipboard) used to show "Copied" anyway.
          navigator.clipboard.writeText(text).then(announceCopy, function () {
            if (legacyCopy()) announceCopy();
          });
        } else if (legacyCopy()) {
          announceCopy();
        }
      });
    });
  }

  /* ------------------------------------------------------------------------
   * 图片题注
   *
   * 正文里独立成段的图片，只要 alt 非空，就包成 <figure class="vp-figure">，
   * 题注取 alt。以下图片保持原样：链接里的图片、作者已经放进 <figure> 的
   * 图片、声明了 data-no-caption 的图片，以及行内表情、徽标这类小图。
   * 必须排在下面的 mediumZoom 初始化之前，放大才作用到包好的图片上。
   * --------------------------------------------------------------------- */

  var CAPTION_MIN_WIDTH = 64;
  // 这些容器只允许短语内容，或者图片必须留在原位（链接的点击区域、
  // <picture> 的 source 兄弟节点），其中的图片不改成 figure
  var CAPTION_EXCLUDES = 'a, figure, figcaption, picture, button, label, summary, h1, h2, h3, h4, h5, h6';

  // 段落里只有图片与空白：这些图片各占一行，可以整体改成 figure
  function isImageParagraph(p) {
    for (var node = p.firstChild; node; node = node.nextSibling) {
      if (node.nodeType === 8) continue;
      if (node.nodeType === 3 && !node.nodeValue.trim()) continue;
      if (node.nodeType === 1 && node.tagName === 'IMG') continue;
      return false;
    }
    return true;
  }

  // 渲染宽度优先：原图很大、被缩成行内表情大小的图片不算插图
  function captionWidth(img) {
    var rendered = img.getBoundingClientRect().width;
    if (rendered > 0) return rendered;
    if (img.naturalWidth) return img.naturalWidth;
    // 图片未加载时用 width 属性兜底
    var declared = parseInt(img.getAttribute('width') || '', 10);
    return isNaN(declared) ? 0 : declared;
  }

  // true / false 表示现在就能判断，null 表示要等图片加载后再量
  function captionSized(img) {
    // 加载失败的图片（complete 为真却没有固有尺寸）浏览器会直接显示 alt 文字，
    // 再加题注就是重复一遍
    if (img.complete && !img.naturalWidth) return false;
    var width = captionWidth(img);
    if (width > 0) return width >= CAPTION_MIN_WIDTH;
    return img.complete ? false : null;
  }

  // 段落里的图片换成了 figure，而 <p> 不允许包含 figure 这样的块级元素：
  // 用这些块级节点顶替整个段落，没得到题注的图片原样包回 <p>
  function splitImageParagraph(p) {
    var parent = p.parentNode;
    if (!parent) return;
    var fragment = document.createDocumentFragment();
    var rest = null;
    function flush() {
      if (rest && rest.querySelector('img')) fragment.appendChild(rest);
      rest = null;
    }
    var paragraphClass = p.getAttribute('class');
    while (p.firstChild) {
      var node = p.firstChild;
      p.removeChild(node);
      if (node.nodeType === 1 && node.tagName === 'FIGURE') {
        if (paragraphClass) node.className += ' ' + paragraphClass;
        flush();
        fragment.appendChild(node);
      } else {
        if (!rest) rest = p.cloneNode(false);
        rest.appendChild(node);
      }
    }
    flush();
    // 整个段落只变成一个 figure 时，段落上的其余属性（锚点 id、data-* 等）
    // 一并移交，原始 HTML 里指向段落的锚点不至于失效
    var only = fragment.firstChild;
    if (only && only === fragment.lastChild) {
      each(p.attributes, function (attr) {
        if (attr.name !== 'class') only.setAttribute(attr.name, attr.value);
      });
    }
    parent.replaceChild(fragment, p);
  }

  function wrapInFigure(img) {
    // 等待加载的图片可能在加载前就被别的脚本移走了
    if (!img.parentNode) return;
    var figure = document.createElement('figure');
    figure.className = 'vp-figure';
    var caption = document.createElement('figcaption');
    caption.textContent = img.alt;
    img.parentNode.insertBefore(figure, img);
    figure.appendChild(img);
    figure.appendChild(caption);
    var p = figure.parentNode;
    if (p && p.tagName === 'P') splitImageParagraph(p);
  }

  // 先把所有图片量完再动手改文档，避免每包一张图都强制一次重排
  var captionReady = [];
  var captionPending = [];
  each(document.querySelectorAll('.vp-doc img'), function (img) {
    if (img.closest(CAPTION_EXCLUDES) || !img.alt.trim() || img.hasAttribute('data-no-caption')) return;
    // 与文字或其它元素同处一个段落的图片是行内插图，块级题注会把句子拆开
    var parent = img.parentElement;
    if (parent && parent.tagName === 'P' && !isImageParagraph(parent)) return;
    var sized = captionSized(img);
    if (sized === true) captionReady.push(img);
    else if (sized === null) captionPending.push(img);
  });
  each(captionReady, wrapInFigure);
  // 图片还没加载，也没有 width 属性可用：等加载完再量
  each(captionPending, function (img) {
    img.addEventListener('load', function onLoad() {
      img.removeEventListener('load', onLoad);
      if (captionWidth(img) >= CAPTION_MIN_WIDTH) wrapInFigure(img);
    });
  });

  /* ------------------------------------------------------------------------
   * 表格横向溢出
   *
   * 供应商样式让 <table> 自己滚动，边缘没有提示。这里套一层滚动容器，
   * 只有真正溢出时才加 is-scrollable，样式据此在两端画渐隐。
   * --------------------------------------------------------------------- */

  var tableScrollLabel = root.getAttribute('data-table-scroll-label') || 'Scrollable table';
  var tableScrollIndex = 0;
  each(document.querySelectorAll('.vp-doc table'), function (table) {
    if (table.parentElement && table.parentElement.classList.contains('vp-table-scroll')) return;
    var wrap = document.createElement('div');
    wrap.className = 'vp-table-scroll';
    table.parentNode.insertBefore(wrap, table);
    wrap.appendChild(table);
    // Edge state only changes when a table scrolls; measuring scrollWidth/clientWidth
    // forces a layout, so scroll frames reuse the cached max and resize/observer
    // callbacks are coalesced to one measurement per animation frame. Flame graphs
    // on doc.bsdcn.org put this handler at the top of mobile script time before.
    var tableFrame = 0;
    var tableMaxScroll = 0;
    var tableState = { scrollable: null, start: null, end: null };
    function applyTableEdges() {
      if (!tableState.scrollable) return;
      var start = wrap.scrollLeft <= 1;
      var end = wrap.scrollLeft >= tableMaxScroll - 1;
      if (start !== tableState.start) {
        wrap.classList.toggle('at-start', start);
        tableState.start = start;
      }
      if (end !== tableState.end) {
        wrap.classList.toggle('at-end', end);
        tableState.end = end;
      }
    }
    function updateTableFade() {
      tableFrame = 0;
      var scrollable = wrap.scrollWidth > wrap.clientWidth + 1;
      if (scrollable !== tableState.scrollable) {
        tableState.scrollable = scrollable;
        wrap.classList.toggle('is-scrollable', scrollable);
        // A region that scrolls has to be reachable by keyboard (WCAG 2.1.1) and
        // carry an accessible name (axe: role=region requires a name). Only
        // tables that actually overflow get a tab stop.
        if (scrollable) {
          if (!wrap.hasAttribute('tabindex')) wrap.setAttribute('tabindex', '0');
          if (!wrap.hasAttribute('role')) wrap.setAttribute('role', 'region');
          if (!wrap.hasAttribute('aria-label')) {
            tableScrollIndex += 1;
            wrap.setAttribute('aria-label', tableScrollLabel + ' ' + tableScrollIndex);
          }
        } else {
          wrap.removeAttribute('tabindex');
          wrap.removeAttribute('role');
          wrap.removeAttribute('aria-label');
        }
      }
      if (!scrollable) {
        tableMaxScroll = 0;
        return;
      }
      tableMaxScroll = wrap.scrollWidth - wrap.clientWidth;
      tableState.start = null;
      tableState.end = null;
      applyTableEdges();
    }
    function scheduleTableFade() {
      if (tableFrame) return;
      tableFrame = requestAnimationFrame(updateTableFade);
    }
    wrap.addEventListener('scroll', function () {
      if (tableFrame) return;
      tableFrame = requestAnimationFrame(function () {
        tableFrame = 0;
        applyTableEdges();
      });
    }, { passive: true });
    window.addEventListener('resize', scheduleTableFade);
    // Fonts loading or container width changes can turn a fitting table into
    // an overflowing one after the initial pass; resize alone misses that.
    if (window.ResizeObserver) {
      var tableObserver = new ResizeObserver(scheduleTableFade);
      tableObserver.observe(wrap);
      tableObserver.observe(table);
    }
    if (document.fonts && document.fonts.ready) {
      document.fonts.ready.then(scheduleTableFade).catch(function () {});
    }
    updateTableFade();
  });

  /* ------------------------------------------------------------------------
   * Image zoom (mediumZoom on standalone prose images; linked images keep
   * their link, and `data-no-zoom` opts a figure out)
   * --------------------------------------------------------------------- */

  if (typeof window.mediumZoom === 'function') {
    window.mediumZoom('.vp-doc img:not(a img):not([data-no-zoom])', { background: 'transparent' });
  }

  /* ------------------------------------------------------------------------
   * Accessibility: give every rendered formula and every task-list checkbox an
   * accessible name. Neither needs a new control, only a name.
   * --------------------------------------------------------------------- */

  // MathJax renders a formula as an SVG with `role="img"` but no name, so a
  // screen reader announces an unlabelled image. MathJax keeps the source in
  // `data-latex` (and its speech text in `data-semantic-speech` when the
  // semantic enrichment is enabled); either one is a usable name.
  function labelMathSvgs() {
    each(document.querySelectorAll('mjx-container svg[role="img"]'), function (svg) {
      if (svg.getAttribute('aria-label')) return;
      var math = svg.querySelector('g[data-mml-node="math"]');
      if (!math) return;
      var label = math.getAttribute('data-semantic-speech') || math.getAttribute('data-latex');
      if (label) svg.setAttribute('aria-label', label);
    });
  }

  function attachMathLabels() {
    if (!(window.MathJax && window.MathJax.startup && window.MathJax.startup.promise)) return false;
    window.MathJax.startup.promise.then(function () {
      // typeset may still be finishing right after startup resolves; label
      // now and once more on the next tick.
      labelMathSvgs();
      window.setTimeout(labelMathSvgs, 300);
    }, labelMathSvgs);
    return true;
  }
  // js/mathjax-init.js runs after this file (both are deferred) and registers
  // a MathJax `startup.ready` hook that calls this once typesetting is done.
  // Publishing the function is the hand-off; no polling for MathJax is needed.
  window.__zolaLabelMath = function () {
    if (!attachMathLabels()) labelMathSvgs();
  };
  // Fallback for a page whose MathJax scripts failed to load or a configuration
  // without the hook: after window.load every deferred script has run, so one
  // final attempt covers it (and the small delay catches a typeset still in
  // progress).
  window.addEventListener('load', function () {
    if (!attachMathLabels()) window.setTimeout(labelMathSvgs, 600);
  });

  // A Markdown task list renders as a bare checkbox: without a name the
  // checkbox is announced as "check box" with no state. The item text is the
  // label.
  each(document.querySelectorAll('.vp-doc input[type="checkbox"]'), function (input) {
    if (input.getAttribute('aria-label') || input.getAttribute('aria-labelledby')) return;
    var item = input.closest('li');
    var text = item ? item.textContent.replace(/\s+/g, ' ').trim() : '';
    if (text) input.setAttribute('aria-label', text);
  });
})();
