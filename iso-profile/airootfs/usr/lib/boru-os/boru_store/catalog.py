"""Unified app catalog (pacman core/extra/multilib, Flatpak, F-Droid, NeoStore, Play Store, Waydroid) & Proton-GE."""

from __future__ import annotations

import configparser
import hashlib
import html
import json
import os
import re
import shutil
import sys
import tarfile
import tempfile
import time
import urllib.parse
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from typing import Any, Callable

from boru_ui.helpers import run_cmd

from .http_cache import (
    cache_dir,
    http_download_file,
    http_get_json,
    http_get_text,
    http_post_json,
    now_iso,
    proton_default_config_path,
    proton_env_dropin_path,
    proton_tools_dir,
)

APP_SOURCES: list[dict[str, str]] = [
    {"key": "all", "label": "Tümü"},
    {"key": "pacman", "label": "pacman"},
    {"key": "core", "label": "core"},
    {"key": "extra", "label": "extra"},
    {"key": "multilib", "label": "multilib"},
    {"key": "flatpak", "label": "Flatpak"},
    {"key": "fdroid", "label": "F-Droid"},
    {"key": "neostore", "label": "NeoStore"},
    {"key": "playstore", "label": "Play Store"},
    {"key": "waydroid", "label": "Waydroid"},
]

APP_CATEGORIES: list[str] = [
    "Tüm Kategoriler",
    "Oyun",
    "Tasarım",
    "Geliştirme",
    "İnternet",
    "Medya",
    "İletişim",
    "Üretkenlik",
    "Sistem",
    "Güvenlik",
    "Araçlar",
]

IZZY_INDEX_TTL_SECONDS = 6 * 3600

# --- Rich Curated Catalogs across pacman (core/extra/multilib), Flatpak, F-Droid, NeoStore, Play Store ---

CURATED_PACMAN_CORE: list[dict[str, Any]] = [
    {"id": "btrfs-progs", "name": "Btrfs Progs", "category": "Sistem", "icon_name": "drive-harddisk", "developer": "Btrfs Projesi", "license": "GPL-2.0", "description": "Börü OS atomik geri dönüş (snapshot) ve dosya sistemi bakım araçları."},
    {"id": "networkmanager", "name": "NetworkManager", "category": "Sistem", "icon_name": "network-wired", "developer": "NetworkManager", "license": "GPL-2.0", "description": "Wi-Fi, Ethernet ve VPN bağlantılarını yöneten temel sistem servisi."},
    {"id": "openssh", "name": "OpenSSH", "category": "Güvenlik", "icon_name": "utilities-terminal", "developer": "OpenBSD", "license": "BSD", "description": "Şifreli uzak kabuk oturumu ve güvenli dosya aktarımı araçları."},
    {"id": "curl", "name": "cURL", "category": "Geliştirme", "icon_name": "network-transmit-receive", "developer": "Daniel Stenberg", "license": "MIT", "description": "Komut satırı HTTP, HTTPS, FTP ve API veri aktarım aracı."},
    {"id": "zram-generator", "name": "zram-generator", "category": "Sistem", "icon_name": "cpu", "developer": "systemd", "license": "MIT", "description": "Hızlı sıkıştırılmış RAM takas alanı oluşturan systemd üreticisi."},
    {"id": "dosfstools", "name": "dosfstools", "category": "Araçlar", "icon_name": "drive-removable-media", "developer": "dosfstools", "license": "GPL-3.0", "description": "UEFI ESP ve FAT32 disk bölümlerini oluşturma ve onarma araçları."},
    {"id": "e2fsprogs", "name": "e2fsprogs", "category": "Sistem", "icon_name": "drive-harddisk", "developer": "Theodore Ts'o", "license": "GPL-2.0", "description": "ext2, ext3 ve ext4 dosya sistemi kontrol ve onarım yardımcı paketi."},
    {"id": "nano", "name": "GNU nano", "category": "Üretkenlik", "icon_name": "accessories-text-editor", "developer": "GNU Projesi", "license": "GPL-3.0", "description": "Hafif, hızlı ve öğrenmesi kolay uçbirim metin düzenleyici."},
]

CURATED_PACMAN_EXTRA: list[dict[str, Any]] = [
    {"id": "lutris", "name": "Lutris", "category": "Oyun", "icon_name": "lutris", "developer": "Lutris Team", "license": "GPL-3.0", "description": "GOG, EA, Ubisoft ve yerel oyunlar için açık kaynak Linux başlatıcı yöneticisi."},
    {"id": "obs-studio", "name": "OBS Studio", "category": "Medya", "icon_name": "com.obsproject.Studio", "developer": "OBS Project", "license": "GPL-2.0", "description": "PipeWire ve Wayland destekli profesyonel ekran kaydı ve canlı yayın stüdyosu."},
    {"id": "blender", "name": "Blender", "category": "Tasarım", "icon_name": "blender", "developer": "Blender Foundation", "license": "GPL-3.0", "description": "Üç boyutlu modelleme, heykel, animasyon, render ve VFX üretim paketi."},
    {"id": "gimp", "name": "GIMP", "category": "Tasarım", "icon_name": "gimp", "developer": "GIMP Team", "license": "GPL-3.0", "description": "Açık kaynak, katmanlı piksel tabanlı görsel ve fotoğraf düzenleme stüdyosu."},
    {"id": "krita", "name": "Krita", "category": "Tasarım", "icon_name": "krita", "developer": "Krita Foundation", "license": "GPL-3.0", "description": "Dijital çizim, konsept sanat ve grafik tablet odaklı boyama uygulaması."},
    {"id": "godot", "name": "Godot Engine", "category": "Geliştirme", "icon_name": "godot", "developer": "Godot Foundation", "license": "MIT", "description": "2B ve 3B oyun geliştirme için hafif, açık kaynak modern oyun motoru."},
    {"id": "vlc", "name": "VLC Media Player", "category": "Medya", "icon_name": "vlc", "developer": "VideoLAN", "license": "GPL-2.0", "description": "Her tür video ve ses biçimini ek kodek olmadan oynatan evrensel oynatıcı."},
    {"id": "firefox", "name": "Firefox (Gecko)", "category": "İnternet", "icon_name": "firefox", "developer": "Mozilla", "license": "MPL-2.0", "description": "Börü OS Gecko tabanlı, gizlilik odaklı hızlı masaüstü web tarayıcısı."},
    {"id": "mpv", "name": "mpv", "category": "Medya", "icon_name": "mpv", "developer": "mpv Projesi", "license": "GPL-2.0", "description": "Donanım hızlandırmalı, minimal ve yüksek kaliteli komut/pencere medya oynatıcı."},
    {"id": "inkscape", "name": "Inkscape", "category": "Tasarım", "icon_name": "inkscape", "developer": "Inkscape Project", "license": "GPL-2.0", "description": "SVG odaklı profesyonel vektör grafik ve ikon tasarım aracı."},
    {"id": "neovim", "name": "Neovim", "category": "Geliştirme", "icon_name": "nvim", "developer": "Neovim Contributors", "license": "Apache-2.0", "description": "Lua genişletmeli, LSP uyumlu yüksek hızlı modern kod düzenleyici."},
    {"id": "btop", "name": "btop++", "category": "Sistem", "icon_name": "utilities-system-monitor", "developer": "aristocratos", "license": "Apache-2.0", "description": "İşlemci, bellek, disk, ağ ve GPU kaynaklarını gösteren şık sistem monitörü."},
]

CURATED_PACMAN_MULTILIB: list[dict[str, Any]] = [
    {"id": "steam", "name": "Steam", "category": "Oyun", "icon_name": "steam", "developer": "Valve Corporation", "license": "Özel", "description": "Proton uyumlu PC oyun istemcisi. BörüVault çoklu hesap kasalarıyla sorunsuz çalışır."},
    {"id": "wine", "name": "Wine", "category": "Oyun", "icon_name": "wine", "developer": "WineHQ", "license": "LGPL-2.1", "description": "Windows uygulama ve oyunlarını Linux üzerinde doğrudan çalıştırma katmanı."},
    {"id": "gamemode", "name": "GameMode", "category": "Oyun", "icon_name": "applications-games", "developer": "Feral Interactive", "license": "BSD", "description": "Oyun çalışırken CPU/GPU ve G/Ç zamanlayıcısını otomatik hızlandıran servis."},
    {"id": "mangohud", "name": "MangoHud", "category": "Oyun", "icon_name": "utilities-system-monitor", "developer": "flightlessmango", "license": "MIT", "description": "Vulkan ve OpenGL oyunlarında FPS, kare süresi, sıcaklık ve watt göstergesi."},
    {"id": "lib32-mesa", "name": "lib32-mesa", "category": "Sistem", "icon_name": "video-display", "developer": "Mesa Projesi", "license": "MIT", "description": "32-bit Windows oyunları ve Steam için açık kaynak grafik sürücü katmanı."},
    {"id": "lib32-vulkan-icd-loader", "name": "lib32-vulkan-icd-loader", "category": "Oyun", "icon_name": "video-display", "developer": "Khronos Group", "license": "Apache-2.0", "description": "32-bit oyunlarda DXVK ve Vulkan donanım hızlandırma yükleyicisi."},
    {"id": "lib32-gamemode", "name": "lib32-gamemode", "category": "Oyun", "icon_name": "applications-games", "developer": "Feral Interactive", "license": "BSD", "description": "32-bit oyun ve Proton süreçleri için Feral GameMode kütüphanesi."},
    {"id": "umu-launcher", "name": "umu-launcher", "category": "Oyun", "icon_name": "boru-game", "developer": "Open Wine Components", "license": "GPL-3.0", "description": "Steam dışı oyunları Proton-GE çalışma ortamıyla çalıştıran birleşik başlatıcı."},
]

