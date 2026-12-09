#!/usr/bin/env bash
# Boru OS - airootfs customization script executed during ISO creation

set -euo pipefail

# 1. Disable conflicting releng network services (if present) and enable core Boru OS services
systemctl disable systemd-networkd.service iwd.service 2>/dev/null || true
systemctl enable NetworkManager.service
systemctl enable boru-battery-limit.service

# 2. Strip PXE hooks (requires nbd/nfs-utils omitted from minimal profile) and inject 'plymouth' hook idempotently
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

# 3. Render lossless 1920x1080 PNG from vector SVG for Plymouth before building initramfs
PLYMOUTH_THEME_DIR="/usr/share/plymouth/themes/boru-splash"
if command -v rsvg-convert >/dev/null 2>&1 && [[ -f "${PLYMOUTH_THEME_DIR}/logo.svg" ]]; then
  rsvg-convert -w 1920 -h 1080 \
    "${PLYMOUTH_THEME_DIR}/logo.svg" \
    -o "${PLYMOUTH_THEME_DIR}/logo.png"
fi

# 4. Rebuild initramfs so the plymouth hook and boru-splash theme (with logo.png) are embedded
if command -v mkinitcpio >/dev/null 2>&1; then
  mkinitcpio -P
fi

# 5. Record initial Boru OS release identifier
printf 'BoruOS-Phase1-%s\n' "$(date +%Y.%m.%d)" > /etc/boru-release
