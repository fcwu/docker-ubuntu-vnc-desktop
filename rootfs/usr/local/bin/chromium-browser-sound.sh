#!/bin/sh
# Start Chromium with ALSA output to $ALSADEV (see README, Sound).

if [ -z "$ALSADEV" ]; then
    zenity --error --text "To support audio, please read README.md and run container with --device /dev/snd -e ALSADEV=..."
    exit 1
fi

exec /usr/bin/chromium --no-sandbox --alsa-output-device="$ALSADEV" "$@"
