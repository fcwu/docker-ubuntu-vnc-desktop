// Injected into noVNC's vnc.html at image build time.
//
// 1. Reports the RFB connection state ("connecting", "connected",
//    "disconnected") to the parent page whenever it changes.
// 2. Syncs the clipboard with the desktop over vncd's /api/clipboard
//    WebSocket instead of RFB cut text, which x11vnc limits to Latin-1.
// 3. Adds a "Fit desktop to window" button to the control bar. A click
//    makes the parent page resize the screen with /api/reset. A "Resize
//    desktop with window" toggle in Settings, on by default, lets the
//    parent page do that by itself whenever the window changes size.
// 4. Uploads files dropped from the local file manager into the desktop
//    user's home directory with /api/upload.
// 5. Lets the browser's input method type into the desktop: noVNC's
//    keyboard listens on a text field instead of the canvas, and text the
//    input method commits is typed by vncd through /api/type.
// 6. Shows the desktop over WebRTC when the server offers it (labwc
//    flavor): a <video> lies on the noVNC canvas without taking input, and
//    keyboard and mouse still go through VNC. A control bar button turns
//    the sound on. Without a picture after 5 seconds, or when the
//    connection drops, the video goes away and the VNC picture shows.
//    ?webrtc=0 on the page keeps the VNC picture.
// 7. Replaces noVNC's side control bar with the floating dock of
//    vncd-dock.js, whose controls drive the buttons above.
// 8. Reconnects by itself after a disconnect or a failed attempt, waiting
//    longer each time, and hides noVNC's connect dialog, overlay and
//    status popups. The page loads noVNC with reconnect=0, so noVNC never
//    retries on its own.
//
// The state is polled instead of taken from RFB events: a connection can
// fail or succeed before this module gets a chance to add listeners.
import UI from './novnc/app/ui.js';
import _ from './novnc/app/localization.js';
import { isTouchDevice } from './novnc/core/util/browser.js';
import './vncd-dock.js';

let last = null;
let lastRfb = null;

function current() {
  const rfb = UI.rfb;
  if (!rfb) return 'disconnected';
  const s = rfb._rfbConnectionState;
  if (s === 'connected' || s === 'connecting') return s;
  return 'disconnected';
}

// ---------------------------------------------------------------------------
// Reconnect

// Waits before each attempt; the last one repeats.
const RECONNECT_WAITS_MS = [1000, 2000, 4000, 5000];
let attempt = 0;
let nextAttemptAt = null;

const hideStyle = document.createElement('style');
hideStyle.textContent = `
#noVNC_connect_dlg, #noVNC_transition, #noVNC_status, #noVNC_credentials_dlg {
  display: none !important; }
`;
document.head.appendChild(hideStyle);

// Called on every poll. A connection in progress (UI.rfb set) is left
// alone; without one, the next attempt starts after the wait.
function reconnectTick(state) {
  if (state === 'connected') {
    attempt = 0;
    nextAttemptAt = null;
    return;
  }
  if (UI.rfb) return;
  if (nextAttemptAt === null) {
    nextAttemptAt = Date.now() + RECONNECT_WAITS_MS[Math.min(attempt, RECONNECT_WAITS_MS.length - 1)];
    return;
  }
  if (Date.now() < nextAttemptAt) return;
  attempt += 1;
  nextAttemptAt = null;
  console.info('vncd: reconnecting, attempt ' + attempt);
  UI.connect();
}

setInterval(() => {
  const s = current();
  reconnectTick(s);
  if (s !== last) {
    last = s;
    if (window.parent !== window) {
      window.parent.postMessage(JSON.stringify({ from: 'novnc', state: s }), '*');
    }
  }
  if (UI.rfb && UI.rfb !== lastRfb) {
    lastRfb = UI.rfb;
    detachRfbClipboard(UI.rfb);
    installImeBridge(UI.rfb);
  }
  webrtcTick();
}, 250);

// ---------------------------------------------------------------------------
// Clipboard

// The text both sides last agreed on, and desktop text that arrived while
// the page had no focus (the browser only lets a focused page write).
let lastSynced = null;
let pendingWrite = null;
let channel = null;

const asyncClipboard = !!(navigator.clipboard && navigator.clipboard.readText &&
  navigator.clipboard.writeText);

