//! Unified catalog (Flathub/Flatpak, pacman core/extra/multilib, AUR, AppImage, ArtCraft,
//! F-Droid, NeoStore, Play Store, Waydroid), Proton-GE manager, and safe tar.gz extractor.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::fs::{symlink as unix_symlink, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha512};
use tar::{Archive, EntryType};

use crate::http_cache::{
    build_url_with_query, find_in_path, home_dir, http_download_file, http_get_json,
    http_get_json_cached, http_get_text, http_post_json, now_iso, proton_default_config_path,
    proton_env_dropin_path, proton_tools_dir, run_cmd_args, url_encode, validate_https_url,
    write_atomic_bytes, write_atomic_json, TempDirGuard, STORES_TTL_SECONDS,
};

const MAX_EXTRACT_BYTES: u64 = 4 * 1024 * 1024 * 1024; // 4 GiB tar-bomb guard

pub const APP_SOURCES: &[(&str, &str)] = &[
    ("all", "Tümü"),
    ("pacman", "pacman"),
    ("core", "core"),
    ("extra", "extra"),
    ("multilib", "multilib"),
    ("flatpak", "Flatpak"),
    ("aur", "AUR"),
    ("appimage", "AppImage"),
    ("artcraft", "ArtCraft"),
    ("fdroid", "F-Droid"),
    ("neostore", "NeoStore"),
    ("playstore", "Play Store"),
    ("waydroid", "Waydroid"),
];

