#!/usr/bin/env bash
# Boru OS - airootfs customization script executed during ISO creation

set -euo pipefail

# 1. Disable conflicting releng network services (if present) and enable core Boru OS services
systemctl disable systemd-networkd.service iwd.service 2>/dev/null || true
systemctl enable NetworkManager.service
systemctl enable boru-battery-limit.service

# 2. Inject 'plymouth' hook into /etc/mkinitcpio.conf (and releng drop-in if present) idempotently
inject_plymouth_hook() {
  local conf="$1"
  if [[ -f "${conf}" ]] && grep -Eq '^HOOKS=' "${conf}" && ! grep -Eq '^HOOKS=.*\bplymouth\b' "${conf}"; then
    if grep -Eq '^HOOKS=.*\budev\b' "${conf}"; then
      sed -i -E '/^HOOKS=/ s/\budev\b/udev plymouth/' "${conf}"
    elif grep -Eq '^HOOKS=.*\bsystemd\b' "${conf}"; then
      sed -i -E '/^HOOKS=/ s/\bsystemd\b/systemd plymouth/' "${conf}"
    else
      sed -i -E '/^HOOKS=/ s/\)/ plymouth)/' "${conf}"
    fi
  fi
}

inject_plymouth_hook "/etc/mkinitcpio.conf"
if [[ -d /etc/mkinitcpio.conf.d ]]; then
  for dropin in /etc/mkinitcpio.conf.d/*.conf; do
    inject_plymouth_hook "${dropin}"
  done
fi

# Rebuild initramfs so the plymouth hook and boru-splash theme are embedded
if command -v mkinitcpio >/dev/null 2>&1; then
  mkinitcpio -P
fi

# 3. Record initial Boru OS release identifier
printf 'BoruOS-Phase1-%s\n' "$(date +%Y.%m.%d)" > /etc/boru-release
