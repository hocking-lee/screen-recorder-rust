#!/usr/bin/env bash
# Run i3 on a private X server without touching the user's i3 socket.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1:-} != --inside ]]; then
    if [[ -z ${BIN:-} ]]; then
        cargo build --locked
        BIN="$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/debug/deepin-screen-recorder"
    fi
    base="$(mktemp -d)"
    export BIN WORK
    trap 'rm -rf "$base"' EXIT
    unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS I3SOCK SWAYSOCK SESSION_MANAGER
    export NO_AT_BRIDGE=1 GTK_A11Y=none GSK_RENDERER=cairo GDK_BACKEND=x11 GDK_DISABLE=gl GTK_IM_MODULE=gtk-im-context-simple
    for layout in single dual; do
        WORK="$base/$layout"
        export HOME="$WORK" XDG_CONFIG_HOME="$WORK/config" XDG_CACHE_HOME="$WORK/cache" XDG_RUNTIME_DIR="$WORK/run"
        mkdir -p -m 700 "$XDG_RUNTIME_DIR"
        export PULSE_SERVER="unix:$WORK/run/pulse/native"
        timeout 40s xvfb-run -a -s "-screen 0 1024x700x24" dbus-run-session -- bash "$0" --inside "$layout"
    done
    echo "i3 integration checks passed"
    exit
fi
cd "$WORK"
cat >i3.conf <<'I3'
# i3 config file (v4)
font pango:monospace 10
default_border pixel 0
bindsym Mod4+Return nop
I3
if [[ $2 == dual ]]; then
    echo "fake-outputs 512x700+0+0,512x700+512+0" >>i3.conf
fi
i3 -c "$WORK/i3.conf" >i3.log 2>&1 & wm=$!
trap 'kill "$wm" 2>/dev/null || true' EXIT
for _ in {1..50}; do
    if i3-msg -t get_version &>/dev/null; then break; fi
    sleep .1
done
i3-msg -t get_version | grep -F "$WORK/i3.conf" || { cat i3.log; exit 1; }
window() {
    timeout 6s xdotool search --onlyvisible --sync --name "^$1$" | head -1
}
geometry() {
    xdotool getwindowgeometry --shell "$1" | sed -n '2,5p' | paste -sd ' '
}
xfce4-terminal --disable-server --title=i3-reference -x sleep 50 >terminal.log 2>&1 &
ref=$(window i3-reference)
sleep .3
if [[ $2 == dual ]]; then
    [[ $(geometry "$ref") == *'WIDTH=512 HEIGHT=700' ]]
fi

before=$(geometry "$ref")
"$BIN" -n & job=$!
window 截图录屏 >/dev/null
sleep .3
xdotool mousemove 620 100 mousedown 1 mousemove 940 340 sleep .2 mouseup 1 sleep .2 key alt+p
pin=$(window 贴图)
sleep .3
[[ $(geometry "$ref") == "$before" ]]
xprop -id "$pin" _NET_WM_WINDOW_TYPE | grep -F _NET_WM_WINDOW_TYPE_DIALOG
xdotool key Escape
wait "$job"
sleep .2

for mode in tiled fullscreen; do
    if [[ $mode == fullscreen ]]; then i3-msg fullscreen enable; sleep .2; fi
    before=$(geometry "$ref")
    focus=$(xdotool getwindowfocus -f)
    "$BIN" -n -s "$mode.png" & job=$!
    capture=$(window 截图录屏)
    sleep .4
    echo "$2 $mode: before $before; during $(geometry "$ref"); capture $(geometry "$capture")"
    [[ $(geometry "$capture") == 'X=0 Y=0 WIDTH=1024 HEIGHT=700' ]]
    [[ $(xdotool getwindowfocus -f) == "$capture" ]]
    [[ $(geometry "$ref") == "$before" ]]
    if [[ $mode == tiled ]]; then
        xdotool mousemove 60 80 mousedown 1 mousemove 960 620 sleep .2 mouseup 1 sleep .2 key Return
    else
        xdotool key Escape
    fi
    wait "$job"
    [[ $(geometry "$ref") == "$before" ]]
    [[ $(xdotool getwindowfocus -f) == "$focus" ]]
done
xprop -id "$ref" _NET_WM_STATE | grep -F _NET_WM_STATE_FULLSCREEN
[[ $(magick identify -format '%wx%h' tiled.png) == 900x540 ]]
[[ ! -f fullscreen.png ]]

"$BIN" -n --record --audio none -s cancelled.mkv & job=$!
window 截图录屏 >/dev/null
sleep .3
xdotool mousemove 60 80 mousedown 1 mousemove 960 620 sleep .2 mouseup 1 sleep .2 key Return
countdown=$(window 录屏倒计时)
sleep .2
[[ $(geometry "$countdown") == 'X=452 Y=292 WIDTH=116 HEIGHT=116' ]]
[[ $(geometry "$ref") == "$before" ]]
xdotool key Escape
wait "$job"
[[ ! -f cancelled.mkv && $(xdotool getwindowfocus -f) == "$focus" ]]
xprop -id "$ref" _NET_WM_STATE | grep -F _NET_WM_STATE_FULLSCREEN