pub const APP_CATEGORIES: &[&str] = &[
    "Tüm Kategoriler",
    "Oyun",
    "Tasarım",
    "Yaratıcı",
    "Geliştirme",
    "İnternet",
    "Medya",
    "İletişim",
    "Üretkenlik",
    "Sistem",
    "Güvenlik",
    "Araçlar",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogApp {
    pub uid: String,
    pub source: String,
    pub repo: String,
    pub repo_label: String,
    pub id: String,
    pub name: String,
    pub summary: String,
    pub description: String,
    pub platform: String,
    pub platform_family: String,
    pub category: String,
    pub version: String,
    pub developer: String,
    pub license: String,
    pub size_text: String,
    pub rating: String,
    pub verified: bool,
    pub icon_url: String,
    pub icon_name: String,
    pub homepage: String,
    pub store_url: String,
    pub apk_url: String,
    pub github_repo: String,
    pub remote: String,
    pub installed: bool,
    pub can_auto_maintain: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArtCraftApp {
    pub slug: String,
    pub name: String,
    pub category: String,
    pub desktop_categories: String,
    pub summary: String,
    pub repo: String,
    pub binary: String,
    pub desktop_id: String,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub install_source: String,
    #[serde(default)]
    pub binary_path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProtonRelease {
    pub tag_name: String,
    pub name: String,
    pub published_at: String,
    pub download_url: String,
    pub size: u64,
    pub checksum_url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstalledProton {
    pub name: String,
    pub path: String,
    pub is_default: bool,
    pub has_proton_bin: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DefaultProtonConfig {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub proton_path: String,
    #[serde(default)]
    pub updated_at: String,
}

struct CuratedSeed {
    id: &'static str,
    name: &'static str,
    source: &'static str,
    repo: &'static str,
    category: &'static str,
    developer: &'static str,
    license: &'static str,
    icon_name: &'static str,
    icon_url: &'static str,
    github_repo: &'static str,
    description: &'static str,
}

const CURATED_APPS: &[CuratedSeed] = &[
    // pacman core
    CuratedSeed {
        id: "btrfs-progs",
        name: "Btrfs Progs",
        source: "pacman",
        repo: "core",
        category: "Sistem",
        developer: "Btrfs Projesi",
        license: "GPL-2.0",
        icon_name: "drive-harddisk",
        icon_url: "",
        github_repo: "",
        description: "Börü OS atomik geri dönüş (snapshot) ve dosya sistemi bakım araçları.",
    },
    CuratedSeed {
        id: "networkmanager",
        name: "NetworkManager",
        source: "pacman",
        repo: "core",
        category: "Sistem",
        developer: "NetworkManager",
        license: "GPL-2.0",
        icon_name: "network-wired",
        icon_url: "",
        github_repo: "",
        description: "Wi-Fi, Ethernet ve VPN bağlantılarını yöneten temel sistem servisi.",
    },
    CuratedSeed {
        id: "openssh",
        name: "OpenSSH",
        source: "pacman",
        repo: "core",
        category: "Güvenlik",
        developer: "OpenBSD",
        license: "BSD",
        icon_name: "utilities-terminal",
        icon_url: "",
        github_repo: "",
        description: "Şifreli uzak kabuk oturumu ve güvenli dosya aktarımı araçları.",
    },
    CuratedSeed {
        id: "zram-generator",
        name: "zram-generator",
        source: "pacman",
        repo: "core",
        category: "Sistem",
        developer: "systemd",
        license: "MIT",
        icon_name: "cpu",
        icon_url: "",
        github_repo: "",
        description: "Hızlı sıkıştırılmış RAM takas alanı oluşturan systemd üreticisi.",
    },
    // pacman extra
    CuratedSeed {
        id: "lutris",
        name: "Lutris",
        source: "pacman",
        repo: "extra",
        category: "Oyun",
        developer: "Lutris Team",
        license: "GPL-3.0",
        icon_name: "lutris",
        icon_url: "",
        github_repo: "",
        description: "GOG, EA, Ubisoft ve yerel oyunlar için açık kaynak Linux başlatıcı yöneticisi.",
    },
    CuratedSeed {
        id: "obs-studio",
        name: "OBS Studio",
        source: "pacman",
        repo: "extra",
        category: "Medya",
        developer: "OBS Project",
        license: "GPL-2.0",
        icon_name: "com.obsproject.Studio",
        icon_url: "",
        github_repo: "",
        description: "PipeWire ve Wayland destekli profesyonel ekran kaydı ve canlı yayın stüdyosu.",
    },
    CuratedSeed {
        id: "blender",
        name: "Blender",
        source: "pacman",
        repo: "extra",
        category: "Tasarım",
        developer: "Blender Foundation",
        license: "GPL-3.0",
        icon_name: "blender",
        icon_url: "",
        github_repo: "",
        description: "Üç boyutlu modelleme, heykel, animasyon, render ve VFX üretim paketi.",
    },
    CuratedSeed {
        id: "gimp",
        name: "GIMP",
        source: "pacman",
        repo: "extra",
        category: "Tasarım",
        developer: "GIMP Team",
        license: "GPL-3.0",
        icon_name: "gimp",
        icon_url: "",
        github_repo: "",
        description: "Açık kaynak, katmanlı piksel tabanlı görsel ve fotoğraf düzenleme stüdyosu.",
    },
    CuratedSeed {
        id: "krita",
        name: "Krita",
        source: "pacman",
        repo: "extra",
        category: "Tasarım",
        developer: "Krita Foundation",
        license: "GPL-3.0",
        icon_name: "krita",
        icon_url: "",
        github_repo: "",
        description: "Dijital çizim, konsept sanat ve grafik tablet odaklı boyama uygulaması.",
    },
    CuratedSeed {
        id: "godot",
        name: "Godot Engine",
        source: "pacman",
        repo: "extra",
        category: "Geliştirme",
        developer: "Godot Foundation",
        license: "MIT",
        icon_name: "godot",
        icon_url: "",
        github_repo: "",
        description: "2B ve 3B oyun geliştirme için hafif, açık kaynak modern oyun motoru.",
    },
    CuratedSeed {
        id: "vlc",
        name: "VLC Media Player",
        source: "pacman",
        repo: "extra",
        category: "Medya",
        developer: "VideoLAN",
        license: "GPL-2.0",
        icon_name: "vlc",
        icon_url: "",
        github_repo: "",
        description: "Her tür video ve ses biçimini ek kodek olmadan oynatan evrensel oynatıcı.",
    },
    CuratedSeed {
        id: "firefox",
        name: "Firefox (Gecko)",
        source: "pacman",
        repo: "extra",
        category: "İnternet",
        developer: "Mozilla",
        license: "MPL-2.0",
        icon_name: "firefox",
        icon_url: "",
        github_repo: "",
        description: "Börü OS Gecko tabanlı, gizlilik odaklı hızlı masaüstü web tarayıcısı.",
    },
    CuratedSeed {
        id: "neovim",
        name: "Neovim",
        source: "pacman",
        repo: "extra",
        category: "Geliştirme",
        developer: "Neovim Contributors",
        license: "Apache-2.0",
        icon_name: "nvim",
        icon_url: "",
        github_repo: "",
        description: "Lua genişletmeli, LSP uyumlu yüksek hızlı modern kod düzenleyici.",
    },
    CuratedSeed {
        id: "btop",
        name: "btop++",
        source: "pacman",
        repo: "extra",
        category: "Sistem",
        developer: "aristocratos",
        license: "Apache-2.0",
        icon_name: "utilities-system-monitor",
        icon_url: "",
        github_repo: "",
        description: "İşlemci, bellek, disk, ağ ve GPU kaynaklarını gösteren sistem monitörü.",
    },
    // pacman multilib (Steam / Wine / Gaming stack)
    CuratedSeed {
        id: "steam",
        name: "Steam",
        source: "pacman",
        repo: "multilib",
        category: "Oyun",
        developer: "Valve Corporation",
        license: "Özel",
        icon_name: "steam",
        icon_url: "",
        github_repo: "",
        description: "Proton uyumlu PC oyun istemcisi. BörüVault çoklu hesap kasalarıyla sorunsuz çalışır.",
    },
    CuratedSeed {
        id: "wine",
        name: "Wine",
        source: "pacman",
        repo: "multilib",
        category: "Oyun",
        developer: "WineHQ",
        license: "LGPL-2.1",
        icon_name: "wine",
        icon_url: "",
        github_repo: "",
        description: "Windows uygulama ve oyunlarını Linux üzerinde doğrudan çalıştırma katmanı.",
    },
    CuratedSeed {
        id: "gamemode",
        name: "GameMode",
        source: "pacman",
        repo: "multilib",
        category: "Oyun",
        developer: "Feral Interactive",
        license: "BSD",
        icon_name: "applications-games",
        icon_url: "",
        github_repo: "",
        description: "Oyun çalışırken CPU/GPU ve G/Ç zamanlayıcısını otomatik hızlandıran servis.",
    },
    CuratedSeed {
        id: "mangohud",
        name: "MangoHud",
        source: "pacman",
        repo: "multilib",
        category: "Oyun",
        developer: "flightlessmango",
        license: "MIT",
        icon_name: "utilities-system-monitor",
        icon_url: "",
        github_repo: "",
        description: "Vulkan ve OpenGL oyunlarında FPS, kare süresi, sıcaklık ve watt göstergesi.",
    },
    CuratedSeed {
        id: "umu-launcher",
        name: "umu-launcher",
        source: "pacman",
        repo: "multilib",
        category: "Oyun",
        developer: "Open Wine Components",
        license: "GPL-3.0",
        icon_name: "boru-game",
        icon_url: "",
        github_repo: "",
        description: "Steam dışı oyunları Proton-GE çalışma ortamıyla çalıştıran birleşik başlatıcı.",
    },
    // Flatpak / Flathub
    CuratedSeed {
        id: "com.heroicgameslauncher.hgl",
        name: "Heroic Games Launcher",
        source: "flatpak",
        repo: "flathub",
        category: "Oyun",
        developer: "Heroic Games",
        license: "GPL-3.0",
        icon_name: "",
        icon_url: "https://dl.flathub.org/media/com/heroicgameslauncher/hgl/f72e711f6b7028f7f7e0d6229b9f9f31/icons/128x128/com.heroicgameslauncher.hgl.png",
        github_repo: "",
        description: "Epic Games Store, GOG ve Amazon Prime Gaming oyunlarını Linux'ta doğrudan yönetip başlatır.",
    },
    CuratedSeed {
        id: "com.usebottles.bottles",
        name: "Bottles",
        source: "flatpak",
        repo: "flathub",
        category: "Oyun",
        developer: "Bottles Developers",
        license: "GPL-3.0",
        icon_name: "",
        icon_url: "https://dl.flathub.org/media/com/usebottles/bottles/63e6c7818a0853c1b0c9bb7509d5d6b8/icons/128x128/com.usebottles.bottles.png",
        github_repo: "",
        description: "Windows yazılımları ve oyunları için izole Wine şişeleri (prefix) yönetim arayüzü.",
    },
    CuratedSeed {
        id: "com.discordapp.Discord",
        name: "Discord",
        source: "flatpak",
        repo: "flathub",
        category: "İletişim",
        developer: "Discord Inc.",
        license: "Özel",
        icon_name: "",
        icon_url: "https://dl.flathub.org/media/com/discordapp/Discord/6f4c7d9b8f36f9be3e8ab7879184323b/icons/128x128/com.discordapp.Discord.png",
        github_repo: "",
        description: "Sesli, görüntülü ve metin kanallarıyla oyuncu topluluk iletişimi.",
    },
    CuratedSeed {
        id: "org.libreoffice.LibreOffice",
        name: "LibreOffice",
        source: "flatpak",
        repo: "flathub",
        category: "Üretkenlik",
        developer: "The Document Foundation",
        license: "MPL-2.0",
        icon_name: "",
        icon_url: "https://dl.flathub.org/media/org/libreoffice/LibreOffice/e1e4cccf51f40f97a82026581c0f0e39/icons/128x128/org.libreoffice.LibreOffice.png",
        github_repo: "",
        description: "Belge, tablo ve sunumlar için eksiksiz açık kaynak ofis paketi.",
    },
    CuratedSeed {
        id: "md.obsidian.Obsidian",
        name: "Obsidian",
        source: "flatpak",
        repo: "flathub",
        category: "Üretkenlik",
        developer: "Obsidian",
        license: "Özel",
        icon_name: "",
        icon_url: "https://dl.flathub.org/media/md/obsidian/Obsidian/7d1c309b574896f6b4b092cc04a7d563/icons/128x128/md.obsidian.Obsidian.png",
        github_repo: "",
        description: "Yerel Markdown dosyaları üzerinde bağlantılı bilgi tabanı ve not yönetimi.",
    },
    CuratedSeed {
        id: "com.github.tchx84.Flatseal",
        name: "Flatseal",
        source: "flatpak",
        repo: "flathub",
        category: "Güvenlik",
        developer: "Martin Abente Lahaye",
        license: "GPL-3.0",
        icon_name: "",
        icon_url: "https://dl.flathub.org/media/com/github/tchx84.Flatseal/d0c91cb884647a876f7755e980d6df86/icons/128x128/com.github.tchx84.Flatseal.png",
        github_repo: "",
        description: "Flatpak uygulamalarının dosya, ağ ve cihaz izinlerini görsel olarak düzenler.",
    },
    CuratedSeed {
        id: "org.kde.kdenlive",
        name: "Kdenlive",
        source: "flatpak",
        repo: "flathub",
        category: "Medya",
        developer: "KDE",
        license: "GPL-3.0",
        icon_name: "",
        icon_url: "https://dl.flathub.org/media/org/kde/kdenlive/2c9798718d3e3f98b8d9a3e546644f0d/icons/128x128/org.kde.kdenlive.png",
        github_repo: "",
        description: "Çok kanallı, proxy destekli açık kaynak profesyonel video kurgu stüdyosu.",
    },
    CuratedSeed {
        id: "com.vscodium.codium",
        name: "VSCodium",
        source: "flatpak",
        repo: "flathub",
        category: "Geliştirme",
        developer: "VSCodium",
        license: "MIT",
        icon_name: "",
        icon_url: "https://dl.flathub.org/media/com/vscodium/codium/b28246be81878e97f0f5785c75a6f82f/icons/128x128/com.vscodium.codium.png",
        github_repo: "",
        description: "Telemetrisiz, açık kaynak eklenti ekosistemiyle modern kod geliştirme ortamı.",
    },
    CuratedSeed {
        id: "org.localsend.localsend_app",
        name: "LocalSend",
        source: "flatpak",
        repo: "flathub",
        category: "Araçlar",
        developer: "Tien Do Nam",
        license: "MIT",
        icon_name: "",
        icon_url: "https://dl.flathub.org/media/org/localsend/localsend_app/9cf07c3917b54a83b1b3e96eb81c59be/icons/128x128/org.localsend.localsend_app.png",
        github_repo: "",
        description: "Yerel ağ üzerinden şifreli, internet gerektirmeyen çapraz platform dosya paylaşımı.",
    },
    // AUR
    CuratedSeed {
        id: "paru-bin",
        name: "Paru (AUR Yardımcısı)",
        source: "aur",
        repo: "aur",
        category: "Sistem",
        developer: "Morganamilo",
        license: "GPL-3.0",
        icon_name: "system-software-install",
        icon_url: "",
        github_repo: "Morganamilo/paru",
        description: "Rust ile yazılmış hızlı, güvenli ve inceleme destekli Arch AUR paket yardımcısı.",
    },
    CuratedSeed {
        id: "protonup-qt-bin",
        name: "ProtonUp-Qt (AUR)",
        source: "aur",
        repo: "aur",
        category: "Oyun",
        developer: "DavidoTek",
        license: "GPL-3.0",
        icon_name: "applications-games",
        icon_url: "",
        github_repo: "DavidoTek/ProtonUp-Qt",
        description: "Steam, Lutris ve Heroic için GE-Proton ve Wine-GE uyumluluk katmanı yöneticisi.",
    },
    CuratedSeed {
        id: "heroic-games-launcher-bin",
        name: "Heroic Games Launcher (AUR)",
        source: "aur",
        repo: "aur",
        category: "Oyun",
        developer: "Heroic Games",
        license: "GPL-3.0",
        icon_name: "applications-games",
        icon_url: "",
        github_repo: "Heroic-Games-Launcher/HeroicGamesLauncher",
        description: "Epic Games, GOG ve Amazon Prime Gaming için yerel Arch AUR paketi.",
    },
    CuratedSeed {
        id: "waydroid-script-git",
        name: "Waydroid Extras Script",
        source: "aur",
        repo: "aur",
        category: "Sistem",
        developer: "casualsnek",
        license: "GPL-3.0",
        icon_name: "phone",
        icon_url: "",
        github_repo: "casualsnek/waydroid_script",
        description: "Waydroid Android konteyneri için libhoudini/libndk ve eklenti yönetim aracı.",
    },
    // AppImage
    CuratedSeed {
        id: "appimagelauncher",
        name: "AppImage Entegrasyonu",
        source: "appimage",
        repo: "appimage",
        category: "Araçlar",
        developer: "AppImage Community",
        license: "MIT",
        icon_name: "application-x-executable",
        icon_url: "",
        github_repo: "TheAssassin/AppImageLauncher",
        description: "Taşınabilir Linux AppImage paketlerini masaüstü menüsüne ve ~/Applications dizinine entegre eder.",
    },
    CuratedSeed {
        id: "prismlauncher-appimage",
        name: "Prism Launcher (AppImage)",
        source: "appimage",
        repo: "appimage",
        category: "Oyun",
        developer: "PrismLauncher",
        license: "GPL-3.0",
        icon_name: "applications-games",
        icon_url: "",
        github_repo: "PrismLauncher/PrismLauncher",
        description: "Çoklu profil ve mod paketi destekli açık kaynak Minecraft başlatıcısı (AppImage).",
    },
    // F-Droid / NeoStore / Play Store (Waydroid Android)
    CuratedSeed {
        id: "org.fdroid.fdroid",
        name: "F-Droid",
        source: "fdroid",
        repo: "fdroid",
        category: "Araçlar",
        developer: "F-Droid Limited",
        license: "GPL-3.0",
        icon_name: "",
        icon_url: "https://f-droid.org/repo/org.fdroid.fdroid/en-US/icon.png",
        github_repo: "",
        description: "Android için özgür ve açık kaynak yazılım deposu istemcisi.",
    },
    CuratedSeed {
        id: "com.termux",
        name: "Termux",
        source: "fdroid",
        repo: "fdroid",
        category: "Geliştirme",
        developer: "Fredrik Fornwall",
        license: "GPL-3.0",
        icon_name: "",
        icon_url: "https://f-droid.org/repo/com.termux/en-US/icon.png",
        github_repo: "",
        description: "Android içinde tam Linux paket ortamı sunan uçbirim emülatörü.",
    },
    CuratedSeed {
        id: "com.machiav3lli.fdroid",
        name: "NeoStore",
        source: "neostore",
        repo: "neostore",
        category: "Araçlar",
        developer: "NeoApplications",
        license: "GPL-3.0",
        icon_name: "",
        icon_url: "https://apt.izzysoft.de/fdroid/repo/com.machiav3lli.fdroid/en-US/icon.png",
        github_repo: "NeoApplications/Neo-Store",
        description: "F-Droid ve IzzyOnDroid depolarını tek hızlı arayüzde birleştiren modern Android mağazası.",
    },
    CuratedSeed {
        id: "com.aurora.store",
        name: "Aurora Store",
        source: "neostore",
        repo: "neostore",
        category: "Araçlar",
        developer: "Aurora OSS",
        license: "GPL-3.0",
        icon_name: "",
        icon_url: "https://apt.izzysoft.de/fdroid/repo/com.aurora.store/en-US/icon.png",
        github_repo: "",
        description: "Google Play Store uygulamalarını anonim oturumla indiren açık kaynak istemci.",
    },
    CuratedSeed {
        id: "org.telegram.messenger",
        name: "Telegram (Android)",
        source: "playstore",
        repo: "playstore",
        category: "İletişim",
        developer: "Telegram FZ-LLC",
        license: "GPL-2.0",
        icon_name: "",
        icon_url: "",
        github_repo: "",
        description: "Waydroid üzerinde hızlı bulut eşitlemeli mesajlaşma ve kanal istemcisi.",
    },
];

const EMBEDDED_ARTCRAFT_REGISTRY: &str = r#"{
  "schema_version": "2.0",
  "suite": "ArtCraft Native Creative Suite",
  "apps": [
    {"slug": "photocraft", "name": "PhotoCraft", "category": "Görsel & Piksel", "desktop_categories": "Graphics;RasterGraphics;Photography;", "summary": "Katmanlı piksel ve PSD/PSB uyumlu yerel Rust görüntü düzenleyici.", "repo": "storytold/photocraft", "binary": "photocraft", "desktop_id": "ai.storyteller.photocraft.desktop"},
    {"slug": "vectorcraft", "name": "VectorCraft", "category": "Vektör & Tasarım", "desktop_categories": "Graphics;VectorGraphics;2DGraphics;", "summary": "Saf Rust tabanlı hassas vektör çizim ve tipografi stüdyosu.", "repo": "storytold/vectorcraft", "binary": "vectorcraft", "desktop_id": "ai.storyteller.vectorcraft.desktop"},
    {"slug": "filmcraft", "name": "FilmCraft", "category": "Video & Hareket", "desktop_categories": "AudioVideo;Video;AudioVideoEditing;", "summary": "Zaman çizelgesi ve renk düzeltme odaklı yerel doğrusal olmayan video kurgu aracı.", "repo": "storytold/filmcraft", "binary": "filmcraft", "desktop_id": "ai.storyteller.filmcraft.desktop"},
    {"slug": "lightcraft", "name": "LightCraft", "category": "Görsel & Piksel", "desktop_categories": "Graphics;Photography;RasterGraphics;", "summary": "Yıkıcı olmayan RAW fotoğraf geliştirme ve kütüphane yöneticisi.", "repo": "storytold/lightcraft", "binary": "lightcraft", "desktop_id": "ai.storyteller.lightcraft.desktop"},
    {"slug": "pdfcraft", "name": "PdfCraft", "category": "Belge & Ofis", "desktop_categories": "Office;Viewer;Publishing;", "summary": "PDF okuma, sayfa düzenleme, birleştirme, bölme ve güvenlik tezgâhı.", "repo": "storytold/pdfcraft", "binary": "pdfcraft", "desktop_id": "ai.storyteller.pdfcraft.desktop"},
    {"slug": "effectcraft", "name": "EffectCraft", "category": "Video & Hareket", "desktop_categories": "AudioVideo;Video;Graphics;", "summary": "Katman tabanlı hareketli grafikler ve görsel efekt kompozitörü.", "repo": "storytold/effectcraft", "binary": "effectcraft", "desktop_id": "ai.storyteller.effectcraft.desktop"},
    {"slug": "anicraft", "name": "AniCraft", "category": "Video & Hareket", "desktop_categories": "Graphics;2DGraphics;AudioVideo;", "summary": "Sahne, kare ve eğrilerle 2B vektör animasyon üretim ortamı.", "repo": "storytold/anicraft", "binary": "anicraft", "desktop_id": "ai.storyteller.anicraft.desktop"},
    {"slug": "designcraft", "name": "DesignCraft", "category": "Vektör & Tasarım", "desktop_categories": "Graphics;Publishing;Office;", "summary": "Dergi, kitap ve baskı odaklı çok sütunlu sayfa mizanpaj aracı.", "repo": "storytold/designcraft", "binary": "designcraft", "desktop_id": "ai.storyteller.designcraft.desktop"},
    {"slug": "figcraft", "name": "FigCraft", "category": "Vektör & Tasarım", "desktop_categories": "Graphics;Development;Design;", "summary": "Arayüz tasarımı, bileşen sistemleri ve etkileşimli prototipleme aracı.", "repo": "storytold/figcraft", "binary": "figcraft", "desktop_id": "ai.storyteller.figcraft.desktop"},
    {"slug": "texturecraft", "name": "TextureCraft", "category": "3D & Materyal", "desktop_categories": "Graphics;3DGraphics;", "summary": "Gerçek zamanlı 3B görüntüleyicili yüzey ve doku boyama aracı.", "repo": "storytold/texturecraft", "binary": "texturecraft", "desktop_id": "ai.storyteller.texturecraft.desktop"},
    {"slug": "materialcraft", "name": "MaterialCraft", "category": "3D & Materyal", "desktop_categories": "Graphics;3DGraphics;", "summary": "Düğüm tabanlı prosedürel PBR materyal üretim tezgâhı.", "repo": "storytold/materialcraft", "binary": "materialcraft", "desktop_id": "ai.storyteller.materialcraft.desktop"},
    {"slug": "soundcraft", "name": "SoundCraft", "category": "Ses", "desktop_categories": "AudioVideo;Audio;Music;", "summary": "Çok kanallı ses kaydı, MIDI ve miksaj odaklı dijital ses istasyonu.", "repo": "storytold/soundcraft", "binary": "soundcraft", "desktop_id": "ai.storyteller.soundcraft.desktop"},
    {"slug": "wordcraft", "name": "WordCraft", "category": "Belge & Ofis", "desktop_categories": "Office;WordProcessor;", "summary": "Hızlı, sade ve biçim kontrollü yerel kelime işlemci.", "repo": "storytold/wordcraft", "binary": "wordcraft", "desktop_id": "ai.storyteller.wordcraft.desktop"},
    {"slug": "deckcraft", "name": "DeckCraft", "category": "Belge & Ofis", "desktop_categories": "Office;Presentation;", "summary": "Vektör destekli slayt düzenleme ve sunum aracı.", "repo": "storytold/deckcraft", "binary": "deckcraft", "desktop_id": "ai.storyteller.deckcraft.desktop"},
    {"slug": "cadcraft", "name": "CADCraft", "category": "Mühendislik & Veri", "desktop_categories": "Graphics;Engineering;Science;", "summary": "Teknik çizim, mimari planlama ve ölçülendirme için CAD aracı.", "repo": "storytold/cadcraft", "binary": "cadcraft", "desktop_id": "ai.storyteller.cadcraft.desktop"},
    {"slug": "gridcraft", "name": "GridCraft", "category": "Mühendislik & Veri", "desktop_categories": "Office;Spreadsheet;", "summary": "Yüksek performanslı hesap tablosu ve veri analiz motoru.", "repo": "storytold/gridcraft", "binary": "gridcraft", "desktop_id": "ai.storyteller.gridcraft.desktop"},
    {"slug": "craft-anything", "name": "Craft Anything", "category": "Mühendislik & Veri", "desktop_categories": "Development;Utility;", "summary": "Yazılım mimarisini keşfetme ve yerel araç üretme çalışma ortamı.", "repo": "storytold/craft-anything", "binary": "craft-anything", "desktop_id": "ai.storyteller.craft-anything.desktop"}
  ]
}"#;

pub fn curated_fdroid_ids() -> BTreeSet<String> {
    CURATED_APPS
        .iter()
        .filter(|s| s.source == "fdroid")
        .map(|s| s.id.to_string())
        .collect()
}

pub fn platform_info(source: &str, repo: &str) -> (String, &'static str, &'static str) {
    match source.to_ascii_lowercase().as_str() {
        "pacman" => match repo.to_ascii_lowercase().as_str() {
            "core" => ("pacman • core".into(), "Linux x86_64", "linux"),
            "multilib" => (
                "pacman • multilib".into(),
                "Linux x86_64 / 32-bit",
                "linux",
            ),
            other => {
                let r = if other.is_empty() { "extra" } else { other };
                (format!("pacman • {r}"), "Linux x86_64", "linux")
            }
        },
        "flatpak" => ("Flatpak • Flathub".into(), "Linux (Flatpak)", "linux"),
        "aur" => ("Arch AUR".into(), "Linux x86_64 (AUR)", "linux"),
        "appimage" => ("AppImage".into(), "Linux (AppImage)", "linux"),
        "artcraft" => ("ArtCraft Suite".into(), "Linux x86_64 (Rust)", "linux"),
        "fdroid" => ("F-Droid".into(), "Android (Waydroid)", "android"),
        "neostore" => ("NeoStore".into(), "Android (Waydroid)", "android"),
        "playstore" => ("Play Store".into(), "Android (Waydroid)", "android"),
        "waydroid" => ("Waydroid".into(), "Android (Kurulu)", "android"),
        other => (other.to_string(), "Linux", "linux"),
    }
}

pub fn make_catalog_app(
    source: &str,
    repo: &str,
    id: &str,
    name: &str,
    category: &str,
    description: &str,
) -> CatalogApp {
    let src = source.trim().to_ascii_lowercase();
    let rep = if repo.trim().is_empty() {
        src.clone()
    } else {
        repo.trim().to_ascii_lowercase()
    };
    let (repo_label, default_plat, plat_family) = platform_info(&src, &rep);
    let clean_id = id.trim().to_string();
    let clean_name = if name.trim().is_empty() {
        clean_id.clone()
    } else {
        name.trim().to_string()
    };
    let desc = if description.trim().is_empty() {
        format!("{clean_name} — {repo_label} üzerinden kurulabilir {default_plat} paketi.")
    } else {
        description.trim().to_string()
    };
    let summary = if desc.chars().count() > 160 {
        let trunc: String = desc.chars().take(157).collect();
        format!("{}...", trunc.trim_end())
    } else {
        desc.clone()
    };
    let remote = if src == "flatpak" {
        "flathub".to_string()
    } else {
        rep.clone()
    };
    let can_auto_maintain = matches!(
        src.as_str(),
        "pacman" | "flatpak" | "fdroid" | "neostore" | "waydroid" | "artcraft"
    );

    CatalogApp {
        uid: format!("{src}:{clean_id}"),
        source: src,
        repo: rep,
        repo_label: repo_label.clone(),
        id: clean_id,
        name: clean_name,
        summary,
        description: desc,
        platform: default_plat.into(),
        platform_family: plat_family.into(),
        category: if category.trim().is_empty() {
            "Araçlar".into()
        } else {
            category.trim().to_string()
        },
        version: String::new(),
        developer: repo_label,
        license: String::new(),
        size_text: String::new(),
        rating: String::new(),
        verified: false,
        icon_url: String::new(),
        icon_name: String::new(),
        homepage: String::new(),
        store_url: String::new(),
        apk_url: String::new(),
        github_repo: String::new(),
        remote,
        installed: false,
        can_auto_maintain,
    }
}

pub fn artcraft_registry_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(env_dir) = env::var("BORU_ARTCRAFT_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            out.push(PathBuf::from(trimmed).join("registry.json"));
        }
    }
    out.push(PathBuf::from("/opt/artcraft/registry.json"));
    if let Ok(cwd) = env::current_dir() {
        out.push(cwd.join("iso-profile/airootfs/opt/artcraft/registry.json"));
    }
    out
}

pub fn load_artcraft_registry(override_path: Option<&Path>) -> Vec<ArtCraftApp> {
    let raw_text = override_path
        .and_then(|p| fs::read_to_string(p).ok())
        .or_else(|| {
            artcraft_registry_candidates()
                .into_iter()
                .find_map(|p| fs::read_to_string(p).ok())
        })
        .unwrap_or_else(|| EMBEDDED_ARTCRAFT_REGISTRY.to_string());

    let parsed: Value = serde_json::from_str(&raw_text)
        .or_else(|_| serde_json::from_str(EMBEDDED_ARTCRAFT_REGISTRY))
        .unwrap_or(Value::Null);
    let Some(arr) = parsed.get("apps").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let appimage_bin_dir = env::var("BORU_ARTCRAFT_BIN_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/opt/artcraft/bin"));

    let mut apps = Vec::new();
    for item in arr {
        if let Ok(mut app) = serde_json::from_value::<ArtCraftApp>(item.clone()) {
            let appimg = appimage_bin_dir.join(&app.slug);
            if appimg.is_file() {
                app.installed = true;
                app.install_source = "appimage".into();
                app.binary_path = appimg.display().to_string();
            } else if let Some(found) = find_in_path(&app.binary) {
                app.installed = true;
                app.install_source = "system".into();
                app.binary_path = found.display().to_string();
            }
            apps.push(app);
        }
    }
    apps
}

pub fn scan_local_appimages(extra_dirs: &[PathBuf]) -> Vec<CatalogApp> {
    let mut dirs = vec![
        home_dir().join("Applications"),
        home_dir().join(".local/bin"),
        PathBuf::from("/opt/artcraft/bin"),
    ];
    dirs.extend_from_slice(extra_dirs);

    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for dir in dirs {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy().to_string();
            if !fname.to_ascii_lowercase().ends_with(".appimage") {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&fname)
                .to_string();
            if !seen.insert(stem.to_ascii_lowercase()) {
                continue;
            }
            let mut app = make_catalog_app(
                "appimage",
                "appimage",
                &stem,
                &stem,
                "Araçlar",
                &format!("Yerel taşınabilir AppImage ({}).", path.display()),
            );
            app.installed = true;
            app.homepage = path.display().to_string();
            out.push(app);
        }
    }
    out
}

