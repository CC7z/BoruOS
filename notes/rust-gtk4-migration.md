# Börü OS v2.0 uygulama geçişi

Kaynak tabanı `9d0254c`. Mevcut sekiz Rust uygulaması kendi Cargo paketlerinde kalıyor. Dosyalar, KurtGözü, Pad, Hesap, Terminal, Arşiv, Kesit ve Ayarlar aynı `boru-ui-rs` kütüphanesini kullanıyor. Terminal VTE, Ayarlar PulseAudio için C köprülerine sahip. Diğer on uygulamanın v2 kaynakları bu revizyonda yoktu.

## ISO'da çalışan hedefler

Yeni [boru-desktop](../apps/boru-desktop) paketi 17 pencere ve bir Wayland çizim katmanı derler. [Kurulum betiği](../scripts/install-desktop.sh) hazırlanan ISO ağacındaki aynı adlı Python dosyalarının yerine Rust ikililerini yerleştirir. Depodaki `iso-profile` v1 doğrulaması için korunur. Sadece bu klasörü kopyalamak v2 ikililerini kurmaz.

| Hedef | Rust + GTK4 işlevleri | Dış bileşenler veya kalan işler |
|---|---|---|
| boru-qr | Ekran, PNG pano ve dosya taraması, bağlantı açma | slurp, grim, wl-clipboard, zbarimg, BörüDrop |
| boru-sozluk | İki yönlü yerel arama, seçili metin, isteğe bağlı çevrimiçi çeviri | MyMemory yalnızca çeviri düğmesine basılınca çağrılır |
| boru-kalem | Kalem, çizgi, ok, kutu, yazı, silgi, görsel üzerine çizim, PNG/SVG | Cairo ve BörüDrop |
| boru-game | Profil, HUD ayarı, FPS, FSR, Turbo, komut satırı | MangoHud ve boru-power |
| boru-golge | Kayıt ayarları, tampon başlatma ve durdurma, klipler | Kayıt motoru boru-golged Python |
| boru-kisa | Kurallar, etkinleştirme, çalıştırma, silme, günlük | Tetikleyiciler boru-kisad Python |
| boru-kopru | Eşleştirme ve APK QR kodları, pano ayarı, paylaşım ve arşiv | Ağ protokolü boru-koprud Python. Fiziksel Android testi gerekli |
| boru-kopru-overlay | Wayland katmanı, basınçlı çizim, silgi, geri alma, sayfa takibi | İsteğe bağlı takip Hyprland ve grim kullanır. Görüntü şeridi bellekte işlenir |
| boru-hosgeldin | İlk açılış işareti, güç, telefon, yüz ve uygulama kısayolları | Waydroid, boru-power ve diğer uygulamalar |
| boru-sounds | Ana ses, uygulama sesleri, mikrofon filtresi ve odak ayarları | pactl, PipeWire, Python lofi hizmeti. Özel klasör editörü eksik |
| boru-yedek | Saklama ayarları, görüntü oluşturma, geri dönüş ve silme onayı | boru-ota, Btrfs ve polkit. Zamanlama dosyasını kaydetmek tek başına zamanlayıcı başlatmaz |
| boru-nabiz | CPU ve RAM ölçümleri, süreç, disk, ağ ve port görünümleri | Gelişmiş yönetim v1 |
| boru-serv | Kullanıcı kapsamında sunucu planı, başlatma, durum, günlük, durdurma | boru-node Python. Tünel ve webhook yönetimi v1 |
| boru-case | Kasa oluşturma ve başlatma, çevrimdışı seçim, Windows ortam ve dizinleri | boru-vault ve boru-win Python. Gelişmiş profil yönetimi v1 |
| boru-apps | Kütüphane arama, özel kayıt ekleme, HUD ve Turbo seçimi | Tarama, başlatma ve gelişmiş düzenleme v1 |
| boru-store | Oyun ve paket arama, Pacman ve Flatpak işlemleri, bakım ve Proton sorguları | Katalog, arka plan hizmeti, gelişmiş yönetim ve diğer kaynaklar v1 |
| boru-face | Kamera listesi, kayıt ve doğrulama ekranı | OpenCV motoru, komut satırı ve PAM yardımcısı Python |
| boru-kur | Disk listesi ve tam disk veya çift önyükleme plan önizlemesi | Plan üretici ve gerçek kurulum sihirbazı v1. Hedef sihirbazda yeniden seçilir |

Yedi uyumluluk dosyası ISO'da `/usr/local/lib/boru-v1/` altında tutulur. Bunlar Apps, Store, Face, Kur, Nabız, Case ve Serv'dir. PAM yardımcısı doğrudan Face Python modülünü yükler. Python çalışma zamanı, boru_ui ve boru_store henüz kaldırılamaz. Diğer komut satırı yardımcıları, sistem hizmetleri, Quickshell ve Android bu geçişin dışında kalır.

## Doğrulama

```sh
cargo build --locked --manifest-path apps/Cargo.toml -p boru-desktop
cargo test --locked --manifest-path apps/Cargo.toml
python3 scripts/verify-all.py
```

GTK4 4.14+, gtk4-layer-shell, Cairo, pkg-config ve Rust gerekir. Tüm çalışma alanı için VTE GTK4 ve libpulse geliştirme paketleri de gerekir. Yerel denemede `apps/target/debug` dizinini PATH başına ekleyin. Debug derlemesi, kurulu uyumluluk dosyaları bulunmadığında depodaki v1 kaynaklarını kullanabilir.

Rust testleri uygulama kimliklerini, ayar dosyalarını, örnek kalem verisini, oyun komutlarını ve ilk açılışı denetler. Python doğrulaması kaynak profili kontrol eder. ISO önyüklemesi, gerçek kurulum ve geri alma, PAM, ses donanımı, GPU kaydı ve telefon bağlantısı ayrıca sınanmalıdır.