function panel() {
  return document.getElementById('noVNC_clipboard_text');
}

// noVNC would put garbled RFB cut text into the panel and send panel edits
// through RFB, where x11vnc drops them. Route both through the channel.
function detachRfbClipboard(rfb) {
  rfb.removeEventListener('clipboard', UI.clipboardReceive);
  const ta = panel();
  if (ta) {
    ta.removeEventListener('change', UI.clipboardSend);
    ta.addEventListener('change', onPanelChange);
  }
}

function onPanelChange() {
  send(panel().value);
}

function send(text) {
  lastSynced = text;
  if (channel && channel.readyState === WebSocket.OPEN) {
    channel.send(JSON.stringify({ text: text }));
  }
}

function writeBrowserClipboard(text) {
  navigator.clipboard.writeText(text).then(() => {
    if (pendingWrite === text) pendingWrite = null;
  }, () => {
    pendingWrite = text;
  });
}

function onDesktopText(text, initial) {
  const ta = panel();
  if (ta && document.activeElement !== ta) ta.value = text;
  lastSynced = text;
  if (initial || !asyncClipboard) return;
  if (document.hasFocus()) {
    writeBrowserClipboard(text);
  } else {
    pendingWrite = text;
  }
}

// On focus, hand pending desktop text to the browser; otherwise pick up
// whatever the user copied outside the VNC view.
let reading = false;
function onFocus(event) {
  if (!asyncClipboard || reading) return;
  if (event && event.target === panel()) return;
  if (pendingWrite !== null) {
    writeBrowserClipboard(pendingWrite);
    return;
  }
  reading = true;
  navigator.clipboard.readText().then((text) => {
    if (text !== lastSynced) {
      const ta = panel();
      if (ta) ta.value = text;
      send(text);
    }
  }, () => {}).finally(() => { reading = false; });
}

function clipboardURL() {
  const url = new URL('../../api/clipboard', location.href);
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
  url.username = '';
  url.password = '';
  return url.toString();
}

function connectChannel() {
  const ws = new WebSocket(clipboardURL());
  ws.addEventListener('message', (event) => {
    let msg;
    try {
      msg = JSON.parse(event.data);
    } catch (e) {
      return;
    }
    if (msg && typeof msg.text === 'string') onDesktopText(msg.text, !!msg.initial);
  });
  ws.addEventListener('open', () => { channel = ws; });
  ws.addEventListener('close', () => {
    if (channel === ws) channel = null;
    setTimeout(connectChannel, 1000);
  });
}

window.addEventListener('focus', onFocus);
document.addEventListener('focusin', onFocus);
connectChannel();

// ---------------------------------------------------------------------------
// Fit desktop to window
//
// The screen changes size live: open windows stay and noVNC keeps its
// connection. The parent page sends the request because it owns the API
// calls and knows whether RESOLUTION fixes the size.

const embedded = window.parent !== window;
let fixedResolution = false;
let resizeButton = null;

const resizeStyle = document.createElement('style');
resizeStyle.textContent = `
:root:not(.noVNC_connected) #vncd_resize_button { display: none; }
#noVNC_control_bar .noVNC_button.vncd_disabled { opacity: 0.4; cursor: default; }
`;
document.head.appendChild(resizeStyle);

function postToParent(msg) {
  window.parent.postMessage(JSON.stringify(msg), location.origin);
}

function addResizeButton() {
  const fullscreen = document.getElementById('noVNC_fullscreen_button');
  if (!fullscreen) return;
  const b = document.createElement('input');
  b.type = 'image';
  b.src = '../vncd-resize.svg';
  b.id = 'vncd_resize_button';
  b.className = 'noVNC_button';
  b.addEventListener('click', fitToWindow);
  fullscreen.after(b);
  resizeButton = b;
  updateResizeButton();
}

// Shared with the parent page, which has the same origin.
const AUTO_RESIZE_KEY = 'vncd.autoResize';
let autoResizeToggle = null;

function autoResizeOn() {
  try {
    return localStorage.getItem(AUTO_RESIZE_KEY) !== '0';
  } catch (e) {
    return true;
  }
}