pub fn parse_pacman_search(output: &str) -> Vec<CatalogApp> {
    let lines: Vec<&str> = output.lines().collect();
    let mut items = Vec::new();
    let mut idx = 0;
    while idx < lines.len() {
        let header = lines[idx];
        if header.contains('/') && !header.starts_with(' ') {
            let mut desc = "";
            if idx + 1 < lines.len() && lines[idx + 1].starts_with(' ') {
                desc = lines[idx + 1].trim();
                idx += 1;
            }
            let parts: Vec<&str> = header.split_whitespace().collect();
            if let Some(repo_pkg) = parts.first() {
                if let Some((repo, pkg)) = repo_pkg.split_once('/') {
                    let ver = parts.get(1).copied().unwrap_or("");
                    let installed = header.contains("[installed");
                    let mut app = make_catalog_app("pacman", repo, pkg, pkg, "Araçlar", desc);
                    app.version = ver.to_string();
                    app.installed = installed;
                    app.store_url = format!("https://archlinux.org/packages/{repo}/x86_64/{pkg}/");
                    items.push(app);
                }
            }
        }
        idx += 1;
    }
    items
}

pub fn parse_flatpak_search(output: &str, installed_ids: &BTreeSet<String>) -> Vec<CatalogApp> {
    let mut items = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split('\t').map(|c| c.trim()).collect();
        if cols.len() < 3 {
            continue;
        }
        let name = cols[0];
        let desc = cols[1];
        let app_id = cols[2];
        let ver = cols.get(3).copied().unwrap_or("");
        let remote = cols
            .get(4)
            .and_then(|r| r.split(',').next())
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .unwrap_or("flathub");
        let mut app = make_catalog_app("flatpak", remote, app_id, name, "Araçlar", desc);
        app.version = ver.to_string();
        app.remote = remote.to_string();
        app.store_url = format!("https://flathub.org/apps/{app_id}");
        app.installed = installed_ids.contains(app_id);
        items.push(app);
    }
    items
}

