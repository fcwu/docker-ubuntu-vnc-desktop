## MODIFIED Requirements

### Requirement: Bundled software
Every image SHALL contain TigerVNC `Xvnc`, `xrandr`, sudo, a terminal for the flavor, `vim-tiny`, the WenQuanYi Zen Hei font, and Chromium as its web browser (from the xtradeb PPA on Ubuntu, from the archive on Debian). Images SHALL NOT install Xvfb or x11vnc. ffmpeg SHALL be installed only when the build argument `VIDEO` is `true`; its default is `false`. The runtime image SHALL NOT contain Python, Node.js, nginx or supervisord installed by this build.

#### Scenario: No interpreter stack
- **WHEN** `which python3 node nginx supervisord` runs in a fresh container
- **THEN** none of them is found, unless the base image or a desktop package dependency installed python3

#### Scenario: Browser present
- **WHEN** the desktop menu or dock is opened on any supported image
- **THEN** a Chromium entry starts a working browser

#### Scenario: VNC server
- **WHEN** `which Xvnc xrandr Xvfb x11vnc` runs in a fresh container
- **THEN** `Xvnc` and `xrandr` are found and `Xvfb` and `x11vnc` are not

#### Scenario: Default image without ffmpeg
- **WHEN** the image is built without `VIDEO`
- **THEN** `which ffmpeg` finds nothing in the container

#### Scenario: Video build
- **WHEN** the image is built with `--build-arg VIDEO=true`
- **THEN** `which ffmpeg` prints a path in the container
