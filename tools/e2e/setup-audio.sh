#!/bin/sh
# Virtual sound cards for the end-to-end test, on Linux with PulseAudio: one
# per browser, each with a "microphone" that hears what the browser plays.
# A browser recording through one hears the clip exactly as played, which is
# how the test checks that takes line up.
set -e
pulseaudio --check 2>/dev/null || pulseaudio --daemonize=yes --exit-idle-time=-1
for name in A B; do
  if ! pactl list short sinks | grep -q "loop$name"; then
    pactl load-module module-null-sink "sink_name=loop$name" "sink_properties=device.description=loop$name" >/dev/null
    # Browsers hide monitor sources, so offer each as an ordinary microphone.
    pactl load-module module-remap-source "master=loop$name.monitor" "source_name=mic$name" "source_properties=device.description=mic$name" >/dev/null
  fi
done
echo "PULSE_SERVER=unix:$(pactl info | sed -n 's/Server String: //p')"
