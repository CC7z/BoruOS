# Börü OS (`BoruOS v2.0`)

Saf **Arch Linux (`archiso`)** tabanlı, klasik masaüstü ortamı (GNOME/KDE) barındırmayan, **Wayfire 0.11** + **Quickshell 0.3.2** + **Rust/GTK4 & Python/GTK4** ekosistemi üzerine kurulu, **Oxygen Labs esinli Börü OS v2.0 Tasarım Anayasası**'nı tüm yüzeylerde birebir uygulayan özel işletim sistemi.

---

## Öne Çıkan Özellikler (v2.0)

### 1. Tasarım Anayasası v2.0 (Tek Kaynak & Sıfır Sapma)
- **Mat Paletler:** **Kum Beji** (aydınlık: `#F2E6D8` / `#FAF4EC` / `#E8DAC9` / `#2B3033`) ve **RAL 7016** (karanlık: `#2B3033` / `#383E42` / `#31373B` / `#F2E6D8`).
- **Yarı Saydam Kabuk & Yüzen Kağıt:** `%82` opaklıkta kabuk/kenar çubuğu + `%96` opaklıkta `20px` köşe yuvarlatmalı yüzen ana sayfa (sheet) + aktif yan menü sekmesinin ana sayfayla bütünleştiği katmanlı yerleşim.
- **0px Çerçevesiz Yüzeyler:** Tüm yüzeyler `box-shadow`, `drop-shadow`, gradyan, `backdrop-filter` ve `1px solid` kenarlık olmadan yalnızca mat yüzey tonu farkıyla ayrılır.
- **Sabit Pencere Süslemesi:** `20px` düz başlık çubuğu, sağ üstte `14px` dairesel düğmeler (`#5E8B7E` küçült, `#D49B35` büyüt, `#C84B31` kapat).
- **12px Topuzsuz Kapsül Çubuklar:** Tüm kaydırıcılar ve ilerleme çubukları `12px` yüksekliğinde, `9999px` tam kapsül ve topuzsuz (knobless) dolgu çubuklarıdır.
- **Tipografi & İkonlar:** Yerel `IBM Plex Sans` ve `JetBrains Mono` (`tabular-nums`), yasaklı web fontları sıfır, 26 özel **BoruOS** SVG uygulama ikonu.
- **Otomatik Parite Doğrulayıcı:** [`scripts/verify-tokens.py`](scripts/verify-tokens.py), [`design-tokens.json`](iso-profile/airootfs/etc/boru-os/theme/design-tokens.json) (`2.0.0`) değerlerini Rust `boru-ui-rs`, Python `boru_ui`, sistem CSS (`boru-theme.css`, `boru-gtk3.css`), Gecko (`userChrome.css`, `boru-palette.css`), Quickshell (`Theme.qml`, `FlatSlider.qml`, 19 QML) ve Android `ThemePalette.kt` arasında doğrular.

### 2. Wayfire 0.11 + Özel İzole BörüKilit
- **Tam Wayfire 0.11 Geçişi (Hyprland Kaldırıldı):** [`wayfire.ini`](iso-profile/airootfs/etc/boru-os/wayfire/wayfire.ini) üzerinde `5×1` yatay çalışma alanı, `simple-tile`, `grid`, `expo` (`Super+G`), `scale`, `kawase` bulanıklık (`kawase_iterations = 3`), `20px` köşe yuvarlatma (oyunlar/`wine`/`umu-*`/`mpv`/`waydroid` hariç), `0px` kenarlık ve `autostart_wf_shell = false`.
- **iGPU Öncelikli Oturum:** [`boru-session`](iso-profile/airootfs/usr/local/bin/boru-session) ve `greetd` + `seatd` ile `WLR_DRM_DEVICES` ayarlanarak dGPU RTD3/D3cold uykuda tutulur.
- **Wayfire IPC & Köprü:** [`boru-wf-ipc`](iso-profile/airootfs/usr/local/bin/boru-wf-ipc) ve [`WayfireBridge.qml`](iso-profile/airootfs/etc/boru-os/quickshell/WayfireBridge.qml) üzerinden canlı çalışma alanı ve pencere kontrolü.
- **İzole BörüKilit (`boru-lock`) & `boru-idle`:** Wayland `ext-session-lock-v1` (`WlSessionLock` + `WlSessionLockSurface`) ve yerel `PamContext` (`/etc/pam.d/boru-lock` + **BörüYüz** `boru-face-auth`) kullanan bağımsız [`BoruLock.qml`](iso-profile/airootfs/etc/boru-os/quickshell/BoruLock.qml) süreci (fail-closed, 3 hatalı denemede üssel bekleme + titreme animasyonu). Boşta yönetimi `swayidle` + `wlopm` ile [`idle.conf`](iso-profile/airootfs/etc/boru-os/wayfire/idle.conf) üzerinden çalışır.

