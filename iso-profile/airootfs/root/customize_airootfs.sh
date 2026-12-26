#!/usr/bin/env bash
# Boru OS - airootfs customization script executed during ISO creation

set -euo pipefail

# 1. Disable & mask conflicting releng network & tty1 autologin services, clean /etc/issue, and enable core Boru OS services
systemctl disable systemd-networkd.service iwd.service 2>/dev/null || true
rm -rf \
  /etc/systemd/system/getty@tty1.service.d \
  /etc/systemd/system/getty@tty1.service.d/autologin.conf \
  /etc/systemd/system/getty.target.wants/getty@tty1.service \
  /etc/systemd/system/multi-user.target.wants/getty@tty1.service \
  /etc/systemd/system/autovt@tty1.service
systemctl disable getty@tty1.service 2>/dev/null || true
systemctl mask getty@tty1.service

printf 'Börü OS (\\l)\n\n' > /etc/issue

systemctl enable NetworkManager.service
systemctl enable bluetooth.service 2>/dev/null || true
systemctl enable avahi-daemon.service 2>/dev/null || true
systemctl enable boru-battery-limit.service
systemctl enable boru-powerd.service
systemctl enable seatd.service
systemctl enable greetd.service
systemctl set-default graphical.target

if systemctl list-unit-files waydroid-container.service >/dev/null 2>&1; then
  systemctl enable waydroid-container.service || true
fi

# 2. Ensure system groups, greeter user, and live session user 'boru' exist
systemd-sysusers 2>/dev/null || true
for grp_name in wheel seat video audio input render; do
  getent group "${grp_name}" >/dev/null 2>&1 || groupadd -r "${grp_name}"
done

if ! id -u greeter >/dev/null 2>&1; then
  useradd -M -G video,seat -s /usr/bin/nologin greeter
else
  usermod -aG video,seat greeter 2>/dev/null || true
fi

if ! id -u boru >/dev/null 2>&1; then
  useradd -m -G wheel,seat,video,audio,input,render -s /bin/bash boru
else
  usermod -aG wheel,seat,video,audio,input,render boru 2>/dev/null || true
fi
printf 'boru:boru\n' | chpasswd

if [[ -f /etc/sudoers.d/10-boru-wheel ]]; then
  chmod 0440 /etc/sudoers.d/10-boru-wheel
fi

# Seed user defaults (Kum Beji light theme, GTK 20px lock, Foot, BoruDrop, Screenshots, MangoHud, Pad, Sounds)
mkdir -p \
  /home/boru/.config/boru-os \
  /home/boru/.config/gtk-3.0 \
  /home/boru/.config/gtk-4.0 \
  /home/boru/.config/foot \
  /home/boru/.config/MangoHud \
  /home/boru/.local/share/boru-pad \
  /home/boru/.local/share/boru-sounds/lofi \
  /home/boru/.local/share/boru-kopru \
  /home/boru/.local/share/boru-kisa \
  /home/boru/.local/share/Steam/compatibilitytools.d \
  /home/boru/.cache/boru-store \
  /home/boru/BoruDrop \
  /home/boru/BoruDrop/BoruKopru \
  /home/boru/Videos/BoruGolge \
  /home/boru/Pictures/Screenshots \
  /home/boru/Pictures/BoruKalem
cp /etc/boru-os/theme/default-theme /home/boru/.config/boru-os/theme
cp /etc/boru-os/wayfire/wayfire.ini /home/boru/.config/wayfire.ini
cp /etc/gtk-3.0/settings.ini /home/boru/.config/gtk-3.0/settings.ini
cp /etc/boru-os/theme/boru-gtk3.css /home/boru/.config/gtk-3.0/gtk.css
cp /etc/gtk-4.0/settings.ini /home/boru/.config/gtk-4.0/settings.ini
cp /etc/xdg/foot/foot.ini /home/boru/.config/foot/foot.ini
cp /etc/boru-os/mangohud/MangoHud.conf /home/boru/.config/MangoHud/MangoHud.conf
chown -R boru:boru /home/boru

