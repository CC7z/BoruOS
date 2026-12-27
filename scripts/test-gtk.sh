#!/usr/bin/env bash
# Run the installed desktop entry points against a private X server and D-Bus.
set -euo pipefail
cd "$(dirname "$0")/.."
bin=$(realpath "${CARGO_TARGET_DIR:-apps/target}/${PROFILE:-debug}")
out=$(realpath -m "${1:-out/gtk}")
mkdir -p "$out"
for tool in Xvfb xvfb-run xdotool dbus-run-session import identify; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work"/{bin,run,home/.config/boru-os}
chmod 700 "$work/run"
for name in nabiz kur hosgeldin face serv case game kisa sounds sozluk qr golge yedek kalem; do
    ln -s "$bin/boru-desktop" "$work/bin/boru-$name"
done
for name in apps store; do
    ln -s "$bin/boru-store-suite" "$work/bin/boru-$name"
done
ln -s "$bin/boru-kopru-suite" "$work/bin/boru-kopru"
export HOME="$work/home" XDG_RUNTIME_DIR="$work/run" PATH="$work/bin:$bin:$PATH"
export XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share" XDG_CACHE_HOME="$HOME/.cache"
export LC_NUMERIC=C GDK_BACKEND=x11 GTK_A11Y=none GSK_RENDERER=cairo
unset WAYLAND_DISPLAY
xvfb-run -a -s "-screen 0 1440x1000x24 -nolisten tcp -noreset" dbus-run-session -- bash -s -- "$out" <<'RUN'
set -euo pipefail
out=$1
fail=0
for theme in light dark; do
    echo "$theme" > "$XDG_CONFIG_HOME/boru-os/theme"
    for name in files ayar archive hesap kesit kurtgozu pad terminal nabiz kur hosgeldin face serv case game kisa sounds sozluk qr golge yedek kalem apps store kopru; do
        base="$out/$name-$theme"
        passed=0
        "boru-$name" >"$base.log" 2>&1 &
        pid=$!
        window=
        for ((n=0; n<80; n++)); do
            kill -0 "$pid" 2>/dev/null || break
            window=$(xdotool search --onlyvisible --pid "$pid" 2>/dev/null | head -1 || true)
            [[ -z "$window" ]] || break
            sleep 0.1
        done
        sleep 0.5
        if [[ -n "$window" ]] && kill -0 "$pid" 2>/dev/null &&
           import -silent -window "$window" "$base.png" &&
           [[ $(identify -format '%k' "$base.png") -gt 8 ]] &&
           ! grep -Eq 'CRITICAL|panicked at|reported min width -' "$base.log"; then
            passed=1
            if [[ $theme == dark ]]; then
                # Compare the two rendered windows, allowing e.g. a white drawing canvas.
                if ! light=$(identify -colorspace Gray -format '%[fx:mean]' "$out/$name-light.png") ||
                   ! dark=$(identify -colorspace Gray -format '%[fx:mean]' "$base.png") ||
                   ! LC_ALL=C awk -v l="$light" -v d="$dark" 'BEGIN {exit !(l > d)}'; then
                    passed=0
                fi
            fi
        fi
        if ((passed)); then
            echo "PASS $name $theme"
        else
            echo "FAIL $name $theme ($base.log)" >&2
            fail=1
        fi
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
done
exit "$fail"
RUN
