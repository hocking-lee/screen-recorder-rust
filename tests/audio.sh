#!/usr/bin/env bash
# Use a private policy-only PipeWire graph, with no hardware monitors.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1:-} != --inside ]]; then
    cargo build --locked
    export BIN="$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/debug/deepin-screen-recorder"
    WORK="$(mktemp -d)"
    export WORK
    trap 'rm -rf "$WORK"' EXIT
    export HOME="$WORK" XDG_RUNTIME_DIR="$WORK/run" XDG_CONFIG_HOME="$WORK/config" XDG_CACHE_HOME="$WORK/cache"
    mkdir -m 700 "$XDG_RUNTIME_DIR"
    unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS PIPEWIRE_REMOTE
    export PULSE_SERVER="unix:$XDG_RUNTIME_DIR/pulse/native" GTK_A11Y=none GDK_BACKEND=x11 GDK_DISABLE=gl
    timeout 80s xvfb-run -a dbus-run-session -- bash "$0" --inside
    exit
fi
cd "$WORK"
pipewire >pw.log 2>&1 & pw=$!
pipewire-pulse >pulse.log 2>&1 & pp=$!
wireplumber -p policy >wp.log 2>&1 & wp=$!
trap 'kill "$pw" "$pp" "$wp" ${tone:-} 2>/dev/null || true' EXIT
sleep 1
pactl load-module module-null-sink sink_name=dsrtest
sleep .3
pactl load-module module-remap-source master=dsrtest.monitor source_name=dsrmic
sleep .5
[[ "$(pactl get-default-source)" == dsrmic && "$(pactl get-default-sink)" == dsrtest ]]
ffmpeg -loglevel quiet -f lavfi -i 'sine=frequency=600:duration=60' -f pulse -device dsrtest tone & tone=$!
for mode in mic system both gst; do
    flags=(--audio "$mode")
    if [[ "$mode" == gst ]]; then flags=(-g --audio both); fi
    "$BIN" --record --area 0,0,320,240 -n --duration 2 --fps 10 "${flags[@]}" -s "$mode.mp4"
    ffprobe -v error -show_entries stream=codec_name,duration -of csv=p=0 "$mode.mp4"
    ffprobe -v error -show_entries stream=duration -of csv=p=0 "$mode.mp4" | \
        awk '$1 < 1.85 || $1 > 2.25 {exit 1} END{if(NR!=2) exit 1}'
    ffmpeg -i "$mode.mp4" -map 0:a -af volumedetect -f null - 2>"$mode.log"
    awk '/mean_volume:/{print; if ($(NF-1)>-60) ok=1} END{exit !ok}' "$mode.log"
done
echo 'Virtual audio integration checks passed'
