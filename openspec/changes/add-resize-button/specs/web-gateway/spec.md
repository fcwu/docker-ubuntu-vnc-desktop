## ADDED Requirements

### Requirement: Fit-to-window button
The noVNC control bar of the web client SHALL have an icon button with the tooltip "Fit desktop to window", placed after the full screen button. Clicking it SHALL open a confirm dialog in noVNC's dialog style that shows the current screen size and the size of the browser's VNC view, and says that resizing restarts the desktop and that open windows will close and unsaved work will be lost. The dialog SHALL have a Resize button and a Cancel button; Cancel and Escape SHALL close it without sending a request, and Cancel SHALL have the initial focus. Resize SHALL make the client page send `GET api/reset?w=W&h=H` with the size of the VNC view and show "Resizing the desktop to WxH..." until the request returns. The client SHALL NOT reload the page or the noVNC frame afterwards: noVNC SHALL reconnect by itself and show the desktop at the new size. When `RESOLUTION` is set, the button SHALL be disabled and its tooltip SHALL say that the screen size is fixed by `RESOLUTION`. When noVNC is opened without the client page around it, the button SHALL be hidden. The dialog and tooltip strings SHALL go through noVNC's localization function.

#### Scenario: Cancel
- **WHEN** the user clicks the button and then Cancel
- **THEN** the dialog closes, no request is sent and the open windows stay

#### Scenario: Resize to the window
- **WHEN** the desktop is 1024x768, the browser's VNC view is 1400x900, and the user clicks the button and then Resize
- **THEN** `api/reset?w=1400&h=900` is sent, the desktop restarts at 1400x900, and noVNC reconnects and shows it without a page reload

#### Scenario: Fixed resolution
- **WHEN** the container runs with `RESOLUTION=1920x1080`
- **THEN** the button is disabled and its tooltip says the size is fixed by `RESOLUTION`
