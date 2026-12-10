#!/usr/bin/env bash
# Boru OS - airootfs customization script executed during ISO creation

set -euo pipefail

# 1. Disable conflicting releng network & tty1 autologin services and enable core Boru OS services
systemctl disable systemd-networkd.service iwd.service 2>/dev/null || true
rm -rf /etc/systemd/system/getty@tty1.service.d
rm -f /etc/systemd/system/getty.target.wants/getty@tty1.service
systemctl disable getty@tty1.service 2>/dev/null || true

systemctl enable NetworkManager.service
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

# Seed user defaults (Kum Beji light theme, GTK 20px lock, Foot, BoruDrop, Screenshots)
mkdir -p \
  /home/boru/.config/boru-os \
  /home/boru/.config/gtk-3.0 \
  /home/boru/.config/gtk-4.0 \
  /home/boru/.config/foot \
  /home/boru/BoruDrop \
  /home/boru/Pictures/Screenshots
cp /etc/boru-os/theme/default-theme /home/boru/.config/boru-os/theme
cp /etc/gtk-3.0/settings.ini /home/boru/.config/gtk-3.0/settings.ini
cp /etc/boru-os/theme/boru-gtk3.css /home/boru/.config/gtk-3.0/gtk.css
cp /etc/gtk-4.0/settings.ini /home/boru/.config/gtk-4.0/settings.ini
cp /etc/xdg/foot/foot.ini /home/boru/.config/foot/foot.ini
chown -R boru:boru /home/boru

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
  /opt/artcraft/bin \
  /var/cache/boru-artcraft \
  /srv/boru-shared/SteamLibrary
chmod 1777 \
  /var/lib/boru-vaults \
  /var/lib/boru-nodes \
  /var/lib/boru-win \
  /var/lib/boru-win/prefixes \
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

echo "[customize_airootfs] Verifying Phase 3A Ecosystem (Hyprland + Quickshell + Gecko + greetd):"
for pkg in hyprland xdg-desktop-portal-hyprland qt6-wayland qt6-5compat qt6-svg firefox wl-clipboard cliphist playerctl brightnessctl pamixer polkit-gnome seatd greetd grim slurp foot; do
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

if command -v luac >/dev/null 2>&1; then
  luac -p /etc/boru-os/hypr/hyprland.lua
  echo "[customize_airootfs] hyprland.lua syntax check OK"
fi

for req_file in \
  /etc/boru-os/hypr/hyprland.conf \
  /etc/boru-os/hypr/hyprland.lua \
  /etc/boru-os/gecko-app/user.js \
  /etc/boru-os/gecko-app/chrome/userChrome.css \
  /etc/boru-os/quickshell/shell.qml \
  /etc/boru-os/quickshell/ShellControl.qml \
  /etc/boru-os/quickshell/TopBar.qml \
  /etc/boru-os/quickshell/LeftPanel.qml \
  /etc/boru-os/quickshell/FastTerminal.qml \
  /etc/boru-os/quickshell/BoruDrop.qml \
  /etc/greetd/config.toml \
  /usr/local/bin/boru-session \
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

echo "[customize_airootfs] Enabled system services:"
systemctl is-enabled greetd.service seatd.service NetworkManager.service boru-powerd.service boru-battery-limit.service || true

# 6. Refresh dynamic linker, fontconfig, icon, and desktop entry caches
ldconfig 2>/dev/null || true
if command -v fc-cache >/dev/null 2>&1; then
  fc-cache -f || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1 && [[ -d /usr/share/icons/hicolor ]]; then
  gtk-update-icon-cache -f -t /usr/share/icons/hicolor || true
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
printf 'BoruOS-Phase3B-%s\n' "$(date +%Y.%m.%d)" > /etc/boru-release

