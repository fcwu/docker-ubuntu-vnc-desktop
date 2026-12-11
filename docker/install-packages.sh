#!/bin/sh
# Install the desktop, VNC stack and browser for one flavor on Ubuntu or
# Debian. Usage: install-packages.sh <xfce4|gnome|labwc>
# ffmpeg for video mode of the X11 flavors is installed by the Dockerfile
# (build arg VIDEO); the Wayland desktops always get it for WebRTC.
# gnome is X11 on Ubuntu 24.04 and Debian 13 and Wayland on Ubuntu 26.04.
set -eu

FLAVOR="${1:-xfce4}"
. /etc/os-release
DISTRO="$ID"

export DEBIAN_FRONTEND=noninteractive
APT_INSTALL="apt-get install -y --no-install-recommends"

case "$DISTRO" in
  ubuntu|debian) ;;
  *)
    echo "unsupported distribution '$DISTRO': only Ubuntu and Debian are supported" >&2
    exit 1
    ;;
esac

# The X11 flavors run Xvnc; labwc brings wayvnc and Xwayland instead.
X11_PKGS="dbus-x11 x11-xserver-utils xauth tigervnc-standalone-server alsa-utils"

# Packages of the Wayland desktops: a session bus, PipeWire as the sound
# server and ffmpeg for WebRTC.
WAYLAND_PKGS="dbus xwayland pipewire pipewire-pulse pipewire-alsa wireplumber pulseaudio-utils ffmpeg"

GNOME_WAYLAND=false
if [ "$FLAVOR" = gnome ]; then
  case "$DISTRO:${VERSION_ID%%.*}" in
    ubuntu:24|debian:13) ;;
    ubuntu:26) GNOME_WAYLAND=true ;;
    *)
      echo "FLAVOR=gnome is supported on ubuntu:24.04, ubuntu:26.04 and debian:13, not on $DISTRO $VERSION_ID" >&2
      exit 1
      ;;
  esac
fi

if [ "$GNOME_WAYLAND" = true ]; then
  # GNOME 50 has no X11 session: GNOME Shell runs as a headless Wayland
  # compositor that vncd starts without gnome-session. GStreamer reads its
  # screen cast. Background services a container has no use for keep their
  # files but lose their D-Bus activation (path-exclude), so nothing starts
  # them: file indexing, online accounts, volume monitors, location, disks.
  # The snap extensions of the Ubuntu session are left out: there is no snapd.
  cat > /etc/dpkg/dpkg.cfg.d/vncd-gnome <<'CFG'