CURATED_FLATPAK: list[dict[str, Any]] = [
    {"id": "com.heroicgameslauncher.hgl", "name": "Heroic Games Launcher", "category": "Oyun", "developer": "Heroic Games", "icon_url": "https://dl.flathub.org/media/com/heroicgameslauncher/hgl/f72e711f6b7028f7f7e0d6229b9f9f31/icons/128x128/com.heroicgameslauncher.hgl.png", "description": "Epic Games Store, GOG ve Amazon Prime Gaming oyunlarını Linux'ta doğrudan yönetip başlatır."},
    {"id": "com.discordapp.Discord", "name": "Discord", "category": "İletişim", "developer": "Discord Inc.", "icon_url": "https://dl.flathub.org/media/com/discordapp/Discord/6f4c7d9b8f36f9be3e8ab7879184323b/icons/128x128/com.discordapp.Discord.png", "description": "Sesli, görüntülü ve metin kanallarıyla oyuncu topluluk iletişimi."},
    {"id": "com.usebottles.bottles", "name": "Bottles", "category": "Oyun", "developer": "Bottles Developers", "icon_url": "https://dl.flathub.org/media/com/usebottles/bottles/63e6c7818a0853c1b0c9bb7509d5d6b8/icons/128x128/com.usebottles.bottles.png", "description": "Windows yazılımları ve oyunları için izole Wine şişeleri (prefix) yönetim arayüzü."},
    {"id": "com.spotify.Client", "name": "Spotify", "category": "Medya", "developer": "Spotify AB", "icon_url": "https://dl.flathub.org/media/com/spotify/Client/73a5e724628d002f36d7198967c22577/icons/128x128/com.spotify.Client.png", "description": "Milyonlarca şarkı, çalma listesi ve podcast için resmi masaüstü akış uygulaması."},
    {"id": "org.telegram.desktop", "name": "Telegram Desktop", "category": "İletişim", "developer": "Telegram FZ-LLC", "icon_url": "https://dl.flathub.org/media/org/telegram/desktop/83d13dc0e632f8bb07c1522b44457799/icons/128x128/org.telegram.desktop.png", "description": "Hızlı, bulut tabanlı ve şifreli sohbet imkanı sunan masaüstü mesajlaşma istemcisi."},
    {"id": "org.libreoffice.LibreOffice", "name": "LibreOffice", "category": "Üretkenlik", "developer": "The Document Foundation", "icon_url": "https://dl.flathub.org/media/org/libreoffice/LibreOffice/e1e4cccf51f40f97a82026581c0f0e39/icons/128x128/org.libreoffice.LibreOffice.png", "description": "Belge, tablo ve sunumlar için eksiksiz açık kaynak ofis paketi."},
    {"id": "md.obsidian.Obsidian", "name": "Obsidian", "category": "Üretkenlik", "developer": "Obsidian", "icon_url": "https://dl.flathub.org/media/md/obsidian/Obsidian/7d1c309b574896f6b4b092cc04a7d563/icons/128x128/md.obsidian.Obsidian.png", "description": "Yerel Markdown dosyaları üzerinde bağlantılı bilgi tabanı ve not yönetimi."},
    {"id": "net.davidotek.pupgui2", "name": "ProtonUp-Qt", "category": "Oyun", "developer": "DavidoTek", "icon_url": "https://dl.flathub.org/media/net/davidotek/pupgui2/95749f2a42eb8d36f6bc7b4831f44b28/icons/128x128/net.davidotek.pupgui2.png", "description": "Steam ve Lutris için GE-Proton ve Wine-GE uyumluluk araçlarını yönetir."},
    {"id": "com.github.tchx84.Flatseal", "name": "Flatseal", "category": "Güvenlik", "developer": "Martin Abente Lahaye", "icon_url": "https://dl.flathub.org/media/com/github/tchx84.Flatseal/d0c91cb884647a876f7755e980d6df86/icons/128x128/com.github.tchx84.Flatseal.png", "description": "Flatpak uygulamalarının dosya, ağ ve cihaz izinlerini görsel olarak düzenler."},
    {"id": "org.kde.kdenlive", "name": "Kdenlive", "category": "Medya", "developer": "KDE", "icon_url": "https://dl.flathub.org/media/org/kde/kdenlive/2c9798718d3e3f98b8d9a3e546644f0d/icons/128x128/org.kde.kdenlive.png", "description": "Çok kanallı, proxy destekli açık kaynak profesyonel video kurgu stüdyosu."},
    {"id": "com.vscodium.codium", "name": "VSCodium", "category": "Geliştirme", "developer": "VSCodium", "icon_url": "https://dl.flathub.org/media/com/vscodium/codium/b28246be81878e97f0f5785c75a6f82f/icons/128x128/com.vscodium.codium.png", "description": "Telemetrisiz, açık kaynak eklenti ekosistemiyle modern kod geliştirme ortamı."},
    {"id": "org.localsend.localsend_app", "name": "LocalSend", "category": "Araçlar", "developer": "Tien Do Nam", "icon_url": "https://dl.flathub.org/media/org/localsend/localsend_app/9cf07c3917b54a83b1b3e96eb81c59be/icons/128x128/org.localsend.localsend_app.png", "description": "Yerel ağ üzerinden şifreli, internet gerektirmeyen çapraz platform dosya paylaşımı."},
]

CURATED_FDROID: list[dict[str, Any]] = [
    {"id": "org.fdroid.fdroid", "name": "F-Droid", "category": "Araçlar", "developer": "F-Droid Limited", "license": "GPL-3.0", "description": "Android için özgür ve açık kaynak yazılım deposu istemcisi."},
    {"id": "com.termux", "name": "Termux", "category": "Geliştirme", "developer": "Fredrik Fornwall", "license": "GPL-3.0", "description": "Android içinde tam Linux paket ortamı sunan uçbirim emülatörü."},
    {"id": "app.organicmaps", "name": "Organic Maps", "category": "Araçlar", "developer": "Organic Maps", "license": "Apache-2.0", "description": "Gizlilik odaklı, reklamsız çevrimdışı OpenStreetMap harita ve navigasyon."},
    {"id": "org.schabi.newpipe", "name": "NewPipe", "category": "Medya", "developer": "Team NewPipe", "license": "GPL-3.0", "description": "Hesapsız, arka plan oynatmalı ve hafif açık kaynak video oynatıcı."},
    {"id": "de.danoeh.antennapod", "name": "AntennaPod", "category": "Medya", "developer": "AntennaPod", "license": "MIT", "description": "Açık kaynak, reklamsız ve RSS tabanlı podcast oynatıcı ve yöneticisi."},
    {"id": "com.kunzisoft.keepass.libre", "name": "KeePassDX", "category": "Güvenlik", "developer": "Kunzisoft", "license": "GPL-3.0", "description": "KeePass veritabanları için modern, çevrimdışı parola kasası."},
    {"id": "org.localsend.localsend_app", "name": "LocalSend", "category": "Araçlar", "developer": "Tien Do Nam", "license": "Apache-2.0", "description": "Aynı ağdaki bilgisayar ve telefonlar arasında hızlı dosya gönderimi."},
    {"id": "org.videolan.vlc", "name": "VLC for Android", "category": "Medya", "developer": "VideoLAN", "license": "GPL-2.0", "description": "Android için tüm video ve ses biçimlerini oynatan açık kaynak oynatıcı."},
    {"id": "com.github.catfriend1.syncthingandroid", "name": "Syncthing-Fork", "category": "Üretkenlik", "developer": "Catfriend1", "license": "MPL-2.0", "description": "Bulut sunucusu olmadan cihazlar arası uçtan uca klasör eşitleme."},
    {"id": "org.fossify.gallery", "name": "Fossify Gallery", "category": "Medya", "developer": "Fossify", "license": "GPL-3.0", "description": "Reklamsız, hızlı ve çevrimdışı fotoğraf/video galeri uygulaması."},
    {"id": "net.mullvad.mullvadvpn", "name": "Mullvad VPN", "category": "Güvenlik", "developer": "Mullvad AB", "license": "GPL-3.0", "description": "Anonim hesap numaralı, yüksek gizlilik odaklı WireGuard VPN istemcisi."},
    {"id": "org.koreader.launcher.fdroid", "name": "KOReader", "category": "Üretkenlik", "developer": "KOReader Team", "license": "AGPL-3.0", "description": "PDF, EPUB ve DJVU belgeler için gelişmiş açık kaynak e-kitap okuyucu."},
]

