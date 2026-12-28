#!/usr/bin/env bash
# Exercise real Firefox remote forwarding using only disposable local pages.
set -euo pipefail
cd "$(dirname "$0")/.."
bin=$(realpath "${CARGO_TARGET_DIR:-apps/target}/${PROFILE:-debug}")
out=$(realpath -m "${1:-out/firefox}")
mkdir -p "$out"
for tool in firefox Xvfb xvfb-run xdotool dbus-run-session import; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
ln -s "$bin/boru-core" "$work/boru-web"
export HOME="$work" XDG_RUNTIME_DIR="$work/run" PATH="$work:$PATH"
export XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share" XDG_CACHE_HOME="$HOME/.cache"
export BORU_GECKO_TEMPLATE="$PWD/iso-profile/airootfs/etc/boru-os/gecko-app"
export MOZ_ENABLE_WAYLAND=0 GDK_BACKEND=x11
unset WAYLAND_DISPLAY
mkdir -p "$work/run" "$XDG_CONFIG_HOME/boru-os"
chmod 700 "$work/run"
for id in 1 2 3; do
    printf '<!doctype html><meta charset="utf-8"><title>BoruOS Test %s</title><h1>BörüOS Test %s</h1>\n' "$id" "$id" >"$work/$id.html"
done
for theme in light dark; do
    echo "$theme" >"$XDG_CONFIG_HOME/boru-os/theme"
    xvfb-run -a -s "-screen 0 1440x1000x24 -nolisten tcp -noreset" dbus-run-session -- bash -s -- "$out" "$theme" <<'RUN'
set -euo pipefail
out=$1
theme=$2
boru-web --profile "$theme" --new-window "file://$HOME/1.html" >"$out/$theme.log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" || true' EXIT
page() {
    timeout 20 xdotool search --sync --onlyvisible --name "^BoruOS Test $1" | head -1
}
first=$(page 1)
# Follow the default link handler, then prove both tabs are still reachable.
timeout 12 boru-web --profile "$theme" "file://$HOME/2.html"
second=$(page 2)
[[ "$first" == "$second" ]]
xdotool windowfocus --sync "$first" key --clearmodifiers --delay 60 ctrl+Page_Up
[[ $(page 1) == "$first" ]]
xdotool key --clearmodifiers --delay 60 ctrl+Page_Down
[[ $(page 2) == "$second" ]]
sleep 0.5
import -silent -window "$second" "$out/tabs-$theme.png"
timeout 12 boru-web --profile "$theme" --new-window "file://$HOME/3.html"
third=$(page 3)
[[ "$second" != "$third" ]]
[[ $(xdotool search --onlyvisible --name '^BoruOS Test' | wc -l) -eq 2 ]]
sleep 0.5
import -silent -window "$third" "$out/window-$theme.png"
xdotool windowfocus --sync "$third" key --clearmodifiers --delay 60 ctrl+w
for ((n=0; n<50; n++)); do
    # The closing window can disappear while xdotool enumerates X11 clients.
    remaining=$(xdotool search --onlyvisible --name '^BoruOS Test' 2>/dev/null || true)
    [[ "$remaining" != "$second" ]] || break
    sleep 0.1
done
[[ "$remaining" == "$second" ]]
xdotool windowfocus --sync "$second" key --clearmodifiers --delay 60 ctrl+w
[[ $(page 1) == "$first" ]]
echo "PASS Firefox $theme (tabs $first/$second, window $third)"
RUN
done