// Placed after noVNC's "Clip to window", styled like its other toggles.
function addAutoResizeToggle() {
  const clip = document.getElementById('noVNC_setting_view_clip');
  const item = clip && clip.closest('li');
  if (!item) return;
  const li = document.createElement('li');
  const label = document.createElement('label');
  const input = document.createElement('input');
  input.id = 'vncd_setting_auto_resize';
  input.type = 'checkbox';
  input.className = 'toggle';
  input.checked = autoResizeOn();
  input.addEventListener('change', () => {
    try {
      localStorage.setItem(AUTO_RESIZE_KEY, input.checked ? '1' : '0');
    } catch (e) {
      // storage blocked: the setting lasts until the page reloads
    }
    postToParent({ from: 'novnc', autoResize: input.checked });
  });
  label.append(input, ' ' + _('Resize desktop with window'));
  li.append(label);
  li.hidden = !embedded;
  item.after(li);
  autoResizeToggle = input;
}

// The screen size noVNC shows, read by the parent page.
window.vncdScreenSize = () => {
  const rfb = UI.rfb;
  if (!rfb || current() !== 'connected' || !rfb._fbWidth) return null;
  return { w: rfb._fbWidth, h: rfb._fbHeight };
};

function updateResizeButton() {
  if (autoResizeToggle) {
    autoResizeToggle.disabled = fixedResolution;
    autoResizeToggle.parentElement.title = fixedResolution ?
      _('The screen size is fixed by the RESOLUTION environment variable') : '';
  }
  if (!resizeButton) return;
  resizeButton.classList.toggle('noVNC_hidden', !embedded);
  resizeButton.classList.toggle('vncd_disabled', fixedResolution);
  resizeButton.setAttribute('aria-disabled', String(fixedResolution));
  resizeButton.alt = _('Fit desktop to window');
  resizeButton.title = fixedResolution ?
    _('The screen size is fixed by the RESOLUTION environment variable') :
    _('Fit desktop to window');
}

function fitToWindow() {
  if (fixedResolution || !UI.rfb) return;
  if (typeof UI.closeAllPanels === 'function') UI.closeAllPanels();
  postToParent({ from: 'novnc', action: 'resize' });
  if (typeof UI.rfb.focus === 'function') UI.rfb.focus();
}

// The parent page tells whether RESOLUTION fixes the screen size.
window.addEventListener('message', (event) => {
  if (event.source !== window.parent || event.origin !== location.origin) return;
  let data;
  try {
    data = typeof event.data === 'string' ? JSON.parse(event.data) : event.data;
  } catch (e) {
    return;
  }
  if (data && data.from === 'vncd' && typeof data.fixedResolution === 'boolean') {
    fixedResolution = data.fixedResolution;
    updateResizeButton();
  }
});

addResizeButton();
addAutoResizeToggle();

// ---------------------------------------------------------------------------
// File drop
//
// Drag events go to the document under the pointer, which is this one, so
// the drop is handled here and not in the parent page. Files upload one
// after another; progress and results go to the noVNC status bar.

const dropStyle = document.createElement('style');
dropStyle.textContent = `
#vncd_drop_overlay {
  position: fixed; inset: 0; z-index: 200; display: none; pointer-events: none;
  align-items: center; justify-content: center;
  background: rgba(20, 40, 80, 0.45); border: 4px dashed rgba(255, 255, 255, 0.85);
  font: 600 22px/1.4 system-ui, sans-serif; color: #fff; text-align: center;
}
#vncd_drop_overlay.vncd_open { display: flex; }
`;
document.head.appendChild(dropStyle);

const dropOverlay = document.createElement('div');
dropOverlay.id = 'vncd_drop_overlay';
dropOverlay.textContent = _('Drop files to copy them to the home directory');
document.body.appendChild(dropOverlay);

let dragDepth = 0;
const uploadQueue = [];
let uploading = false;
const uploadResults = { stored: [], failed: [] };

function hasFiles(event) {
  const dt = event.dataTransfer;
  return !!dt && Array.from(dt.types || []).includes('Files');
}

function status(text, type, time) {
  if (typeof UI.hideStatus === 'function') UI.hideStatus();
  if (typeof UI.showStatus === 'function') UI.showStatus(text, type, time);
}

function uploadURL(name) {
  const url = new URL('../../api/upload', location.href);
  url.username = '';
  url.password = '';
  url.search = new URLSearchParams({ name: name }).toString();
  return url.toString();
}