CURATED_NEOSTORE: list[dict[str, Any]] = [
    {"id": "com.machiav3lli.fdroid", "name": "NeoStore", "category": "Araçlar", "developer": "NeoApplications", "license": "GPL-3.0", "github_repo": "NeoApplications/Neo-Store", "repo_tag": "NeoStore • GitHub", "description": "F-Droid ve IzzyOnDroid depolarını tek hızlı arayüzde birleştiren modern Android mağazası."},
    {"id": "com.aurora.store", "name": "Aurora Store", "category": "Araçlar", "developer": "Aurora OSS", "license": "GPL-3.0", "repo_tag": "NeoStore • F-Droid", "description": "Google Play Store uygulamalarını anonim oturumla indiren açık kaynak istemci."},
    {"id": "dev.imranr.obtainium", "name": "Obtainium", "category": "Araçlar", "developer": "ImranR98", "license": "GPL-3.0", "github_repo": "ImranR98/Obtainium", "repo_tag": "NeoStore • GitHub", "description": "Uygulama güncellemelerini doğrudan GitHub ve GitLab yayın sayfalarından takip eder."},
    {"id": "com.junkfood.seal", "name": "Seal", "category": "Medya", "developer": "JunkFood02", "license": "GPL-3.0", "github_repo": "JunkFood02/Seal", "repo_tag": "NeoStore • GitHub", "description": "yt-dlp tabanlı, modern arayüzlü açık kaynak video ve ses indirici."},
    {"id": "com.futo.platform.grayjay", "name": "Grayjay", "category": "Medya", "developer": "FUTO", "license": "Kaynak Erişimli", "repo_tag": "NeoStore • IzzyOnDroid", "description": "İçerik üreticilerini tek platformdan bağımsız izlemeyi sağlayan çok kaynaklı oynatıcı."},
    {"id": "app.mihon", "name": "Mihon", "category": "Medya", "developer": "Mihon Contributors", "license": "Apache-2.0", "github_repo": "mihonapp/mihon", "repo_tag": "NeoStore • GitHub", "description": "Eklenti tabanlı, açık kaynak manga ve çizgi roman okuyucu."},
    {"id": "com.celzero.bravedns", "name": "RethinkDNS", "category": "Güvenlik", "developer": "Celzero", "license": "Apache-2.0", "repo_tag": "NeoStore • IzzyOnDroid", "description": "Android için DNS engelleyici, güvenlik duvarı ve WireGuard ağ denetleyicisi."},
    {"id": "moe.shizuku.privileged.api", "name": "Shizuku", "category": "Sistem", "developer": "Rikka", "license": "Apache-2.0", "repo_tag": "NeoStore • IzzyOnDroid", "description": "Android uygulamalarının sistem API'lerine root gerektirmeden erişmesini sağlar."},
    {"id": "com.looker.droidify", "name": "Droid-ify", "category": "Araçlar", "developer": "Iamlooker", "license": "GPL-3.0", "repo_tag": "NeoStore • F-Droid", "description": "Hızlı önbellekleme ve çoklu depo destekli sade F-Droid istemcisi."},
    {"id": "com.zionhuang.music", "name": "InnerTune", "category": "Medya", "developer": "z-huang", "license": "GPL-3.0", "github_repo": "z-huang/InnerTune", "repo_tag": "NeoStore • GitHub", "description": "Çevrimdışı önbellek ve şarkı sözü destekli açık kaynak müzik istemcisi."},
    {"id": "org.breezyweather", "name": "Breezy Weather", "category": "Araçlar", "developer": "Breezy Weather", "license": "LGPL-3.0", "github_repo": "breezy-weather/breezy-weather", "repo_tag": "NeoStore • IzzyOnDroid", "description": "Açık kaynak, gizlilik dostu ve ayrıntılı hava durumu uygulaması."},
    {"id": "com.x8bit.bitwarden", "name": "Bitwarden", "category": "Güvenlik", "developer": "Bitwarden Inc.", "license": "GPL-3.0", "repo_tag": "NeoStore • IzzyOnDroid", "description": "Tüm cihazlarda eşitlenen, uçtan uca şifreli açık kaynak parola yöneticisi."},
]

CURATED_PLAYSTORE: list[dict[str, Any]] = [
    {"id": "com.whatsapp", "name": "WhatsApp Messenger", "category": "İletişim", "developer": "WhatsApp LLC", "rating": "4.3", "description": "Uçtan uca şifreli metin, sesli ve görüntülü mesajlaşma uygulaması."},
    {"id": "com.spotify.music", "name": "Spotify: Müzik ve Podcast", "category": "Medya", "developer": "Spotify AB", "rating": "4.4", "description": "Milyonlarca şarkı, çalma listesi ve podcast için akış platformu."},
    {"id": "com.google.android.youtube", "name": "YouTube", "category": "Medya", "developer": "Google LLC", "rating": "4.2", "description": "Video, canlı yayın, müzik ve eğitici içerikler için resmi uygulama."},
    {"id": "org.telegram.messenger", "name": "Telegram", "category": "İletişim", "developer": "Telegram FZ-LLC", "rating": "4.4", "description": "Hızlı bulut eşitlemeli mesajlaşma, kanallar ve büyük dosya paylaşımı."},
    {"id": "com.instagram.android", "name": "Instagram", "category": "İletişim", "developer": "Instagram", "rating": "4.1", "description": "Fotoğraf, kısa video (Reels) ve hikayeler paylaşım ağı."},
    {"id": "com.netflix.mediaclient", "name": "Netflix", "category": "Medya", "developer": "Netflix, Inc.", "rating": "4.2", "description": "Film, dizi ve belgesel içerikleri için abonelikli yayın servisi."},
    {"id": "notion.id", "name": "Notion: Notlar & Görevler", "category": "Üretkenlik", "developer": "Notion Labs, Inc.", "rating": "4.6", "description": "Çalışma alanı, veritabanı, wiki ve görev takibi için üretkenlik uygulaması."},
    {"id": "com.duolingo", "name": "Duolingo: Dil Öğrenme", "category": "Üretkenlik", "developer": "Duolingo", "rating": "4.7", "description": "Oyunlaştırılmış günlük derslerle yabancı dil öğrenme platformu."},
    {"id": "com.mojang.minecraftpe", "name": "Minecraft", "category": "Oyun", "developer": "Mojang", "rating": "4.5", "description": "Hayatta kalma ve yaratıcı modlarda sınırsız blok dünyası inşa oyunu."},
    {"id": "com.roblox.client", "name": "Roblox", "category": "Oyun", "developer": "Roblox Corporation", "rating": "4.4", "description": "Topluluk tarafından geliştirilen milyonlarca çevrimiçi 3B deneyim."},
    {"id": "com.discord", "name": "Discord", "category": "İletişim", "developer": "Discord Inc.", "rating": "4.2", "description": "Topluluk sunucuları, sesli odalar ve canlı ekran paylaşımı uygulaması."},
    {"id": "com.google.android.apps.maps", "name": "Google Haritalar", "category": "Araçlar", "developer": "Google LLC", "rating": "4.3", "description": "Gerçek zamanlı trafik, toplu taşıma ve adım adım navigasyon."},
]


def _make_uid(source: str, pkg_id: str) -> str:
    return f"{source}:{pkg_id}"