# Global `börü win` / `boru win` wrapper symlink + interactive bash integration
if [[ -f /usr/local/bin/boru ]]; then
  chmod 755 /usr/local/bin/boru
  ln -sf /usr/local/bin/boru /usr/local/bin/börü
fi
if [[ -f /etc/bash.bashrc && -f /etc/profile.d/boru-win-shell.sh ]]; then
  if ! grep -q 'boru-win-shell.sh' /etc/bash.bashrc; then
    printf '\n[ -r /etc/profile.d/boru-win-shell.sh ] && . /etc/profile.d/boru-win-shell.sh\n' >> /etc/bash.bashrc
  fi
fi

# 3. Enable [multilib] and strip build-time [boru-artcraft] file:// repo from live /etc/pacman.conf
if [[ -f /etc/pacman.conf ]]; then
  if grep -Eq '^#\[multilib\]' /etc/pacman.conf; then
    sed -i -E '/^#\[multilib\]/,/^#Include = \/etc\/pacman\.d\/mirrorlist/ s/^#//' /etc/pacman.conf
  elif ! grep -Eq '^\[multilib\]' /etc/pacman.conf; then
    cat >> /etc/pacman.conf <<'EOF'

[multilib]
Include = /etc/pacman.d/mirrorlist
EOF
  fi

  if grep -Eq '^\[boru-artcraft\]' /etc/pacman.conf; then
    sed -i '/^\[boru-artcraft\]/,+2d' /etc/pacman.conf
  fi
fi

# 4. Prepare shared directories, vaults, nodes, BörüWin prefixes, and native ArtCraft bin directory
mkdir -p \
  /run/boru-power \
  /var/lib/boru-power \
  /var/lib/boru-vaults \
  /var/lib/boru-nodes \
  /var/lib/boru-win/prefixes \
  /var/lib/boru-face \
  /opt/artcraft/bin \
  /var/cache/boru-artcraft \
  /srv/boru-shared/SteamLibrary
chmod 1777 \
  /var/lib/boru-vaults \
  /var/lib/boru-nodes \
  /var/lib/boru-win \
  /var/lib/boru-win/prefixes \
  /var/lib/boru-face \
  /var/cache/boru-artcraft \
  /srv/boru-shared/SteamLibrary

if [[ -f /opt/microsoft/powershell/7/pwsh ]]; then
  chmod 755 /opt/microsoft/powershell/7/pwsh
  ln -sf /opt/microsoft/powershell/7/pwsh /usr/local/bin/pwsh
fi

# 5. Verify & log embedded native ArtCraft packages, binaries, BörüWin tools, and Phase 3A Ecosystem
echo "[customize_airootfs] Installed native ArtCraft pacman packages:"
pacman -Q \
  photocraft vectorcraft filmcraft lightcraft pdfcraft \
  effectcraft anicraft designcraft figcraft texturecraft \
  materialcraft soundcraft wordcraft deckcraft cadcraft \
  gridcraft craft-anything 2>/dev/null || true