function uploadOne(file) {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('POST', uploadURL(file.name));
    xhr.setRequestHeader('Content-Type', 'application/octet-stream');
    xhr.upload.addEventListener('progress', (event) => {
      if (!event.lengthComputable) return;
      const pct = Math.floor(event.loaded * 100 / event.total);
      status(_('Uploading') + ' ' + file.name + ' ' + pct + '%', 'normal', 60000);
    });
    xhr.addEventListener('load', () => {
      let body = null;
      try {
        body = JSON.parse(xhr.responseText);
      } catch (e) {
        // Fall through to the HTTP status.
      }
      if (xhr.status === 200 && body && body.data && body.data.name) {
        resolve(body.data.name);
      } else {
        reject(new Error((body && body.errorMessage) || 'HTTP ' + xhr.status));
      }
    });
    xhr.addEventListener('error', () => reject(new Error(_('connection failed'))));
    xhr.addEventListener('abort', () => reject(new Error(_('aborted'))));
    status(_('Uploading') + ' ' + file.name + ' 0%', 'normal', 60000);
    xhr.send(file);
  });
}

function reportUploads() {
  const { stored, failed } = uploadResults;
  if (failed.length) {
    status(failed.map((f) => f.name + ': ' + f.error).join('; '), 'error');
  } else if (stored.length) {
    status(_('Saved to the home directory') + ': ' + stored.join(', '), 'normal', 5000);
  }
  uploadResults.stored = [];
  uploadResults.failed = [];
}

async function runUploads() {
  if (uploading) return;
  uploading = true;
  while (uploadQueue.length) {
    const file = uploadQueue.shift();
    try {
      uploadResults.stored.push(await uploadOne(file));
    } catch (e) {
      uploadResults.failed.push({ name: file.name, error: e.message });
    }
  }
  uploading = false;
  reportUploads();
}

function onDragEnter(event) {
  if (!hasFiles(event)) return;
  event.preventDefault();
  dragDepth += 1;
  dropOverlay.classList.add('vncd_open');
}

function onDragOver(event) {
  if (!hasFiles(event)) return;
  event.preventDefault();
  event.dataTransfer.dropEffect = 'copy';
}

function onDragLeave(event) {
  if (!hasFiles(event)) return;
  dragDepth = Math.max(0, dragDepth - 1);
  if (dragDepth === 0) dropOverlay.classList.remove('vncd_open');
}

function onDrop(event) {
  if (!hasFiles(event)) return;
  event.preventDefault();
  event.stopPropagation();
  dragDepth = 0;
  dropOverlay.classList.remove('vncd_open');
  // The DataTransfer is only readable during this event, so collect the
  // files before anything asynchronous happens.
  const files = [];
  const folders = [];
  const items = Array.from(event.dataTransfer.items || []);
  if (items.length) {
    for (const item of items) {
      if (item.kind !== 'file') continue;
      const entry = typeof item.webkitGetAsEntry === 'function' ? item.webkitGetAsEntry() : null;
      if (entry && entry.isDirectory) {
        folders.push(entry.name);
        continue;
      }
      const file = item.getAsFile();
      if (file) files.push(file);
    }
  } else {
    files.push(...Array.from(event.dataTransfer.files || []));
  }
  for (const name of folders) {
    uploadResults.failed.push({ name: name, error: _('folders are not uploaded') });
  }
  uploadQueue.push(...files);
  if (files.length) {
    runUploads();
  } else if (!uploading) {
    reportUploads();
  }
}

window.addEventListener('dragenter', onDragEnter, true);
window.addEventListener('dragover', onDragOver, true);
window.addEventListener('dragleave', onDragLeave, true);
window.addEventListener('drop', onDrop, true);

// Input method bridge
//
// A canvas is not editable, so the browser never starts its input method
// there and noVNC sends the Latin letters of the keys instead. noVNC's
// keyboard is moved to a text field: keys outside a composition still go
// to noVNC, composing keys are left to the browser, and the committed text
// is typed by vncd. RFB keysyms cannot carry it, because Xvnc runs out of
// keycodes after a few dozen distinct characters.

