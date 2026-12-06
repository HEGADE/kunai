#!/bin/bash
# One command from a change to a screenshot of it, on the headless Linux box.
#
#   scripts/preview.sh EXAMPLE out.png [seconds] [-- example flags...]
#
#   scripts/preview.sh conversation /tmp/a.png              the reference screen
#   scripts/preview.sh conversation /tmp/a.png 4 -- --idle --width 760
#   scripts/preview.sh settings /tmp/s.png 6 -- --server http://127.0.0.1:8896 --section app
#   scripts/preview.sh quick /tmp/q.png
#   scripts/preview.sh screens /tmp/u.png 4 -- --screen usage --fixture
#
# EXAMPLE is a file in examples/ (each one's header lists its flags; most
# screens need no server). It builds that example with the shared warm target
# dir, runs it on a virtual display of its own, waits, saves the screenshot
# and stops BOTH the app and the display, so nothing is left running. The
# display number is picked free, so parallel runs never collide.
#
# To click or hover before the shot, pass --drive "move:X,Y click:X,Y
# shot:/tmp/b.png ..." to the example (see src/drive.rs) and a wait long
# enough for it.
set -eu
example=${1:?usage: preview.sh EXAMPLE out.png [seconds] [-- flags]}
out=${2:?usage: preview.sh EXAMPLE out.png [seconds] [-- flags]}
shift 2
wait_s=4
if [ $# -gt 0 ] && [ "$1" != "--" ]; then wait_s=$1; shift; fi
[ "${1:-}" = "--" ] && shift

here="$(cd "$(dirname "$0")/.." && pwd)"
# The shared warm target dir: a fresh one rebuilds GPUI from scratch (an hour).
export PATH="$HOME/.cargo/bin:$PATH"
export LIBRARY_PATH="${LIBRARY_PATH:-$HOME/apps/gpui-libs}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/home/ninja/coding/kunai/desktop/target}"

(cd "$here" && cargo build -q --example "$example")
bin="$CARGO_TARGET_DIR/debug/examples/$example"

# A display nobody is using.
n=200
while [ -e "/tmp/.X11-unix/X$n" ] || [ -e "/tmp/.X$n-lock" ]; do n=$((n + 1)); done
disp=":$n"
Xvfb "$disp" -screen 0 1280x820x24 >/dev/null 2>&1 &
xvfb=$!
app=""
cleanup() {
  # Every step may fail (the app already gone); none may stop the next, or
  # the display is left running. A killed child's wait returns 143.
  set +e
  [ -n "$app" ] && kill "$app" 2>/dev/null; [ -n "$app" ] && wait "$app" 2>/dev/null
  kill "$xvfb" 2>/dev/null; wait "$xvfb" 2>/dev/null
  return 0
}
trap cleanup EXIT
for _ in $(seq 1 25); do [ -S "/tmp/.X11-unix/X$n" ] && break; sleep 0.2; done

DISPLAY="$disp" VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/nvidia_icd.json \
  "$bin" "$@" > "${out%.png}.log" 2>&1 &
app=$!
sleep "$wait_s"
if ! kill -0 "$app" 2>/dev/null; then
  echo "the app exited before the shot; see ${out%.png}.log" >&2
  exit 1
fi
ffmpeg -loglevel error -y -f x11grab -draw_mouse 0 -video_size 1280x820 -i "$disp" -frames:v 1 "$out"
echo "$out"
