# Börü OS

[v2.0 Rust ve GTK4 geçiş durumu](notes/rust-gtk4-migration.md) uygulama bazında işlevleri, kalan Python bağımlılıklarını ve test adımlarını içerir.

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

## Faz 3A: Börü Ekosistemi (Hyprland + Quickshell) ve BörüKontrols

- **Oturum ve iGPU Öncelikli Başlatma ([`boru-session`](iso-profile/airootfs/usr/local/bin/boru-session), [`greetd/config.toml`](iso-profile/airootfs/etc/greetd/config.toml))**: `seatd` + `greetd` ile doğrudan Börü OS Hyprland oturumuna açılır; `/sys/class/drm/card*` taramasıyla AMD/Intel iGPU'yu (`0x1002` / `0x8086`) birincil, NVIDIA dGPU'yu (`0x10de`) ikincil sıraya koyarak `AQ_DRM_DEVICES` değişkenini ayarlar (`boru-power set arm` modunda `0.0W` D3cold uyku korunur).
- **Tek Havuz & Pencere-Sekme Birleştirme ([`hyprland.conf`](iso-profile/airootfs/etc/boru-os/hypr/hyprland.conf) & [`hyprland.lua`](iso-profile/airootfs/etc/boru-os/hypr/hyprland.lua))**: Gölgesiz, blürsüz, gradyansız `1px` mat çerçeveli tek çalışma alanı akışı; Linux, Waydroid, BörüWin ve BörüWeb pencerelerini `Super+G` ile `20px` ince sekme çubuğunda birleştirir.
- **Gecko Web Kapsayıcısı ([`boru-web`](iso-profile/airootfs/usr/local/bin/boru-web) & [`userChrome.css`](iso-profile/airootfs/etc/boru-os/gecko-app/chrome/userChrome.css))**: Chromium olmadan Firefox Gecko motoru üzerinde `20px` ultra ince başlık çubuğu, sağ üstte `14px` yuvarlak pencere düğmeleri (`#5E8B7E`, `#D49B35`, `#C84B31`) ve DuckDuckGo varsayılanıyla sade web uygulaması deneyimi.
- **BörüKontrols ([`shell.qml`](iso-profile/airootfs/etc/boru-os/quickshell/shell.qml), [`TopBar.qml`](iso-profile/airootfs/etc/boru-os/quickshell/TopBar.qml), [`LeftPanel.qml`](iso-profile/airootfs/etc/boru-os/quickshell/LeftPanel.qml))**:
  - `28px` tam ekranda otomatik gizlenen Akıllı Üst Bar: çalışma alanları, aktif pencere, `playerctl` canlı medya kapsülü, anlık watt + `ARM`/`Balanced`/`Turbo` BörüPower seçici, BörüNode sunucu anahtarı, ağ/ses/batarya ve Kum Beji $\leftrightarrow$ RAL 7016 tema düğmesi.
  - İki kademeli Zen Sol Panel (`4px` tetik şeridi $\to$ `44px` ikon şeridi $\to$ `260px` Zen paneli): çalışma alanları, parlaklık (`brightnessctl`), ses (`pamixer`), tema değiştirici, ekran kesiti (`boru-shot`) ve BörüDrop/hızlı not.

## Faz 3B: BörüFastTerminal ve BörüDrop

- **BörüFastTerminal ([`FastTerminal.qml`](iso-profile/airootfs/etc/boru-os/quickshell/FastTerminal.qml) & [`boru-launcher-index`](iso-profile/airootfs/usr/local/bin/boru-launcher-index))**: `Super+Space` veya Üst Bar'daki `ARA` tuşuyla açılan klavye odaklı Süper Arama ve Hızlı Terminal penceresi.
  - **Klasör Kilitleme (`Tab` Mekaniği)**: Yerel veya sanal `C:` Windows dizinleri `Tab` ile arama çubuğunun solunda renkli sabit etikete (Pinned Directory Pill) kilitlenir (`Backspace` ile açılır); kilitliyken girilen kabuk komutları doğrudan o çalışma dizininde çalışıp `JetBrains Mono` çıktısı gösterir veya `Shift+Enter` ile `foot` penceresinde açılır.
  - **Birleşik Arama**: `.desktop` uygulamaları (17 ArtCraft aracı, BörüWin, `boru-web`), URL veya `?` ile Gecko DuckDuckGo araması, `=` veya doğrudan matematik/HEX/döviz dönüşümü ve `>` kabuk komutu çalıştırma.
- **BörüDrop ([`BoruDrop.qml`](iso-profile/airootfs/etc/boru-os/quickshell/BoruDrop.qml) & [`boru-dropd`](iso-profile/airootfs/usr/local/bin/boru-dropd))**: `Super+V` veya sol üst `8×8px` sıcak köşeden açılan `20px` başlık çubuklu çok katmanlı pano rafı (`maksimum 25 katman`, sabitleme/pinleme destekli).
  - `wl-paste --watch` ve [`boru-shot`](iso-profile/airootfs/usr/local/bin/boru-shot) ekran kesitleriyle senkronize olur; metin/kod, dosya yığını, görsel/ekran kesiti ve HEX/RGB renk katmanlarını tek tıkla panoya aktarır ya da sürükle-bırak (`text/uri-list`) ile açık uygulamalara taşır.

## Bulutta ISO Derleme

`main` dalına push yapıldığında veya GitHub Actions sekmesinden **Build Boru OS ISO** iş akışı manuel (`workflow_dispatch`) tetiklendiğinde ISO otomatik olarak derlenir ve **Artifacts** bölümünde `BoruOS-x86_64-ISO` adıyla indirilebilir hale gelir.

