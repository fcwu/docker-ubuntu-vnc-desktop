// Injected into noVNC's vnc.html at image build time.
//
// 1. Reports the RFB connection state ("connecting", "connected",
//    "disconnected") to the parent page whenever it changes.
// 2. Syncs the clipboard with the desktop over vncd's /api/clipboard
//    WebSocket instead of RFB cut text, which x11vnc limits to Latin-1.
// 3. Adds a "Fit desktop to window" button to the control bar. A click
//    makes the parent page resize the screen with /api/reset.
//
// The state is polled instead of taken from RFB events: a connection can
// fail or succeed before this module gets a chance to add listeners.
import UI from './novnc/app/ui.js';
import _ from './novnc/app/localization.js';

let last = null;
let lastRfb = null;

function current() {
  const rfb = UI.rfb;
  if (!rfb) return 'disconnected';
  const s = rfb._rfbConnectionState;
  if (s === 'connected' || s === 'connecting') return s;
  return 'disconnected';
}

setInterval(() => {
  const s = current();
  if (s !== last) {
    last = s;
    if (window.parent !== window) {
      window.parent.postMessage(JSON.stringify({ from: 'novnc', state: s }), '*');
    }
  }
  if (UI.rfb && UI.rfb !== lastRfb) {
    lastRfb = UI.rfb;
    detachRfbClipboard(UI.rfb);
  }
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

function updateResizeButton() {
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

// Exposed for debugging and automated checks.
window.vncdResize = {
  get embedded() { return embedded; },
  get fixedResolution() { return fixedResolution; },
  fit: fitToWindow,
};
window.vncdClipboard = {
  get asyncClipboard() { return asyncClipboard; },
  get connected() { return channel !== null; },
  get lastSynced() { return lastSynced; },
  get pendingWrite() { return pendingWrite; },
};