path-exclude=/usr/share/gnome-shell/extensions/snapd-*@canonical.com/*
path-exclude=/usr/share/dbus-1/services/org.freedesktop.LocalSearch3*.service
path-exclude=/usr/share/dbus-1/services/org.freedesktop.Tracker3.Miner.*.service
path-exclude=/usr/share/dbus-1/services/org.gnome.OnlineAccounts.service
path-exclude=/usr/share/dbus-1/services/org.gnome.Identity.service
path-exclude=/usr/share/dbus-1/services/org.gtk.vfs.*VolumeMonitor.service
path-exclude=/usr/share/dbus-1/system-services/org.freedesktop.GeoClue2.service
path-exclude=/usr/share/dbus-1/system-services/org.freedesktop.UDisks2.service
CFG
  DESKTOP_PKGS="$WAYLAND_PKGS gnome-shell gnome-shell-ubuntu-extensions gnome-settings-daemon \
    gnome-terminal nautilus ubuntu-settings ubuntu-wallpapers fonts-ubuntu \
    yaru-theme-gtk yaru-theme-icon yaru-theme-gnome-shell yaru-theme-sound \
    gstreamer1.0-tools gstreamer1.0-pipewire"
  install -d /etc/vncd
  echo gnome-wayland > /etc/vncd/desktop
else
case "$FLAVOR" in
  xfce4) DESKTOP_PKGS="$X11_PKGS xfce4 xfce4-terminal" ;;
  gnome)
    DESKTOP_PKGS="$X11_PKGS gnome-session gnome-shell gnome-terminal nautilus adwaita-icon-theme at-spi2-core"
    if [ "$DISTRO" = ubuntu ]; then
      # ubuntu-settings carries the Ubuntu look (Yaru, accent colour, fonts)
      # as gschema overrides; wallpapers and shell extensions complete it.
      DESKTOP_PKGS="$DESKTOP_PKGS ubuntu-session ubuntu-settings ubuntu-wallpapers fonts-ubuntu \
        yaru-theme-gtk yaru-theme-icon yaru-theme-gnome-shell yaru-theme-sound \
        gnome-shell-extension-ubuntu-dock gnome-shell-extension-desktop-icons-ng \
        gnome-shell-extension-appindicator gnome-shell-extension-ubuntu-tiling-assistant"
    else
      DESKTOP_PKGS="$DESKTOP_PKGS desktop-base"
    fi
    ;;
  labwc)
    # labwc on the wlroots headless backend, served by wayvnc. PipeWire is
    # the sound server; ffmpeg encodes for WebRTC. Older releases ship labwc
    # without the input method protocol the browser input bridge uses.
    if [ "$DISTRO" != ubuntu ] || [ "${VERSION_ID%%.*}" -lt 26 ]; then
      echo "FLAVOR=labwc is only supported on Ubuntu 26.04, not on $DISTRO $VERSION_ID" >&2
      exit 1
    fi
    # Yaru for GTK, icons and cursor. The background is a plain colour: a
    # wallpaper picture costs swaybg tens of MiB.
    DESKTOP_PKGS="$WAYLAND_PKGS labwc wayvnc wlr-randr waybar foot swaybg wl-clipboard \
      yaru-theme-gtk yaru-theme-icon"
    ;;
  *)
    echo "unknown FLAVOR '$FLAVOR': use xfce4, gnome or labwc" >&2
    exit 1
    ;;
esac
fi

# Install packages that exist in this release and skip the rest; theme
# package names differ between releases.
install_available() {
  avail=""
  for p in "$@"; do
    if apt-cache show "$p" >/dev/null 2>&1; then
      avail="$avail $p"
    else
      echo "note: package $p is not available on $DISTRO $VERSION_ID, skipping"
    fi
  done
  # shellcheck disable=SC2086
  [ -z "$avail" ] || $APT_INSTALL $avail
}

apt-get update

# shellcheck disable=SC2086
$APT_INSTALL \
  ca-certificates curl gnupg sudo procps net-tools xz-utils less \
  x11-utils mesa-utils libgl1-mesa-dri \
  zenity vim-tiny sensible-utils librsvg2-common \
  fonts-wqy-zenhei fonts-dejavu-core \
  $DESKTOP_PKGS

install_available gtk2-engines-murrine gtk2-engines-pixbuf arc-theme gnome-themes-extra \
  dmz-cursor-theme
if [ "$DISTRO" = ubuntu ]; then
  install_available fonts-ubuntu
fi
# Debian 13 moved the GNOME X11 session into its own package.
if [ "$FLAVOR" = gnome ] && [ "$GNOME_WAYLAND" = false ]; then
  install_available gnome-session-xsession
fi

# Browser: Chromium on every image. Ubuntu's chromium package only installs
# a snap, which does not run in a container, so on Ubuntu the deb build comes
# from the xtradeb PPA; the pin lets only chromium* come from that PPA.
if [ "$DISTRO" = ubuntu ]; then
  XTRADEB_FPR=5301FA4FD93244FBC6F6149982BB6851C64F6880
  install -d -m 0755 /etc/apt/keyrings
  curl -fsSL "https://keyserver.ubuntu.com/pks/lookup?op=get&search=0x$XTRADEB_FPR" \
    | gpg --dearmor -o /etc/apt/keyrings/xtradeb.gpg
  fpr="$(gpg --show-keys --with-colons /etc/apt/keyrings/xtradeb.gpg | awk -F: '/^fpr/ {print $10; exit}')"
  if [ "$fpr" != "$XTRADEB_FPR" ]; then
    echo "xtradeb key fingerprint mismatch: $fpr" >&2
    exit 1
  fi
  echo "deb [signed-by=/etc/apt/keyrings/xtradeb.gpg] https://ppa.launchpadcontent.net/xtradeb/apps/ubuntu $VERSION_CODENAME main" \
    > /etc/apt/sources.list.d/xtradeb.list
  printf 'Package: *\nPin: origin ppa.launchpadcontent.net\nPin-Priority: 100\n\nPackage: chromium*\nPin: origin ppa.launchpadcontent.net\nPin-Priority: 700\n' \
    > /etc/apt/preferences.d/xtradeb
  apt-get update
fi
$APT_INSTALL chromium

# Xvnc names its only monitor "VNC-0". xfdesktop has no backdrop for that
# name and falls back to a plain colour, so give it the Xfce wallpaper. The
# migration version keeps xfdesktop 4.20 from rewriting these defaults.
XFDESKTOP_XML=/etc/xdg/xfce4/xfconf/xfce-perchannel-xml/xfce4-desktop.xml
if [ "$FLAVOR" = xfce4 ] && [ ! -e "$XFDESKTOP_XML" ]; then
  for img in xfce-shapes.svg xfce-verticals.svg xfce-blue.jpg; do
    [ -f "/usr/share/backgrounds/xfce/$img" ] || continue
    cat > "$XFDESKTOP_XML" <<XML
<?xml version="1.0" encoding="UTF-8"?>
<channel name="xfce4-desktop" version="1.0">
  <property name="backdrop" type="empty">
    <property name="screen0" type="empty">
      <property name="monitorVNC-0" type="empty">
        <property name="workspace0" type="empty">
          <property name="image-style" type="int" value="5"/>
          <property name="last-image" type="string" value="/usr/share/backgrounds/xfce/$img"/>
        </property>
      </property>
    </property>
  </property>
  <property name="last-settings-migration-version" type="uint" value="1"/>
</channel>
XML
    break
  done
fi

# One workspace by default (#283): an accidental touchpad swipe or wheel
# scroll on the desktop otherwise lands on another workspace. These are
# system defaults, so every user, including USER=, gets them and can still
# add workspaces in the desktop's settings.
if [ "$FLAVOR" = xfce4 ]; then
  XFWM4_XML=/etc/xdg/xfce4/xfconf/xfce-perchannel-xml/xfwm4.xml
  [ -e "$XFWM4_XML" ] || cat > "$XFWM4_XML" <<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<channel name="xfwm4" version="1.0">
  <property name="general" type="empty">
    <property name="workspace_count" type="int" value="1"/>
  </property>
</channel>
XML
  # The workspace switcher (pager) has nothing to show with one workspace;
  # drop it from the default panel. It can be added back in the panel.
  # Only a pager entry without settings (a one-line element) is removed.
  PANEL_XML=/etc/xdg/xfce4/panel/default.xml
  pager_id="$(sed -n 's/.*name="plugin-\([0-9]*\)" type="string" value="pager"\/>.*/\1/p' "$PANEL_XML")"
  if [ -n "$pager_id" ]; then
    sed -i -e "/name=\"plugin-$pager_id\" type=\"string\" value=\"pager\"\/>/d" \
      -e "/<value type=\"int\" value=\"$pager_id\"\/>/d" "$PANEL_XML"
  fi