def _platform_info(source: str, repo: str = "") -> tuple[str, str, str]:
    s = source.lower()
    r = repo.lower()
    if s == "pacman":
        if r == "core":
            return "pacman • core", "Linux x86_64", "linux"
        if r == "multilib":
            return "pacman • multilib", "Linux x86_64 / 32-bit", "linux"
        return f"pacman • {r or 'extra'}", "Linux x86_64", "linux"
    if s == "flatpak":
        return "Flatpak • Flathub", "Linux (Flatpak)", "linux"
    if s == "fdroid":
        return "F-Droid", "Android (Waydroid)", "android"
    if s == "neostore":
        return "NeoStore", "Android (Waydroid)", "android"
    if s == "playstore":
        return "Play Store", "Android (Waydroid)", "android"
    if s == "waydroid":
        return "Waydroid", "Android (Kurulu)", "android"
    return source, "Linux", "linux"


def _strip_html(raw: str) -> str:
    if not raw:
        return ""
    txt = re.sub(r"<[^>]+>", " ", str(raw))
    return re.sub(r"\s+", " ", html.unescape(txt)).strip()


def _normalize_app(raw: dict[str, Any]) -> dict[str, Any]:
    src = str(raw.get("source") or "pacman").strip().lower()
    repo = str(raw.get("repo") or raw.get("remote") or src).strip().lower()
    repo_label, default_plat, plat_family = _platform_info(src, repo)
    pkg_id = str(raw.get("id") or "").strip()
    name = str(raw.get("name") or pkg_id).strip()
    desc = str(raw.get("description") or raw.get("summary") or "").strip()
    if not desc:
        desc = f"{name} — {repo_label} üzerinden kurulabilir {default_plat} paketi."
    summary = str(raw.get("summary") or desc).strip()
    if len(summary) > 160:
        summary = summary[:157].rstrip() + "..."
    return {
        "uid": _make_uid(src, pkg_id),
        "source": src,
        "repo": repo,
        "repo_label": str(raw.get("repo_tag") or repo_label),
        "id": pkg_id,
        "name": name,
        "summary": summary,
        "description": desc,
        "platform": str(raw.get("platform") or default_plat),
        "platform_family": str(raw.get("platform_family") or plat_family),
        "category": str(raw.get("category") or "Araçlar"),
        "version": str(raw.get("version") or ""),
        "developer": str(raw.get("developer") or repo_label),
        "license": str(raw.get("license") or ""),
        "size_text": str(raw.get("size_text") or ""),
        "rating": str(raw.get("rating") or ""),
        "verified": bool(raw.get("verified", False)),
        "icon_url": str(raw.get("icon_url") or ""),
        "icon_name": str(raw.get("icon_name") or ""),
        "homepage": str(raw.get("homepage") or ""),
        "store_url": str(raw.get("store_url") or ""),
        "apk_url": str(raw.get("apk_url") or ""),
        "github_repo": str(raw.get("github_repo") or ""),
        "remote": str(raw.get("remote") or ("flathub" if src == "flatpak" else repo)),
        "installed": bool(raw.get("installed", False)),
        "can_auto_maintain": src in ("pacman", "flatpak", "fdroid", "neostore", "waydroid"),
    }


def index_local_desktop_apps() -> dict[str, dict[str, str]]:
    """Map local executable/package slugs to real .desktop Name, Icon, and Comment."""
    mapping: dict[str, dict[str, str]] = {}
    dirs = [
        Path("/usr/share/applications"),
        Path.home() / ".local" / "share" / "applications",
    ]
    for d in dirs:
        if not d.is_dir():
            continue
        for fp in d.glob("*.desktop"):
            cp = configparser.ConfigParser(interpolation=None)
            try:
                cp.read(fp, encoding="utf-8")
            except Exception:
                continue
            if not cp.has_section("Desktop Entry"):
                continue
            de = cp["Desktop Entry"]
            name = de.get("Name", "").strip()
            icon = de.get("Icon", "").strip()
            comment = de.get("Comment", "").strip()
            exec_cmd = de.get("Exec", "").strip()
            exec_bin = Path(exec_cmd.split()[0]).name.lower() if exec_cmd else ""
            meta = {"name": name, "icon_name": icon, "comment": comment}
            stem = fp.stem.lower()
            for key in {stem, exec_bin, stem.split(".")[-1]}:
                if key:
                    mapping[key] = meta
    return mapping


def parse_pacman_search(output: str, desktop_index: dict[str, dict[str, str]] | None = None) -> list[dict[str, Any]]:
    didx = desktop_index if desktop_index is not None else {}
    items: list[dict[str, Any]] = []
    lines = output.splitlines()
    idx = 0
    while idx < len(lines):
        header = lines[idx]
        if "/" in header and not header.startswith(" "):
            desc = ""
            if idx + 1 < len(lines) and lines[idx + 1].startswith(" "):
                desc = lines[idx + 1].strip()
                idx += 1
            parts = header.strip().split()
            repo_pkg = parts[0]
            repo, pkg = repo_pkg.split("/", 1)
            ver = parts[1] if len(parts) > 1 else ""
            installed = "[installed" in header
            meta = didx.get(pkg.lower()) or {}
            items.append(
                _normalize_app(
                    {
                        "source": "pacman",
                        "id": pkg,
                        "name": meta.get("name") or pkg,
                        "repo": repo,
                        "remote": repo,
                        "version": ver,
                        "description": desc or meta.get("comment") or "",
                        "icon_name": meta.get("icon_name") or "",
                        "installed": installed,
                    }
                )
            )
        idx += 1
    return items


def parse_flatpak_search(output: str, installed_ids: set[str] | None = None) -> list[dict[str, Any]]:
    inst = installed_ids or set()
    items: list[dict[str, Any]] = []
    for line in output.splitlines():
        s = line.strip()
        if not s:
            continue
        cols = [c.strip() for c in s.split("\t")]
        if len(cols) < 3:
            continue
        name = cols[0]
        desc = cols[1]
        app_id = cols[2]
        ver = cols[3] if len(cols) > 3 else ""
        remote = cols[4].split(",")[0].strip() if len(cols) > 4 and cols[4] else "flathub"
        items.append(
            _normalize_app(
                {
                    "source": "flatpak",
                    "id": app_id,
                    "name": name or app_id,
                    "remote": remote,
                    "repo": remote,
                    "version": ver,
                    "description": desc,
                    "store_url": f"https://flathub.org/apps/{app_id}",
                    "installed": app_id in inst,
                }
            )
        )
    return items


def parse_waydroid_apps(output: str) -> list[dict[str, Any]]:
    items: list[dict[str, Any]] = []
    cur: dict[str, str] = {}
    for line in output.splitlines() + [""]:
        s = line.strip()
        if not s:
            if cur.get("packageName"):
                pkg = cur["packageName"]
                items.append(
                    _normalize_app(
                        {
                            "source": "waydroid",
                            "id": pkg,
                            "name": cur.get("Name") or pkg,
                            "remote": "waydroid",
                            "repo": "waydroid",
                            "version": cur.get("Version") or "Android",
                            "description": f"Waydroid konteynerinde kurulu Android uygulaması ({pkg}).",
                            "installed": True,
                        }
                    )
                )
            cur = {}
            continue
        if ":" in s:
            k, v = [x.strip() for x in s.split(":", 1)]
            cur[k] = v
    return items


def parse_fdroid_search(data: Any, installed_ids: set[str] | None = None) -> list[dict[str, Any]]:
    inst = installed_ids or set()
    apps = data.get("apps") if isinstance(data, dict) else None
    if not isinstance(apps, list):
        return []
    items: list[dict[str, Any]] = []
    for row in apps:
        if not isinstance(row, dict):
            continue
        name = str(row.get("name") or "").strip()
        summary = str(row.get("summary") or "").strip()
        url = str(row.get("url") or "").strip()
        icon = str(row.get("icon") or "").strip()
        pkg_id = ""
        m = re.search(r"/packages/([^/?#]+)", url)
        if m:
            pkg_id = m.group(1).strip()
        if not pkg_id:
            continue
        items.append(
            _normalize_app(
                {
                    "source": "fdroid",
                    "id": pkg_id,
                    "name": name or pkg_id,
                    "repo": "fdroid",
                    "category": "Araçlar",
                    "description": summary,
                    "summary": summary,
                    "icon_url": icon,
                    "store_url": url or f"https://f-droid.org/packages/{pkg_id}/",
                    "installed": pkg_id in inst,
                }
            )
        )
    return items


