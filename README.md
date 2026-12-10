# Börü OS

Saf **Arch Linux (`archiso`)** tabanlı, klasik masaüstü ortamı (GNOME/KDE vb.) barındırmayan, modern donanımlarla uyumlu ve GitHub Actions üzerinde bulutta ISO olarak derlenen özel işletim sistemi.

## Faz 1: Çekirdek İskelet, Açılış ve Temel Donanım Kontrolü

Bu fazda Börü OS'un minimal çekirdek yapısı, bulut ISO derleme hattı, tam ekran Plymouth açılış animasyonu ve temel sistem araçları yer alır:

- **Bulut ISO Derleyici** ([`.github/workflows/build-iso.yml`](.github/workflows/build-iso.yml)): `ubuntu-latest` üzerinde `--privileged` `archlinux:latest` container'ı kullanarak `archiso` `releng` şablonu üzerine `iso-profile` katmanını uygular ve `BoruOS-x86_64-ISO` artifact'ini üretir.
- **Pure Arch Paket Listesi** ([`iso-profile/packages.x86_64`](iso-profile/packages.x86_64)): `base`, `linux`, `linux-firmware`, `amd-ucode`, `intel-ucode`, `networkmanager`, `pipewire`, `plymouth`, `btrfs-progs`, `zram-generator` ve temel CLI araçları.
- **Tam Ekran Açılış Animasyonu (`boru-splash`)**: Siyah (`#000000`) arka plan üzerinde ekran çözünürlüğüne dinamik ölçeklenen ve açılış ilerlemesine bağlı nefes alma/parlama animasyonu yapan Plymouth teması.
- **%80 Batarya Koruma Limiti (`boru-battery-limit.service`)**: Destekleyen tüm `/sys/class/power_supply/BAT*/charge_control_end_threshold` arayüzlerini açılışta otomatik olarak `80` değerine kilitler.
- **Tek Tıkla Rekabetçi Mod (`boru-dontpress`)**: `efibootmgr` üzerinden Windows Boot Manager hex girdisini tespit edip `--bootnext` ayarlar ve sistemi anında yeniden başlatır.
- **Atomik Güncelleme & Rollback İskeleti (`boru-ota`)**: Btrfs (`@` / `@snapshots`) geri dönüş noktası oluşturma, GitHub Releases kontrolü ve atomik `rollback` CLI iskeleti.

## Faz 2: Güç Profilleri, İzolasyon, Uyumluluk Motorları ve Tasarım Anayasası

- **Börü OS Tasarım Sistemi ve Anayasası** ([`design-tokens.json`](iso-profile/airootfs/etc/boru-os/theme/design-tokens.json), [`boru-theme.css`](iso-profile/airootfs/etc/boru-os/theme/boru-theme.css), [`CONSTITUTION.md`](iso-profile/airootfs/etc/boru-os/theme/CONSTITUTION.md)): Kum Beji (aydınlık) ve RAL 7016 (karanlık) paletleri, yerel teknik tipografi (`IBM Plex Sans` & `JetBrains Mono`), 1px çizgisel ayrım, Gestalt boşlukları, fiziksel mikro etkileşimler ve 12 anti-kalıp kuralı.
- **Güç ve Performans Motoru (`boru-powerd` & `boru-power`)**:
  - **Börü ARM Modu (`arm`)**: Pil modunda otomatik veya manuel tetiklenir; harici NVIDIA GPU varsa RTD3/D3cold (`auto`) zorlar, ikincil servisleri kısar, CPU governor'ı `powersave` yapar, turbo boost'u kapatır ve fazla çekirdek/SMT izleklerini çevrimdışı parka çekerek ~7–8W hedefini uygular.
  - **Dengeli Mod (`balanced`)**: Tüm çekirdekleri çevrimiçi yapar ve dinamik frekans ölçeklemeye döner.
  - **Börü Turbo Modu (`turbo`)**: Yalnızca AC adaptör bağlıyken izin verir; `performance` governor, tam çekirdek, `ryzenadj` ve `nvidia-smi` profillerini uygular.
  - `boru-power status --json` ile Faz 3 panelleri için anlık watt, batarya, sıcaklık ve çekirdek telemetrisi üretir.
- **Gömülü Windows & Android Uyumluluk Katmanları (`boru-compat-init`, `boru-build-ryzenadj`)**: `[multilib]` deposu üzerinden `wine`, `wine-mono`, `wine-gecko`, `winetricks`, `lib32-mesa`, `lib32-vulkan-icd-loader`, `gamemode`, `lib32-gamemode`, `waydroid`, `flatpak` ve `ryzenadj`; Waydroid `persist.waydroid.multi_windows true` yerel çoklu pencere yapılandırması.
- **Yerel ArtCraft Yaratıcı Paketi ([registry.json](iso-profile/airootfs/opt/artcraft/registry.json) & [`boru-artcraft`](iso-profile/airootfs/usr/local/bin/boru-artcraft))**: PhotoCraft, VectorCraft, FilmCraft, LightCraft, PdfCraft, EffectCraft, AniCraft, DesignCraft, FigCraft, TextureCraft, MaterialCraft, SoundCraft, WordCraft, DeckCraft, CADCraft, GridCraft ve Craft Anything araçlarının gerçek yerel Linux derlemeleri (`*-linux-x86_64.pkg.tar.zst` / `.AppImage`) ISO derlemesi sırasında doğrudan kurulur ve yerel `.desktop` başlatıcılarıyla açılır; `boru-artcraft` gerçek paket yöneticisi olarak kurulum/güncelleme/kaldırma sağlar.
- **BörüWin (`boru-win` & `boru-wincmd`)**: `umu-launcher` / `wine` ile `.exe` çalıştırma, `msitools` (`msiinfo`) ile akıllı `.msi` analizi, kurulum sonrası gerçek yol raporlama ve `.desktop` kısayolu oluşturma, `x86_64-w64-mingw32-gcc`/`g++` ile doğrudan Windows `.exe`/`.dll` çapraz derleme, `pwsh` (PowerShell) + `cmd.exe` sanal `C:\` oturumları ve `ntfs-3g` tabanlı Dual-Boot Windows klasör köprüsü (`boru-win paths --json`).
- **BörüVaults (`boru-vault`)**: `bubblewrap` (`bwrap`) ile izole `$HOME` ve `/tmp`, salt-okunur sistem bağlamaları, paylaşımlı `/srv/boru-shared/SteamLibrary` ve `--no-net` seçeneğiyle çakışmasız çoklu hesap kasaları.
- **BörüNode (`boru-node`)**: GPU'ya hiç dokunmadan (`PrivateDevices=yes`, temizlenmiş GPU ortamı) `cgroups v2` (`systemd-run`, `boru-node.slice`) üzerinden dinamik 4–16 GB RAM ve `AllowedCPUs` ile sunucu/servis yönetimi.

## Bulutta ISO Derleme

`main` dalına push yapıldığında veya GitHub Actions sekmesinden **Build Boru OS ISO** iş akışı manuel (`workflow_dispatch`) tetiklendiğinde ISO otomatik olarak derlenir ve **Artifacts** bölümünde `BoruOS-x86_64-ISO` adıyla indirilebilir hale gelir.