pub fn parse_aur_rpc_json(data: &Value, installed_ids: &BTreeSet<String>) -> Vec<CatalogApp> {
    let Some(results) = data.get("results").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for row in results.iter().take(24) {
        let Some(obj) = row.as_object() else {
            continue;
        };
        let pkg = obj
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if pkg.is_empty() {
            continue;
        }
        let desc = obj
            .get("Description")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let ver = obj.get("Version").and_then(|v| v.as_str()).unwrap_or("");
        let maint = obj
            .get("Maintainer")
            .and_then(|v| v.as_str())
            .unwrap_or("AUR Topluluğu");
        let votes = obj.get("NumVotes").and_then(|v| v.as_u64()).unwrap_or(0);
        let homepage = obj.get("URL").and_then(|v| v.as_str()).unwrap_or("");

        let mut app = make_catalog_app("aur", "aur", pkg, pkg, "Araçlar", desc);
        app.version = ver.to_string();
        app.developer = maint.to_string();
        app.rating = if votes > 0 {
            format!("{votes} oy")
        } else {
            String::new()
        };
        app.homepage = homepage.to_string();
        app.store_url = format!("https://aur.archlinux.org/packages/{pkg}");
        app.installed = installed_ids.contains(pkg);
        items.push(app);
    }
    items
}

pub fn parse_fdroid_search(data: &Value, installed_ids: &BTreeSet<String>) -> Vec<CatalogApp> {
    let Some(apps) = data.get("apps").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for row in apps {
        let Some(obj) = row.as_object() else {
            continue;
        };
        let name = obj.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
        let summary = obj
            .get("summary")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let url = obj.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
        let icon = obj
            .get("icon")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let pkg_id = url
            .split("/packages/")
            .nth(1)
            .map(|s| s.split(['/', '?', '#']).next().unwrap_or(""))
            .unwrap_or("")
            .trim();
        if pkg_id.is_empty() {
            continue;
        }
        let mut app = make_catalog_app("fdroid", "fdroid", pkg_id, name, "Araçlar", summary);
        app.icon_url = icon.to_string();
        app.store_url = if url.is_empty() {
            format!("https://f-droid.org/packages/{pkg_id}/")
        } else {
            url.to_string()
        };
        app.installed = installed_ids.contains(pkg_id);
        items.push(app);
    }
    items
}

pub fn parse_waydroid_apps(output: &str) -> Vec<CatalogApp> {
    let mut items = Vec::new();
    let mut cur: BTreeMap<String, String> = BTreeMap::new();
    for line in output.lines().chain(std::iter::once("")) {
        let s = line.trim();
        // Waydroid may list consecutive applications without blank separators.
        if s.is_empty() || (s.starts_with("Name:") && cur.contains_key("packageName")) {
            if let Some(pkg) = cur.get("packageName").cloned() {
                if validate_pkg_id(&pkg).is_ok() {
                    let name = cur.get("Name").cloned().unwrap_or_else(|| pkg.clone());
                    let ver = cur
                        .get("Version")
                        .cloned()
                        .unwrap_or_else(|| "Android".into());
                    let desc = format!("Waydroid konteynerinde kurulu Android uygulaması ({pkg}).");
                    let mut app = make_catalog_app("waydroid", "waydroid", &pkg, &name, "Araçlar", &desc);
                    app.version = ver;
                    app.installed = true;
                    items.push(app);
                }
            }
            cur.clear();
        }
        if let Some((k, v)) = s.split_once(':') {
            cur.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    items
}

pub fn resolve_fdroid_apk(pkg_id: &str) -> Option<(u64, String)> {
    if validate_pkg_id(pkg_id).is_err() {
        return None;
    }
    let url = format!(
        "https://f-droid.org/api/v1/packages/{}",
        url_encode(pkg_id)
    );
    let data = http_get_json(&url, &[], 8).ok()?;
    if let Some(ver) = data.get("suggestedVersionCode").and_then(|v| v.as_u64()) {
        if ver > 0 {
            return Some((ver, format!("https://f-droid.org/repo/{pkg_id}_{ver}.apk")));
        }
    }
    if let Some(first) = data
        .get("packages")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
    {
        if let Some(vc) = first.get("versionCode").and_then(|v| v.as_u64()) {
            return Some((vc, format!("https://f-droid.org/repo/{pkg_id}_{vc}.apk")));
        }
    }
    None
}

fn map_flathub_category(raw_cat: &str) -> &'static str {
    let low = raw_cat.to_ascii_lowercase();
    if low.contains("game") {
        "Oyun"
    } else if low.contains("graphic") {
        "Tasarım"
    } else if low.contains("develop") {
        "Geliştirme"
    } else if low.contains("network") || low.contains("web") {
        "İnternet"
    } else if low.contains("audio") || low.contains("video") {
        "Medya"
    } else if low.contains("chat") || low.contains("communicat") {
        "İletişim"
    } else if low.contains("office") {
        "Üretkenlik"
    } else if low.contains("system") || low.contains("settings") {
        "Sistem"
    } else if low.contains("security") {
        "Güvenlik"
    } else {
        "Araçlar"
    }
}

fn fetch_flathub_apps(query: &str, installed_ids: &BTreeSet<String>) -> Vec<CatalogApp> {
    let q = query.trim();
    let data = if q.is_empty() {
        build_url_with_query(
            "https://flathub.org/api/v2/collection/popular",
            &[("page", "1"), ("per_page", "20")],
        )
        .and_then(|u| http_get_json_cached(&u, STORES_TTL_SECONDS, &[], 8, None))
    } else {
        http_post_json(
            "https://flathub.org/api/v2/search",
            &serde_json::json!({ "query": q }),
            &[],
            8,
        )
    };
    let Ok(val) = data else {
        return Vec::new();
    };
    let Some(hits) = val.get("hits").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for h in hits.iter().take(24) {
        let Some(obj) = h.as_object() else {
            continue;
        };
        let app_id = obj
            .get("app_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if app_id.is_empty() {
            continue;
        }
        let name = obj
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(app_id)
            .trim();
        let summary = obj.get("summary").and_then(|v| v.as_str()).unwrap_or("");
        let cat_raw = obj
            .get("categories")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let mut app = make_catalog_app(
            "flatpak",
            "flathub",
            app_id,
            name,
            map_flathub_category(cat_raw),
            summary,
        );
        app.developer = obj
            .get("developer_name")
            .and_then(|v| v.as_str())
            .unwrap_or("Flathub")
            .to_string();
        app.icon_url = obj
            .get("icon")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        app.verified = obj
            .get("verification_verified")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        app.store_url = format!("https://flathub.org/apps/{app_id}");
        app.installed = installed_ids.contains(app_id);
        out.push(app);
    }
    out
}

fn fetch_aur_apps(query: &str, installed_ids: &BTreeSet<String>) -> Vec<CatalogApp> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let url = format!("https://aur.archlinux.org/rpc/v5/search/{}", url_encode(q));
    match http_get_json_cached(&url, 1800, &[], 8, None) {
        Ok(data) => parse_aur_rpc_json(&data, installed_ids),
        Err(_) => Vec::new(),
    }
}