fi

if [ "$GNOME_WAYLAND" = true ]; then
  # Dock favorites that exist in this image, one static workspace, no lock
  # screen and no blanking, and the vncd shell extension. ubuntu-settings
  # sets some keys in [<schema>:ubuntu] sections, which win in the Ubuntu
  # session mode, so set both.
  favs="favorite-apps = ['chromium.desktop', 'org.gnome.Nautilus.desktop', 'org.gnome.Terminal.desktop']"
  ext="enabled-extensions = ['vncd@fcwu.github.io']"
  mutter="dynamic-workspaces = false"
  {
    printf '[org.gnome.shell]\n%s\n%s\n\n[org.gnome.shell:ubuntu]\n%s\n%s\n\n' "$favs" "$ext" "$favs" "$ext"
    printf '[org.gnome.mutter]\n%s\n\n[org.gnome.mutter:GNOME]\n%s\n\n[org.gnome.mutter:ubuntu]\n%s\n\n' \
      "$mutter" "$mutter" "$mutter"
    printf '[org.gnome.desktop.wm.preferences]\nnum-workspaces = 1\n\n'
    printf '[org.gnome.desktop.screensaver]\nlock-enabled = false\n\n'
    printf '[org.gnome.desktop.lockdown]\ndisable-lock-screen = true\n\n'
    printf '[org.gnome.desktop.session]\nidle-delay = uint32 0\n'
  } > /usr/share/glib-2.0/schemas/90_vncd.gschema.override
  glib-compile-schemas /usr/share/glib-2.0/schemas
  # The desktop icons extension shows ~/Desktop; new users get it from /root.
  mkdir -p /root/Desktop
  # dpkg leaves the directories of the excluded snap extensions behind.
  rm -rf /usr/share/gnome-shell/extensions/snapd-*@canonical.com
