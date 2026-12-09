# Börü OS

Saf **Arch Linux (`archiso`)** tabanlı, klasik masaüstü ortamı (GNOME/KDE vb.) barındırmayan, modern donanımlarla uyumlu ve GitHub Actions üzerinde bulutta ISO olarak derlenen özel işletim sistemi.

## Faz 1: Çekirdek İskelet, Açılış ve Temel Donanım Kontrolü

Bu fazda Börü OS'un minimal çekirdek yapısı, bulut ISO derleme hattı, tam ekran Plymouth açılış animasyonu ve temel sistem araçları yer alır:

- **Bulut ISO Derleyici** ([`.github/workflows/build-iso.yml`](.github/workflows/build-iso.yml)): `ubuntu-latest` üzerinde `--privileged` `archlinux:latest` container'ı kullanarak `archiso` `releng` şablonu üzerine `iso-profile` katmanını uygular ve `BoruOS-x86_64-ISO` artifact'ini üretir.
- **Minimal Saf Arch Paket Listesi** ([`iso-profile/packages.x86_64`](iso-profile/packages.x86_64)): `base`, `linux`, `linux-firmware`, `amd-ucode`, `intel-ucode`, `networkmanager`, `pipewire`, `plymouth`, `btrfs-progs`, `zram-generator` ve temel CLI araçları.
- **Tam Ekran Açılış Animasyonu (`boru-splash`)**: Siyah (`#000000`) arka plan üzerinde ekran çözünürlüğüne dinamik ölçeklenen ve açılış ilerlemesine bağlı nefes alma/parlama animasyonu yapan Plymouth teması.
- **%80 Batarya Koruma Limiti (`boru-battery-limit.service`)**: Destekleyen tüm `/sys/class/power_supply/BAT*/charge_control_end_threshold` arayüzlerini açılışta otomatik olarak `80` değerine kilitler.
- **Tek Tıkla Rekabetçi Mod (`boru-dontpress`)**: `efibootmgr` üzerinden Windows Boot Manager hex girdisini tespit edip `--bootnext` ayarlar ve sistemi anında yeniden başlatır.
- **Atomik Güncelleme & Rollback İskeleti (`boru-ota`)**: Btrfs (`@` / `@snapshots`) geri dönüş noktası oluşturma, GitHub Releases kontrolü ve atomik `rollback` CLI iskeleti.

## Bulutta ISO Derleme

`main` dalına push yapıldığında veya GitHub Actions sekmesinden **Build Boru OS ISO** iş akışı manuel (`workflow_dispatch`) tetiklendiğinde ISO otomatik olarak derlenir ve **Artifacts** bölümünde `BoruOS-x86_64-ISO` adıyla indirilebilir hale gelir.
