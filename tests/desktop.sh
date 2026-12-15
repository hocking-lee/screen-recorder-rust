#!/usr/bin/env bash
# Exercise only a private X server and session bus. No physical audio devices.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1:-} != --inside ]]; then
    cargo build --locked
    export BIN="$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/debug/deepin-screen-recorder"
    WORK="$(mktemp -d)"
    export WORK
    trap 'rm -rf "$WORK"' EXIT
    export HOME="$WORK" XDG_CONFIG_HOME="$WORK/config" XDG_CACHE_HOME="$WORK/cache" XDG_RUNTIME_DIR="$WORK/run"
    mkdir -m 700 "$XDG_RUNTIME_DIR"
    unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
    export GTK_A11Y=none GSK_RENDERER=cairo GDK_BACKEND=x11 GDK_DISABLE=gl GTK_IM_MODULE=gtk-im-context-simple
    export PULSE_SERVER="unix:$WORK/run/pulse/native"
    timeout 160s xvfb-run -a -s "-screen 0 1024x700x24" dbus-run-session -- bash "$0" --inside
    exit
fi
cd "$WORK"
size() {
    [[ "$(identify -format '%wx%h' "$1")" == "$2" ]] || { identify "$1"; exit 1; }
}
probe() {
    local actual
    actual=$(ffprobe -v error -select_streams v:0 -show_entries stream=width,height -of csv=p=0 "$1")
    [[ "$actual" == "$2" ]] || { echo "$1: $actual != $2"; exit 1; }
    ffprobe -v error -show_entries stream=codec_name,width,height,avg_frame_rate -of csv=p=0 "$1"
    ffmpeg -v error -xerror -i "$1" -f null -
}
window() {
    timeout 12s xdotool search --onlyvisible --sync --name "$1" >/dev/null
    sleep .4
}
for fmt in png jpg bmp; do
    "$BIN" -fn -s "full.$fmt"
    size "full.$fmt" 1024x700
done
"$BIN" --area 13,7,199,143 -n -s small.png
size small.png 199x143
if "$BIN" --area 1020,50,50,50 -n -s invalid.png; then exit 1; fi
[[ ! -f invalid.png ]]
"$BIN" -n -s edit.png & job=$!
window 截图录屏
xdotool mousemove 100 100 mousedown 1 mousemove 650 430 sleep .2 mouseup 1 sleep .2 \
    key r mousemove 130 150 mousedown 1 mousemove 350 350 sleep .2 mouseup 1 sleep .2 key Return
wait "$job"
size edit.png 550x330
[[ "$(magick edit.png -format '%[pixel:p{30,60}]' info:)" == *"255,64,79"* ]]
"$BIN" -u > custom-path & job=$!
gdbus wait --session --timeout 8 com.deepin.Screenshot
gdbus monitor --session --dest com.deepin.Screenshot > signals & mon=$!
sleep .2
gdbus call --session --dest com.deepin.Screenshot --object-path /com/deepin/Screenshot \
    --method com.deepin.Screenshot.CustomScreenshot "{'showToolBar': <false>, 'showNotification': <false>}"
window 截图录屏
xdotool mousemove 75 72 mousedown 1 mousemove 375 272 sleep .2 mouseup 1
wait "$job"
sleep .1
kill "$mon" 2>/dev/null || true
grep -F 'com.deepin.Screenshot.CustomDone' signals
size "$(cat custom-path)" 300x200

"$BIN" -n & pin=$!
window 截图录屏
xdotool mousemove 100 100 mousedown 1 mousemove 420 340 sleep .2 mouseup 1 sleep .2 key alt+p
window 贴图
"$BIN" -wn -s pinned.png
size pinned.png 320x240
xdotool key Escape
wait "$pin"

for fmt in mp4 mkv gif webm; do
    "$BIN" --screenRecord --area 10,20,320,240 --audio none --fps 10 --duration 1 -n -s "x.$fmt"
    probe "x.$fmt" 320,240
done
"$BIN" --record --area 10,20,320,240 --audio none --fps 10 --duration 2 -ng -s gst.mp4
probe gst.mp4 320,240
"$BIN" -n --rf stop.mkv --keys --clicks --audio none & job=$!
recorder() {
    gdbus call --session --dest com.deepin.ScreenRecorder --object-path /com/deepin/ScreenRecorder --method "$@"
}
for _ in {1..80}; do
    if recorder org.freedesktop.DBus.Properties.Get com.deepin.ScreenRecorder IsRecording 2>/dev/null | grep -q true; then break; fi
    sleep .1
done
recorder org.freedesktop.DBus.Properties.Get com.deepin.ScreenRecorder IsRecording | grep -q true
sleep 1
xdotool mousemove 50 50 mousedown 1 sleep .1 mouseup 1 keydown ctrl keydown a sleep .2 keyup a keyup ctrl
sleep .5
recorder com.deepin.ScreenRecorder.stopRecord
wait "$job"
probe stop.mkv 1024,700
"$BIN" --record --area 50,50,320,240 --audio none -n -s hotkey.mkv & job=$!
sleep 2
magick import -window root outline.png
[[ "$(magick outline.png -format '%[pixel:p{49,100}]' info:)" == *"0,140,255"* ]]
xdotool key ctrl+alt+r
wait "$job"
probe hotkey.mkv 320,240
ffmpeg -v error -i hotkey.mkv -frames:v 1 decoded.png
[[ "$(magick decoded.png -format '%[fx:maxima]' info:)" == 0 ]]
echo "X11 integration checks passed"
