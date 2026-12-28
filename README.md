# Börü OS (`BoruOS v2.0`)

Saf **Arch Linux (`archiso`)** tabanlı, klasik masaüstü ortamı (GNOME/KDE) ve Python çalışma zamanı barındırmayan (**Sıfır Python**), **Wayfire 0.11** + **Quickshell 0.3.2** + **Saf Rust + GTK4 + C11** ekosistemi üzerine kurulu, **Oxygen Labs esinli Börü OS v2.0 Tasarım Anayasası**'nı tüm yüzeylerde birebir uygulayan özel işletim sistemi.

---

## Öne Çıkan Özellikler (v2.0)

### 1. Tasarım Anayasası v2.0 (Tek Kaynak, WCAG AA & Sıfır Sapma)
- **Mat Paletler & WCAG AA (`>= 4.5:1`):**
  - **Kum Beji (Aydınlık):** `#F2E6D8` (zemin), `#FAF4EC` (yüzey), `#E8DAC9` (giriş), `#2B3033` (ana metin), `#575E63` (WCAG AA ikincil metin).
  - **RAL 7016 (Karanlık):** `#2B3033` (zemin), `#383E42` (yüzey), `#31373B` (giriş), `#F2E6D8` (ana metin), `#BDB3A7` (ikincil metin), `#E6938C` (WCAG AA tehlike vurgusu).
- **Yarı Saydam Kabuk & Yüzen Kağıt:** `%82` opaklıkta kabuk/kenar çubuğu + `%96` opaklıkta `20px` köşe yuvarlatmalı yüzen ana sayfa (sheet) + aktif yan menü sekmesinin ana sayfayla bütünleştiği katmanlı yerleşim.
- **0px Çerçevesiz Yüzeyler:** Tüm yüzeyler `box-shadow`, `drop-shadow`, gradyan, `backdrop-filter` ve `1px solid` kenarlık olmadan yalnızca mat yüzey tonu farkıyla ayrılır.
- **Sabit Pencere Süslemesi:** `20px` düz başlık çubuğu, sağ üstte `14px` dairesel düğmeler (`#5E8B7E` küçült, `#D49B35` büyüt, `#C84B31` kapat).
- **12px Topuzsuz Kapsül Çubuklar:** Tüm kaydırıcılar ve ilerleme çubukları `12px` yüksekliğinde, `9999px` tam kapsül ve topuzsuz (knobless) dolgu çubuklarıdır.
- **Tipografi & İkonlar:** Yerel `IBM Plex Sans` ve `JetBrains Mono` (`tabular-nums`), yasaklı web fontları sıfır, 26 özel **BoruOS** SVG uygulama ikonu.
- **Saf Rust Parite & Denetim Motoru (`boru-audit`):** `cargo test --manifest-path apps/Cargo.toml` altındaki [`apps/boru-audit`](apps/boru-audit) paketi; [`design-tokens.json`](iso-profile/airootfs/etc/boru-os/theme/design-tokens.json) (`2.0.0`) değerlerini Rust `boru-ui-rs`, sistem CSS (`boru-theme.css`, `boru-gtk3.css`), Gecko (`userChrome.css`, `boru-palette.css`), Quickshell (`Theme.qml`, `FlatSlider.qml`, 19 QML) ve Android `ThemePalette.kt` arasında doğrular.