pub fn installed_pacman_set() -> BTreeSet<String> {
    if find_in_path("pacman").is_none() {
        return BTreeSet::new();
    }
    match run_cmd_args("pacman", &["-Qq".into()]) {
        Ok((0, out, _)) => out
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToOwned::to_owned)
            .collect(),
        _ => BTreeSet::new(),
    }
}

pub fn installed_flatpak_set() -> BTreeSet<String> {
    if find_in_path("flatpak").is_none() {
        return BTreeSet::new();
    }
    match run_cmd_args(
        "flatpak",
        &[
            "list".into(),
            "--app".into(),
            "--columns=application".into(),
        ],
    ) {
        Ok((0, out, _)) => out
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToOwned::to_owned)
            .collect(),
        _ => BTreeSet::new(),
    }
}

pub fn installed_waydroid_list() -> Vec<CatalogApp> {
    if find_in_path("waydroid").is_none() {
        return Vec::new();
    }
    match run_cmd_args("waydroid", &["app".into(), "list".into()]) {
        Ok((0, out, _)) if !out.trim().is_empty() => parse_waydroid_apps(&out),
        _ => Vec::new(),
    }
}

fn curated_catalog_items(
    source_filter: &str,
    pac_installed: &BTreeSet<String>,
    fp_installed: &BTreeSet<String>,
    wd_installed: &BTreeSet<String>,
) -> Vec<CatalogApp> {
    let sf = source_filter.trim().to_ascii_lowercase();
    let mut out = Vec::new();

    for seed in CURATED_APPS {
        let matches_source = match sf.as_str() {
            "" | "all" => true,
            "pacman" => seed.source == "pacman",
            "core" | "extra" | "multilib" => seed.source == "pacman" && seed.repo == sf,
            other => seed.source == other,
        };
        if !matches_source {
            continue;
        }
        let mut app = make_catalog_app(
            seed.source,
            seed.repo,
            seed.id,
            seed.name,
            seed.category,
            seed.description,
        );
        app.developer = seed.developer.into();
        app.license = seed.license.into();
        app.icon_name = seed.icon_name.into();
        app.icon_url = seed.icon_url.into();
        app.github_repo = seed.github_repo.into();
        app.installed = match seed.source {
            "pacman" | "aur" => pac_installed.contains(seed.id),
            "flatpak" => fp_installed.contains(seed.id),
            "fdroid" | "neostore" | "playstore" | "waydroid" => wd_installed.contains(seed.id),
            _ => false,
        };
        app.store_url = match seed.source {
            "pacman" => format!(
                "https://archlinux.org/packages/{}/x86_64/{}/",
                seed.repo, seed.id
            ),
            "flatpak" => format!("https://flathub.org/apps/{}", seed.id),
            "aur" => format!("https://aur.archlinux.org/packages/{}", seed.id),
            "fdroid" => format!("https://f-droid.org/packages/{}/", seed.id),
            "playstore" => {
                format!(
                    "https://play.google.com/store/apps/details?id={}&hl=tr&gl=TR",
                    seed.id
                )
            }
            _ => {
                if !seed.github_repo.is_empty() {
                    format!("https://github.com/{}/releases", seed.github_repo)
                } else {
                    String::new()
                }
            }
        };
        out.push(app);
    }

    if matches!(sf.as_str(), "" | "all" | "artcraft") {
        for ac in load_artcraft_registry(None) {
            let mut app = make_catalog_app(
                "artcraft",
                "artcraft",
                &ac.slug,
                &ac.name,
                "Yaratıcı",
                &ac.summary,
            );
            app.developer = "ArtCraft Native Suite".into();
            app.license = "Açık Kaynak".into();
            app.github_repo = ac.repo.clone();
            app.store_url = format!("https://github.com/{}/releases", ac.repo);
            app.installed = ac.installed;
            app.version = if ac.install_source.is_empty() {
                ac.category.clone()
            } else {
                format!("{} • {}", ac.category, ac.install_source)
            };
            out.push(app);
        }
    }

    if matches!(sf.as_str(), "" | "all" | "appimage") {
        out.extend(scan_local_appimages(&[]));
    }

    out
}

pub fn search_unified_packages(
    query: &str,
    source_filter: &str,
    category_filter: &str,
    allow_network: bool,
) -> Vec<CatalogApp> {
    let q = query.trim();
    let qlow = q.to_ascii_lowercase();
    let sf = source_filter.trim().to_ascii_lowercase();
    let cat_f = category_filter.trim();

    let pac_installed = installed_pacman_set();
    let fp_installed = installed_flatpak_set();
    let wd_apps = installed_waydroid_list();
    let wd_installed: BTreeSet<String> = wd_apps.iter().map(|a| a.id.clone()).collect();

    let mut results: Vec<CatalogApp> = Vec::new();
    let mut seen_uids: BTreeSet<String> = BTreeSet::new();
    let mut push_unique = |batch: Vec<CatalogApp>| {
        for app in batch {
            if seen_uids.insert(app.uid.clone()) {
                results.push(app);
            }
        }
    };

    if q.is_empty() {
        push_unique(curated_catalog_items(
            &sf,
            &pac_installed,
            &fp_installed,
            &wd_installed,
        ));
        if matches!(sf.as_str(), "" | "all" | "flatpak") && allow_network {
            push_unique(fetch_flathub_apps("", &fp_installed));
        }
        if matches!(sf.as_str(), "" | "all" | "waydroid") {
            push_unique(wd_apps);
        }
    } else {
        // Local pacman search if available
        if matches!(sf.as_str(), "" | "all" | "pacman" | "core" | "extra" | "multilib")
            && find_in_path("pacman").is_some()
        {
            if let Ok((0, out, _)) = run_cmd_args("pacman", &["-Ss".into(), q.to_string()]) {
                let mut parsed = parse_pacman_search(&out);
                if matches!(sf.as_str(), "core" | "extra" | "multilib") {
                    parsed.retain(|p| p.repo == sf);
                }
                parsed.truncate(30);
                push_unique(parsed);
            }
        }

        // Local flatpak search + live Flathub
        if matches!(sf.as_str(), "" | "all" | "flatpak") {
            if find_in_path("flatpak").is_some() {
                if let Ok((0, out, _)) = run_cmd_args(
                    "flatpak",
                    &[
                        "search".into(),
                        "--columns=name,description,application,version,remotes".into(),
                        q.to_string(),
                    ],
                ) {
                    let mut parsed = parse_flatpak_search(&out, &fp_installed);
                    parsed.truncate(20);
                    push_unique(parsed);
                }
            }
            if allow_network {
                push_unique(fetch_flathub_apps(q, &fp_installed));
            }
        }

        // Live AUR RPC search
        if matches!(sf.as_str(), "" | "all" | "aur") && allow_network {
            push_unique(fetch_aur_apps(q, &pac_installed));
        }

        // Live F-Droid search
        if matches!(sf.as_str(), "" | "all" | "fdroid") && allow_network {
            if let Ok(url) =
                build_url_with_query("https://search.f-droid.org/api/search_apps", &[("q", q)])
            {
                if let Ok(val) = http_get_json(&url, &[], 8) {
                    push_unique(parse_fdroid_search(&val, &wd_installed));
                }
            }
        }

        // Always match curated catalog (including ArtCraft, AppImage, Steam/Wine/Waydroid)
        let curated = curated_catalog_items(&sf, &pac_installed, &fp_installed, &wd_installed)
            .into_iter()
            .filter(|a| {
                format!("{} {} {} {} {}", a.name, a.id, a.description, a.category, a.repo_label)
                    .to_ascii_lowercase()
                    .contains(&qlow)
            })
            .collect();
        push_unique(curated);

        if matches!(sf.as_str(), "" | "all" | "waydroid") {
            let matching_wd = wd_apps
                .into_iter()
                .filter(|a| {
                    format!("{} {}", a.name, a.id)
                        .to_ascii_lowercase()
                        .contains(&qlow)
                })
                .collect();
            push_unique(matching_wd);
        }
    }

    if !cat_f.is_empty() && cat_f != "Tüm Kategoriler" {
        results.retain(|a| {
            a.category.eq_ignore_ascii_case(cat_f)
                || (cat_f == "Yaratıcı" && (a.source == "artcraft" || a.category == "Tasarım"))
        });
    }

    results
}