def parse_playstore_search_html(html_text: str, installed_ids: set[str] | None = None) -> list[dict[str, Any]]:
    inst = installed_ids or set()
    items: list[dict[str, Any]] = []
    seen: set[str] = set()
    # Extract store app anchors and nearby title/icon heuristically
    for m in re.finditer(r'href="/store/apps/details\?id=([A-Za-z0-9_.]+)"', html_text):
        pkg_id = m.group(1)
        if pkg_id in seen or "." not in pkg_id:
            continue
        seen.add(pkg_id)
        start = max(0, m.start() - 200)
        end = min(len(html_text), m.end() + 1400)
        chunk = html_text[start:end]

        icon_m = re.search(r'src="(https://play-lh\.googleusercontent\.com/[^"]+)"', chunk)
        icon_url = html.unescape(icon_m.group(1)) if icon_m else ""

        title = ""
        title_m = re.search(r'class="[^"]*DdYX5[^"]*"[^>]*>([^<]{2,80})<', chunk)
        if not title_m:
            title_m = re.search(r'aria-label="([^"]{2,80})"', chunk)
        if title_m:
            title = html.unescape(title_m.group(1)).strip()

        dev_m = re.search(r'class="[^"]*wMUdtb[^"]*"[^>]*>([^<]{2,60})<', chunk)
        developer = html.unescape(dev_m.group(1)).strip() if dev_m else "Google Play"

        rating_m = re.search(r'([0-5][.,][0-9])\s*(?:yıldız|star|★)', chunk, re.IGNORECASE)
        rating = rating_m.group(1).replace(",", ".") if rating_m else ""

        if not title:
            title = pkg_id.split(".")[-1].replace("_", " ").title()

        items.append(
            _normalize_app(
                {
                    "source": "playstore",
                    "id": pkg_id,
                    "name": title,
                    "developer": developer,
                    "rating": rating,
                    "icon_url": icon_url,
                    "description": f"Google Play Store Android uygulaması ({pkg_id}). Waydroid veya Aurora Store ile kurulabilir.",
                    "store_url": f"https://play.google.com/store/apps/details?id={pkg_id}&hl=tr&gl=TR",
                    "installed": pkg_id in inst,
                }
            )
        )
        if len(items) >= 20:
            break
    return items


def fetch_playstore_app_details(pkg_id: str) -> dict[str, Any]:
    try:
        page = http_get_text(
            "https://play.google.com/store/apps/details",
            params={"id": pkg_id, "hl": "tr", "gl": "TR"},
            timeout=8.0,
        )
        og_title = re.search(r'<meta property="og:title" content="([^"]+)"', page)
        og_desc = re.search(r'<meta property="og:description" content="([^"]+)"', page)
        og_img = re.search(r'<meta property="og:image" content="([^"]+)"', page)
        out: dict[str, Any] = {}
        if og_title:
            out["name"] = html.unescape(og_title.group(1)).replace(" - Google Play'de Uygulamalar", "").strip()
        if og_desc:
            out["description"] = html.unescape(og_desc.group(1)).strip()
        if og_img:
            out["icon_url"] = html.unescape(og_img.group(1)).strip()
        return out
    except Exception:
        return {}


def resolve_fdroid_apk(pkg_id: str) -> tuple[int | None, str | None]:
    try:
        data = http_get_json(f"https://f-droid.org/api/v1/packages/{urllib.parse.quote(pkg_id)}", timeout=8.0)
        if isinstance(data, dict):
            ver = int(data.get("suggestedVersionCode") or 0)
            if ver > 0:
                return ver, f"https://f-droid.org/repo/{pkg_id}_{ver}.apk"
            pkgs = data.get("packages") or []
            if pkgs and isinstance(pkgs[0], dict) and pkgs[0].get("versionCode"):
                vc = int(pkgs[0]["versionCode"])
                return vc, f"https://f-droid.org/repo/{pkg_id}_{vc}.apk"
    except Exception:
        pass
    return None, None


def resolve_github_apk_url(github_repo: str) -> tuple[str | None, str | None]:
    try:
        data = http_get_json(
            f"https://api.github.com/repos/{github_repo}/releases/latest",
            headers={"Accept": "application/vnd.github+json"},
            timeout=9.0,
        )
        if isinstance(data, dict):
            tag = str(data.get("tag_name") or "")
            for asset in data.get("assets") or []:
                if not isinstance(asset, dict):
                    continue
                name = str(asset.get("name") or "").lower()
                url = str(asset.get("browser_download_url") or "")
                if name.endswith(".apk") and url:
                    if any(k in name for k in ("universal", "arm64", "x86_64", "foss", "release")) or "debug" not in name:
                        return tag, url
            for asset in data.get("assets") or []:
                if isinstance(asset, dict) and str(asset.get("name") or "").lower().endswith(".apk"):
                    return tag, str(asset.get("browser_download_url") or "")
    except Exception:
        pass
    return None, None


def fetch_pacman_package_details(pkg_id: str) -> dict[str, Any]:
    if not shutil.which("pacman"):
        return {}
    rc, out, _ = run_cmd(["pacman", "-Si", pkg_id], timeout=6.0)
    if rc != 0 or not out.strip():
        return {}
    kv: dict[str, str] = {}
    last_key = ""
    for line in out.splitlines():
        if ":" in line and not line.startswith(" "):
            k, v = line.split(":", 1)
            last_key = k.strip().lower()
            kv[last_key] = v.strip()
        elif last_key and line.startswith(" "):
            kv[last_key] = (kv[last_key] + " " + line.strip()).strip()
    return {
        "repo": kv.get("repository", ""),
        "version": kv.get("version", ""),
        "description": kv.get("description", ""),
        "homepage": kv.get("url", ""),
        "license": kv.get("licenses", ""),
        "developer": kv.get("packager", ""),
        "size_text": kv.get("installed size", "") or kv.get("download size", ""),
    }


def _fetch_arch_packages_online(query: str, repo_filter: str = "all", installed_ids: set[str] | None = None) -> list[dict[str, Any]]:
    inst = installed_ids or set()
    params: dict[str, Any] = {"q": query.strip()} if query.strip() else {"sort": "-last_update"}
    repo_map = {"core": "Core", "extra": "Extra", "multilib": "Multilib"}
    if repo_filter in repo_map:
        params["repo"] = repo_map[repo_filter]
    else:
        params["repo"] = ["Core", "Extra", "Multilib"]
    try:
        # Handle list param cleanly with urllib if requests unavailable
        url = "https://archlinux.org/packages/search/json/"
        if isinstance(params.get("repo"), list):
            qs = urllib.parse.urlencode([(k, v) for k, val in params.items() for v in (val if isinstance(val, list) else [val])])
            url = f"{url}?{qs}"
            data = http_get_json(url, timeout=8.0)
        else:
            data = http_get_json(url, params=params, timeout=8.0)
        results = data.get("results") if isinstance(data, dict) else None
        if not isinstance(results, list):
            return []
        items: list[dict[str, Any]] = []
        for row in results[:24]:
            if not isinstance(row, dict):
                continue
            pkg = str(row.get("pkgname") or "").strip()
            repo = str(row.get("repo") or "extra").lower()
            if not pkg:
                continue
            ver = f"{row.get('pkgver', '')}-{row.get('pkgrel', '')}".strip("-")
            sz = int(row.get("installed_size") or row.get("compressed_size") or 0)
            sz_txt = f"{sz / (1024 * 1024):.1f} MB" if sz >= 1024 * 1024 else (f"{sz // 1024} KB" if sz else "")
            items.append(
                _normalize_app(
                    {
                        "source": "pacman",
                        "id": pkg,
                        "name": pkg,
                        "repo": repo,
                        "remote": repo,
                        "version": ver,
                        "description": str(row.get("pkgdesc") or ""),
                        "developer": ", ".join(str(x) for x in (row.get("maintainers") or [])[:2]),
                        "license": ", ".join(str(x) for x in (row.get("licenses") or [])[:2]),
                        "homepage": str(row.get("url") or ""),
                        "store_url": f"https://archlinux.org/packages/{repo}/x86_64/{pkg}/",
                        "size_text": sz_txt,
                        "installed": pkg in inst,
                    }
                )
            )
        return items
    except Exception:
        return []


def _fetch_flathub_apps(query: str, installed_ids: set[str] | None = None) -> list[dict[str, Any]]:
    inst = installed_ids or set()
    items: list[dict[str, Any]] = []
    try:
        if query.strip():
            data = http_post_json(
                "https://flathub.org/api/v2/search",
                payload={"query": query.strip()},
                timeout=8.0,
            )
        else:
            data = http_get_json(
                "https://flathub.org/api/v2/collection/popular",
                params={"page": 1, "per_page": 20},
                timeout=8.0,
            )
        hits = data.get("hits") if isinstance(data, dict) else None
        if not isinstance(hits, list):
            return []
        for h in hits[:24]:
            if not isinstance(h, dict):
                continue
            app_id = str(h.get("app_id") or "").strip()
            name = str(h.get("name") or app_id).strip()
            if not app_id:
                continue
            cats = h.get("categories") or []
            cat_tr = _map_flathub_category(str(cats[0]) if cats else "")
            items.append(
                _normalize_app(
                    {
                        "source": "flatpak",
                        "id": app_id,
                        "name": name,
                        "repo": "flathub",
                        "remote": "flathub",
                        "category": cat_tr,
                        "description": str(h.get("summary") or ""),
                        "developer": str(h.get("developer_name") or "Flathub"),
                        "icon_url": str(h.get("icon") or ""),
                        "verified": bool(h.get("verification_verified", False)),
                        "store_url": f"https://flathub.org/apps/{app_id}",
                        "installed": app_id in inst,
                    }
                )
            )
    except Exception:
        pass
    return items