const imeStyle = document.createElement('style');
imeStyle.textContent = `
#vncd_ime {
  position: fixed; left: 0; top: 0; z-index: 100;
  width: 1px; height: 1px; margin: 0; padding: 0; border: 0;
  opacity: 0; resize: none; overflow: hidden; white-space: pre;
  outline: none; background: transparent; color: transparent;
  font: 16px/1.4 sans-serif;
}
#vncd_ime.vncd_ime_active {
  opacity: 1; height: 1.6em; padding: 1px 4px;
  background: #fff; color: #000; border: 1px solid #888;
  box-shadow: 0 2px 6px rgba(0, 0, 0, 0.3);
}
`;
document.head.appendChild(imeStyle);

const ime = {
  field: null,
  composing: false,
  pointer: { x: 0, y: 0 },
  queue: [],
  running: false,
  rfb: null,
  installed: false,
  typed: 0,
};

function typeURL() {
  const url = new URL('../../api/type', location.href);
  url.username = '';
  url.password = '';
  return url.toString();
}

async function typeText(text) {
  const rfb = ime.rfb;
  if (!rfb || rfb.viewOnly || current() !== 'connected') return;
  try {
    const res = await fetch(typeURL(), {
      method: 'POST',
      // Marks the person's own typing, which a paused agent does not stop.
      headers: { 'Content-Type': 'application/json', 'X-Vncd-Client': 'page' },
      body: JSON.stringify({ text: text }),
    });
    if (!res.ok) console.warn('vncd: typing failed:', res.status, await res.text());
    else ime.typed += 1;
  } catch (e) {
    console.warn('vncd: typing failed:', e);
  }
}

// Committed text and the key events after it go out in order: keys wait
// while text is being typed.
async function drain() {
  if (ime.running) return;
  ime.running = true;
  try {
    while (ime.queue.length) {
      const item = ime.queue.shift();
      if (item.text !== undefined) await typeText(item.text);
      else item.send(...item.key);
    }
  } finally {
    ime.running = false;
  }
}

function flushField() {
  const f = ime.field;
  if (!f || ime.composing) return;
  const text = f.value;
  f.value = '';
  if (!text) return;
  const rfb = ime.rfb;
  if (!rfb || rfb.viewOnly) return;
  ime.queue.push({ text: text });
  drain();
}

function placeField() {
  const f = ime.field;
  const x = Math.min(ime.pointer.x, window.innerWidth - 40);
  const y = Math.min(ime.pointer.y + 4, window.innerHeight - 30);
  f.style.left = Math.max(0, x) + 'px';
  f.style.top = Math.max(0, y) + 'px';
}

function sizeField() {
  const f = ime.field;
  f.style.width = ime.composing ? (Math.max(1, [...f.value].length) + 1.5) + 'em' : '';
}

function createField() {
  const f = document.createElement('textarea');
  f.id = 'vncd_ime';
  f.setAttribute('autocomplete', 'off');
  f.setAttribute('autocorrect', 'off');
  f.setAttribute('autocapitalize', 'off');
  f.setAttribute('spellcheck', 'false');
  f.setAttribute('aria-hidden', 'true');
  f.tabIndex = -1;
  f.addEventListener('compositionstart', () => {
    ime.composing = true;
    placeField();
    f.classList.add('vncd_ime_active');
    sizeField();
  });
  f.addEventListener('compositionupdate', () => setTimeout(sizeField, 0));
  f.addEventListener('compositionend', () => {
    ime.composing = false;
    f.classList.remove('vncd_ime_active');
    sizeField();
    // Some browsers update the value after this event.
    setTimeout(flushField, 0);
  });
  f.addEventListener('input', (e) => {
    if (!ime.composing && !e.isComposing) flushField();
    else sizeField();
  });
  document.body.appendChild(f);
  return f;
}

function isComposingKey(e) {
  return ime.composing || e.isComposing || e.keyCode === 229;
}