### 3. Yerel Uygulama Ekosistemi
- **8 Yerel Rust + GTK4 Uygulaması (`apps/`):** `boru-files` (Klasörler), `boru-kurtgozu` (KurtGözü), `boru-pad` (Pad), `boru-hesap` (Hesap), `boru-terminal` (Terminal / VTE4), `boru-archive` (Arşiv Yöneticisi), `boru-kesit` (Kesit), `boru-ayar` (Ayarlar — C11/sysfs/D-Bus/Wayfire INI).
- **16 Python GTK4 v2.0 Uygulaması:**
  - *Bütünleşik kenar çubuğu + `20px` yüzen sayfa (10):* `boru-apps`, `boru-nabiz`, `boru-kur`, `boru-hosgeldin`, `boru-kopru`, `boru-serv`, `boru-case`, `boru-game`, `boru-kisa`, `boru-sounds`.
  - *Kompakt `20px` yüzen sayfa (5):* `boru-sozluk`, `boru-qr`, `boru-golge`, `boru-yedek`, `boru-kalem`.
  - *Katman (1):* `boru-kopru-overlay` (`gtk4-layer-shell`).
- **Mağaza, Uyumluluk & Web:** **BörüStore** & **BörüApps**, **BörüWin** (`umu-launcher`, `wine`, `msitools`, `mingw-w64`, `pwsh`), **BörüVaults** (`bubblewrap`), **BörüNode** (`cgroups v2`), **BörüPower** (`arm`/`balanced`/`turbo`, `%80` batarya sınırı), **ArtCraft** yaratıcı paketi, **Gecko** web kapsayıcısı (`boru-web`, Chromium yok).
- **Quickshell v2.0 Panelleri:** `TopBar`, `LeftPanel`, `FastTerminal` (`Super+Space`, `Tab` ile klasör kilitleme), `BoruDrop` (`Super+V`), `NotificationPopup` / `NotificationDrawer` (DND + `boru-dnd` senkronu).
- **Android BörüKöprü v2.0 (`android/boru-kopru-app`):** `versionCode = 3`, `versionName = "2.0"`, `16dp` kartlar, `12dp` girişler, `9999` kapsül butonlar, `20dp` yüzen sayfa, `12dp` topuzsuz ilerleme çubuğu, S Pen desteği, SHA-256 canlı pano eşitleme.
- **Sertleştirilmiş Kurulum (`boru-kur`):** Canlı ISO'da `boru` kullanıcısı mevcuttur; diske kurulumda `boru-kur` şifreli `sudoers` (`%wheel ALL=(ALL:ALL) ALL`), güvenli `chpasswd`, `~/.config/wayfire.ini` ve `BoruOS v2.0` systemd-boot girdisi oluşturur.

---

## Merkezi `boru` / `börü` Terminal Komut Sistemi

Tek bir çatı altında toplanmış, tam Bash otomatik tamamlama ([`etc/bash_completion.d/boru`](iso-profile/airootfs/etc/bash_completion.d/boru)) destekli komut paketi:

