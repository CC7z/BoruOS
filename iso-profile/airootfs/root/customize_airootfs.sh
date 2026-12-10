#!/usr/bin/env bash
# Boru OS - airootfs customization script executed during ISO creation

set -euo pipefail

# 1. Disable conflicting releng network services (if present) and enable core Boru OS services
systemctl disable systemd-networkd.service iwd.service 2>/dev/null || true
systemctl enable NetworkManager.service
systemctl enable boru-battery-limit.service
systemctl enable boru-powerd.service

if systemctl list-unit-files waydroid-container.service >/dev/null 2>&1; then
  systemctl enable waydroid-container.service || true
fi

# 2. Enable [multilib] and strip build-time [boru-artcraft] file:// repo from live /etc/pacman.conf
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

# 3. Prepare Phase 2 shared directories, vaults, nodes, BörüWin prefixes, and native ArtCraft bin directory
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
  /var/lib/boru-win \
  /var/lib/boru-win/prefixes \
  /var/cache/boru-artcraft \
  /srv/boru-shared/SteamLibrary

if [[ -f /opt/microsoft/powershell/7/pwsh ]]; then
  chmod 755 /opt/microsoft/powershell/7/pwsh
  ln -sf /opt/microsoft/powershell/7/pwsh /usr/local/bin/pwsh
fi

# 4. Verify & log embedded native ArtCraft packages, binaries, BörüWin tools, and desktop entries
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

# 5. Refresh dynamic linker, fontconfig, icon, and desktop entry caches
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

# 6. Strip PXE hooks (requires nbd/nfs-utils omitted from minimal profile) and inject 'plymouth' hook idempotently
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

# 7. Render lossless 1920x1080 PNG from vector SVG for Plymouth before building initramfs
PLYMOUTH_THEME_DIR="/usr/share/plymouth/themes/boru-splash"
if command -v rsvg-convert >/dev/null 2>&1 && [[ -f "${PLYMOUTH_THEME_DIR}/logo.svg" ]]; then
  rsvg-convert -w 1920 -h 1080 \
    "${PLYMOUTH_THEME_DIR}/logo.svg" \
    -o "${PLYMOUTH_THEME_DIR}/logo.png"
fi

# 8. Rebuild initramfs so the plymouth hook and boru-splash theme (with logo.png) are embedded
if command -v mkinitcpio >/dev/null 2>&1; then
  mkinitcpio -P
fi

# 9. Record Boru OS release identifier
printf 'BoruOS-Phase2-%s\n' "$(date +%Y.%m.%d)" > /etc/boru-release