function installImeBridge(rfb) {
  ime.rfb = rfb;
  if (isTouchDevice) return;
  const kb = rfb._keyboard;
  const canvas = kb && kb._target;
  const handlers = kb && kb._eventHandlers;
  if (!canvas || !handlers || !handlers.keydown || !handlers.keyup ||
      typeof kb.onkeyevent !== 'function') {
    console.warn('vncd: noVNC keyboard internals changed; input method bridge disabled');
    return;
  }
  if (!ime.field) ime.field = createField();
  const field = ime.field;

  const down = handlers.keydown;
  const up = handlers.keyup;
  kb.ungrab();
  handlers.keydown = (e) => { if (!isComposingKey(e)) down(e); };
  handlers.keyup = (e) => { if (!isComposingKey(e)) up(e); };
  kb._target = field;
  kb.grab();

  const send = kb.onkeyevent;
  kb.onkeyevent = (...key) => {
    if (ime.running || ime.queue.length) {
      ime.queue.push({ key: key, send: send });
      drain();
    } else {
      send(...key);
    }
  };

  const track = (e) => { ime.pointer = { x: e.clientX, y: e.clientY }; };
  canvas.addEventListener('mousemove', track, { passive: true });
  canvas.addEventListener('mousedown', track, { passive: true });
  canvas.addEventListener('focus', () => field.focus({ preventScroll: true }));
  if (document.activeElement === canvas) field.focus({ preventScroll: true });
  ime.installed = true;
}

// Exposed for debugging and automated checks.
window.vncdResize = {
  get embedded() { return embedded; },
  get fixedResolution() { return fixedResolution; },
  fit: fitToWindow,
};
window.vncdUpload = {
  get uploading() { return uploading; },
  get queued() { return uploadQueue.length; },
};
window.vncdClipboard = {
  get asyncClipboard() { return asyncClipboard; },
  get connected() { return channel !== null; },
  get lastSynced() { return lastSynced; },
  get pendingWrite() { return pendingWrite; },
};
window.vncdIme = {
  get installed() { return ime.installed; },
  get composing() { return ime.composing; },
  get queued() { return ime.queue.length; },
  get typed() { return ime.typed; },
};

// ---------------------------------------------------------------------------
// WebRTC view

const WEBRTC_FALLBACK_MS = 5000;

function webrtcOptedOut() {
  for (const w of [window, window.parent]) {
    try {
      const q = new URLSearchParams(w.location.search);
      const h = new URLSearchParams(w.location.hash.split('?')[1] || '');
      if (q.get('webrtc') === '0' || h.get('webrtc') === '0') return true;
    } catch (e) {
      // another origin
    }
  }
  return false;
}

const rtcStyle = document.createElement('style');
rtcStyle.textContent = `
#vncd_webrtc_video {
  position: fixed; display: none; pointer-events: none; z-index: 1;
  object-fit: fill; background: #000;
}
:root:not(.noVNC_connected) #vncd_sound_button { display: none; }
`;
document.head.appendChild(rtcStyle);

const rtcVideo = document.createElement('video');
rtcVideo.id = 'vncd_webrtc_video';
rtcVideo.muted = true;
rtcVideo.autoplay = true;
rtcVideo.playsInline = true;
document.body.appendChild(rtcVideo);

let rtc = null;          // the running session
let rtcRfb = null;       // the VNC connection WebRTC was tried for
let soundButton = null;

function addSoundButton() {
  const anchor = document.getElementById('vncd_resize_button') ||
    document.getElementById('noVNC_fullscreen_button');
  if (!anchor) return;
  const b = document.createElement('input');
  b.type = 'image';
  b.id = 'vncd_sound_button';
  b.className = 'noVNC_button noVNC_hidden';
  b.addEventListener('click', () => {
    rtcVideo.muted = !rtcVideo.muted;
    if (!rtcVideo.muted) rtcVideo.play().catch(() => {});
    updateSoundButton();
    if (UI.rfb && typeof UI.rfb.focus === 'function') UI.rfb.focus();
  });
  anchor.after(b);
  soundButton = b;
  updateSoundButton();
}

function updateSoundButton() {
  if (!soundButton) return;
  soundButton.classList.toggle('noVNC_hidden', !(rtc && rtc.shown));
  soundButton.src = rtcVideo.muted ? '../vncd-sound-off.svg' : '../vncd-sound.svg';
  soundButton.alt = rtcVideo.muted ? _('Turn sound on') : _('Turn sound off');
  soundButton.title = soundButton.alt;
}

addSoundButton();