elif [ "$FLAVOR" = gnome ]; then
  if ! ls /usr/share/xsessions/gnome-xorg.desktop /usr/share/xsessions/ubuntu-xorg.desktop >/dev/null 2>&1 \
     && ! ls /usr/share/xsessions/gnome.desktop >/dev/null 2>&1; then
    echo "FLAVOR=gnome: no GNOME X11 session on $DISTRO $VERSION_ID" >&2
    exit 1
  fi
  # gsd-power exits without logind; as a required session component it
  # would end the session in the "Oh no! Something has gone wrong" screen.
  sed -i 's/org\.gnome\.SettingsDaemon\.Power;//' /usr/share/gnome-session/sessions/*.session
  # Dock favorites that exist in this image; the Ubuntu defaults are snaps.
  # ubuntu-settings sets them in a [org.gnome.shell:ubuntu] section, which
  # wins over a plain section in the Ubuntu session, so set both.
  favs="favorite-apps = ['chromium.desktop', 'org.gnome.Nautilus.desktop', 'org.gnome.Terminal.desktop']"
  # One static workspace. GNOME Shell and ubuntu-settings turn dynamic
  # workspaces on in [org.gnome.mutter:GNOME] and [org.gnome.mutter:ubuntu],
  # so turn them off in those sections too.
  mutter="dynamic-workspaces = false"
  {
    printf '[org.gnome.shell]\n%s\n\n[org.gnome.shell:ubuntu]\n%s\n\n' "$favs" "$favs"
    printf '[org.gnome.mutter]\n%s\n\n[org.gnome.mutter:GNOME]\n%s\n\n[org.gnome.mutter:ubuntu]\n%s\n\n' \
      "$mutter" "$mutter" "$mutter"
    printf '[org.gnome.desktop.wm.preferences]\nnum-workspaces = 1\n'
  } > /usr/share/glib-2.0/schemas/90_vncd.gschema.override
  glib-compile-schemas /usr/share/glib-2.0/schemas
fi

if [ "$FLAVOR" = labwc ]; then
  # GTK reads these from GSettings on Wayland and from settings.ini under
  # Xwayland, where no XSETTINGS daemon runs.
  {
    printf "[org.gnome.desktop.interface]\ngtk-theme = 'Yaru'\nicon-theme = 'Yaru'\n"
    printf "cursor-theme = 'Yaru'\nfont-name = 'Ubuntu 11'\nmonospace-font-name = 'Ubuntu Mono 13'\n"
  } > /usr/share/glib-2.0/schemas/90_vncd.gschema.override
  glib-compile-schemas /usr/share/glib-2.0/schemas
  for v in 3.0 4.0; do
    install -d "/etc/gtk-$v"
    printf '[Settings]\ngtk-theme-name=Yaru\ngtk-icon-theme-name=Yaru\ngtk-cursor-theme-name=Yaru\ngtk-font-name=Ubuntu 11\n' \
      > "/etc/gtk-$v/settings.ini"
  done
fi

apt-get autoremove -y
apt-get clean
rm -rf /var/lib/apt/lists/* /var/cache/apt/*.bin /tmp/*