echo "[customize_airootfs] Installed ArtCraft native binaries:"
ls -lh /usr/bin/*craft* /opt/artcraft/bin/* 2>/dev/null || true

echo "[customize_airootfs] Installed ArtCraft desktop entries:"
ls -1 /usr/share/applications/*craft*.desktop 2>/dev/null || true

echo "[customize_airootfs] Installed BörüWin toolchain:"
for tool in umu-run wine msiinfo x86_64-w64-mingw32-gcc x86_64-w64-mingw32-g++ ntfs-3g pwsh boru-win boru-wincmd; do
  printf '  %-24s -> %s\n' "${tool}" "$(command -v "${tool}" 2>/dev/null || echo 'missing')"
done
if command -v pwsh >/dev/null 2>&1; then
  pwsh --version || true
fi

echo "[customize_airootfs] Verifying Phase 3A Ecosystem (Wayfire + Quickshell + Gecko + greetd):"
for pkg in wayfire xdg-desktop-portal-wlr wlopm wlr-randr qt6-wayland qt6-5compat qt6-svg firefox wl-clipboard cliphist playerctl brightnessctl pamixer polkit-gnome seatd greetd grim slurp foot; do
  pacman -Q "${pkg}"
done
if ! (pacman -Q quickshell >/dev/null 2>&1 || pacman -Q quickshell-git >/dev/null 2>&1); then
  echo "[customize_airootfs] ERROR: quickshell (or quickshell-git) is not installed!" >&2
  exit 1
fi
pacman -Q quickshell 2>/dev/null || pacman -Q quickshell-git

if pacman -Q chromium >/dev/null 2>&1; then
  echo "[customize_airootfs] ERROR: chromium must not be installed in Boru OS!" >&2
  exit 1
fi

for req_file in \
  /etc/boru-os/wayfire/wayfire.ini \
  /etc/boru-os/wayfire/idle.conf \
  /etc/boru-os/gecko-app/user.js \
  /etc/boru-os/gecko-app/chrome/userChrome.css \
  /etc/boru-os/quickshell/shell.qml \
  /etc/boru-os/quickshell/ShellControl.qml \
  /etc/boru-os/quickshell/WayfireBridge.qml \
  /etc/boru-os/quickshell/BoruLock.qml \
  /etc/boru-os/quickshell/TopBar.qml \
  /etc/boru-os/quickshell/LeftPanel.qml \
  /etc/boru-os/quickshell/FastTerminal.qml \
  /etc/boru-os/quickshell/BoruDrop.qml \
  /etc/bash_completion.d/boru \
  /etc/greetd/config.toml \
  /usr/lib/boru-os/boru_cli.py \
  /usr/share/wayland-sessions/boru-wayfire.desktop \
  /usr/local/bin/boru-session \
  /usr/local/bin/boru-wf-ipc \
  /usr/local/bin/boru-lock \
  /usr/local/bin/boru-idle \
  /usr/local/bin/boru-web \
  /usr/local/bin/boru-theme \
  /usr/local/bin/boru-shot \
  /usr/local/bin/boru-launcher-index \
  /usr/local/bin/boru-dropd; do
  if [[ ! -f "${req_file}" ]]; then
    echo "[customize_airootfs] ERROR: Missing Phase 3A/3B file: ${req_file}" >&2
    exit 1
  fi
done

echo "[customize_airootfs] Verifying Phase 3C-1 GTK4 UI Library & 12 Native Apps:"
for pkg in gtk4 python-cairo mpv 7zip unrar unzip zip tar mangohud iproute2 nftables nmap arp-scan bluez bluez-utils pipewire-alsa gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav libheif libavif libjxl libraw vte4 cryptsetup polkit python-gobject python-psutil wireplumber; do
  pacman -Q "${pkg}"
done

for req_3c1 in \
  /usr/lib/boru-os/boru_ui/__init__.py \
  /usr/lib/boru-os/boru_ui/tokens.py \
  /usr/lib/boru-os/boru_ui/css.py \
  /usr/lib/boru-os/boru_ui/helpers.py \
  /usr/lib/boru-os/boru_ui/theme.py \
  /usr/lib/boru-os/boru_ui/window.py \
  /usr/lib/boru-os/boru_ui/widgets.py \
  /etc/boru-os/mangohud/MangoHud.conf \
  /etc/profile.d/boru-win-shell.sh \
  /usr/share/polkit-1/actions/org.boruos.netctl.policy \
  /usr/local/bin/boru-files \
  /usr/local/bin/boru-kurtgozu \
  /usr/local/bin/boru-pad \
  /usr/local/bin/boru-hesap \
  /usr/local/bin/boru-nabiz \
  /usr/local/bin/boru-netctl \
  /usr/local/bin/boru-kesit \
  /usr/local/bin/boru-terminal \
  /usr/local/bin/boru \
  /usr/local/bin/boru-archive \
  /usr/local/bin/boru-ayar \
  /usr/local/bin/boru-case \
  /usr/local/bin/boru-game \
  /usr/local/bin/boru-sounds \
  /usr/local/bin/boru-lofi-daemon \
  /usr/local/bin/boru-lofi-gen \
  /usr/share/applications/boru-files.desktop \
  /usr/share/applications/boru-kurtgozu.desktop \
  /usr/share/applications/boru-pad.desktop \
  /usr/share/applications/boru-hesap.desktop \
  /usr/share/applications/boru-nabiz.desktop \
  /usr/share/applications/boru-kesit.desktop \
  /usr/share/applications/boru-terminal.desktop \
  /usr/share/applications/boru-archive.desktop \
  /usr/share/applications/boru-ayar.desktop \
  /usr/share/applications/boru-case.desktop \
  /usr/share/applications/boru-game.desktop \
  /usr/share/applications/boru-sounds.desktop; do
  if [[ ! -f "${req_3c1}" ]]; then
    echo "[customize_airootfs] ERROR: Missing Phase 3C-1 file: ${req_3c1}" >&2
    exit 1
  fi
done

# Compile-check boru_ui, boru_cli, boru-wf-ipc and all Phase 3C-1 Python tools inside target rootfs
python3 -m py_compile \
  /usr/lib/boru-os/boru_cli.py \
  /usr/lib/boru-os/boru_ui/*.py \
  /usr/local/bin/boru-wf-ipc \
  /usr/local/bin/boru-nabiz \
  /usr/local/bin/boru-netctl \
  /usr/local/bin/boru-case \
  /usr/local/bin/boru-game \
  /usr/local/bin/boru-sounds \
  /usr/local/bin/boru-lofi-daemon \
  /usr/local/bin/boru-lofi-gen

/usr/local/bin/boru-files --check
/usr/local/bin/boru-kurtgozu --check
/usr/local/bin/boru-pad --check
/usr/local/bin/boru-hesap --check
/usr/local/bin/boru-terminal --check
/usr/local/bin/boru-archive --check
/usr/local/bin/boru-kesit --check
/usr/local/bin/boru-ayar --check

# Generate 3 offline warm analog ambient/lofi .ogg tracks for BörüSounds
echo "[customize_airootfs] Generating 3 offline ambient/lofi .ogg tracks..."
mkdir -p /usr/share/boru-os/sounds/lofi
/usr/local/bin/boru-lofi-gen --output-dir /usr/share/boru-os/sounds/lofi
for ogg in 01-kum-beji-huzur.ogg 02-gece-yagmuru-doku.ogg 03-derin-odak-analog.ogg; do
  if [[ ! -s "/usr/share/boru-os/sounds/lofi/${ogg}" ]]; then
    echo "[customize_airootfs] ERROR: Missing lofi track ${ogg}" >&2
    exit 1
  fi
  sz=$(stat -c%s "/usr/share/boru-os/sounds/lofi/${ogg}")
  if (( sz < 10240 )); then
    echo "[customize_airootfs] ERROR: Lofi track ${ogg} unexpectedly small (${sz} B)" >&2
    exit 1
  fi
done
ls -lh /usr/share/boru-os/sounds/lofi/

echo "[customize_airootfs] Verifying Phase 3C-2 Advanced 7 Apps & BörüKöprü Ecosystem:"
for pkg in wf-recorder ffmpeg zbar gtk4-layer-shell python-websockets python-aiohttp python-qrcode python-pillow python-evdev avahi nss-mdns openssh; do
  pacman -Q "${pkg}"
done

for req_3c2 in \
  /etc/udev/rules.d/99-boru-uinput.rules \
  /etc/modules-load.d/boru-uinput.conf \
  /usr/share/boru-os/sozluk/core-dict.json \
  /usr/share/boru-os/android/boru-kopru.apk \
  /usr/local/bin/boru-kisa \
  /usr/local/bin/boru-kisad \
  /usr/local/bin/boru-golge \
  /usr/local/bin/boru-golged \
  /usr/local/bin/boru-yedek \
  /usr/local/bin/boru-serv \
  /usr/local/bin/boru-sozluk \
  /usr/local/bin/boru-qr \
  /usr/local/bin/boru-kalem \
  /usr/local/bin/boru-kopru \
  /usr/local/bin/boru-koprud \
  /usr/local/bin/boru-kopru-overlay \
  /usr/share/applications/boru-kisa.desktop \
  /usr/share/applications/boru-golge.desktop \
  /usr/share/applications/boru-yedek.desktop \
  /usr/share/applications/boru-serv.desktop \
  /usr/share/applications/boru-sozluk.desktop \
  /usr/share/applications/boru-qr.desktop \
  /usr/share/applications/boru-kalem.desktop \
  /usr/share/applications/boru-kopru.desktop; do
  if [[ ! -f "${req_3c2}" ]]; then
    echo "[customize_airootfs] ERROR: Missing Phase 3C-2 file: ${req_3c2}" >&2
    exit 1
  fi
done

apk_sz=$(stat -c%s /usr/share/boru-os/android/boru-kopru.apk)
if (( apk_sz < 500000 )); then
  echo "[customize_airootfs] ERROR: /usr/share/boru-os/android/boru-kopru.apk unexpectedly small (${apk_sz} B)" >&2
  exit 1
fi
echo "[customize_airootfs] Verified /usr/share/boru-os/android/boru-kopru.apk (${apk_sz} bytes)"

python3 -m py_compile \
  /usr/local/bin/boru-kisa \
  /usr/local/bin/boru-kisad \
  /usr/local/bin/boru-golge \
  /usr/local/bin/boru-golged \
  /usr/local/bin/boru-yedek \
  /usr/local/bin/boru-serv \
  /usr/local/bin/boru-sozluk \
  /usr/local/bin/boru-qr \
  /usr/local/bin/boru-kalem \
  /usr/local/bin/boru-kopru \
  /usr/local/bin/boru-koprud \
  /usr/local/bin/boru-kopru-overlay

echo "[customize_airootfs] Verifying Phase 3D BörüStore & BörüApps:"
pacman -Q python-requests

for req_3d in \
  /usr/lib/boru-os/boru_store/__init__.py \
  /usr/lib/boru-os/boru_store/http_cache.py \
  /usr/lib/boru-os/boru_store/games.py \
  /usr/lib/boru-os/boru_store/catalog.py \
  /usr/lib/boru-os/boru_store/maintainer.py \
  /usr/local/bin/boru-store \
  /usr/local/bin/boru-apps \
  /usr/share/applications/boru-store.desktop \
  /usr/share/applications/boru-apps.desktop; do
  if [[ ! -f "${req_3d}" ]]; then
    echo "[customize_airootfs] ERROR: Missing Phase 3D file: ${req_3d}" >&2
    exit 1
  fi
done

python3 -m py_compile \
  /usr/lib/boru-os/boru_store/*.py \
  /usr/local/bin/boru-store \
  /usr/local/bin/boru-apps

echo "[customize_airootfs] Verifying Phase 4 (BoruOS v2.0 — BörüYüz, BörüKur, BörüHoşgeldin, BörüKilit, 26 SVG Icons):"
for pkg in swayidle python-opencv v4l-utils parted dosfstools e2fsprogs arch-install-scripts; do
  pacman -Q "${pkg}"
done

for req_4 in \
  /etc/boru-os/release \
  /etc/boru-os/face.json \
  /etc/boru-os/wayfire/wayfire.ini \
  /etc/boru-os/wayfire/idle.conf \
  /etc/boru-os/quickshell/BoruLock.qml \
  /etc/boru-os/quickshell/WayfireBridge.qml \
  /etc/boru-os/quickshell/NotificationStore.qml \
  /etc/boru-os/quickshell/NotificationPopup.qml \
  /etc/boru-os/quickshell/components/NotificationDrawer.qml \
  /etc/pam.d/boru-lock \
  /etc/pam.d/greetd \
  /etc/pam.d/sudo \
  /etc/pam.d/polkit-1 \
  /usr/share/icons/BoruOS/index.theme \
  /usr/local/bin/boru-lock \
  /usr/local/bin/boru-idle \
  /usr/local/bin/boru-face \
  /usr/local/bin/boru-face-auth \
  /usr/local/bin/boru-kur \
  /usr/local/bin/boru-hosgeldin \
  /usr/share/applications/boru-kur.desktop \
  /usr/share/applications/boru-hosgeldin.desktop; do
  if [[ ! -f "${req_4}" ]]; then
    echo "[customize_airootfs] ERROR: Missing Phase 4 file: ${req_4}" >&2
    exit 1
  fi
done

svg_cnt=$(find /usr/share/icons/BoruOS/scalable/apps -maxdepth 1 -name '*.svg' | wc -l)
if (( svg_cnt < 26 )); then
  echo "[customize_airootfs] ERROR: Expected at least 26 BoruOS SVG icons, found ${svg_cnt}" >&2
  exit 1
fi

python3 -m py_compile \
  /usr/local/bin/boru-face \
  /usr/local/bin/boru-face-auth \
  /usr/local/bin/boru-kur \
  /usr/local/bin/boru-hosgeldin

echo "[customize_airootfs] Enabled system services:"
systemctl is-enabled greetd.service seatd.service NetworkManager.service avahi-daemon.service boru-powerd.service boru-battery-limit.service || true

# 6. Refresh dynamic linker, fontconfig, icon, and desktop entry caches
ldconfig 2>/dev/null || true
if command -v fc-cache >/dev/null 2>&1; then
  fc-cache -f || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  [[ -d /usr/share/icons/hicolor ]] && gtk-update-icon-cache -f -t /usr/share/icons/hicolor || true
  [[ -d /usr/share/icons/BoruOS ]] && gtk-update-icon-cache -f -t /usr/share/icons/BoruOS || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database /usr/share/applications || true
fi

# 7. Strip PXE hooks (requires nbd/nfs-utils omitted from minimal profile) and inject 'plymouth' hook idempotently
configure_mkinitcpio_hooks() {
  local conf="$1"
  if [[ -f "${conf}" ]] && grep -Eq '^HOOKS=' "${conf}"; then
    sed -i -E '/^HOOKS=/ s/\barchiso_pxe_(common|nbd|http|nfs)\b//g; /^HOOKS=/ s/  +/ /g; /^HOOKS=/ s/\( /(/g; /^HOOKS=/ s/ \)/)/g' "${conf}"

    if ! grep -Eq '^HOOKS=.*\bplymouth\b' "${conf}"; then
      if grep -Eq '^HOOKS=.*\budev\b' "${conf}"; then
        sed -i -E '/^HOOKS=/ s/\budev\b/udev plymouth/' "${conf}"
      elif grep -Eq '^HOOKS=.*\bsystemd\b' "${conf}"; then
        sed -i -E '/^HOOKS=/ s/\bsystemd\b/systemd plymouth/' "${conf}"
      else
        sed -i -E '/^HOOKS=/ s/\)/ plymouth)/' "${conf}"
      fi
    fi
  fi
}

configure_mkinitcpio_hooks "/etc/mkinitcpio.conf"
if [[ -d /etc/mkinitcpio.conf.d ]]; then
  for dropin in /etc/mkinitcpio.conf.d/*.conf; do
    configure_mkinitcpio_hooks "${dropin}"
  done
fi

# 8. Render lossless 1920x1080 PNG from vector SVG for Plymouth before building initramfs
PLYMOUTH_THEME_DIR="/usr/share/plymouth/themes/boru-splash"
if command -v rsvg-convert >/dev/null 2>&1 && [[ -f "${PLYMOUTH_THEME_DIR}/logo.svg" ]]; then
  rsvg-convert -w 1920 -h 1080 \
    "${PLYMOUTH_THEME_DIR}/logo.svg" \
    -o "${PLYMOUTH_THEME_DIR}/logo.png"
fi

# 9. Rebuild initramfs so the plymouth hook and boru-splash theme (with logo.png) are embedded
if command -v mkinitcpio >/dev/null 2>&1; then
  mkinitcpio -P
fi

# 10. Record Boru OS release identifier
printf 'BoruOS v2.0 (%s)\n' "$(date +%Y.%m.%d)" > /etc/boru-release