def fetch_flathub_details(app_id: str) -> dict[str, Any]:
    try:
        d = http_get_json(f"https://flathub.org/api/v2/appstream/{urllib.parse.quote(app_id)}", timeout=8.0)
        if isinstance(d, dict):
            return {
                "name": str(d.get("name") or ""),
                "description": _strip_html(str(d.get("description") or d.get("summary") or "")),
                "developer": str(d.get("developer_name") or ""),
                "license": str(d.get("project_license") or ""),
                "icon_url": str(d.get("icon") or ""),
                "homepage": str((d.get("urls") or {}).get("homepage") or ""),
            }
    except Exception:
        pass
    return {}


def _map_flathub_category(raw_cat: str) -> str:
    low = raw_cat.lower()
    if "game" in low:
        return "Oyun"
    if "graphic" in low:
        return "Tasarım"
    if "develop" in low:
        return "Geliştirme"
    if "network" in low or "web" in low:
        return "İnternet"
    if "audio" in low or "video" in low:
        return "Medya"
    if "chat" in low or "communicat" in low:
        return "İletişim"
    if "office" in low:
        return "Üretkenlik"
    if "system" in low or "settings" in low:
        return "Sistem"
    if "security" in low:
        return "Güvenlik"
    return "Araçlar"


def _fetch_fdroid_apps(query: str, installed_ids: set[str] | None = None) -> list[dict[str, Any]]:
    inst = installed_ids or set()
    q = query.strip()
    if q:
        try:
            data = http_get_json(
                "https://search.f-droid.org/api/search_apps",
                params={"q": q},
                timeout=8.0,
            )
            parsed = parse_fdroid_search(data, inst)
            if parsed:
                return parsed[:24]
        except Exception:
            pass
    out = []
    qlow = q.lower()
    for row in CURATED_FDROID:
        if qlow and qlow not in f"{row['name']} {row['id']} {row['description']} {row['category']}".lower():
            continue
        item = dict(row)
        item["source"] = "fdroid"
        item["repo"] = "fdroid"
        item["icon_url"] = f"https://f-droid.org/repo/{row['id']}/en-US/icon.png"
        item["store_url"] = f"https://f-droid.org/packages/{row['id']}/"
        item["installed"] = row["id"] in inst
        out.append(_normalize_app(item))
    return out


def _fetch_izzyondroid_search(query: str, installed_ids: set[str] | None = None) -> list[dict[str, Any]]:
    """Query cached IzzyOnDroid repository index (NeoStore's primary companion repo)."""
    inst = installed_ids or set()
    qlow = query.strip().lower()
    if not qlow:
        return []
    cpath = cache_dir() / "izzyondroid-index.json"
    now = time.time()
    index_data: dict[str, Any] | None = None
    if cpath.is_file():
        try:
            cached = json.loads(cpath.read_text(encoding="utf-8"))
            if isinstance(cached, dict) and (now - float(cached.get("ts") or 0)) < IZZY_INDEX_TTL_SECONDS:
                index_data = cached
        except (OSError, json.JSONDecodeError):
            pass
    if index_data is None:
        return []

    out: list[dict[str, Any]] = []
    for app in index_data.get("apps") or []:
        if not isinstance(app, dict):
            continue
        pkg_id = str(app.get("id") or "")
        name = str(app.get("name") or pkg_id)
        desc = str(app.get("summary") or "")
        if qlow in name.lower() or qlow in pkg_id.lower() or qlow in desc.lower():
            out.append(
                _normalize_app(
                    {
                        "source": "neostore",
                        "id": pkg_id,
                        "name": name,
                        "repo": "izzyondroid",
                        "repo_tag": "NeoStore • IzzyOnDroid",
                        "developer": str(app.get("developer") or "IzzyOnDroid"),
                        "description": desc,
                        "icon_url": str(app.get("icon_url") or ""),
                        "store_url": f"https://apt.izzysoft.de/fdroid/index/apk/{pkg_id}",
                        "installed": pkg_id in inst,
                    }
                )
            )
            if len(out) >= 16:
                break
    return out


def _fetch_neostore_apps(query: str, installed_ids: set[str] | None = None) -> list[dict[str, Any]]:
    inst = installed_ids or set()
    qlow = query.strip().lower()
    out: list[dict[str, Any]] = []
    for row in CURATED_NEOSTORE:
        if qlow and qlow not in f"{row['name']} {row['id']} {row['description']} {row['category']}".lower():
            continue
        item = dict(row)
        item["source"] = "neostore"
        item["repo"] = "neostore"
        item["icon_url"] = f"https://apt.izzysoft.de/fdroid/repo/{row['id']}/en-US/icon.png"
        item["store_url"] = (
            f"https://github.com/{row['github_repo']}/releases"
            if row.get("github_repo")
            else f"https://apt.izzysoft.de/fdroid/index/apk/{row['id']}"
        )
        item["installed"] = row["id"] in inst
        out.append(_normalize_app(item))

    if qlow:
        existing = {x["id"] for x in out}
        for hit in _fetch_izzyondroid_search(query, inst):
            if hit["id"] not in existing:
                out.append(hit)
                existing.add(hit["id"])
    return out


def _fetch_playstore_apps(query: str, installed_ids: set[str] | None = None, allow_network: bool = True) -> list[dict[str, Any]]:
    inst = installed_ids or set()
    q = query.strip()
    if q and allow_network:
        try:
            page = http_get_text(
                "https://play.google.com/store/search",
                params={"q": q, "c": "apps", "hl": "tr", "gl": "TR"},
                timeout=8.0,
            )
            parsed = parse_playstore_search_html(page, inst)
            if parsed:
                return parsed[:20]
        except Exception:
            pass
    out: list[dict[str, Any]] = []
    qlow = q.lower()
    for row in CURATED_PLAYSTORE:
        if qlow and qlow not in f"{row['name']} {row['id']} {row['description']} {row['category']}".lower():
            continue
        item = dict(row)
        item["source"] = "playstore"
        item["repo"] = "playstore"
        item["store_url"] = f"https://play.google.com/store/apps/details?id={row['id']}&hl=tr&gl=TR"
        item["installed"] = row["id"] in inst
        out.append(_normalize_app(item))
    return out


def _curated_pacman_list(repo_filter: str, pac_installed: set[str], didx: dict[str, dict[str, str]]) -> list[dict[str, Any]]:
    buckets: list[tuple[str, list[dict[str, Any]]]] = []
    if repo_filter in ("all", "pacman", "core"):
        buckets.append(("core", CURATED_PACMAN_CORE))
    if repo_filter in ("all", "pacman", "extra"):
        buckets.append(("extra", CURATED_PACMAN_EXTRA))
    if repo_filter in ("all", "pacman", "multilib"):
        buckets.append(("multilib", CURATED_PACMAN_MULTILIB))
    out: list[dict[str, Any]] = []
    for repo, entries in buckets:
        for e in entries:
            meta = didx.get(e["id"].lower()) or {}
            out.append(
                _normalize_app(
                    {
                        "source": "pacman",
                        "repo": repo,
                        "remote": repo,
                        "id": e["id"],
                        "name": e["name"],
                        "category": e["category"],
                        "developer": e["developer"],
                        "license": e["license"],
                        "icon_name": meta.get("icon_name") or e.get("icon_name") or "",
                        "version": f"Arch [{repo}]",
                        "description": e["description"],
                        "store_url": f"https://archlinux.org/packages/{repo}/x86_64/{e['id']}/",
                        "installed": e["id"] in pac_installed,
                    }
                )
            )
    return out


def _installed_pacman_set() -> set[str]:
    if not shutil.which("pacman"):
        return set()
    rc, out, _ = run_cmd(["pacman", "-Qq"], timeout=6.0)
    if rc != 0:
        return set()
    return {line.strip() for line in out.splitlines() if line.strip()}


def _installed_flatpak_set() -> set[str]:
    if not shutil.which("flatpak"):
        return set()
    rc, out, _ = run_cmd(["flatpak", "list", "--app", "--columns=application"], timeout=6.0)
    if rc != 0:
        return set()
    return {line.strip() for line in out.splitlines() if line.strip()}