pub fn validate_pkg_id(pkg_id: &str) -> Result<String, String> {
    let trimmed = pkg_id.trim();
    if trimmed.is_empty() || trimmed.len() > 160 {
        return Err("Geçersiz paket kimliği uzunluğu.".into());
    }
    if trimmed.starts_with('-') || trimmed.contains("..") {
        return Err(format!("Güvensiz paket kimliği reddedildi: {trimmed}"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-' | '@' | ':'))
    {
        return Err(format!("Paket kimliğinde geçersiz karakter: {trimmed}"));
    }
    Ok(trimmed.to_string())
}

pub fn build_pkg_action_cmd(
    source: &str,
    action: &str,
    pkg_id: &str,
    remote: &str,
) -> Result<Vec<String>, String> {
    let clean_pkg = validate_pkg_id(pkg_id)?;
    let src = source.trim().to_ascii_lowercase();
    let act = action.trim().to_ascii_lowercase();
    let clean_remote = if remote.trim().is_empty() {
        "flathub".to_string()
    } else {
        validate_pkg_id(remote)?
    };

    match src.as_str() {
        "pacman" | "core" | "extra" | "multilib" => {
            let mut base = match act.as_str() {
                "install" => vec!["pacman".into(), "-S".into(), "--noconfirm".into(), clean_pkg],
                "remove" => vec![
                    "pacman".into(),
                    "-Rns".into(),
                    "--noconfirm".into(),
                    clean_pkg,
                ],
                _ => return Err(format!("pacman için geçersiz eylem: {act}")),
            };
            if !is_root_uid() {
                if find_in_path("pkexec").is_some() {
                    base.insert(0, "pkexec".into());
                } else if find_in_path("sudo").is_some() {
                    base.insert(0, "-n".into());
                    base.insert(0, "sudo".into());
                }
            }
            Ok(base)
        }
        "aur" => {
            let helper = if find_in_path("paru").is_some() {
                "paru"
            } else if find_in_path("yay").is_some() {
                "yay"
            } else {
                return Err("AUR işlemleri için paru veya yay kurulu değil.".into());
            };
            match act.as_str() {
                "install" => Ok(vec![
                    helper.into(),
                    "-S".into(),
                    "--noconfirm".into(),
                    clean_pkg,
                ]),
                "remove" => Ok(vec![
                    helper.into(),
                    "-Rns".into(),
                    "--noconfirm".into(),
                    clean_pkg,
                ]),
                _ => Err(format!("AUR için geçersiz eylem: {act}")),
            }
        }
        "flatpak" => match act.as_str() {
            "install" => Ok(vec![
                "flatpak".into(),
                "install".into(),
                "-y".into(),
                clean_remote,
                clean_pkg,
            ]),
            "launch" => Ok(vec!["flatpak".into(), "run".into(), clean_pkg]),
            "remove" => Ok(vec![
                "flatpak".into(),
                "uninstall".into(),
                "-y".into(),
                clean_pkg,
            ]),
            _ => Err(format!("Flatpak için geçersiz eylem: {act}")),
        },
        "artcraft" => match act.as_str() {
            "install" => Ok(vec!["boru-artcraft".into(), "install".into(), clean_pkg]),
            "remove" => Ok(vec!["boru-artcraft".into(), "remove".into(), clean_pkg]),
            "launch" => Ok(vec!["boru-artcraft".into(), "launch".into(), clean_pkg]),
            _ => Err(format!("ArtCraft için geçersiz eylem: {act}")),
        },
        "waydroid" | "fdroid" | "neostore" | "playstore" => match act.as_str() {
            "install" => Ok(vec![
                "waydroid".into(),
                "app".into(),
                "install".into(),
                clean_pkg,
            ]),
            "launch" => Ok(vec![
                "waydroid".into(),
                "app".into(),
                "launch".into(),
                clean_pkg,
            ]),
            "remove" => Ok(vec![
                "waydroid".into(),
                "app".into(),
                "remove".into(),
                clean_pkg,
            ]),
            _ => Err(format!("Waydroid için geçersiz eylem: {act}")),
        },
        _ => Err(format!("Bilinmeyen paket kaynağı: {source}")),
    }
}

pub fn execute_app_action(item: &CatalogApp, action: &str) -> Result<String, String> {
    let act = action.trim().to_ascii_lowercase();
    if item.source == "appimage" && act == "launch" && !item.homepage.is_empty() {
        let path = Path::new(&item.homepage);
        if path.is_file() {
            boru_ui_rs::spawn_detached(&item.homepage, &[], None)?;
            return Ok(format!("{} başlatıldı.", item.name));
        }
    }

    let cmd = build_pkg_action_cmd(&item.source, &act, &item.id, &item.remote)?;
    let Some((prog, args)) = cmd.split_first() else {
        return Err("Boş komut oluşturuldu.".into());
    };
    if find_in_path(prog).is_none() {
        return Err(format!("'{prog}' sistemde bulunamadı."));
    }
    if act == "launch" {
        boru_ui_rs::spawn_detached(prog, args, None)?;
        return Ok(format!("{} başlatıldı.", item.name));
    }

    let (code, stdout, stderr) = run_cmd_args(prog, args)?;
    if code == 0 {
        let verb = match act.as_str() {
            "install" => "kuruldu",
            "remove" => "kaldırıldı",
            _ => "tamamlandı",
        };
        Ok(format!("{} {verb}.", item.name))
    } else {
        let detail = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .or_else(|| stdout.lines().rev().find(|l| !l.trim().is_empty()))
            .unwrap_or("Bilinmeyen hata");
        Err(format!("{} ({code}): {detail}", item.name))
    }
}

fn is_root_uid() -> bool {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|txt| {
            txt.lines()
                .find(|l| l.starts_with("Uid:"))
                .and_then(|l| l.split_whitespace().nth(2))
                .map(|euid| euid == "0")
        })
        .unwrap_or(false)
}

// --- Safe tar.gz Extractor (Rejects .., absolute paths, and escaping symlinks/hardlinks) ---

fn validate_archive_rel_path(path: &Path) -> Result<PathBuf, String> {
    let raw = path.to_string_lossy();
    if raw.contains('\0') {
        return Err("Arşiv girdisinde NUL baytı tespit edildi.".into());
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(format!("Mutlak arşiv yolu reddedildi: {raw}"));
    }

    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s == ".." || s.contains('/') || s.contains('\\') {
                    return Err(format!("Güvensiz yol bileşeni reddedildi: {raw}"));
                }
                clean.push(seg);
            }
            Component::ParentDir => {
                return Err(format!("Yol dışına kaçış ('..') reddedildi: {raw}"));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Mutlak yol kökü reddedildi: {raw}"));
            }
        }
    }
    Ok(clean)
}

