// Web client wrapper around noVNC.
//
// Polls /api/state (long polling), asks the server to resize the X screen
// to the browser window unless RESOLUTION is fixed, keeps the noVNC iframe
// connected, resizes again when the browser window changes size (unless
// the "Resize desktop with window" setting is off) or the noVNC "Fit
// desktop to window" button asks, and optionally plays the FLV stream in
// video mode.
(function () {
  'use strict';

  // Relative URLs below must resolve inside RELATIVE_URL_ROOT, so the page
  // path has to end with a slash.
  if (!location.pathname.endsWith('/')) {
    location.replace(location.pathname + '/' + location.search + location.hash);
    return;
  }

  const MAX_ERRORS = 10;
  const vncFrame = document.getElementById('vncFrame');
  const videoFrame = document.getElementById('videoFrame');
  const message = document.getElementById('message');

  const query = new URLSearchParams(location.search);
  const hashQuery = new URLSearchParams((location.hash.split('?')[1] || ''));
  let videoMode = query.has('video') || hashQuery.has('video');

  // stopped -> connecting -> connected -> disconnected
  let vncState = 'stopped';
  let videoState = 'stopped';
  let stateID = -1;
  let errorCount = 0;
  let timer = null;
  let disconnectedSince = null;
  let fixedResolution = null;
  let resizing = false;
  let resizeAgain = false;
  let autoTimer = null;
  let lastAsked = null;   // { w, h, at } of the last resize request
  const RELOAD_AFTER_MS = 5000;
  // The window size has to hold this long before the desktop follows it.
  const AUTO_RESIZE_DELAY_MS = 500;
  // noVNC learns the new screen size a moment after /api/reset returns.
  const SIZE_SETTLE_MS = 3000;
  // Shared with vncd-hook.js, which has the same origin: "0" turns
  // automatic resize off; any other value or none leaves it on.
  const AUTO_RESIZE_KEY = 'vncd.autoResize';

  if (videoMode) {
    videoFrame.style.display = '';
    vncFrame.classList.add('hidden-vnc');
  }

  function showError(text) {
    message.textContent = text;
    message.style.display = text ? 'block' : 'none';
  }

  function frameSize() {
    return { w: vncFrame.clientWidth, h: vncFrame.clientHeight };
  }

  async function getJSON(path, params) {
    // fetch() rejects URLs with user:password@, which the page URL carries
    // when credentials were typed into the address bar. The browser still
    // sends the cached basic-auth header for the stripped URL.
    const url = new URL(path, location.href);
    url.username = '';
    url.password = '';
    url.search = new URLSearchParams(params).toString();
    const res = await fetch(url.toString(), { credentials: 'same-origin', cache: 'no-store' });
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
    if (!quiet) showError('Resizing the desktop to ' + w + 'x' + h + '...');
    try {
      const reset = await getJSON('api/reset', { w: w, h: h });
      if (reset.code !== 200) {
        showError(reset.errorMessage || 'Resize failed');
      } else {
        showError('');
        // The stream captured the old screen.
        if (videoMode) {
          videoState = 'stopped';
          reconnect(false);
        }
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

  function countError() {
    errorCount += 1;
    if (errorCount > MAX_ERRORS) {
      showError('Service is unavailable. Please check the container and reload this page.');
      return false;
    }
    return true;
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
        reconnect: '1',
        reconnect_delay: '1000',
        logging: 'warn',
      });
      vncFrame.src = 'static/novnc/vnc.html?' + params.toString();
    }
    if (videoMode) {
      if (force || videoState === 'stopped') {
        const { w, h } = frameSize();
        videoFrame.src = 'static/video.html?' + new URLSearchParams({ width: w, height: h }).toString();
        videoState = 'connecting';
      }
    } else if (videoState !== 'stopped') {
      videoFrame.src = 'about:blank';
      videoState = 'stopped';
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
        if (!countError()) return;
        schedule();
        return;
      }
      errorCount = 0;
      stateID = body.data.id;
      fixedResolution = !!body.data.config.fixedResolution;
      tellFrame();

      // Images built without ffmpeg have no stream: fall back to VNC.
      if (videoMode && body.data.config.videoAvailable === false) {
        console.warn('video mode needs an image built with --build-arg VIDEO=true; showing VNC');
        videoMode = false;
        videoFrame.style.display = 'none';
        vncFrame.classList.remove('hidden-vnc');
      }

      // Adaptive resolution: fit the X screen to the window once, until
      // /resize resets the counter. The resize is live, so a connected
      // noVNC follows it without a reload.
      if (!body.data.config.fixedResolution && body.data.config.sizeChangedCount === 0) {
        showError('Resizing the desktop to ' + w + 'x' + h + '...');
        lastAsked = { w: w, h: h, at: Date.now() };
        const reset = await getJSON('api/reset', { w: w, h: h });
        if (reset.code !== 200) {
          countError();
          showError(reset.errorMessage || 'Resize failed');
        } else {
          showError('');
          // The stream captured the old screen.
          if (videoMode && videoState !== 'stopped') {
            videoState = 'stopped';
            reconnect(false);
          }
        }
      }

      if (vncState === 'stopped') reconnect(false);
      schedule(0);
    } catch (e) {
      if (countError()) schedule();
    }
  }

  window.addEventListener('message', (event) => {
    let data;
    try {
      data = typeof event.data === 'string' ? JSON.parse(event.data) : event.data;
    } catch (e) {
      return;
    }
    if (!data) return;
    if (data.from === 'novnc' && data.state) {
      vncState = data.state;
      disconnectedSince = vncState === 'disconnected' ? Date.now() : null;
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
    if (data.from === 'flvjs' && data.type === 'event') {
      if (data.eventName === 'onSourceOpen') videoState = 'running';
      else if (data.eventName === 'onSourceClose') videoState = 'stopped';
    }
  });

  window.addEventListener('resize', () => scheduleAutoResize());
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) scheduleAutoResize();
  });

  // Exposed for debugging and automated checks.
  window.vncdClient = {
    get vncState() { return vncState; },
    get videoState() { return videoState; },
    get stateID() { return stateID; },
  };

  // noVNC retries on its own (reconnect=1). Reload the client only when it
  // stays disconnected, e.g. after the page was opened while the server was
  // still starting.
  setInterval(() => {
    if (disconnectedSince !== null && Date.now() - disconnectedSince > RELOAD_AFTER_MS) {
      disconnectedSince = null;
      reconnect(true);
    }
  }, 1000);

  updateStatus();
})();