def _installed_waydroid_list() -> list[dict[str, Any]]:
    if not shutil.which("waydroid"):
        return []
    rc, out, _ = run_cmd(["waydroid", "app", "list"], timeout=4.0)
    if rc == 0 and out.strip():
        return parse_waydroid_apps(out)
    return []


def search_unified_packages(
    query: str = "",
    source_filter: str = "all",
    category_filter: str = "Tüm Kategoriler",
    allow_network: bool = True,
) -> list[dict[str, Any]]:
    q = query.strip()
    src_f = source_filter.strip().lower()
    cat_f = str(category_filter or "Tüm Kategoriler").strip()
    pac_installed = _installed_pacman_set()
    fp_installed = _installed_flatpak_set()
    wd_apps = _installed_waydroid_list()
    wd_installed = {a["id"] for a in wd_apps}
    didx = index_local_desktop_apps()

    results: list[dict[str, Any]] = []
    seen_uids: set[str] = set()

    def _add_all(batch: list[dict[str, Any]]) -> None:
        for it in batch:
            norm = _normalize_app(it)
            if norm["uid"] in seen_uids:
                continue
            seen_uids.add(norm["uid"])
            results.append(norm)

    want_pacman = src_f in ("all", "pacman", "core", "extra", "multilib")
    want_flatpak = src_f in ("all", "flatpak")
    want_fdroid = src_f in ("all", "fdroid")
    want_neostore = src_f in ("all", "neostore")
    want_playstore = src_f in ("all", "playstore")
    want_waydroid = src_f in ("all", "waydroid")

    if not q:
        if want_pacman:
            _add_all(_curated_pacman_list(src_f, pac_installed, didx))
        if want_flatpak:
            fp_batch = _fetch_flathub_apps("", fp_installed) if allow_network else []
            if not fp_batch:
                fp_batch = [
                    _normalize_app({**e, "source": "flatpak", "repo": "flathub", "remote": "flathub", "version": "Flathub", "store_url": f"https://flathub.org/apps/{e['id']}", "installed": e["id"] in fp_installed})
                    for e in CURATED_FLATPAK
                ]
            _add_all(fp_batch)
        if want_fdroid:
            _add_all(_fetch_fdroid_apps("", wd_installed))
        if want_neostore:
            _add_all(_fetch_neostore_apps("", wd_installed))
        if want_playstore:
            _add_all(_fetch_playstore_apps("", wd_installed, allow_network=False))
        if want_waydroid and wd_apps:
            _add_all(wd_apps)
    else:
        tasks: list[Any] = []
        if want_pacman:
            def _do_pacman() -> list[dict[str, Any]]:
                items: list[dict[str, Any]] = []
                if shutil.which("pacman"):
                    rc, out, _ = run_cmd(["pacman", "-Ss", q], timeout=10.0)
                    if rc == 0 and out.strip():
                        parsed = parse_pacman_search(out, didx)
                        if src_f in ("core", "extra", "multilib"):
                            parsed = [p for p in parsed if p["repo"] == src_f]
                        items.extend(parsed[:35])
                if not items and allow_network:
                    items.extend(_fetch_arch_packages_online(q, src_f, pac_installed))
                if not items:
                    qlow = q.lower()
                    items.extend([x for x in _curated_pacman_list(src_f, pac_installed, didx) if qlow in f"{x['name']} {x['id']} {x['description']}".lower()])
                return items
            tasks.append(_do_pacman)

        if want_flatpak:
            def _do_flatpak() -> list[dict[str, Any]]:
                items: list[dict[str, Any]] = []
                if shutil.which("flatpak"):
                    rc, out, _ = run_cmd(["flatpak", "search", "--columns=name,description,application,version,remotes", q], timeout=10.0)
                    if rc == 0 and out.strip():
                        items.extend(parse_flatpak_search(out, fp_installed)[:20])
                if allow_network:
                    existing = {x["id"] for x in items}
                    for hit in _fetch_flathub_apps(q, fp_installed):
                        if hit["id"] not in existing:
                            items.append(hit)
                            existing.add(hit["id"])
                if not items:
                    qlow = q.lower()
                    items.extend([
                        _normalize_app({**e, "source": "flatpak", "repo": "flathub", "remote": "flathub", "installed": e["id"] in fp_installed})
                        for e in CURATED_FLATPAK
                        if qlow in f"{e['name']} {e['id']} {e['description']}".lower()
                    ])
                return items
            tasks.append(_do_flatpak)

        if want_fdroid:
            tasks.append(lambda: _fetch_fdroid_apps(q, wd_installed) if allow_network else [x for x in _fetch_fdroid_apps("", wd_installed) if q.lower() in f"{x['name']} {x['id']} {x['description']}".lower()])
        if want_neostore:
            tasks.append(lambda: _fetch_neostore_apps(q, wd_installed))
        if want_playstore:
            tasks.append(lambda: _fetch_playstore_apps(q, wd_installed, allow_network=allow_network))
        if want_waydroid and wd_apps:
            tasks.append(lambda: [a for a in wd_apps if q.lower() in f"{a['name']} {a['id']}".lower()])

        with ThreadPoolExecutor(max_workers=min(6, len(tasks) or 1)) as pool:
            futs = [pool.submit(fn) for fn in tasks]
            for fut in as_completed(futs):
                try:
                    _add_all(fut.result())
                except Exception:
                    pass

    if cat_f and cat_f != "Tüm Kategoriler":
        results = [r for r in results if r.get("category") == cat_f]

    return results


def build_pkg_action_cmd(
    source: str,
    action: str,
    pkg_id: str,
    remote: str = "flathub",
) -> list[str]:
    src = source.strip().lower()
    act = action.strip().lower()
    if src in ("pacman", "core", "extra", "multilib"):
        if act == "install":
            base = ["pacman", "-S", "--noconfirm", pkg_id]
        else:
            base = ["pacman", "-Rns", "--noconfirm", pkg_id]
        if os.geteuid() != 0:
            if shutil.which("sudo"):
                return ["sudo", "-n", *base]
            if shutil.which("pkexec"):
                return ["pkexec", *base]
        return base
    if src == "flatpak":
        if act == "install":
            return ["flatpak", "install", "-y", remote or "flathub", pkg_id]
        if act == "launch":
            return ["flatpak", "run", pkg_id]
        return ["flatpak", "uninstall", "-y", pkg_id]
    if src in ("waydroid", "fdroid", "neostore", "playstore"):
        if act == "install":
            return ["waydroid", "app", "install", pkg_id]
        if act == "launch":
            return ["waydroid", "app", "launch", pkg_id]
        return ["waydroid", "app", "remove", pkg_id]
    raise ValueError(f"Bilinmeyen paket kaynağı: {source}")


def _verify_apk_file(path: Path) -> bool:
    try:
        with path.open("rb") as fh:
            return fh.read(4) == b"PK\x03\x04" and path.stat().st_size > 4096
    except OSError:
        return False


