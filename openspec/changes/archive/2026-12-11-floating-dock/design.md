## Context

noVNC is fetched unchanged at image build time and `vncd-hook.js` is injected into `vnc.html`. The hook already adds the fit button, the "Resize desktop with window" setting and the sound button to noVNC's control bar. A prototype of the dock, injected the same way, was tried in Chrome on a labwc container.

## Goals / Non-Goals

**Goals:** a dock that covers little of the desktop, makes sound and resize visible, and keeps every control the web client needs.

**Non-Goals:** changing noVNC's sources, its connection dialogs, or the settings the client page sets in the URL (host, port, path, encryption, reconnect).

## Decisions

- **Proxy noVNC's controls.** The dock hides `#noVNC_control_bar_anchor` and each dock control clicks the matching noVNC button or changes the matching settings input and fires `change`. noVNC keeps its own state handling (extra keys, clipboard, settings storage), and the hook's buttons stay the source of truth for sound and fit. A rewrite against `UI` internals would break with noVNC updates.
- **Separate module.** `vncd-dock.js` is imported by `vncd-hook.js`, so the image build still injects one script.
- **Hover by layout boxes.** The dock decides hover on every `pointermove` from the layout boxes of the dock, the handle and open popovers (`offsetLeft`/`offsetTop` inside the fixed wrapper), with a 12 px margin, and checks the last pointer position again before hiding. The prototype used `pointerenter`/`pointerleave` and later `getBoundingClientRect`; both hid the dock under a resting pointer that arrived while the dock was sliding in.
- **Keep keyboard focus.** Dock buttons cancel `mousedown`, so a click does not take focus from noVNC or the input method field.
- **Settings shown.** Only settings that matter with the bundled client: resize with window (hook), scaling (`noVNC_setting_resize` off or scale; remote resize is the hook's job), quality, view only. Connection settings are set by the client page and stay out.
- **Strings.** English, through noVNC's localization function, like the hook's other strings.

## Risks / Trade-offs

- noVNC renames a button id → the dock control does nothing. The dock hides a control whose noVNC element is missing, and the ids are pinned with `NOVNC_VERSION`.
- Touch devices have no hover → the handle opens the dock on tap, and a tap outside starts the hide timer.