fn validate_symlink_target_within_root(link_rel_path: &Path, target: &Path) -> Result<(), String> {
    let raw = target.to_string_lossy();
    if raw.is_empty() || raw.contains('\0') {
        return Err("Boş veya geçersiz sembolik bağ hedefi reddedildi.".into());
    }
    if target.is_absolute() || raw.starts_with('/') || raw.starts_with('\\') {
        return Err(format!("Mutlak sembolik bağ hedefi reddedildi: {raw}"));
    }

    let mut stack: Vec<String> = link_rel_path
        .parent()
        .map(|p| {
            p.components()
                .filter_map(|c| match c {
                    Component::Normal(s) => Some(s.to_string_lossy().to_string()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();

    for comp in target.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(s) => stack.push(s.to_string_lossy().to_string()),
            Component::ParentDir => {
                if stack.pop().is_none() {
                    return Err(format!(
                        "Hedef dışına kaçan sembolik bağ reddedildi: {} -> {raw}",
                        link_rel_path.display()
                    ));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Mutlak sembolik bağ hedefi reddedildi: {raw}"));
            }
        }
    }
    Ok(())
}

fn validate_hardlink_target_within_root(target: &Path) -> Result<PathBuf, String> {
    let clean = validate_archive_rel_path(target)?;
    if clean.as_os_str().is_empty() {
        return Err("Boş sabit bağ (hardlink) hedefi reddedildi.".into());
    }
    Ok(clean)
}

fn ensure_ancestors_stay_inside(dest_canon: &Path, rel: &Path) -> Result<(), String> {
    let mut cur = dest_canon.to_path_buf();
    let Some(parent) = rel.parent() else {
        return Ok(());
    };
    for comp in parent.components() {
        if let Component::Normal(seg) = comp {
            cur.push(seg);
            if let Ok(meta) = fs::symlink_metadata(&cur) {
                if meta.file_type().is_symlink() {
                    return Err(format!(
                        "Sembolik bağ dizin üzerinden yazma engellendi: {}",
                        cur.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Safely extract a `.tar.gz` archive into `dest_dir`.
/// Two-pass validation ensures zero disk writes if ANY entry attempts path traversal (`..`),
/// uses an absolute path, embeds special device nodes, or contains symlinks/hardlinks escaping `dest_dir`.
pub fn safe_extract_tar_gz(archive_path: &Path, dest_dir: &Path) -> Result<Option<PathBuf>, String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Hedef dizin oluşturulamadı ({}): {e}", dest_dir.display()))?;
    let dest_canon = fs::canonicalize(dest_dir)
        .map_err(|e| format!("Hedef dizin çözümlenemedi ({}): {e}", dest_dir.display()))?;

    // Pass 1: full pre-flight security inspection before touching disk
    let mut top_dirs: BTreeSet<String> = BTreeSet::new();
    let mut declared_symlinks: BTreeSet<PathBuf> = BTreeSet::new();
    let mut declared_files: BTreeSet<PathBuf> = BTreeSet::new();
    let mut total_size: u64 = 0;

    {
        let file = File::open(archive_path)
            .map_err(|e| format!("Arşiv açılamadı ({}): {e}", archive_path.display()))?;
        let gz = GzDecoder::new(file);
        let mut archive = Archive::new(gz);
        let entries = archive
            .entries()
            .map_err(|e| format!("Tar.gz akışı okunamadı: {e}"))?;

        for entry_res in entries {
            let entry = entry_res.map_err(|e| format!("Arşiv girdisi okunamadı: {e}"))?;
            let raw_path = entry
                .path()
                .map_err(|e| format!("Arşiv girdi yolu geçersiz: {e}"))?;
            let rel = validate_archive_rel_path(&raw_path)?;
            let etype = entry.header().entry_type();

            if rel.as_os_str().is_empty() {
                if etype == EntryType::Directory {
                    continue;
                }
                return Err("Boş arşiv dosya yolu reddedildi.".into());
            }

            // Block any entry whose ancestor was declared as a symlink inside the archive
            let mut ancestor = PathBuf::new();
            if let Some(parent) = rel.parent() {
                for comp in parent.components() {
                    if let Component::Normal(seg) = comp {
                        ancestor.push(seg);
                        if declared_symlinks.contains(&ancestor) {
                            return Err(format!(
                                "Sembolik bağ dizin üzerinden yazma reddedildi: {}",
                                rel.display()
                            ));
                        }
                    }
                }
            }

            if let Some(Component::Normal(first)) = rel.components().next() {
                top_dirs.insert(first.to_string_lossy().to_string());
            }

            match etype {
                EntryType::Regular | EntryType::Continuous => {
                    let sz = entry.header().size().unwrap_or(0);
                    total_size = total_size.saturating_add(sz);
                    if total_size > MAX_EXTRACT_BYTES {
                        return Err("Arşiv açılmış boyut sınırı (4 GiB) aşıldı.".into());
                    }
                    declared_files.insert(rel);
                }
                EntryType::Directory => {}
                EntryType::Symlink => {
                    let link_name = entry
                        .link_name()
                        .map_err(|e| format!("Sembolik bağ okunamadı: {e}"))?
                        .ok_or_else(|| "Hedefsiz sembolik bağ reddedildi.".to_string())?;
                    validate_symlink_target_within_root(&rel, &link_name)?;
                    declared_symlinks.insert(rel);
                }
                EntryType::Link => {
                    let link_name = entry
                        .link_name()
                        .map_err(|e| format!("Sabit bağ (hardlink) okunamadı: {e}"))?
                        .ok_or_else(|| "Hedefsiz sabit bağ reddedildi.".to_string())?;
                    let clean_target = validate_hardlink_target_within_root(&link_name)?;
                    if declared_symlinks.contains(&clean_target) {
                        return Err(format!(
                            "Sembolik bağa yönlenen sabit bağ reddedildi: {}",
                            clean_target.display()
                        ));
                    }
                    declared_files.insert(rel);
                }
                other => {
                    return Err(format!(
                        "Desteklenmeyen/güvensiz tar girdi türü reddedildi: {other:?}"
                    ));
                }
            }
        }
    }

    // Pass 2: validated extraction into dest_canon
    let file = File::open(archive_path)
        .map_err(|e| format!("Arşiv yeniden açılamadı: {e}"))?;
    let gz = GzDecoder::new(file);
    let mut archive = Archive::new(gz);
    let entries = archive
        .entries()
        .map_err(|e| format!("Tar.gz akışı açılamadı: {e}"))?;

    let mut extracted_bytes: u64 = 0;

    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| format!("Arşiv girdisi okunamadı: {e}"))?;
        let raw_path = entry
            .path()
            .map_err(|e| format!("Arşiv yolu okunamadı: {e}"))?
            .into_owned();
        let rel = validate_archive_rel_path(&raw_path)?;
        let etype = entry.header().entry_type();
        if rel.as_os_str().is_empty() {
            continue;
        }

        ensure_ancestors_stay_inside(&dest_canon, &rel)?;
        let target = dest_canon.join(&rel);
        let raw_mode = entry.header().mode().unwrap_or(0o644) & 0o777;

        match etype {
            EntryType::Directory => {
                fs::create_dir_all(&target)
                    .map_err(|e| format!("Dizin oluşturulamadı ({}): {e}", target.display()))?;
                #[cfg(unix)]
                {
                    let _ = fs::set_permissions(&target, fs::Permissions::from_mode(raw_mode | 0o700));
                }
            }
            EntryType::Regular | EntryType::Continuous => {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|e| {
                        format!("Üst dizin oluşturulamadı ({}): {e}", parent.display())
                    })?;
                }
                if let Ok(meta) = fs::symlink_metadata(&target) {
                    if meta.file_type().is_symlink() {
                        return Err(format!(
                            "Mevcut sembolik bağ üzerine yazma engellendi: {}",
                            target.display()
                        ));
                    }
                }
                let mut out_file = File::create(&target)
                    .map_err(|e| format!("Dosya oluşturulamadı ({}): {e}", target.display()))?;
                let copied = io::copy(&mut entry, &mut out_file)
                    .map_err(|e| format!("Dosya çıkarılamadı ({}): {e}", target.display()))?;
                extracted_bytes = extracted_bytes.saturating_add(copied);
                if extracted_bytes > MAX_EXTRACT_BYTES {
                    return Err("Arşiv çıkarma boyut sınırı aşıldı.".into());
                }
                #[cfg(unix)]
                {
                    let _ = fs::set_permissions(&target, fs::Permissions::from_mode(raw_mode));
                }
            }
            EntryType::Symlink => {
                let link_name = entry
                    .link_name()
                    .map_err(|e| format!("Sembolik bağ okunamadı: {e}"))?
                    .ok_or_else(|| "Hedefsiz sembolik bağ.".to_string())?
                    .into_owned();
                validate_symlink_target_within_root(&rel, &link_name)?;
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("Üst dizin oluşturulamadı: {e}"))?;
                }
                if fs::symlink_metadata(&target).is_ok() {
                    let _ = fs::remove_file(&target);
                }
                #[cfg(unix)]
                {
                    unix_symlink(&link_name, &target).map_err(|e| {
                        format!("Sembolik bağ oluşturulamadı ({}): {e}", target.display())
                    })?;
                }
            }
            EntryType::Link => {
                let link_name = entry
                    .link_name()
                    .map_err(|e| format!("Sabit bağ okunamadı: {e}"))?
                    .ok_or_else(|| "Hedefsiz sabit bağ.".to_string())?
                    .into_owned();
                let clean_link_rel = validate_hardlink_target_within_root(&link_name)?;
                let hard_target = dest_canon.join(&clean_link_rel);
                let hard_canon = fs::canonicalize(&hard_target).map_err(|e| {
                    format!(
                        "Sabit bağ hedefi bulunamadı veya çözümlenemedi ({}): {e}",
                        clean_link_rel.display()
                    )
                })?;
                if !hard_canon.starts_with(&dest_canon) {
                    return Err(format!(
                        "Hedef dışına kaçan sabit bağ engellendi: {}",
                        hard_canon.display()
                    ));
                }
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("Üst dizin oluşturulamadı: {e}"))?;
                }
                if fs::symlink_metadata(&target).is_ok() {
                    let _ = fs::remove_file(&target);
                }
                fs::hard_link(&hard_canon, &target).map_err(|e| {
                    format!("Sabit bağ oluşturulamadı ({}): {e}", target.display())
                })?;
            }
            _ => {}
        }
    }

    if top_dirs.len() == 1 {
        if let Some(single) = top_dirs.into_iter().next() {
            let cand = dest_canon.join(single);
            if cand.is_dir() {
                return Ok(Some(cand));
            }
        }
    }
    Ok(None)
}

// --- Proton-GE & umu-launcher Version Manager ---

pub fn load_default_proton(config_path: Option<&Path>) -> DefaultProtonConfig {
    let fp = config_path
        .map(PathBuf::from)
        .unwrap_or_else(proton_default_config_path);
    fs::read_to_string(fp)
        .ok()
        .and_then(|raw| serde_json::from_str::<DefaultProtonConfig>(&raw).ok())
        .unwrap_or_default()
}

pub fn list_installed_protons(
    tools_dir: Option<&Path>,
    config_path: Option<&Path>,
) -> Vec<InstalledProton> {
    let tdir = tools_dir
        .map(PathBuf::from)
        .unwrap_or_else(proton_tools_dir);
    let cfg = load_default_proton(config_path);
    let Ok(rd) = fs::read_dir(&tdir) else {
        return Vec::new();
    };

    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort_by(|a, b| b.file_name().cmp(&a.file_name()));

    let mut items = Vec::new();
    for entry in entries {
        if !entry.is_dir() {
            continue;
        }
        let name = entry
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if name.is_empty() {
            continue;
        }
        let has_proton_bin = entry.join("proton").exists();
        let is_proton = has_proton_bin
            || entry.join("compatibilitytool.vdf").exists()
            || name.to_ascii_lowercase().contains("proton");
        if !is_proton {
            continue;
        }
        let path_str = entry.display().to_string();
        let is_default = name == cfg.name || path_str == cfg.proton_path;
        items.push(InstalledProton {
            name,
            path: path_str,
            is_default,
            has_proton_bin,
        });
    }
    items
}

pub fn parse_proton_ge_releases(raw_releases: &Value) -> Vec<ProtonRelease> {
    let Some(arr) = raw_releases.as_array() else {
        return Vec::new();
    };
    let mut releases = Vec::new();
    for rel in arr {
        let Some(obj) = rel.as_object() else {
            continue;
        };
        if obj.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let tag = obj
            .get("tag_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if tag.is_empty() {
            continue;
        }
        let mut tar_url = String::new();
        let mut tar_size = 0u64;
        let mut sha_url = String::new();
        if let Some(assets) = obj.get("assets").and_then(|v| v.as_array()) {
            for asset in assets {
                let aname = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let dl = asset
                    .get("browser_download_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if aname.ends_with(".tar.gz") && validate_https_url(dl).is_ok() {
                    tar_url = dl.to_string();
                    tar_size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                } else if aname.ends_with(".sha512sum") && validate_https_url(dl).is_ok() {
                    sha_url = dl.to_string();
                }
            }
        }
        if tar_url.is_empty() {
            continue;
        }
        let published_at: String = obj
            .get("published_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(10)
            .collect();
        let name = obj
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(tag)
            .to_string();
        releases.push(ProtonRelease {
            tag_name: tag.to_string(),
            name,
            published_at,
            download_url: tar_url,
            size: tar_size,
            checksum_url: sha_url,
        });
    }
    releases
}

pub fn fetch_proton_ge_releases(limit: usize) -> Result<Vec<ProtonRelease>, String> {
    let lim = limit.clamp(1, 30).to_string();
    let url = build_url_with_query(
        "https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases",
        &[("per_page", &lim)],
    )?;
    let data = http_get_json_cached(
        &url,
        STORES_TTL_SECONDS,
        &[("Accept", "application/vnd.github+json")],
        12,
        None,
    )?;
    Ok(parse_proton_ge_releases(&data))
}

pub fn set_default_proton(
    name: &str,
    proton_path: &Path,
    config_path: Option<&Path>,
    env_dropin_path: Option<&Path>,
) -> Result<DefaultProtonConfig, String> {
    let cfg_fp = config_path
        .map(PathBuf::from)
        .unwrap_or_else(proton_default_config_path);
    let env_fp = env_dropin_path
        .map(PathBuf::from)
        .unwrap_or_else(proton_env_dropin_path);

    let payload = DefaultProtonConfig {
        name: name.to_string(),
        proton_path: proton_path.display().to_string(),
        updated_at: now_iso(),
    };
    write_atomic_json(&cfg_fp, &payload)?;
    let dropin = format!(
        "# BörüStore varsayılan GE-Proton (umu-run uyumlu)\nPROTONPATH={}\n",
        proton_path.display()
    );
    write_atomic_bytes(&env_fp, dropin.as_bytes())?;
    Ok(payload)
}

fn sha512_file_hex(path: &Path) -> Result<String, String> {
    let mut fh = File::open(path).map_err(|e| format!("SHA-512 okuma hatası: {e}"))?;
    let mut hasher = Sha512::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = fh
            .read(&mut buf)
            .map_err(|e| format!("SHA-512 okuma hatası: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(hex)
}

pub fn install_proton_ge_release<F>(
    release: &ProtonRelease,
    tools_dir: Option<&Path>,
    mut on_progress: Option<F>,
) -> Result<(String, PathBuf), String>
where
    F: FnMut(u64, u64, &str),
{
    let tag = validate_pkg_id(&release.tag_name)?;
    let dl_url = validate_https_url(&release.download_url)?;
    let tdir = tools_dir
        .map(PathBuf::from)
        .unwrap_or_else(proton_tools_dir);
    fs::create_dir_all(&tdir)
        .map_err(|e| format!("Proton dizini oluşturulamadı ({}): {e}", tdir.display()))?;

    // Unique PID/nanosecond temp directory under std::env::temp_dir() — NO fixed /tmp paths
    let tmp_guard = TempDirGuard::new("boru-proton")?;
    let tmp_tar = tmp_guard.path().join(format!("{tag}.tar.gz"));

    http_download_file(
        &dl_url,
        &tmp_tar,
        300,
        Some(|done, total| {
            if let Some(cb) = on_progress.as_mut() {
                cb(done, total, "İndiriliyor");
            }
        }),
    )?;

    if !release.checksum_url.trim().is_empty() {
        let sha_url = validate_https_url(&release.checksum_url)?;
        if let Some(cb) = on_progress.as_mut() {
            cb(1, 1, "SHA-512 doğrulanıyor");
        }
        let sha_txt = http_get_text(&sha_url, &[], 15)?;
        let expected_hex = sha_txt
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().next())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !expected_hex.is_empty() {
            let actual_hex = sha512_file_hex(&tmp_tar)?;
            if actual_hex != expected_hex {
                return Err(format!("SHA-512 doğrulama hatası ({tag})"));
            }
        }
    }

    if let Some(cb) = on_progress.as_mut() {
        cb(1, 1, "Arşiv güvenle açılıyor");
    }
    let extracted = safe_extract_tar_gz(&tmp_tar, &tdir)?;
    let final_dir = extracted
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| tdir.join(&tag));
    Ok((format!("{tag} kuruldu -> {}", final_dir.display()), final_dir))
}

pub fn remove_installed_proton(name: &str, tools_dir: Option<&Path>) -> Result<String, String> {
    let clean_name = validate_pkg_id(name)?;
    if clean_name.contains('/') || clean_name.contains('\\') {
        return Err("Geçersiz Proton klasör adı.".into());
    }
    let tdir = tools_dir
        .map(PathBuf::from)
        .unwrap_or_else(proton_tools_dir);
    let tdir_canon = fs::canonicalize(&tdir)
        .map_err(|_| format!("Proton dizini bulunamadı: {}", tdir.display()))?;
    let target = tdir_canon.join(&clean_name);
    let target_canon = fs::canonicalize(&target)
        .map_err(|_| format!("Bulunamadı: {clean_name}"))?;
    if !target_canon.starts_with(&tdir_canon) || target_canon == tdir_canon {
        return Err("Hedef dışı Proton kaldırma yolu reddedildi.".into());
    }
    fs::remove_dir_all(&target_canon)
        .map_err(|e| format!("Kaldırılamadı ({clean_name}): {e}"))?;
    Ok(format!("Kaldırıldı: {clean_name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use tar::{Builder, Header};

    fn write_test_tar_gz(path: &Path, build_fn: impl FnOnce(&mut Builder<GzEncoder<File>>)) {
        let f = File::create(path).expect("create tar.gz");
        let enc = GzEncoder::new(f, Compression::default());
        let mut builder = Builder::new(enc);
        build_fn(&mut builder);
        let enc = builder.into_inner().expect("finish tar");
        enc.finish().expect("finish gz");
    }

    fn append_raw_entry(
        builder: &mut Builder<GzEncoder<File>>,
        raw_path: &[u8],
        etype: EntryType,
        link_name: Option<&[u8]>,
        data: &[u8],
    ) {
        let mut header = Header::new_gnu();
        header.set_entry_type(etype);
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(0);
        {
            let gnu = header.as_gnu_mut().expect("gnu header");
            gnu.name[..raw_path.len()].copy_from_slice(raw_path);
            if let Some(ln) = link_name {
                gnu.linkname[..ln.len()].copy_from_slice(ln);
            }
        }
        header.set_cksum();
        builder.append(&header, data).expect("append raw entry");
    }

    #[test]
    fn waydroid_consecutive_apps_keep_launch_identity() {
        let apps = parse_waydroid_apps(
            "Name: Bir
packageName: org.test.one
Name: İki
packageName: org.test.two
",
        );
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Bir");
        assert_eq!(apps[1].name, "İki");
        for app in apps {
            assert!(app.installed);
            let cmd = build_pkg_action_cmd(&app.source, "launch", &app.id, "").unwrap();
            assert_eq!(cmd, ["waydroid", "app", "launch", app.id.as_str()]);
        }
    }

    #[test]
    fn waydroid_skips_incomplete_or_invalid_records() {
        let data = "Name: Missing

Name: Broken
packageName: --bad

packageName: org.ok";
        let apps = parse_waydroid_apps(data);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].id, "org.ok");
    }

    #[test]
    fn safe_extract_accepts_clean_archive_with_internal_symlink() {
        let td = TempDirGuard::new("boru-tar-ok").expect("temp dir");
        let tar_path = td.path().join("clean.tar.gz");
        let dest = td.path().join("out");

        write_test_tar_gz(&tar_path, |b| {
            append_raw_entry(b, b"GE-Proton9-25/proton", EntryType::Regular, None, b"#!/bin/sh\n");
            append_raw_entry(
                b,
                b"GE-Proton9-25/files/bin/wine64",
                EntryType::Regular,
                None,
                b"ELF",
            );
            append_raw_entry(
                b,
                b"GE-Proton9-25/files/bin/wine",
                EntryType::Symlink,
                Some(b"wine64"),
                b"",
            );
        });

        let top = safe_extract_tar_gz(&tar_path, &dest)
            .expect("clean archive must succeed")
            .expect("single top dir");
        assert!(top.ends_with("GE-Proton9-25"));
        assert!(top.join("proton").is_file());
        assert!(top.join("files/bin/wine").exists());
    }

    #[test]
    fn safe_extract_rejects_parent_dir_traversal() {
        let td = TempDirGuard::new("boru-tar-dotdot").expect("temp dir");
        let tar_path = td.path().join("evil-dotdot.tar.gz");
        let dest = td.path().join("out");

        write_test_tar_gz(&tar_path, |b| {
            append_raw_entry(b, b"../escaped.txt", EntryType::Regular, None, b"pwn");
        });

        let err = safe_extract_tar_gz(&tar_path, &dest).unwrap_err();
        assert!(err.contains(".."));
        assert!(!td.path().join("escaped.txt").exists());
    }

    #[test]
    fn safe_extract_rejects_absolute_path() {
        let td = TempDirGuard::new("boru-tar-abs").expect("temp dir");
        let tar_path = td.path().join("evil-abs.tar.gz");
        let dest = td.path().join("out");

        write_test_tar_gz(&tar_path, |b| {
            append_raw_entry(b, b"/etc/boru-pwn.conf", EntryType::Regular, None, b"pwn");
        });

        let err = safe_extract_tar_gz(&tar_path, &dest).unwrap_err();
        assert!(err.contains("Mutlak"));
    }

    #[test]
    fn safe_extract_rejects_escaping_symlink_and_hardlink() {
        let td = TempDirGuard::new("boru-tar-links").expect("temp dir");
        let dest = td.path().join("out");

        // Relative symlink escaping root
        let tar_sym_rel = td.path().join("sym-rel.tar.gz");
        write_test_tar_gz(&tar_sym_rel, |b| {
            append_raw_entry(
                b,
                b"pkg/escape",
                EntryType::Symlink,
                Some(b"../../../etc/passwd"),
                b"",
            );
        });
        assert!(safe_extract_tar_gz(&tar_sym_rel, &dest).is_err());

        // Absolute symlink
        let tar_sym_abs = td.path().join("sym-abs.tar.gz");
        write_test_tar_gz(&tar_sym_abs, |b| {
            append_raw_entry(
                b,
                b"pkg/abs",
                EntryType::Symlink,
                Some(b"/etc/shadow"),
                b"",
            );
        });
        assert!(safe_extract_tar_gz(&tar_sym_abs, &dest).is_err());

        // Escaping hardlink
        let tar_hard = td.path().join("hard.tar.gz");
        write_test_tar_gz(&tar_hard, |b| {
            append_raw_entry(
                b,
                b"pkg/hard",
                EntryType::Link,
                Some(b"../../etc/passwd"),
                b"",
            );
        });
        assert!(safe_extract_tar_gz(&tar_hard, &dest).is_err());

        // Symlink dir followed by write through symlink
        let tar_symdir = td.path().join("symdir.tar.gz");
        write_test_tar_gz(&tar_symdir, |b| {
            append_raw_entry(b, b"pkg/sub", EntryType::Symlink, Some(b"."), b"");
            append_raw_entry(b, b"pkg/sub/file.txt", EntryType::Regular, None, b"x");
        });
        assert!(safe_extract_tar_gz(&tar_symdir, &dest).is_err());
    }

    #[test]
    fn catalog_parsers_handle_pacman_flatpak_aur_waydroid_and_proton() {
        let pac = parse_pacman_search("extra/blender 4.3.0-1 [installed]\n    3D creation suite\n");
        assert_eq!(pac.len(), 1);
        assert_eq!(pac[0].id, "blender");
        assert_eq!(pac[0].repo, "extra");
        assert!(pac[0].installed);

        let installed_fp: BTreeSet<String> = ["md.obsidian.Obsidian".into()].into_iter().collect();
        let fp = parse_flatpak_search(
            "Obsidian\tMarkdown knowledge base\tmd.obsidian.Obsidian\t1.7.0\tflathub\n",
            &installed_fp,
        );
        assert_eq!(fp.len(), 1);
        assert!(fp[0].installed);

        let aur_json = serde_json::json!({
            "results": [{
                "Name": "paru-bin",
                "Version": "2.0.4-1",
                "Description": "Feature packed AUR helper",
                "Maintainer": "Morganamilo",
                "NumVotes": 512,
                "URL": "https://github.com/morganamilo/paru"
            }]
        });
        let aur = parse_aur_rpc_json(&aur_json, &BTreeSet::new());
        assert_eq!(aur.len(), 1);
        assert_eq!(aur[0].source, "aur");
        assert_eq!(aur[0].id, "paru-bin");

        let wd = parse_waydroid_apps("Name: F-Droid\npackageName: org.fdroid.fdroid\nVersion: 1.21\n");
        assert_eq!(wd.len(), 1);
        assert_eq!(wd[0].id, "org.fdroid.fdroid");

        let rels_json = serde_json::json!([{
            "tag_name": "GE-Proton9-25",
            "name": "GE-Proton9-25",
            "draft": false,
            "published_at": "2026-01-15T12:00:00Z",
            "assets": [
                {"name": "GE-Proton9-25.tar.gz", "size": 450000000, "browser_download_url": "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-25/GE-Proton9-25.tar.gz"},
                {"name": "GE-Proton9-25.sha512sum", "size": 150, "browser_download_url": "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-25/GE-Proton9-25.sha512sum"}
            ]
        }]);
        let rels = parse_proton_ge_releases(&rels_json);
        assert_eq!(rels.len(), 1);
        assert_eq!(rels[0].tag_name, "GE-Proton9-25");
        assert!(!rels[0].checksum_url.is_empty());

        let artcraft = load_artcraft_registry(None);
        assert!(artcraft.len() >= 17);
        assert!(artcraft.iter().any(|a| a.slug == "photocraft"));
    }

    #[test]
    fn pkg_id_validator_blocks_injection() {
        assert!(validate_pkg_id("obs-studio").is_ok());
        assert!(validate_pkg_id("com.heroicgameslauncher.hgl").is_ok());
        assert!(validate_pkg_id("--noconfirm").is_err());
        assert!(validate_pkg_id("vim;id").is_err());
        assert!(validate_pkg_id("../etc/passwd").is_err());
    }
}