### 2. Wayfire 0.11 + Özel İzole BörüKilit & Saf C11 BörüYüz
- **Saf Wayfire 0.11 Kompozitörü:** [`wayfire.ini`](iso-profile/airootfs/etc/boru-os/wayfire/wayfire.ini) üzerinde `5×1` yatay çalışma alanı, `simple-tile`, `grid`, `expo` (`Super+G`), `scale`, `kawase` bulanıklık (`kawase_iterations = 3`), `20px` köşe yuvarlatma (oyunlar/`wine`/`umu-*`/`mpv`/`waydroid` hariç), `0px` kenarlık ve `autostart_wf_shell = false`.
- **iGPU Öncelikli Oturum:** [`boru-session`](iso-profile/airootfs/usr/local/bin/boru-session) ve `greetd` + `seatd` ile `WLR_DRM_DEVICES` ayarlanarak dGPU RTD3/D3cold uykuda tutulur.
- **Wayfire IPC & Köprü:** `boru-wf-ipc` (Rust `boru-core` çoklu-çağrı) ve [`WayfireBridge.qml`](iso-profile/airootfs/etc/boru-os/quickshell/WayfireBridge.qml) üzerinden canlı çalışma alanı ve pencere kontrolü.
- **İzole BörüKilit (`boru-lock`) & `boru-idle`:** Wayland `ext-session-lock-v1` (`WlSessionLock` + `WlSessionLockSurface`) ve yerel `PamContext` (`/etc/pam.d/boru-lock` + **BörüYüz** `boru-face-auth`) kullanan bağımsız [`BoruLock.qml`](iso-profile/airootfs/etc/boru-os/quickshell/BoruLock.qml) süreci (fail-closed, Caps Lock göstergesi, 3 hatalı denemede üssel bekleme). Boşta yönetimi `swayidle` + `wlopm` ile [`idle.conf`](iso-profile/airootfs/etc/boru-os/wayfire/idle.conf) üzerinden çalışır.
- **Saf C11 V4L2 320-Boyutlu BörüYüz (`boru-face` + `boru-face-auth`):** OpenCV veya Python olmadan saf C11 V4L2 MMAP/`read()` kamera yakalama + Rust integral-görüntü yüz ROI + 320-boyutlu v2 özellik vektörü (`256-bin 3×3 LBP` + `64-katsayılı ortonormal 8×8 2D DCT-II` kosinüs benzerliği, fail-closed PAM `0`/`1`).

### 3. Saf Rust + GTK4 + C11 Uygulama Ekosistemi (Sıfır Python)
Tüm sistem ve masaüstü yazılımı **`apps/` Cargo çalışma alanında 14 crate** (12 derlenmiş yerel Rust ikilisi + `boru-ui-rs` ortak GTK4 kütüphanesi + `boru-audit` denetim paketi), **38 çoklu-çağrı (multicall) sembolik bağ** ve **10 saf Bash sistem betiği** ile çalışır:

