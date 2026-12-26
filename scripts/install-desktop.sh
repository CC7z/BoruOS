#!/usr/bin/env bash
# Install into an archiso staging tree, never onto the build host.
set -euo pipefail
root=${1:?airootfs path required}
target=${2:?Cargo output path required}
[[ "$root" = /* && "$root" != / && -f "$root/usr/local/bin/boru-face-auth" ]] || exit 2
src=$(cd "$(dirname "$0")/../apps/boru-desktop/src/bin" && pwd)
bin="$root/usr/local/bin"
compat="$root/usr/local/lib/boru-v1"
install -d -m755 "$compat"
for file in "$src"/boru-*.rs; do
    app=$(basename "$file" .rs)
    test -x "$target/$app"
    case "$app" in
        boru-apps|boru-store|boru-kur|boru-face|boru-nabiz|boru-serv|boru-case)
            if head -c 32 "$bin/$app" | grep -aq '^#!.*python'; then
                install -m755 "$bin/$app" "$compat/$app"
            fi
            test -x "$compat/$app"
            ;;
    esac
    install -m755 "$target/$app" "$bin/$app"
    cmp "$bin/$app" "$target/$app"
done
