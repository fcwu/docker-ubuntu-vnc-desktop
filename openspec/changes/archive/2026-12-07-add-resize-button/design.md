## Context

The web client is two pages. `index.html` + `app.js` (the parent) polls `/api/state`, does the first adaptive resize and keeps the noVNC iframe connected. `vncd-hook.js` is injected into noVNC's `vnc.html` and talks to the parent with `postMessage`. Only the parent knows `config.fixedResolution` and calls the API with the `video` flag, so `/api/state` must not be called from the iframe: a call without `video=true` would switch x11vnc's framebuffer back on in video mode.

## Decisions

### Restart, not RANDR

`/api/reset` is the only way to change the size (see proposal). The dialog therefore warns, and the button keeps the existing server behaviour.

### The iframe owns the UI, the parent owns the request

- `vncd-hook.js` adds an `<input type="image" class="noVNC_button">` after `#noVNC_fullscreen_button`, so it inherits noVNC's control bar look, and a dialog built like `#noVNC_verify_server_dlg` (`noVNC_center noVNC_connect_layer` wrapper, `noVNC_panel` with `noVNC_heading` and a `button_row`).
- On confirm it posts `{"from":"novnc","action":"resize"}` to the parent.
- `app.js` answers with `GET api/reset?w=W&h=H&video=…` using the iframe size, the same size the first adaptive resize uses, shows its "Resizing the desktop to WxH..." message, and hides it when the reset returns.
- `app.js` posts `{"from":"vncd","fixedResolution":bool}` to the iframe on every state answer and whenever the iframe reports a connection state, so a freshly loaded iframe learns it.
- Without a parent page (`vnc.html` opened directly) the button stays hidden.

### Reconnect

x11vnc goes away during the reset. noVNC already runs with `reconnect=1&reconnect_delay=1000`, so it reconnects to the new x11vnc and picks up the new framebuffer size. The parent does not reload the iframe after a button resize; the existing fallback (reload the iframe after 5 s disconnected) still covers a reconnect that does not come back. In video mode the parent restarts the video frame after the reset, since the stream captured the old screen.

### Strings

Dialog and tooltip text go through noVNC's `_()` from `app/localization.js`, like noVNC's own strings, and are looked up when the dialog opens, after noVNC loaded its dictionary. There are no translations for them yet, so they show in English.

### Disabled, not hidden, with `RESOLUTION`

A disabled button can still show a tooltip that explains why. noVNC's `.noVNC_button:disabled` style dims it.

## Risks

- A user who confirms loses open windows. The dialog says so, focuses Cancel, and Escape cancels.
- Resizing to the size the screen already has still restarts. The dialog shows both sizes so the user can see it.