def execute_app_action(
    item: dict[str, Any],
    action: str,
    on_progress: Callable[[str], None] | None = None,
) -> tuple[bool, str]:
    """Execute install/remove/launch across pacman, Flatpak, Waydroid, F-Droid, NeoStore, and Play Store."""
    src = str(item.get("source") or "pacman").lower()
    pkg_id = str(item.get("id") or "").strip()
    act = action.strip().lower()

    if src in ("fdroid", "neostore") and act == "install":
        if not shutil.which("waydroid"):
            return False, "Waydroid kurulu değil. Android APK kurulumu için önce Waydroid katmanını başlatın."
        if on_progress:
            on_progress(f"{item['name']} için APK bağlantısı çözümleniyor...")
        apk_url = str(item.get("apk_url") or "")
        if not apk_url and src == "fdroid":
            _, apk_url = resolve_fdroid_apk(pkg_id)
        if not apk_url and item.get("github_repo"):
            _, apk_url = resolve_github_apk_url(str(item["github_repo"]))
        if not apk_url and src == "neostore":
            _, apk_url = resolve_fdroid_apk(pkg_id)
        if not apk_url:
            return False, f"{item['name']} için doğrudan APK indirme bağlantısı bulunamadı. Detaylar üzerinden mağaza sayfasını açabilirsiniz."

        try:
            with tempfile.TemporaryDirectory(prefix="boru-apk-") as td:
                dest = Path(td) / f"{pkg_id}.apk"
                if on_progress:
                    on_progress(f"{item['name']} APK indiriliyor...")
                http_download_file(apk_url, dest, timeout=180.0)
                if not _verify_apk_file(dest):
                    return False, "İndirilen dosya geçerli bir APK arşivi değil."
                if on_progress:
                    on_progress(f"Waydroid ile kuruluyor: {pkg_id}...")
                rc, out, err = run_cmd(["waydroid", "app", "install", str(dest)], timeout=180.0)
                if rc == 0:
                    return True, f"{item['name']} Waydroid içine kuruldu."
                return False, (err or out or f"Waydroid hata kodu: {rc}").strip().splitlines()[-1]
        except Exception as exc:
            return False, str(exc)

    if src == "playstore" and act == "install":
        wd_ids = {a["id"] for a in _installed_waydroid_list()}
        if shutil.which("waydroid") and ("com.android.vending" in wd_ids or "com.aurora.store" in wd_ids):
            rc, out, err = run_cmd(
                ["waydroid", "app", "intent", "android.intent.action.VIEW", f"market://details?id={pkg_id}"],
                timeout=15.0,
            )
            if rc == 0:
                return True, f"{item['name']} Waydroid mağaza istemcisinde açıldı."
            return False, (err or out or "Mağaza yönlendirmesi başarısız.").strip()
        return False, "Waydroid içinde Google Play / Aurora Store bulunamadı. NeoStore sekmesinden Aurora Store kurun veya 'Mağazada Aç'ı kullanın."

    cmd = build_pkg_action_cmd(src, act, pkg_id, str(item.get("remote") or "flathub"))
    if on_progress:
        on_progress(f"Çalıştırılıyor: {' '.join(cmd)}")
    rc, out, err = run_cmd(cmd, timeout=300.0)
    if rc == 0:
        verb = {"install": "kuruldu", "remove": "kaldırıldı", "launch": "başlatıldı"}.get(act, "tamamlandı")
        return True, f"{item.get('name') or pkg_id} {verb}."
    detail = (err or out or f"Hata kodu: {rc}").strip().splitlines()[-1]
    return False, detail


# --- Proton-GE & umu-launcher Version Manager ---


def load_default_proton(config_path: Path | None = None) -> dict[str, Any]:
    fp = config_path or proton_default_config_path()
    if fp.is_file():
        try:
            data = json.loads(fp.read_text(encoding="utf-8"))
            if isinstance(data, dict):
                return data
        except (OSError, json.JSONDecodeError):
            pass
    return {}


def list_installed_protons(
    tools_dir: Path | None = None,
    config_path: Path | None = None,
) -> list[dict[str, Any]]:
    tdir = tools_dir or proton_tools_dir()
    cfg = load_default_proton(config_path)
    default_name = str(cfg.get("name") or "")
    default_path = str(cfg.get("proton_path") or "")

    items: list[dict[str, Any]] = []
    if not tdir.is_dir():
        return items
    for entry in sorted(tdir.iterdir(), key=lambda p: p.name, reverse=True):
        if not entry.is_dir():
            continue
        is_proton = (entry / "proton").exists() or (entry / "compatibilitytool.vdf").exists() or "proton" in entry.name.lower()
        if not is_proton:
            continue
        is_def = entry.name == default_name or str(entry) == default_path
        items.append(
            {
                "name": entry.name,
                "path": str(entry),
                "is_default": is_def,
                "has_proton_bin": (entry / "proton").exists(),
            }
        )
    return items


def parse_proton_ge_releases(raw_releases: list[dict[str, Any]]) -> list[dict[str, Any]]:
    releases: list[dict[str, Any]] = []
    for rel in raw_releases:
        if not isinstance(rel, dict) or rel.get("draft"):
            continue
        tag = str(rel.get("tag_name") or "").strip()
        if not tag:
            continue
        tar_url = ""
        tar_size = 0
        sha_url = ""
        for asset in rel.get("assets") or []:
            if not isinstance(asset, dict):
                continue
            aname = str(asset.get("name") or "")
            dl = str(asset.get("browser_download_url") or "")
            if aname.endswith(".tar.gz") and dl:
                tar_url = dl
                tar_size = int(asset.get("size") or 0)
            elif aname.endswith(".sha512sum") and dl:
                sha_url = dl
        if not tar_url:
            continue
        releases.append(
            {
                "tag_name": tag,
                "name": str(rel.get("name") or tag),
                "published_at": str(rel.get("published_at") or "")[:10],
                "download_url": tar_url,
                "size": tar_size,
                "checksum_url": sha_url,
            }
        )
    return releases


def fetch_proton_ge_releases(limit: int = 15) -> list[dict[str, Any]]:
    data = http_get_json(
        "https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases",
        params={"per_page": limit},
        headers={"Accept": "application/vnd.github+json"},
        timeout=12.0,
    )
    if not isinstance(data, list):
        return []
    return parse_proton_ge_releases(data)


def set_default_proton(
    name: str,
    proton_path: Path,
    config_path: Path | None = None,
    env_dropin_path: Path | None = None,
) -> dict[str, Any]:
    cfg_fp = config_path or proton_default_config_path()
    env_fp = env_dropin_path or proton_env_dropin_path()
    payload = {
        "name": name,
        "proton_path": str(proton_path),
        "updated_at": now_iso(),
    }
    cfg_fp.parent.mkdir(parents=True, exist_ok=True)
    cfg_fp.write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    env_fp.parent.mkdir(parents=True, exist_ok=True)
    env_fp.write_text(
        f"# BörüStore varsayılan GE-Proton (umu-run uyumlu)\nPROTONPATH={proton_path}\n",
        encoding="utf-8",
    )
    return payload


def _safe_extract_tar_gz(archive_path: Path, dest_dir: Path) -> Path | None:
    dest_resolved = dest_dir.resolve()
    top_dirs: set[str] = set()
    with tarfile.open(archive_path, "r:gz") as tf:
        members = tf.getmembers()
        for m in members:
            target = (dest_dir / m.name).resolve()
            if not str(target).startswith(str(dest_resolved) + os.sep) and target != dest_resolved:
                raise ValueError(f"Güvensiz arşiv yolu engellendi: {m.name}")
            first = m.name.lstrip("./").split("/", 1)[0]
            if first:
                top_dirs.add(first)
        if os.sys.version_info >= (3, 12):
            tf.extractall(dest_dir, filter="tar")
        else:
            tf.extractall(dest_dir)
    if len(top_dirs) == 1:
        cand = dest_dir / next(iter(top_dirs))
        if cand.is_dir():
            return cand
    return None


def install_proton_ge_release(
    release: dict[str, Any],
    tools_dir: Path | None = None,
    on_progress: Callable[[int, int, str], None] | None = None,
) -> tuple[bool, str, Path | None]:
    tdir = tools_dir or proton_tools_dir()
    tdir.mkdir(parents=True, exist_ok=True)
    tag = str(release.get("tag_name") or "").strip()
    dl_url = str(release.get("download_url") or "").strip()
    sha_url = str(release.get("checksum_url") or "").strip()
    if not tag or not dl_url:
        return False, "Geçersiz Proton-GE sürüm bilgisi.", None

    try:
        with tempfile.TemporaryDirectory(prefix="boru-proton-") as td:
            tmp_tar = Path(td) / f"{tag}.tar.gz"
            http_download_file(
                dl_url,
                tmp_tar,
                on_progress=(lambda d, t: on_progress(d, t, "İndiriliyor") if on_progress else None),
            )
            if sha_url:
                if on_progress:
                    on_progress(1, 1, "SHA-512 doğrulanıyor")
                expected_line = http_get_text(sha_url, timeout=15.0).strip().splitlines()[0]
                expected_hex = expected_line.split()[0].lower()
                h = hashlib.sha512()
                with tmp_tar.open("rb") as fh:
                    while True:
                        buf = fh.read(262144)
                        if not buf:
                            break
                        h.update(buf)
                actual_hex = h.hexdigest().lower()
                if expected_hex and actual_hex != expected_hex:
                    return False, f"SHA-512 doğrulama hatası ({tag})", None

            if on_progress:
                on_progress(1, 1, "Arşiv çıkartılıyor")
            extracted = _safe_extract_tar_gz(tmp_tar, tdir)
            final_dir = extracted if (extracted and extracted.is_dir()) else (tdir / tag)
            return True, f"{tag} kuruldu -> {final_dir}", final_dir
    except Exception as exc:
        return False, str(exc), None


def remove_installed_proton(name: str, tools_dir: Path | None = None) -> tuple[bool, str]:
    tdir = tools_dir or proton_tools_dir()
    target = (tdir / name).resolve()
    if not str(target).startswith(str(tdir.resolve()) + os.sep):
        return False, "Geçersiz Proton yolu."
    if not target.is_dir():
        return False, f"Bulunamadı: {name}"
    shutil.rmtree(target)
    return True, f"Kaldırıldı: {name}"
