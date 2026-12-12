// Web client wrapper around noVNC.
//
// Polls /api/state (long polling), asks the server to resize the X screen
// to the browser window unless RESOLUTION is fixed, loads the noVNC iframe
// again when it failed to load, resizes again when the browser window changes size (unless
// the "Resize desktop with window" setting is off) or the noVNC "Fit
// desktop to window" button asks. Inside an <iframe> of another page the
// dock is hidden unless ?dock=1; ?dock=0 hides it in a top-level page too.
(function () {
  'use strict';

  // Relative URLs below must resolve inside RELATIVE_URL_ROOT, so the page
  // path has to end with a slash.
  if (!location.pathname.endsWith('/')) {
    location.replace(location.pathname + '/' + location.search + location.hash);
    return;
  }

  const RETRY_WAITS_MS = [1000, 2000, 4000, 5000];
  const vncFrame = document.getElementById('vncFrame');
  const message = document.getElementById('message');

  // stopped -> connecting -> connected -> disconnected
  let vncState = 'stopped';
  let stateID = -1;
  let errorCount = 0;
  let timer = null;
  let fixedResolution = null;
  let resizing = false;
  let resizeAgain = false;
  let autoTimer = null;
  let lastAsked = null;   // { w, h, at } of the last resize request
  const FRAME_RELOAD_AFTER_S = 5;
  // The window size has to hold this long before the desktop follows it.
  const AUTO_RESIZE_DELAY_MS = 500;
  // noVNC learns the new screen size a moment after /api/reset returns.
  const SIZE_SETTLE_MS = 3000;
  // Shared with vncd-hook.js, which has the same origin: "0" turns
  // automatic resize off; any other value or none leaves it on.
  const AUTO_RESIZE_KEY = 'vncd.autoResize';

  const embedded = window.parent !== window;
  const dockParam = new URLSearchParams(location.search).get('dock');
  const dockShown = dockParam === '1' || (dockParam !== '0' && !embedded);

  function showError(text) {
    message.textContent = text;
    message.style.display = text ? 'block' : 'none';
  }

  function frameSize() {
    return { w: vncFrame.clientWidth, h: vncFrame.clientHeight };
  }

  async function getJSON(path, params) {
    // fetch() rejects URLs with user:password@, which the page URL carries
    // when credentials were typed into the address bar.
    const url = new URL(path, location.href);
    url.username = '';
    url.password = '';
    url.search = new URLSearchParams(params).toString();
    const res = await fetch(url.toString(), { credentials: 'same-origin', cache: 'no-store' });
    // The session ended (log out, restart, idle): the reload shows the
    // login page.
    if (res.status === 401) location.reload();
    if (!res.ok) throw new Error(path + ': HTTP ' + res.status);
    return res.json();
  }

  // Tell noVNC whether its resize button may be used.
  function tellFrame() {
    if (fixedResolution === null || !vncFrame.contentWindow) return;
    vncFrame.contentWindow.postMessage(JSON.stringify({ from: 'vncd', fixedResolution: fixedResolution }),
      location.origin);
  }

  function autoResizeOn() {
    try {
      return localStorage.getItem(AUTO_RESIZE_KEY) !== '0';
    } catch (e) {
      return true;
    }
  }

  // The screen size noVNC shows, or null before it knows one.
  function screenSize() {
    try {
      const get = vncFrame.contentWindow.vncdScreenSize;
      return typeof get === 'function' ? get() : null;
    } catch (e) {
      return null;
    }
  }

  function scheduleAutoResize(ms) {
    clearTimeout(autoTimer);
    autoTimer = setTimeout(autoResize, ms === undefined ? AUTO_RESIZE_DELAY_MS : ms);
  }

  // Follow the browser window when the setting is on and the sizes differ.
  function autoResize() {
    if (!autoResizeOn() || fixedResolution !== false || vncState !== 'connected' ||
        document.hidden) return;
    const { w, h } = frameSize();
    if (w < 1 || h < 1) return;
    const s = screenSize();
    if (s && s.w === w && s.h === h) return;
    if (lastAsked && lastAsked.w === w && lastAsked.h === h &&
        Date.now() - lastAsked.at < SIZE_SETTLE_MS) return;
    resizeToWindow(true);
  }

  // The X screen changes size live: noVNC keeps its connection and
  // receives the new size. quiet is set for automatic resizes, which show
  // only failures.
  async function resizeToWindow(quiet) {
    if (fixedResolution !== false) return;
    if (resizing) {
      resizeAgain = true;
      return;
    }
    resizing = true;
    const { w, h } = frameSize();
    lastAsked = { w: w, h: h, at: Date.now() };
    if (!quiet && dockShown) showError('Resizing the desktop to ' + w + 'x' + h + '...');
    try {
      const reset = await getJSON('api/reset', { w: w, h: h });
      if (reset.code !== 200) {
        showError(reset.errorMessage || 'Resize failed');
      } else {
        showError('');
      }
    } catch (e) {
      showError('Resize failed: ' + e.message);
    } finally {
      resizing = false;
      lastAsked.at = Date.now();
      if (resizeAgain) {
        resizeAgain = false;
        scheduleAutoResize(0);
      }
    }
  }

  // While vncd is unreachable (a restart), keep asking with the same
  // growing waits as the reconnect in the frame; the dock shows the state.
  function retryDelay() {
    errorCount += 1;
    // A restarted vncd counts state ids from the start again; an old id
    // would make it wait for the next change before answering.
    stateID = -1;
    return RETRY_WAITS_MS[Math.min(errorCount - 1, RETRY_WAITS_MS.length - 1)];
  }

  function reconnect(force) {
    showError('');
    if (force || vncState === 'stopped') {
      vncState = 'connecting';
      let port = location.port;
      if (!port) port = location.protocol === 'https:' ? 443 : 80;
      const params = new URLSearchParams({
        autoconnect: '1',
        host: location.hostname,
        port: String(port),
        path: location.pathname.substring(1) + 'websockify',
        encrypt: location.protocol === 'https:' ? '1' : '0',
        // vncd-hook.js reconnects with growing waits instead.
        reconnect: '0',
        logging: 'warn',
        // Read by vncd-dock.js.
        dock: dockShown ? '1' : '0',
      });
      vncFrame.src = 'static/novnc/vnc.html?' + params.toString();
    }
  }

  function schedule(ms) {
    if (timer !== null) return;
    timer = setTimeout(() => {
      timer = null;
      updateStatus();
    }, ms === undefined ? 1000 : ms);
  }

  async function updateStatus() {
    const { w, h } = frameSize();
    const params = { id: stateID };
    try {
      const body = await getJSON('api/state', params);
      if (body.code !== 200) {
        schedule(retryDelay());
        return;
      }
      errorCount = 0;
      stateID = body.data.id;
      fixedResolution = !!body.data.config.fixedResolution;
      tellFrame();

      // Adaptive resolution: fit the X screen to the window once, until
      // /resize resets the counter. The resize is live, so a connected
      // noVNC follows it without a reload.
      if (!body.data.config.fixedResolution && body.data.config.sizeChangedCount === 0) {
        if (dockShown) showError('Resizing the desktop to ' + w + 'x' + h + '...');
        lastAsked = { w: w, h: h, at: Date.now() };
        const reset = await getJSON('api/reset', { w: w, h: h });
        if (reset.code !== 200) {
          showError(reset.errorMessage || 'Resize failed');
        } else {
          showError('');
        }
      }

      if (vncState === 'stopped') reconnect(false);
      schedule(0);
    } catch (e) {
      schedule(retryDelay());
    }
  }

  // The page around an embedded client logs out with
  // postMessage({ deskduet: 'logout' }). Any origin may ask: without the
  // dock the host page has no other way, and logging out gives it nothing.
  async function logout() {
    try {
      const url = new URL('api/logout', location.href);
      url.username = '';
      url.password = '';
      await fetch(url.toString(), { method: 'POST', credentials: 'same-origin' });
    } catch (e) {
      // the reload shows whatever state the server is in
    }
    location.reload();
  }

  window.addEventListener('message', (event) => {
    let data;
    try {
      data = typeof event.data === 'string' ? JSON.parse(event.data) : event.data;
    } catch (e) {
      return;
    }
    if (!data) return;
    if (data.deskduet === 'logout' && embedded && event.source === window.parent) {
      logout();
      return;
    }
    if (data.from === 'novnc' && data.state) {
      vncState = data.state;
      tellFrame();
      if (vncState === 'connected') scheduleAutoResize();
    }
    const fromFrame = event.source === vncFrame.contentWindow && event.origin === location.origin;
    if (data.from === 'novnc' && data.action === 'resize' && fromFrame) {
      resizeToWindow(false);
    }
    // The setting was switched on: catch up with the window now.
    if (data.from === 'novnc' && data.autoResize === true && fromFrame) {
      scheduleAutoResize(0);
    }
  });

  window.addEventListener('resize', () => scheduleAutoResize());
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) scheduleAutoResize();
  });

  // Exposed for debugging and automated checks.
  window.vncdClient = {
    get vncState() { return vncState; },
    get stateID() { return stateID; },
    get dockShown() { return dockShown; },
  };

  // The hook in the frame reconnects by itself. Load the frame again only
  // when it has no hook, e.g. an error page because vncd was unreachable
  // while the frame loaded.
  function frameHasHook() {
    try {
      return typeof vncFrame.contentWindow.vncdScreenSize === 'function';
    } catch (e) {
      return false;
    }
  }
  let hooklessSeconds = 0;
  setInterval(() => {
    if (vncState === 'stopped' || frameHasHook()) {
      hooklessSeconds = 0;
      return;
    }
    hooklessSeconds += 1;
    if (hooklessSeconds >= FRAME_RELOAD_AFTER_S) {
      hooklessSeconds = 0;
      reconnect(true);
    }
  }, 1000);

  updateStatus();
})();
