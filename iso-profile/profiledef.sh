#!/usr/bin/env bash
# shellcheck disable=SC2034

iso_name="boruos"
iso_label="BORUOS_$(date +%Y%m)"
iso_publisher="Boru OS Project"
iso_application="Boru OS Live/Install Media"
iso_version="$(date +%Y.%m.%d)"
install_dir="arch"
buildmodes=('iso')
bootmodes=(
  'bios.syslinux.mbr'
  'bios.syslinux.eltorito'
  'uefi-x64.systemd-boot.esp'
  'uefi-x64.systemd-boot.eltorito'
)
arch="x86_64"
pacman_conf="pacman.conf"
airootfs_image_type="squashfs"
airootfs_image_tool_options=('-comp' 'zstd' '-Xcompression-level' '15' '-b' '1M')
bootstrap_tarball_compression=('zstd' '-c' '-T0' '--auto-threads=logical' '--long' '-19')

file_permissions=(
  ["/etc/shadow"]="0:0:400"
  ["/root"]="0:0:750"
  ["/root/customize_airootfs.sh"]="0:0:755"
  ["/usr/local/bin/boru-dontpress"]="0:0:755"
  ["/usr/local/bin/boru-ota"]="0:0:755"
  ["/usr/local/bin/boru-powerd"]="0:0:755"
  ["/usr/local/bin/boru-power"]="0:0:755"
  ["/usr/local/bin/boru-build-ryzenadj"]="0:0:755"
  ["/usr/local/bin/boru-compat-init"]="0:0:755"
  ["/usr/local/bin/boru-artcraft"]="0:0:755"
  ["/usr/local/bin/boru-vault"]="0:0:755"
  ["/usr/local/bin/boru-node"]="0:0:755"
  ["/usr/local/bin/boru-win"]="0:0:755"
  ["/usr/local/bin/boru-wincmd"]="0:0:755"
  ["/usr/local/bin/boru-stage-pwsh"]="0:0:755"
  ["/etc/sudoers.d/10-boru-wheel"]="0:0:440"
  ["/usr/local/bin/boru-session"]="0:0:755"
  ["/usr/local/bin/boru-web"]="0:0:755"
  ["/usr/local/bin/boru-theme"]="0:0:755"
  ["/usr/local/bin/boru-shot"]="0:0:755"
  ["/usr/local/bin/boru-launcher-index"]="0:0:755"
  ["/usr/local/bin/boru-dropd"]="0:0:755"
  ["/usr/local/bin/boru-files"]="0:0:755"
  ["/usr/local/bin/boru-kurtgozu"]="0:0:755"
  ["/usr/local/bin/boru-pad"]="0:0:755"
  ["/usr/local/bin/boru-hesap"]="0:0:755"
  ["/usr/local/bin/boru-nabiz"]="0:0:755"
  ["/usr/local/bin/boru-netctl"]="0:0:755"
  ["/usr/local/bin/boru-kesit"]="0:0:755"
  ["/usr/local/bin/boru-terminal"]="0:0:755"
  ["/usr/local/bin/boru"]="0:0:755"
  ["/usr/local/bin/boru-archive"]="0:0:755"
  ["/usr/local/bin/boru-ayar"]="0:0:755"
  ["/usr/local/bin/boru-case"]="0:0:755"
  ["/usr/local/bin/boru-game"]="0:0:755"
  ["/usr/local/bin/boru-sounds"]="0:0:755"
  ["/usr/local/bin/boru-lofi-daemon"]="0:0:755"
  ["/usr/local/bin/boru-lofi-gen"]="0:0:755"
  ["/usr/local/bin/boru-kisa"]="0:0:755"
  ["/usr/local/bin/boru-kisad"]="0:0:755"
  ["/usr/local/bin/boru-golge"]="0:0:755"
  ["/usr/local/bin/boru-golged"]="0:0:755"
  ["/usr/local/bin/boru-yedek"]="0:0:755"
  ["/usr/local/bin/boru-serv"]="0:0:755"
  ["/usr/local/bin/boru-sozluk"]="0:0:755"
  ["/usr/local/bin/boru-qr"]="0:0:755"
  ["/usr/local/bin/boru-kalem"]="0:0:755"
  ["/usr/local/bin/boru-kopru"]="0:0:755"
  ["/usr/local/bin/boru-koprud"]="0:0:755"
  ["/usr/local/bin/boru-kopru-overlay"]="0:0:755"
  ["/usr/local/bin/boru-store"]="0:0:755"
  ["/usr/local/bin/boru-apps"]="0:0:755"
  ["/usr/local/bin/ryzenadj"]="0:0:755"
  ["/opt/microsoft/powershell/7/pwsh"]="0:0:755"
)
