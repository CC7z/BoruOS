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

# 2. Enable [multilib] inside live/target /etc/pacman.conf idempotently
if [[ -f /etc/pacman.conf ]]; then
  if grep -Eq '^#\[multilib\]' /etc/pacman.conf; then
    sed -i -E '/^#\[multilib\]/,/^#Include = \/etc\/pacman\.d\/mirrorlist/ s/^#//' /etc/pacman.conf
  elif ! grep -Eq '^\[multilib\]' /etc/pacman.conf; then
    cat >> /etc/pacman.conf <<'EOF'

[multilib]
Include = /etc/pacman.d/mirrorlist
EOF
  fi
fi

# 3. Prepare Phase 2 shared directories, vaults, nodes, and ArtCraft cache
mkdir -p \
  /run/boru-power \
  /var/lib/boru-power \
  /var/lib/boru-vaults \
  /var/lib/boru-nodes \
  /var/cache/boru-artcraft/bundles \
  /srv/boru-shared/SteamLibrary
chmod 1777 \
  /var/lib/boru-vaults \
  /var/cache/boru-artcraft/bundles \
  /srv/boru-shared/SteamLibrary

# 4. Refresh dynamic linker, fontconfig, and desktop entry caches
ldconfig 2>/dev/null || true
if command -v fc-cache >/dev/null 2>&1; then
  fc-cache -f || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database /usr/share/applications || true
fi

# 5. Strip PXE hooks (requires nbd/nfs-utils omitted from minimal profile) and inject 'plymouth' hook idempotently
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

# 6. Render lossless 1920x1080 PNG from vector SVG for Plymouth before building initramfs
PLYMOUTH_THEME_DIR="/usr/share/plymouth/themes/boru-splash"
if command -v rsvg-convert >/dev/null 2>&1 && [[ -f "${PLYMOUTH_THEME_DIR}/logo.svg" ]]; then
  rsvg-convert -w 1920 -h 1080 \
    "${PLYMOUTH_THEME_DIR}/logo.svg" \
    -o "${PLYMOUTH_THEME_DIR}/logo.png"
fi

# 7. Rebuild initramfs so the plymouth hook and boru-splash theme (with logo.png) are embedded
if command -v mkinitcpio >/dev/null 2>&1; then
  mkinitcpio -P
fi

# 8. Record Boru OS release identifier
printf 'BoruOS-Phase2-%s\n' "$(date +%Y.%m.%d)" > /etc/boru-release
