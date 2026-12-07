#!/bin/sh
# Install the desktop, VNC stack and browser for one flavor on Ubuntu or
# Debian. Usage: install-packages.sh <lxde|lxqt|xfce4>
# ffmpeg for video mode is installed by the Dockerfile (build arg VIDEO).
set -eu

FLAVOR="${1:-lxde}"
ARCH="$(dpkg --print-architecture)"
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

case "$FLAVOR" in
  lxde)  DESKTOP_PKGS="lxde openbox lxterminal" ;;
  lxqt)  DESKTOP_PKGS="lxqt-core openbox qterminal pcmanfm-qt lxqt-panel lxqt-session" ;;
  xfce4) DESKTOP_PKGS="xfce4 xfce4-terminal" ;;
  *)
    echo "unknown FLAVOR '$FLAVOR': use lxde, lxqt or xfce4" >&2
    exit 1
    ;;
esac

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
  dbus-x11 x11-utils x11-xserver-utils xauth \
  xvfb x11vnc \
  alsa-utils mesa-utils libgl1-mesa-dri \
  zenity vim-tiny \
  fonts-wqy-zenhei fonts-dejavu-core \
  $DESKTOP_PKGS

install_available gtk2-engines-murrine gtk2-engines-pixbuf arc-theme gnome-themes-extra \
  lxde-icon-theme dmz-cursor-theme
if [ "$DISTRO" = ubuntu ]; then
  install_available fonts-ubuntu
fi

# lxpanel 0.10.1 on Ubuntu shrinks the whole panel to a few hundred pixels
# when the pager plugin is loaded (newer GLib); Debian ships 0.11 or an
# older GLib and is not affected. Drop the pager from the default panel.
PANEL=/etc/xdg/lxpanel/LXDE/panels/panel
if [ "$FLAVOR" = lxde ] && [ "$DISTRO" = ubuntu ] && [ -f "$PANEL" ]; then
  awk '
    /^Plugin[ \t]*\{/ { inblock = 1; buf = $0 "\n"; next }
    inblock { buf = buf $0 "\n"; if ($0 ~ /^\}/) { inblock = 0; if (buf !~ /type = pager/) printf "%s", buf } ; next }
    { print }
  ' "$PANEL" > "$PANEL.new" && mv "$PANEL.new" "$PANEL"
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

apt-get autoremove -y
apt-get clean
rm -rf /var/lib/apt/lists/* /var/cache/apt/*.bin /tmp/*