| Komut | Açıklama |
| --- | --- |
| `boru sifre <UID\|ad>` | Kullanıcı parolası yönetimi/sıfırlama (`0`: tüm hesapların parola durum özeti, `--kilitle`, `--ac`). |
| `boru gizli [ac\|kapat\|yenile\|durum]` | **Wi-Fi ve Bluetooth radyolarını KAPATMADAN** kimlik/ağ gizleme: BT görünmezlik + rastgele takma ad, geçici hostname, NetworkManager rastgele MAC / `dhcp-send-hostname=no` / IPv6 privacy, `avahi-daemon` & `boru-koprud` durdurma, `nftables inet boru_gizli` gelen filtre (`--rotasyon <dk>`, `--dry-run`, `--json`). |
| `boru gamer [ac\|kapat\|durum] [-- komut...]` | DND + oyun modu (`turbo` AC'de / `balanced` pilde, Wayfire blur azaltma, idle engeli, `MANGOHUD=1` + `gamemoderun`). |
| `boru yayin [ac\|kapat\|durum] [--limit Mbps]` | Yayın modu: DND, idle engeli, `boru-store` otomatik güncelleme duraklatma ve `tc` indirme hız sınırı. |
| `boru hardstop [şifre] [--reboot] [--dry-run]` | PAM parola doğrulamalı zorla kapatma / yeniden başlatma (`sync && systemctl poweroff --force --force`). |
| `boru doktor [--fix] [--json]` | Sistem arıza tespiti ve güvenli otomatik onarım. |
| `boru checkup [--json]` | Salt okunur sistem sağlık testi ve `0–100` puan kartı. |
| `boru kimlik` | ASCII kurt logolu `BoruOS v2.0` sistem kimlik kartı. |
| `boru kilit` | İzole **BörüKilit** oturum kilidini (`WlSessionLock` + PAM + BörüYüz) başlatır. |
| `boru odak [dk\|kapat]` | Bildirimleri susturup odak oturumu başlatır. |
| `boru pencere [liste\|expo\|scale\|alan\|blur]` | Canlı Wayfire pencere, çalışma alanı ve blur kontrolü. |
| `boru anlik [mesaj]` / `boru kurtar [liste\|geri]` | Btrfs anlık görüntü ve geri dönüş (`boru-ota`). |
| `boru kasa ...` / `boru dugum ...` | BörüVaults hesap kasaları ve BörüNode sunucu düğümleri. |
| `boru win ...` / `theme` / `power` / `drop` | BörüWin, tema (`Kum Beji` ↔ `RAL 7016`), güç profili ve BörüDrop kısayolları. |
| `boru help` | Kategorize edilmiş tam Türkçe yardım listesi. |

---

## Yerel Doğrulama & Bulut ISO Derleme

### Yerel Test & Doğrulama
```bash
cargo test --manifest-path apps/Cargo.toml
cargo build --manifest-path apps/Cargo.toml
python3 scripts/verify-all.py --require-rust-tests
```
`verify-all.py` şu 5 paketi çalıştırır: `verify-phase3c1.py`, `verify-phase3c2.py`, `verify-phase3d.py`, `verify-phase4.py` ve `verify-tokens.py`.

### GitHub Actions ISO Derlemesi ve Kararlı APK İmzalama
`main` dalına push yapıldığında veya **Build Boru OS ISO** iş akışı ([`.github/workflows/build-iso.yml`](.github/workflows/build-iso.yml)) manuel tetiklendiğinde:
1. `build-android-apk` işi **BörüKöprü v2.0** APK'sını derleyip imzalar.
   - Kalıcı güncelleme uyumu için isteğe bağlı GitHub Secrets tanımlanabilir:
     - `BORU_KEYSTORE_BASE64` (release `.keystore` dosyasının Base64 hali)
     - `BORU_KEYSTORE_PASS`
     - `BORU_KEY_ALIAS`
     - `BORU_KEY_PASS`
   - Secret tanımlı değilse iş akışı `::warning::` üretip geçici bir release anahtarı oluşturur.
2. `build-iso` işi 8 Rust uygulamasını release modunda derler, `python3 scripts/verify-all.py --require-rust-tests` doğrulamasını çalıştırır ve `mkarchiso` ile `BoruOS-x86_64-ISO` artifact'ini (SHA256SUMS ile) üretir.