function webrtcTick() {
  const rfb = UI.rfb;
  if (rtc && (rtc.rfb !== rfb || current() !== 'connected')) {
    stopWebRtc(rtc);
  }
  if (rtc && rtc.shown) placeVideo(rfb);
  // One try per VNC connection; a reconnect tries again.
  if (!rtc && rfb && rfb !== rtcRfb && current() === 'connected') {
    rtcRfb = rfb;
    if (!webrtcOptedOut()) startWebRtc(rfb);
  }
}

// Keep the video exactly on the canvas, which noVNC moves and scales.
function placeVideo(rfb) {
  const canvas = rfb && rfb._canvas;
  if (!canvas) return;
  const r = canvas.getBoundingClientRect();
  const st = rtcVideo.style;
  st.left = r.left + 'px';
  st.top = r.top + 'px';
  st.width = r.width + 'px';
  st.height = r.height + 'px';
}

async function webrtcAvailable() {
  try {
    const url = new URL('../../api/state', location.href);
    url.username = '';
    url.password = '';
    url.search = 'id=-1';
    const res = await fetch(url.toString(), { credentials: 'same-origin', cache: 'no-store' });
    return !!(await res.json()).data.config.webrtcAvailable;
  } catch (e) {
    return false;
  }
}

async function startWebRtc(rfb) {
  if (!(await webrtcAvailable()) || !window.RTCPeerConnection) return;
  if (UI.rfb !== rfb || rtc) return;
  const url = new URL('../../api/webrtc', location.href);
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
  const pc = new RTCPeerConnection();
  const session = { rfb, pc, ws: new WebSocket(url.toString()), shown: false, timer: null };
  rtc = session;
  pc.addTransceiver('video', { direction: 'recvonly' });
  pc.addTransceiver('audio', { direction: 'recvonly' });
  const stream = new MediaStream();
  // Chrome does not start a muted autoplay video that is not visible, and
  // the video stays hidden until it has a picture: play() it explicitly.
  pc.ontrack = (e) => {
    stream.addTrack(e.track);
    if (rtcVideo.srcObject !== stream) rtcVideo.srcObject = stream;
    rtcVideo.play().catch(() => {});
  };
  pc.onconnectionstatechange = () => {
    if (['failed', 'disconnected', 'closed'].includes(pc.connectionState)) {
      stopWebRtc(session, 'WebRTC connection ' + pc.connectionState);
    }
  };
  session.timer = setTimeout(() => {
    if (!session.shown) {
      stopWebRtc(session, 'no WebRTC picture after ' + WEBRTC_FALLBACK_MS / 1000 +
        ' s; is the UDP port published? Showing the VNC picture');
    }
  }, WEBRTC_FALLBACK_MS);
  session.ws.onopen = async () => {
    await pc.setLocalDescription(await pc.createOffer());
    session.ws.send(JSON.stringify(pc.localDescription));
  };
  session.ws.onmessage = async (e) => {
    let m;
    try {
      m = JSON.parse(e.data);
    } catch (err) {
      return;
    }
    if (m.error) {
      stopWebRtc(session, 'WebRTC: ' + m.error);
      return;
    }
    try {
      await pc.setRemoteDescription(m);
    } catch (err) {
      stopWebRtc(session, 'WebRTC: ' + err);
    }
  };
  session.ws.onclose = () => stopWebRtc(session);
  // Show the video once it has a picture.
  const onFrame = () => {
    if (rtc !== session || session.shown) return;
    session.shown = true;
    clearTimeout(session.timer);
    placeVideo(rfb);
    rtcVideo.style.display = 'block';
    updateSoundButton();
  };
  rtcVideo.onloadeddata = onFrame;
  rtcVideo.onplaying = onFrame;
}

function stopWebRtc(session, reason) {
  if (rtc !== session) return;
  rtc = null;
  if (reason) console.warn(reason);
  clearTimeout(session.timer);
  rtcVideo.style.display = 'none';
  rtcVideo.onloadeddata = null;
  rtcVideo.onplaying = null;
  rtcVideo.srcObject = null;
  try { session.pc.close(); } catch (e) { /* closed */ }
  try { session.ws.close(); } catch (e) { /* closed */ }
  updateSoundButton();
}

// Exposed for automated checks.
window.vncdWebRtc = {
  get state() { return rtc ? (rtc.shown ? 'playing' : 'connecting') : 'off'; },
  get pc() { return rtc && rtc.pc; },
};