- **8 Bağımsız Rust + GTK4 Uygulaması:** `boru-files` (Klasörler), `boru-kurtgozu` (KurtGözü), `boru-pad` (Pad), `boru-hesap` (Hesap), `boru-terminal` (Terminal / VTE4), `boru-archive` (Arşiv Yöneticisi), `boru-kesit` (Kesit), `boru-ayar` (Ayarlar — C11/sysfs/D-Bus/Wayfire INI).
- **4 Çoklu-Çağrı (Multicall) Rust Paketi (38 Sembolik Bağ):**
  - **`boru-core` (GTK4'süz, saf Rust + C11, 19 sembolik bağ):** `boru`, `börü`, `boru-wf-ipc`, `boru-powerd` (`0660` + `wheel` + `SO_PEERCRED`), `boru-power`, `boru-netctl`, `boru-vault`, `boru-node`, `boru-win`, `boru-wincmd`, `boru-artcraft`, `boru-web`, `boru-dropd`, `boru-launcher-index`, `boru-kisad`, `boru-golged`, `boru-lofi-daemon`, `boru-lofi-gen`, `boru-face-auth`.
  - **`boru-desktop` (Rust + GTK4 + C11 V4L2, 14 sembolik bağ):**
    - *Bütünleşik kenar çubuğu + `20px` yüzen sayfa (9):* `boru-nabiz`, `boru-kur`, `boru-hosgeldin`, `boru-face`, `boru-serv`, `boru-case`, `boru-game`, `boru-kisa`, `boru-sounds`.
    - *Kompakt `20px` yüzen sayfa (5):* `boru-sozluk`, `boru-qr`, `boru-golge`, `boru-yedek`, `boru-kalem`.
  - **`boru-store-suite` (Rust + GTK4, 2 sembolik bağ):** `boru-store` (BörüStore — HTTPS-only `ureq`, güvenli tar çıkarıcı, otomatik bakım) ve `boru-apps` (BörüApps).
  - **`boru-kopru-suite` (Rust + GTK4 + TLS, 3 sembolik bağ):** `boru-koprud` (ECDSA P-256 öz-imzalı TLS HTTPS/WSS, QR `fp=` 64-hex SHA-256 sertifika parmak izi sabitleme, saf `libc` `/dev/uinput`), `boru-kopru`, `boru-kopru-overlay` (`dlopen` `libgtk4-layer-shell.so.0`).
- **10 Saf Bash Sistem Betiği:** `boru-build-ryzenadj`, `boru-compat-init`, `boru-dontpress`, `boru-idle`, `boru-lock`, `boru-ota`, `boru-session`, `boru-shot`, `boru-stage-pwsh`, `boru-theme`.
- **Quickshell v2.0 Panelleri:** `TopBar`, `LeftPanel`, `FastTerminal` (`Super+Space`, `Tab` ile klasör kilitleme), `BoruDrop` (`Super+V`), `NotificationPopup` / `NotificationDrawer` (DND + `boru-dnd` senkronu).
- **Android BörüKöprü v2.0 (`android/boru-kopru-app`):** `versionCode = 3`, `versionName = "2.0"`, `usesCleartextTraffic="false"`, `cleartextTrafficPermitted="false"`, fail-closed DER SHA-256 sertifika parmak izi sabitleme (`https://` & `wss://`), R8 (`isMinifyEnabled = true`, `isShrinkResources = true`), `20dp` yüzen sayfa, `12dp` topuzsuz ilerleme çubuğu, S Pen desteği, SHA-256 canlı pano eşitleme.
- **Sertleştirilmiş Kurulum (`boru-kur`):** Varsayılan parola yok; kurulumda zorunlu maskeli parola (`--password-stdin` veya TTY), katı kullanıcı/hostname doğrulaması, şifreli `sudoers` (`%wheel ALL=(ALL:ALL) ALL`), `~/.config/wayfire.ini` ve `BoruOS v2.0` systemd-boot girdisi oluşturur.

---

## Merkezi `boru` / `börü` Terminal Komut Sistemi

Tek bir çatı altında toplanmış, tam Bash otomatik tamamlama ([`etc/bash_completion.d/boru`](iso-profile/airootfs/etc/bash_completion.d/boru)) destekli, GTK4'süz ultra-hızlı Rust komut paketi:

| Komut | Açıklama |
| --- | --- |
| `boru sifre <UID\|ad>` | Kullanıcı parolası yönetimi/sıfırlama (`0`: tüm hesapların parola durum özeti, `--kilitle`, `--ac`). |
| `boru gizli [ac\|kapat\|yenile\|durum]` | **Wi-Fi ve Bluetooth radyolarını KAPATMADAN** kimlik/ağ gizleme: BT görünmezlik + rastgele takma ad, geçici hostname, NetworkManager rastgele MAC / `dhcp-send-hostname=no` / IPv6 privacy, `avahi-daemon` & `boru-koprud` durdurma, `nftables inet boru_gizli` gelen filtre (`--rotasyon <dk>`, `--dry-run`, `--json`). |
| `boru gamer [ac\|kapat\|durum] [-- komut...]` | DND + oyun modu (`turbo` AC'de / `balanced` pilde, Wayfire blur azaltma, idle engeli, `MANGOHUD=1` + `gamemoderun`). |
| `boru yayin [ac\|kapat\|durum] [--limit Mbps]` | Yayın modu: DND, idle engeli, `boru-store` otomatik güncelleme duraklatma ve `tc` indirme hız sınırı. |
| `boru hardstop [şifre] [--reboot] [--dry-run]` | Yerel C11 `libpam` parola doğrulamalı zorla kapatma / yeniden başlatma (`sync && systemctl poweroff --force --force`). |
| `boru doktor [--fix] [--json]` | Sistem arıza tespiti ve güvenli otomatik onarım. |
| `boru checkup [--json]` | Salt okunur sistem sağlık testi ve `0–100` puan kartı. |
| `boru kimlik` | ASCII kurt logolu `BoruOS v2.0` sistem kimlik kartı. |
| `boru kilit` | İzole **BörüKilit** oturum kilidini (`WlSessionLock` + PAM + BörüYüz) başlatır. |
| `boru odak [dk\|kapat\|durum]` | Bildirimleri susturup odak oturumu başlatır veya durumunu gösterir. |
| `boru pencere [liste\|expo\|scale\|alan\|blur]` | Canlı Wayfire pencere, çalışma alanı ve blur kontrolü. |
| `boru anlik [mesaj]` / `boru kurtar [liste\|geri]` | Btrfs anlık görüntü ve geri dönüş (`boru-ota`). |
| `boru kasa ...` / `boru dugum ...` | BörüVaults hesap kasaları ve BörüNode sunucu düğümleri. |
| `boru win ...` / `theme` / `power` / `drop` | BörüWin, tema (`Kum Beji` ↔ `RAL 7016`), güç profili ve BörüDrop kısayolları. |
| `boru help` | Kategorize edilmiş tam Türkçe yardım listesi. |

---

## Yerel Doğrulama & Bulut ISO Derleme

### Yerel Test & Doğrulama (Saf Rust `boru-audit`)
```bash
cargo build --manifest-path apps/Cargo.toml
cargo clippy --manifest-path apps/Cargo.toml --all-targets -- -D clippy::all -D warnings
cargo test --manifest-path apps/Cargo.toml
```
`cargo test --manifest-path apps/Cargo.toml`, tüm 14 Rust crate'inin birim testlerini ve [`apps/boru-audit`](apps/boru-audit) altındaki 7 sistem denetim paketini (`desktop_integration`, `speed`, `optimization`, `security`, `code_quality`, `glaring_issues`, `usability_and_tokens`) çalıştırır.

### Masaüstü entegrasyon testleri

BörüWeb bağlantıları aynı profilde yeni sekmede açar. `Super+B` veya `boru-web --new-tab` yeni sekme, `Super+W` veya `boru-web --new-window` yeni pencere açar. `--isolated` ayrı bir geçici profil kullanır.

Depo kökünde yukarıdaki derlemeden sonra şu testleri çalıştırabilirsiniz. Grafik testleri için Xvfb, xauth, xdotool, D-Bus, ImageMagick ve Firefox gerekir. Her test kendi geçici ev dizinini ve sanal ekranını kullanır. Ekran görüntüleri varsayılan olarak `out/` altında kalır.

```bash
bash scripts/test-gtk.sh
bash scripts/test-firefox.sh
node scripts/test-panels.mjs
```

- GTK testi 25 uygulamada pencere açılışını, kritik hataları ve iki temanın görüntü parlaklığını denetler.
- Firefox testi yerel sayfaların aynı pencerede ayrı sekmelerde açıldığını, sekme geçişlerini ve ikinci pencere kapatıldığında ilk pencerenin açık kaldığını denetler.
- Panel testi Node.js ile yerel bir Wayfire IPC soketi oluşturur. Gerçek `boru-wf-ipc` çıktısını üst ve sol panelin QML içindeki JavaScript ifadelerine verir. Canlı Wayfire oturumu ayrıca sınanmalıdır.

### GitHub Actions ISO Derlemesi ve Kararlı APK İmzalama
`main` dalına push yapıldığında veya **Build Boru OS ISO** iş akışı ([`.github/workflows/build-iso.yml`](.github/workflows/build-iso.yml)) manuel tetiklendiğinde:
1. `build-android-apk` işi **BörüKöprü v2.0** APK'sını R8 optimizasyonuyla derleyip imzalar.
   - Kalıcı güncelleme uyumu için isteğe bağlı GitHub Secrets tanımlanabilir:
     - `BORU_KEYSTORE_BASE64` (release `.keystore` dosyasının Base64 hali)
     - `BORU_KEYSTORE_PASS`
     - `BORU_KEY_ALIAS`
     - `BORU_KEY_PASS`
   - Secret tanımlı değilse iş akışı `::warning::` üretip geçici bir release anahtarı oluşturur.
2. `build-iso` işi Cargo önbelleğini yükler, 12 Rust uygulamasını release profilinde (`opt-level = 3`, `lto = "thin"`, `strip = true`) derleyip 38 çoklu-çağrı sembolik bağ ile airootfs'e yerleştirir, `boru-artcraft stage-repo` çalıştırır, `cargo clippy --all-targets -- -D clippy::all -D warnings` + `cargo test` (`boru-audit` dahil) kapısından geçer ve `mkarchiso` ile `BoruOS-x86_64-ISO` artifact'ini (SHA256SUMS ile) üretir.
