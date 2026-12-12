// Top bar for a desktop that a person and an AI agent share.
//
// Shown above the noVNC frame when the page URL has ?bar=... or TOP_BAR is
// set (the URL wins); otherwise the dock in the frame stays. It always
// shows who controls the desktop, with a one-click switch for each mode,
// and a recording dot. Optional items are chosen by name:
//   action      the agent's last action
//   pause       Pause agent / Resume
//   activity    the recorded actions (once recording provides them)
//   clipboard   the desktop's clipboard text
//   fullscreen  this page full screen
//   logout      log out, with a web password
// ?bar=none shows neither bar nor dock, for a host page that builds its own
// controls on the API. Inside an <iframe> the bar is compact.
//
// The host page that embeds this page can read and switch the mode with
// postMessage; see the README. Messages are taken from the parent window
// only, and answers go to the origin of the parent's last message.
//
// app.js owns the /api/state long poll and hands each state to this file
// as a "vncd:state" event; it asks window.vncdBar.chosen() whether to hide
// the dock in the noVNC frame.
(function () {
  'use strict';

  const MODES = ['person', 'shared', 'agent'];
  const ITEMS = ['action', 'pause', 'activity', 'clipboard', 'fullscreen', 'logout'];
  // The agent counts as working this long after its last action.
  const WORKING_MS = 10000;
  const embedded = window.top !== window;
  const urlBar = new URLSearchParams(location.search).get('bar');

  const LABEL = embedded ?
    { person: 'Person', shared: 'Shared', agent: 'Agent' } :
    { person: 'You control', shared: 'Shared control', agent: 'Agent controls' };
  const TIP = {
    person: 'You control the desktop; agent input is refused',
    shared: 'You and the agent both control the desktop',
    agent: 'The agent controls the desktop; your mouse or keyboard takes it back',
  };

  // What the bar shows: null for no bar (the dock shows), [] or a list of
  // item names for a bar, 'none' for neither.
  function parse(spec) {
    if (spec === null || spec === undefined) return null;
    const names = String(spec).split(',').map((s) => s.trim().toLowerCase()).filter(Boolean);
    if (names.length === 1 && names[0] === 'none') return 'none';
    return names.filter((n) => ITEMS.includes(n));
  }

  function choice(topBar) {
    return parse(urlBar !== null ? urlBar : topBar);
  }

  let state = null;
  let items = null;     // the chosen items once the bar is built
  let bar = null;
  let switching = false;
  let host = null;      // origin of the parent's last message
  let lastSent = '';

  function apiUrl(name) {
    // fetch() rejects URLs with user:password@.
    const url = new URL('api/' + name, location.href);
    url.username = '';
    url.password = '';
    return url.toString();
  }

  async function send(name, method, body) {
    const res = await fetch(apiUrl(name), {
      method: method,
      credentials: 'same-origin',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    });
    if (res.status === 401) location.reload();
    if (!res.ok) throw new Error(name + ': HTTP ' + res.status);
    return res.json();
  }

  async function setControl(mode) {
    if (!MODES.includes(mode)) return;
    switching = true;
    try {
      const r = await send('control', 'PUT', { mode: mode });
      if (state) state.control = r.data.mode;
      if (state) state.agentPaused = r.data.mode === 'person';
    } catch (e) {
      // the next state shows what the server has
    } finally {
      switching = false;
      render();
      tellHost();
    }
  }

  async function setPaused(paused) {
    try {
      const r = await send('agent/pause', 'POST', { paused: paused });
      if (state) Object.assign(state, { control: r.data.control, agentPaused: r.data.agentPaused });
    } catch (e) {
      // the next state shows what the server has
    }
    render();
    tellHost();
  }

  // ---------------------------------------------------------------------------
  // The bar

  const css = `
body.vncd_bar_on #vncFrame { top: var(--vncd-bar-h); height: calc(100% - var(--vncd-bar-h)); }
#vncd_bar { --h: 40px; position: absolute; left: 0; right: 0; top: 0; height: var(--h); z-index: 20;
  display: flex; align-items: center; gap: 10px; padding: 0 10px; box-sizing: border-box;
  background: #1c1d22; border-bottom: 1px solid rgba(255, 255, 255, 0.1); color: #e8e8ea;
  font: 13px/1 Ubuntu, "Noto Sans", system-ui, sans-serif; user-select: none; }
#vncd_bar.vncd_compact { --h: 28px; gap: 6px; padding: 0 6px; font-size: 11.5px; }
#vncd_bar button { appearance: none; margin: 0; font: inherit; color: inherit; cursor: pointer; }
#vncd_bar [hidden] { display: none !important; }
#vncd_bar .vncd_bar_mode { display: flex; align-items: center; gap: 7px; font-weight: 600; white-space: nowrap; }
#vncd_bar .vncd_bar_mode i { width: 9px; height: 9px; border-radius: 50%; background: var(--c); flex: none;
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--c) 30%, transparent); }
#vncd_bar .vncd_bar_seg { display: flex; padding: 2px; border-radius: 8px; background: rgba(255, 255, 255, 0.08); }
#vncd_bar .vncd_bar_seg button { border: 0; background: none; padding: 5px 10px; border-radius: 6px; }
#vncd_bar.vncd_compact .vncd_bar_seg button { padding: 3px 7px; }
#vncd_bar .vncd_bar_seg button:hover { background: rgba(255, 255, 255, 0.1); }
#vncd_bar .vncd_bar_seg button.vncd_on { background: var(--c); color: #fff; font-weight: 600; }
#vncd_bar .vncd_bar_rec { display: flex; align-items: center; gap: 6px; color: #a9a9b3; white-space: nowrap; }
#vncd_bar .vncd_bar_rec i { width: 9px; height: 9px; border-radius: 50%; border: 1.5px solid #8a8a92;
  box-sizing: border-box; flex: none; }
#vncd_bar .vncd_bar_rec.vncd_on { color: #ff6b6b; }
#vncd_bar .vncd_bar_rec.vncd_on i { background: #ff3b30; border-color: #ff3b30;
  animation: vncd_bar_rec 1.6s ease-in-out infinite; }
@keyframes vncd_bar_rec { 50% { opacity: 0.35; } }
#vncd_bar .vncd_bar_action { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  color: #cfcfd6; }
#vncd_bar .vncd_bar_action.vncd_on { color: #fff; }
#vncd_bar .vncd_bar_gap { flex: 1; }
#vncd_bar .vncd_bar_action + .vncd_bar_gap { display: none; }
#vncd_bar .vncd_bar_pill { border: 0; padding: 5px 10px; border-radius: 7px; background: rgba(255, 255, 255, 0.12);
  font-weight: 500; white-space: nowrap; }
#vncd_bar.vncd_compact .vncd_bar_pill { padding: 3px 7px; }
#vncd_bar .vncd_bar_pill.vncd_accent { background: #e95420; color: #fff; }
#vncd_bar .vncd_bar_b { width: 30px; height: 30px; border: 0; border-radius: 7px; background: none; padding: 0;
  display: grid; place-items: center; }
#vncd_bar.vncd_compact .vncd_bar_b { width: 24px; height: 24px; }
#vncd_bar .vncd_bar_b:hover, #vncd_bar .vncd_bar_b.vncd_on { background: rgba(255, 255, 255, 0.12); }
#vncd_bar svg { width: 17px; height: 17px; fill: none; stroke: currentColor; stroke-width: 1.8;
  stroke-linecap: round; stroke-linejoin: round; }
#vncd_bar.vncd_compact svg { width: 15px; height: 15px; }
#vncd_bar_clip { position: absolute; right: 8px; top: calc(var(--vncd-bar-h) + 6px); z-index: 21; width: 320px;
  padding: 10px 12px 12px; border-radius: 10px; background: rgba(28, 29, 34, 0.96); color: #e8e8ea;
  border: 1px solid rgba(255, 255, 255, 0.12); box-shadow: 0 12px 32px rgba(0, 0, 0, 0.5);
  font: 12px/1.4 Ubuntu, "Noto Sans", system-ui, sans-serif; }
#vncd_bar_clip[hidden] { display: none; }
#vncd_bar_clip textarea { width: 100%; height: 100px; margin-top: 8px; box-sizing: border-box; resize: vertical;
  background: rgba(0, 0, 0, 0.3); border: 1px solid rgba(255, 255, 255, 0.12); border-radius: 7px;
  color: inherit; font: 12px/1.4 ui-monospace, monospace; padding: 7px; }
`;

  const COLOR = { person: '#3b82f6', shared: '#2fa36b', agent: '#e95420' };
  const ICON = {
    clipboard: '<rect x="8" y="2" width="8" height="4" rx="1"/>' +
      '<path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"/>',
    fullscreen: '<path d="M8 3H5a2 2 0 0 0-2 2v3M21 8V5a2 2 0 0 0-2-2h-3M3 16v3a2 2 0 0 0 2 2h3' +
      'M16 21h3a2 2 0 0 0 2-2v-3"/>',
    logout: '<path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4M16 17l5-5-5-5M21 12H9"/>',
  };
  const svg = (name) => `<svg viewBox="0 0 24 24" aria-hidden="true">${ICON[name]}</svg>`;
  const iconButton = (name, tip) =>
    `<button class="vncd_bar_b" data-item="${name}" title="${tip}" aria-label="${tip}">${svg(name)}</button>`;

  function build(chosen) {
    items = chosen;
    const style = document.createElement('style');
    style.textContent = css;
    document.head.appendChild(style);
    bar = document.createElement('div');
    bar.id = 'vncd_bar';
    bar.setAttribute('role', 'toolbar');
    bar.classList.toggle('vncd_compact', embedded);
    const seg = MODES.map((m) =>
      `<button data-mode="${m}" title="${TIP[m]}" style="--c:${COLOR[m]}">` +
      `${m[0].toUpperCase() + m.slice(1)}</button>`).join('');
    bar.innerHTML =
      '<div class="vncd_bar_mode" role="status"><i></i><span></span></div>' +
      `<div class="vncd_bar_seg" role="radiogroup" aria-label="Who controls the desktop">${seg}</div>` +
      '<div class="vncd_bar_rec" role="status"><i></i><span></span></div>' +
      (items.includes('action') ? '<div class="vncd_bar_action"></div>' : '') +
      '<div class="vncd_bar_gap"></div>' +
      (items.includes('pause') ? '<button class="vncd_bar_pill" data-item="pause"></button>' : '') +
      (items.includes('activity') ?
        '<button class="vncd_bar_pill" data-item="activity" hidden>Activity</button>' : '') +
      (items.includes('clipboard') ? iconButton('clipboard', 'Clipboard') : '') +
      (items.includes('fullscreen') ? iconButton('fullscreen', 'Full screen') : '') +
      (items.includes('logout') ? iconButton('logout', 'Log out') : '');
    document.body.insertBefore(bar, document.body.firstChild);
    document.documentElement.style.setProperty('--vncd-bar-h', embedded ? '28px' : '40px');
    document.body.classList.add('vncd_bar_on');

    if (items.includes('clipboard')) {
      const pop = document.createElement('div');
      pop.id = 'vncd_bar_clip';
      pop.hidden = true;
      pop.innerHTML = 'Text copied on the desktop shows here; text typed here goes to the desktop.' +
        '<textarea spellcheck="false"></textarea>';
      document.body.appendChild(pop);
      pop.querySelector('textarea').addEventListener('input', (e) => {
        const el = frameClipboard();
        if (!el) return;
        el.value = e.target.value;
        el.dispatchEvent(new Event('change'));
      });
    }

    bar.addEventListener('click', (e) => {
      const m = e.target.closest('[data-mode]');
      if (m) {
        setControl(m.dataset.mode);
        return;
      }
      const b = e.target.closest('[data-item]');
      if (b && actions[b.dataset.item]) actions[b.dataset.item](b);
    });
    // Bar buttons leave keyboard focus with the desktop.
    bar.addEventListener('mousedown', (e) => {
      if (e.target.closest('button')) e.preventDefault();
    });
    setInterval(render, 1000);
    // The frame is shorter now: app.js fits the desktop to it.
    window.dispatchEvent(new Event('resize'));
  }

  function frameClipboard() {
    try {
      return document.getElementById('vncFrame').contentDocument.getElementById('noVNC_clipboard_text');
    } catch (e) {
      return null;
    }
  }

  const actions = {
    pause: () => setPaused(!(state && state.agentPaused)),
    clipboard: (b) => {
      const pop = document.getElementById('vncd_bar_clip');
      pop.hidden = !pop.hidden;
      b.classList.toggle('vncd_on', !pop.hidden);
      if (!pop.hidden) {
        const el = frameClipboard();
        pop.querySelector('textarea').value = el ? el.value : '';
      }
    },
    fullscreen: () => {
      if (document.fullscreenElement) document.exitFullscreen();
      else if (document.documentElement.requestFullscreen) document.documentElement.requestFullscreen();
    },
    logout: async () => {
      try {
        await fetch(apiUrl('logout'), { method: 'POST', credentials: 'same-origin' });
      } catch (e) {
        // the reload shows whatever state the server is in
      }
      location.reload();
    },
  };

  function working() {
    const a = state && state.agentAction;
    return !!a && performance.now() - a.at < WORKING_MS;
  }

  function render() {
    if (!bar || !state) return;
    const mode = state.control || 'shared';
    const m = bar.querySelector('.vncd_bar_mode');
    m.style.setProperty('--c', COLOR[mode]);
    m.querySelector('span').textContent = LABEL[mode];
    m.title = TIP[mode];
    bar.querySelectorAll('[data-mode]').forEach((b) => {
      const on = b.dataset.mode === mode;
      b.classList.toggle('vncd_on', on);
      b.setAttribute('aria-checked', on ? 'true' : 'false');
      b.disabled = switching;
    });
    const rec = bar.querySelector('.vncd_bar_rec');
    rec.classList.toggle('vncd_on', !!state.recording);
    rec.querySelector('span').textContent = state.recording ? 'REC' : (embedded ? 'Not rec.' : 'Not recording');
    rec.title = state.recording ? 'Agent input is being recorded' : 'Nothing is being recorded';

    const action = bar.querySelector('.vncd_bar_action');
    if (action) {
      const a = state.agentAction;
      const busy = working();
      const text = mode === 'person' && a ? 'Agent paused · ' + a.text :
        busy ? 'Agent working · ' + a.text : a ? 'Agent idle · ' + a.text : 'No agent action yet';
      if (action.textContent !== text) action.textContent = text;
      action.title = text;
      action.classList.toggle('vncd_on', busy && mode !== 'person');
    }
    const pause = bar.querySelector('[data-item=pause]');
    if (pause) {
      const text = state.agentPaused ? 'Resume' : 'Pause agent';
      if (pause.textContent !== text) pause.textContent = text;
      pause.classList.toggle('vncd_accent', !!state.agentPaused);
    }
    const logout = bar.querySelector('[data-item=logout]');
    if (logout) logout.hidden = !state.config.webPassword;
  }

  // ---------------------------------------------------------------------------
  // postMessage interface for the host page

  function snapshot() {
    const a = state && state.agentAction;
    return {
      type: 'deskduet:state',
      control: state ? state.control : null,
      agentPaused: state ? !!state.agentPaused : null,
      recording: state ? !!state.recording : null,
      agentAction: a ? { seq: a.seq, text: a.text, x: a.x, y: a.y, click: a.click } : null,
    };
  }

  function tellHost(force) {
    if (!host || !state) return;
    const msg = snapshot();
    const key = JSON.stringify(msg);
    if (!force && key === lastSent) return;
    lastSent = key;
    window.parent.postMessage(msg, host);
  }

  window.addEventListener('message', (event) => {
    if (!embedded || event.source !== window.parent) return;
    let data = event.data;
    if (typeof data === 'string') {
      try {
        data = JSON.parse(data);
      } catch (e) {
        return;
      }
    }
    if (!data || typeof data.type !== 'string' || !data.type.startsWith('deskduet:')) return;
    // An opaque origin cannot be addressed without "*", which would tell
    // any page: such a host gets no answers.
    host = event.origin && event.origin !== 'null' ? event.origin : null;
    if (data.type === 'deskduet:get') tellHost(true);
    else if (data.type === 'deskduet:control') setControl(data.mode);
  });

  // ---------------------------------------------------------------------------
  // State from app.js

  window.addEventListener('vncd:state', (e) => {
    const d = e.detail;
    const a = d.agentAction;
    const prev = state && state.agentAction;
    state = Object.assign({}, d, {
      agentAction: a ? Object.assign({}, a, {
        // performance.now() of the action, kept while the seq holds.
        at: prev && prev.seq === a.seq ? prev.at : performance.now() - a.agoMs,
      }) : null,
    });
    if (bar === null && items === null) {
      const chosen = choice(d.config.topBar);
      if (Array.isArray(chosen)) build(chosen);
      else items = [];
    }
    render();
    tellHost();
  });

  window.vncdBar = {
    // A bar or "none" is chosen: the frame hides its dock.
    chosen: (topBar) => choice(topBar) !== null,
  };
})();
