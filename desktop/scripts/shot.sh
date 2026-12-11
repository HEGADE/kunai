#!/bin/bash
# Screenshot the desktop app on a headless Linux box.
#
#   scripts/shot.sh out.png [seconds-to-wait] [extra app args...]
#
# Runs the debug build on a virtual display the same size as the window (so the
# window, which GPUI centres, fills it exactly), with Vulkan on the NVIDIA GPU,
# waits, grabs the screen, and stops the app. KUNAI_DESKTOP_DISPLAY overrides
# the display number when two runs must not collide.
#
# KUNAI_SHOT_SCREEN=WxH sizes the virtual display (default 1280x820; a display
# already running keeps the size it was started with). The window is made the
# display's size through KUNAI_DESKTOP_WINDOW; set KUNAI_SHOT_NATURAL=1 to let
# the app choose its own first size instead, as it does on a real screen.
set -eu
out=${1:?usage: shot.sh out.png [wait] [app args...]}
wait_s=${2:-4}
shift $(( $# >= 2 ? 2 : 1 ))
here="$(cd "$(dirname "$0")/.." && pwd)"
disp=":${KUNAI_DESKTOP_DISPLAY:-97}"
bin="${KUNAI_DESKTOP_BIN:-$here/target/debug/kunai-desktop}"
screen="${KUNAI_SHOT_SCREEN:-1280x820}"
export KUNAI_SHOT_SCREEN="$screen"
if [ "${KUNAI_SHOT_NATURAL:-0}" != 1 ]; then
  export KUNAI_DESKTOP_WINDOW="${KUNAI_DESKTOP_WINDOW:-$screen}"
fi

if [ ! -S "/tmp/.X11-unix/X${disp#:}" ]; then
  setsid Xvfb "$disp" -screen 0 "${screen}x24" >/dev/null 2>&1 &
  for _ in $(seq 1 20); do [ -S "/tmp/.X11-unix/X${disp#:}" ] && break; sleep 0.2; done
fi

DISPLAY="$disp" VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/nvidia_icd.json \
  "$bin" "$@" > "${out%.png}.log" 2>&1 &
app=$!
sleep "$wait_s"
ffmpeg -loglevel error -y -f x11grab -draw_mouse 0 -video_size "$screen" -i "$disp" -frames:v 1 "$out"
kill "$app" 2>/dev/null || true
wait "$app" 2>/dev/null || true
echo "$out"
