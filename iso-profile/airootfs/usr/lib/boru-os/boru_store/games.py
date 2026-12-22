"""Multi-store game price comparator (Steam, Epic, GOG, Humble, Fanatical), ProtonDB engine & watchlist."""

from __future__ import annotations

import html
import json
import os
import re
import shutil
import threading
import time
import urllib.parse
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from typing import Any

from boru_ui.helpers import run_cmd, send_to_borudrop

from .http_cache import (
    STORES_TTL_SECONDS,
    cache_dir,
    convert_to_try,
    fetch_fx_rates_try,
    format_try,
    http_get_json,
    http_post_json,
    now_iso,
    protondb_cache_path,
    store_config_path,
    watchlist_path,
)

PROTONDB_TTL_SECONDS = 86400
APP_DETAILS_TTL_SECONDS = 3 * 86400

GAME_STORES: list[dict[str, str]] = [
    {"slug": "all", "label": "Tüm Mağazalar"},
    {"slug": "steam", "label": "Steam TR"},
    {"slug": "epic", "label": "Epic Games"},
    {"slug": "gog", "label": "GOG"},
    {"slug": "humble", "label": "Humble Store"},
    {"slug": "fanatical", "label": "Fanatical"},
]

STORE_ALIASES: dict[str, str] = {
    "steam": "Steam",
    "steam tr": "Steam TR",
    "epic games store": "Epic Games Store TR",
    "epic games store tr": "Epic Games Store TR",
    "epic games": "Epic Games Store TR",
    "epic": "Epic Games Store TR",
    "gog": "GOG",
    "gog.com": "GOG",
    "humble store": "Humble Store",
    "humble bundle": "Humble Store",
    "humble": "Humble Store",
    "fanatical": "Fanatical",
    "greenmangaming": "GreenManGaming",
    "gamersgate": "GamersGate",
    "ubisoft store": "Ubisoft",
    "uplay": "Ubisoft",
    "gamesplanet": "Gamesplanet",
    "2game": "2Game",
    "indiegala": "IndieGala",
    "allyouplay": "AllYouPlay",
    "dreamgame": "DreamGame",
}

PROTON_RANK: dict[str, int] = {
    "native": 6,
    "platinum": 5,
    "gold": 4,
    "silver": 3,
    "bronze": 2,
    "pending": 1,
    "unknown": 1,
    "borked": 0,
}

# Rich baseline metadata & resilient showcase across all 5 requested PC game stores
CURATED_GAME_CATALOG: list[dict[str, Any]] = [
    {
        "title": "Cyberpunk 2077",
        "steam_app_id": "1091500",
        "developer": "CD PROJEKT RED",
        "publisher": "CD PROJEKT RED",
        "genres": ["Aksiyon", "RYO", "Açık Dünya"],
        "release_date": "2020-12-10",
        "linux_native": False,
        "platforms": ["Windows (Proton)"],
        "baseline_protondb": "gold",
        "description": "Night City'de geçen açık dünya aksiyon-RYO. Sibernetik geliştirmeler, derin hikaye ve geniş yan görev ağıyla yüksek tempolu bilimkurgu deneyimi.",
        "offers": [
            {"store": "Steam TR", "usd": 29.99, "norm_usd": 44.99, "url": "https://store.steampowered.com/app/1091500/"},
            {"store": "GOG", "usd": 26.99, "norm_usd": 59.99, "url": "https://www.gog.com/en/game/cyberpunk_2077"},
            {"store": "Epic Games Store TR", "usd": 24.99, "norm_usd": 49.99, "url": "https://store.epicgames.com/tr/p/cyberpunk-2077"},
        ],
    },
    {
        "title": "The Witcher 3: Wild Hunt",
        "steam_app_id": "292030",
        "developer": "CD PROJEKT RED",
        "publisher": "CD PROJEKT RED",
        "genres": ["RYO", "Açık Dünya", "Macera"],
        "release_date": "2015-05-19",
        "linux_native": False,
        "platforms": ["Windows (Proton)"],
        "baseline_protondb": "platinum",
        "description": "Canavar avcısı Rivialı Geralt ile savaşın yorduğu fantastik dünyada geçen, zengin diyaloglara ve ödüllü görev tasarımına sahip efsanevi RYO.",
        "offers": [
            {"store": "GOG", "usd": 9.99, "norm_usd": 39.99, "url": "https://www.gog.com/en/game/the_witcher_3_wild_hunt_game_of_the_year_edition"},
            {"store": "Steam TR", "usd": 11.99, "norm_usd": 29.99, "url": "https://store.steampowered.com/app/292030/"},
            {"store": "Epic Games Store TR", "usd": 12.99, "norm_usd": 39.99, "url": "https://store.epicgames.com/tr/p/the-witcher-3-wild-hunt"},
        ],
    },
    {
        "title": "Baldur's Gate 3",
        "steam_app_id": "1086940",
        "developer": "Larian Studios",
        "publisher": "Larian Studios",
        "genres": ["RYO", "Strateji", "Eşli"],
        "release_date": "2023-08-03",
        "linux_native": False,
        "platforms": ["Windows (Proton)"],
        "baseline_protondb": "platinum",
        "description": "Unutulmuş Diyarlar'da sıra tabanlı D&D 5e savaşları, devasa seçim özgürlüğü ve tek/çok oyunculu sinematik rol yapma başyapıtı.",
        "offers": [
            {"store": "Steam TR", "usd": 34.99, "norm_usd": 34.99, "url": "https://store.steampowered.com/app/1086940/"},
            {"store": "GOG", "usd": 47.99, "norm_usd": 59.99, "url": "https://www.gog.com/en/game/baldurs_gate_3"},
        ],
    },
    {
        "title": "Elden Ring",
        "steam_app_id": "1245620",
        "developer": "FromSoftware",
        "publisher": "Bandai Namco",
        "genres": ["Aksiyon RYO", "Souls-like", "Açık Dünya"],
        "release_date": "2022-02-25",
        "linux_native": False,
        "platforms": ["Windows (Proton)"],
        "baseline_protondb": "gold",
        "description": "Aradaki Topraklar'da keşif özgürlüğünü ustalık isteyen dövüş mekanikleri ve görkemli boss karşılaşmalarıyla birleştiren aksiyon-RYO.",
        "offers": [
            {"store": "Fanatical", "usd": 35.99, "norm_usd": 59.99, "url": "https://www.fanatical.com/en/game/elden-ring"},
            {"store": "Humble Store", "usd": 41.99, "norm_usd": 59.99, "url": "https://www.humblebundle.com/store/elden-ring"},
            {"store": "Steam TR", "usd": 39.99, "norm_usd": 39.99, "url": "https://store.steampowered.com/app/1245620/"},
        ],
    },
    {
        "title": "Hades",
        "steam_app_id": "1145360",
        "developer": "Supergiant Games",
        "publisher": "Supergiant Games",
        "genres": ["Roguelike", "Aksiyon", "Bağımsız"],
        "release_date": "2020-09-17",
        "linux_native": False,
        "platforms": ["Windows (Proton)"],
        "baseline_protondb": "platinum",
        "description": "Yunan mitolojisinin yeraltı dünyasından kaçmaya çalışan Zagreus'u yönettiğiniz, akıcı dövüşlü ve sürükleyici anlatılı ödüllü roguelike.",
        "offers": [
            {"store": "Steam TR", "usd": 4.99, "norm_usd": 12.49, "url": "https://store.steampowered.com/app/1145360/"},
            {"store": "Epic Games Store TR", "usd": 6.49, "norm_usd": 14.99, "url": "https://store.epicgames.com/tr/p/hades"},
        ],
    },
    {
        "title": "Hollow Knight",
        "steam_app_id": "367520",
        "developer": "Team Cherry",
        "publisher": "Team Cherry",
        "genres": ["Metroidvania", "Platform", "Bağımsız"],
        "release_date": "2017-02-24",
        "linux_native": True,
        "platforms": ["Linux", "Windows", "macOS"],
        "baseline_protondb": "native",
        "description": "El çizimi yeraltı krallığı Hallownest'i keşfettiğiniz, kusursuz kontrolleri ve atmosferik müzikleriyle öne çıkan yerel Linux metroidvania.",
        "offers": [
            {"store": "GOG", "usd": 7.49, "norm_usd": 14.99, "url": "https://www.gog.com/en/game/hollow_knight"},
            {"store": "Humble Store", "usd": 7.49, "norm_usd": 14.99, "url": "https://www.humblebundle.com/store/hollow-knight"},
            {"store": "Steam TR", "usd": 3.99, "norm_usd": 7.99, "url": "https://store.steampowered.com/app/367520/"},
        ],
    },
    {
        "title": "Stardew Valley",
        "steam_app_id": "413150",
        "developer": "ConcernedApe",
        "publisher": "ConcernedApe",
        "genres": ["Simülasyon", "RYO", "Eşli"],
        "release_date": "2016-02-26",
        "linux_native": True,
        "platforms": ["Linux", "Windows", "macOS"],
        "baseline_protondb": "native",
        "description": "Dedenizden kalan eski çiftliği yenileyip kasaba sakinleriyle bağ kurduğunuz, tek veya çok oyunculu oynanabilen sıcak çiftlik simülasyonu.",
        "offers": [
            {"store": "Steam TR", "usd": 5.99, "norm_usd": 5.99, "url": "https://store.steampowered.com/app/413150/"},
            {"store": "GOG", "usd": 11.99, "norm_usd": 14.99, "url": "https://www.gog.com/en/game/stardew_valley"},
            {"store": "Humble Store", "usd": 14.99, "norm_usd": 14.99, "url": "https://www.humblebundle.com/store/stardew-valley"},
        ],
    },
    {
        "title": "Disco Elysium - The Final Cut",
        "steam_app_id": "632470",
        "developer": "ZA/UM",
        "publisher": "ZA/UM",
        "genres": ["RYO", "Hikaye Odaklı", "Dedektif"],
        "release_date": "2019-10-15",
        "linux_native": False,
        "platforms": ["Windows (Proton)"],
        "baseline_protondb": "platinum",
        "description": "Özgün beceri sistemi ve eksiksiz seslendirmesiyle hafızasını yitirmiş bir dedektifi yönettiğiniz, edebiyat tadında politik-polisiye RYO.",
        "offers": [
            {"store": "GOG", "usd": 9.99, "norm_usd": 39.99, "url": "https://www.gog.com/en/game/disco_elysium_the_final_cut"},
            {"store": "Epic Games Store TR", "usd": 8.99, "norm_usd": 35.99, "url": "https://store.epicgames.com/tr/p/disco-elysium"},
            {"store": "Fanatical", "usd": 9.49, "norm_usd": 39.99, "url": "https://www.fanatical.com/en/game/disco-elysium-the-final-cut"},
        ],
    },
    {
        "title": "Control Ultimate Edition",
        "steam_app_id": "870780",
        "developer": "Remedy Entertainment",
        "publisher": "505 Games",
        "genres": ["Aksiyon", "Bilimkurgu", "Macera"],
        "release_date": "2020-08-27",
        "linux_native": False,
        "platforms": ["Windows (Proton)"],
        "baseline_protondb": "gold",
        "description": "Gizemli Federal Kontrol Bürosu'nda telekinetik güçlerle savaştığınız, iki genişleme paketini de içeren doğaüstü aksiyon-macera.",
        "offers": [
            {"store": "Epic Games Store TR", "usd": 7.99, "norm_usd": 39.99, "url": "https://store.epicgames.com/tr/p/control"},
            {"store": "GOG", "usd": 9.99, "norm_usd": 39.99, "url": "https://www.gog.com/en/game/control_ultimate_edition"},
            {"store": "Fanatical", "usd": 8.79, "norm_usd": 39.99, "url": "https://www.fanatical.com/en/game/control-ultimate-edition"},
        ],
    },
    {
        "title": "Metro Exodus",
        "steam_app_id": "412020",
        "developer": "4A Games",
        "publisher": "Deep Silver",
        "genres": ["FPS", "Hayatta Kalma", "Hikaye"],
        "release_date": "2019-02-15",
        "linux_native": True,
        "platforms": ["Linux", "Windows", "macOS"],
        "baseline_protondb": "native",
        "description": "Aurora treniyle kıyamet sonrası Rusya'yı boydan boya kat ettiğiniz, yerel Linux destekli atmosferik birinci şahıs nişancı ve hayatta kalma oyunu.",
        "offers": [
            {"store": "Fanatical", "usd": 5.99, "norm_usd": 29.99, "url": "https://www.fanatical.com/en/game/metro-exodus"},
            {"store": "GOG", "usd": 6.99, "norm_usd": 29.99, "url": "https://www.gog.com/en/game/metro_exodus"},
            {"store": "Steam TR", "usd": 5.49, "norm_usd": 22.99, "url": "https://store.steampowered.com/app/412020/"},
        ],
    },
    {
        "title": "Factorio",
        "steam_app_id": "427520",
        "developer": "Wube Software",
        "publisher": "Wube Software",
        "genres": ["Otomasyon", "Strateji", "İnşa"],
        "release_date": "2020-08-14",
        "linux_native": True,
        "platforms": ["Linux", "Windows", "macOS"],
        "baseline_protondb": "native",
        "description": "Yabancı bir gezegende kaynak toplayıp dev otomasyon fabrikaları kurduğunuz, kusursuz yerel Linux performansıyla efsaneleşen mühendislik oyunu.",
        "offers": [
            {"store": "Steam TR", "usd": 17.99, "norm_usd": 17.99, "url": "https://store.steampowered.com/app/427520/"},
            {"store": "Humble Store", "usd": 35.00, "norm_usd": 35.00, "url": "https://www.humblebundle.com/store/factorio"},
        ],
    },
    {
        "title": "Deep Rock Galactic",
        "steam_app_id": "548430",
        "developer": "Ghost Ship Games",
        "publisher": "Coffee Stain",
        "genres": ["Eşli FPS", "Aksiyon", "Bilimkurgu"],
        "release_date": "2020-05-13",
        "linux_native": False,
        "platforms": ["Windows (Proton)"],
        "baseline_protondb": "gold",
        "description": "Tamamen yok edilebilir mağaralarda 4 cüce madenciyle birlikte uzaylı sürülerine karşı maden çıkardığınız yüksek tempolu eşli aksiyon.",
        "offers": [
            {"store": "Steam TR", "usd": 4.94, "norm_usd": 14.99, "url": "https://store.steampowered.com/app/548430/"},
            {"store": "Humble Store", "usd": 9.89, "norm_usd": 29.99, "url": "https://www.humblebundle.com/store/deep-rock-galactic"},
        ],
    },
    {
        "title": "Terraria",
        "steam_app_id": "105600",
        "developer": "Re-Logic",
        "publisher": "Re-Logic",
        "genres": ["Sandbox", "Macera", "Hayatta Kalma"],
        "release_date": "2011-05-16",
        "linux_native": True,
        "platforms": ["Linux", "Windows", "macOS"],
        "baseline_protondb": "native",
        "description": "Kaz, savaş, keşfet, inşa et: yeraltı zindanlarından gökyüzü adalarına sınırsız içerik sunan yerel Linux destekli 2B sandbox klasiği.",
        "offers": [
            {"store": "Steam TR", "usd": 2.89, "norm_usd": 5.79, "url": "https://store.steampowered.com/app/105600/"},
            {"store": "GOG", "usd": 4.99, "norm_usd": 9.99, "url": "https://www.gog.com/en/game/terraria"},
            {"store": "Humble Store", "usd": 4.99, "norm_usd": 9.99, "url": "https://www.humblebundle.com/store/terraria"},
        ],
    },
    {
        "title": "Portal 2",
        "steam_app_id": "620",
        "developer": "Valve",
        "publisher": "Valve",
        "genres": ["Bulmaca", "FPS", "Eşli"],
        "release_date": "2011-04-18",
        "linux_native": True,
        "platforms": ["Linux", "Windows", "macOS"],
        "baseline_protondb": "native",
        "description": "Aperture Science laboratuvarlarında fizik tabanlı portallarla zekice bulmacalar çözdüğünüz, unutulmaz diyaloglu Valve klasiği.",
        "offers": [
            {"store": "Steam TR", "usd": 0.99, "norm_usd": 5.79, "url": "https://store.steampowered.com/app/620/"},
        ],
    },
    {
        "title": "Subnautica",
        "steam_app_id": "264710",
        "developer": "Unknown Worlds",
        "publisher": "Unknown Worlds",
        "genres": ["Hayatta Kalma", "Keşif", "Açık Dünya"],
        "release_date": "2018-01-23",
        "linux_native": False,
        "platforms": ["Windows (Proton)"],
        "baseline_protondb": "platinum",
        "description": "Okyanusla kaplı yabancı bir gezegende derinlikleri keşfedip denizaltılar inşa ettiğiniz gerilimli ve büyüleyici hayatta kalma oyunu.",
        "offers": [
            {"store": "Epic Games Store TR", "usd": 14.99, "norm_usd": 29.99, "url": "https://store.epicgames.com/tr/p/subnautica"},
            {"store": "Steam TR", "usd": 9.89, "norm_usd": 14.99, "url": "https://store.steampowered.com/app/264710/"},
            {"store": "Fanatical", "usd": 13.49, "norm_usd": 29.99, "url": "https://www.fanatical.com/en/game/subnautica"},
        ],
    },
    {
        "title": "Red Dead Redemption 2",
        "steam_app_id": "1174180",
        "developer": "Rockstar Games",
        "publisher": "Rockstar Games",
        "genres": ["Aksiyon", "Açık Dünya", "Vahşi Batı"],
        "release_date": "2019-12-05",
        "linux_native": False,
        "platforms": ["Windows (Proton)"],
        "baseline_protondb": "gold",
        "description": "Arthur Morgan ve Van der Linde çetesinin destansı hikayesini benzersiz dünya detayıyla anlatan sinematik açık dünya klasiği.",
        "offers": [
            {"store": "Epic Games Store TR", "usd": 19.79, "norm_usd": 59.99, "url": "https://store.epicgames.com/tr/p/red-dead-redemption-2"},
            {"store": "Humble Store", "usd": 19.79, "norm_usd": 59.99, "url": "https://www.humblebundle.com/store/red-dead-redemption-2"},
            {"store": "Fanatical", "usd": 19.19, "norm_usd": 59.99, "url": "https://www.fanatical.com/en/game/red-dead-redemption-2"},
            {"store": "Steam TR", "usd": 19.79, "norm_usd": 59.99, "url": "https://store.steampowered.com/app/1174180/"},
        ],
    },
]

_CURATED_BY_NORM: dict[str, dict[str, Any]] = {}
_CURATED_BY_STEAM: dict[str, dict[str, Any]] = {}
_PDB_LOCK = threading.Lock()
_DETAILS_LOCK = threading.Lock()


def normalize_game_title(title: str) -> str:
    s = str(title or "").lower()
    for ch in ("™", "®", "©", ":", "–", "—", "-", "'", '"', ".", ",", "!", "?"):
        s = s.replace(ch, " ")
    s = re.sub(r"\s+", " ", s).strip()
    return s


for _entry in CURATED_GAME_CATALOG:
    _norm = normalize_game_title(_entry["title"])
    _CURATED_BY_NORM[_norm] = _entry
    if _entry.get("steam_app_id"):
        _CURATED_BY_STEAM[str(_entry["steam_app_id"])] = _entry


def canonical_store_name(name: str) -> str:
    raw = str(name or "").strip()
    if not raw:
        return "Mağaza"
    low = raw.lower()
    if low in STORE_ALIASES:
        return STORE_ALIASES[low]
    return raw


def store_slug(store_name: str) -> str:
    low = canonical_store_name(store_name).lower()
    if "steam" in low:
        return "steam"
    if "epic" in low:
        return "epic"
    if "gog" in low:
        return "gog"
    if "humble" in low:
        return "humble"
    if "fanatical" in low:
        return "fanatical"
    return "other"


def _steam_header_url(steam_app_id: str | None) -> str:
    sid = str(steam_app_id or "").strip()
    if sid.isdigit():
        return f"https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{sid}/header.jpg"
    return ""


def _strip_html_text(raw: str) -> str:
    if not raw:
        return ""
    txt = re.sub(r"<[^>]+>", " ", str(raw))
    txt = html.unescape(txt)
    return re.sub(r"\s+", " ", txt).strip()


def _format_count(n: int) -> str:
    if n >= 1000:
        return f"{n / 1000.0:.1f}B".replace(".", ",")
    return str(n)


def normalize_protondb_tier(
    tier: str | None,
    linux_native: bool = False,
    total_reports: int = 0,
    confidence: str = "",
    score: float | None = None,
    steam_app_id: str | None = None,
    source: str = "protondb",
) -> dict[str, Any]:
    raw = str(tier or "").strip().lower()
    if linux_native or raw == "native":
        key = "native"
        label = "Linux Yerel"
        detail = "Doğrudan yerel Linux sürümü mevcut."
        level = "ok"
        css_class = "boru-proton-native"
    elif raw == "platinum":
        key = "platinum"
        label = "ProtonDB: Platinum"
        detail = "Kutudan çıktığı gibi kusursuz çalışır."
        level = "ok"
        css_class = "boru-proton-platinum"
    elif raw == "gold":
        key = "gold"
        label = "ProtonDB: Gold"
        detail = "Küçük ayarlarla çok iyi çalışır."
        level = "info"
        css_class = "boru-proton-gold"
    elif raw == "silver":
        key = "silver"
        label = "ProtonDB: Silver"
        detail = "Küçük sorunlarla oynanabilir."
        level = "warn"
        css_class = "boru-proton-silver"
    elif raw == "bronze":
        key = "bronze"
        label = "ProtonDB: Bronze"
        detail = "Çalışır fakat çökmeler/hatalar görülebilir."
        level = "warn"
        css_class = "boru-proton-bronze"
    elif raw == "borked":
        key = "borked"
        label = "ProtonDB: Borked"
        detail = "Şu an Linux/Proton üzerinde çalışmıyor."
        level = "danger"
        css_class = "boru-proton-borked"
    else:
        key = "pending"
        label = "ProtonDB: Beklemede"
        detail = "Henüz yeterli Linux topluluk raporu yok."
        level = "neutral"
        css_class = "boru-proton-pending"

    if total_reports > 0:
        badge_text = f"{label} ({_format_count(total_reports)})"
    else:
        badge_text = label

    sid = str(steam_app_id or "").strip() or None
    return {
        "tier": key,
        "label": label,
        "badge_text": badge_text,
        "detail": detail,
        "level": level,
        "css_class": css_class,
        "total_reports": int(total_reports or 0),
        "confidence": str(confidence or ""),
        "score": float(score) if score is not None else None,
        "linux_native": bool(linux_native or key == "native"),
        "rank": PROTON_RANK.get(key, 1),
        "steam_app_id": sid,
        "url": f"https://www.protondb.com/app/{sid}" if sid else "",
        "source": source,
    }


def _load_json_cache(path: Path) -> dict[str, Any]:
    if path.is_file():
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
            if isinstance(data, dict):
                return data
        except (OSError, json.JSONDecodeError):
            pass
    return {}


def _save_json_cache(path: Path, data: dict[str, Any]) -> None:
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    except OSError:
        pass


def fetch_protondb_summary(
    steam_app_id: str | None,
    linux_native: bool = False,
    cache_path: Path | None = None,
    allow_network: bool = True,
) -> dict[str, Any]:
    """Fetch ProtonDB compatibility summary for a Steam AppID with 24h disk cache."""
    sid = str(steam_app_id or "").strip()
    if linux_native and not sid:
        return normalize_protondb_tier("native", linux_native=True, source="platform")
    if not sid or not sid.isdigit():
        return normalize_protondb_tier("pending", linux_native=linux_native, source="unavailable")

    cpath = cache_path or protondb_cache_path()
    now = time.time()
    with _PDB_LOCK:
        cache = _load_json_cache(cpath)
        entry = cache.get(sid)
        if isinstance(entry, dict) and (now - float(entry.get("ts") or 0)) < PROTONDB_TTL_SECONDS:
            payload = entry.get("data")
            if isinstance(payload, dict):
                return normalize_protondb_tier(
                    payload.get("tier"),
                    linux_native=linux_native,
                    total_reports=int(payload.get("total") or 0),
                    confidence=str(payload.get("confidence") or ""),
                    score=payload.get("score"),
                    steam_app_id=sid,
                    source="protondb-cache",
                )

    if allow_network:
        try:
            raw = http_get_json(f"https://www.protondb.com/api/v1/reports/summaries/{sid}.json", timeout=6.0)
            if isinstance(raw, dict) and (raw.get("tier") or raw.get("bestReportedTier") or raw.get("trendingTier")):
                tier = str(raw.get("tier") or raw.get("trendingTier") or raw.get("bestReportedTier") or "pending")
                summary = {
                    "tier": tier,
                    "total": int(raw.get("total") or 0),
                    "confidence": str(raw.get("confidence") or ""),
                    "score": raw.get("score"),
                }
                with _PDB_LOCK:
                    cache = _load_json_cache(cpath)
                    cache[sid] = {"ts": now, "data": summary}
                    _save_json_cache(cpath, cache)
                return normalize_protondb_tier(
                    tier,
                    linux_native=linux_native,
                    total_reports=summary["total"],
                    confidence=summary["confidence"],
                    score=summary["score"],
                    steam_app_id=sid,
                    source="protondb",
                )
        except Exception:
            pass

    cur = _CURATED_BY_STEAM.get(sid)
    if cur and cur.get("baseline_protondb"):
        return normalize_protondb_tier(
            str(cur["baseline_protondb"]),
            linux_native=bool(linux_native or cur.get("linux_native")),
            steam_app_id=sid,
            source="baseline",
        )
    return normalize_protondb_tier("pending", linux_native=linux_native, steam_app_id=sid, source="pending")


def resolve_steam_app_id_for_title(title: str, allow_network: bool = True) -> str | None:
    """Resolve missing Steam AppID for GOG/Epic/Humble/Fanatical games so ProtonDB works cross-store."""
    norm = normalize_game_title(title)
    if not norm:
        return None
    cur = _CURATED_BY_NORM.get(norm)
    if cur and cur.get("steam_app_id"):
        return str(cur["steam_app_id"])

    id_cache_path = cache_dir() / "steam-id-map.json"
    with _PDB_LOCK:
        id_cache = _load_json_cache(id_cache_path)
        if norm in id_cache:
            val = id_cache[norm]
            return str(val) if val else None

    if not allow_network:
        return None
    try:
        data = http_get_json(
            "https://store.steampowered.com/api/storesearch/",
            params={"term": title.strip(), "l": "english", "cc": "us"},
            timeout=6.0,
        )
        items = data.get("items") if isinstance(data, dict) else None
        if isinstance(items, list):
            for it in items[:5]:
                if not isinstance(it, dict):
                    continue
                cand_norm = normalize_game_title(str(it.get("name") or ""))
                appid = str(it.get("id") or "").strip()
                if appid.isdigit() and (cand_norm == norm or norm in cand_norm or cand_norm in norm):
                    with _PDB_LOCK:
                        id_cache = _load_json_cache(id_cache_path)
                        id_cache[norm] = appid
                        _save_json_cache(id_cache_path, id_cache)
                    return appid
    except Exception:
        pass
    return None


def fetch_steam_app_details(steam_app_id: str | None, allow_network: bool = True) -> dict[str, Any]:
    """Fetch localized Turkish short description, genres, developer, publisher, and platforms from Steam."""
    sid = str(steam_app_id or "").strip()
    if not sid or not sid.isdigit():
        return {}
    cpath = cache_dir() / "steam-details-cache.json"
    now = time.time()
    with _DETAILS_LOCK:
        cache = _load_json_cache(cpath)
        entry = cache.get(sid)
        if isinstance(entry, dict) and (now - float(entry.get("ts") or 0)) < APP_DETAILS_TTL_SECONDS:
            data = entry.get("data")
            if isinstance(data, dict):
                return data

    if allow_network:
        try:
            res = http_get_json(
                "https://store.steampowered.com/api/appdetails",
                params={"appids": sid, "l": "turkish", "cc": "tr"},
                timeout=8.0,
            )
            node = res.get(sid) if isinstance(res, dict) else None
            if isinstance(node, dict) and node.get("success") and isinstance(node.get("data"), dict):
                d = node["data"]
                plat_obj = d.get("platforms") or {}
                plats: list[str] = []
                if plat_obj.get("linux"):
                    plats.append("Linux")
                if plat_obj.get("windows"):
                    plats.append("Windows")
                if plat_obj.get("mac"):
                    plats.append("macOS")
                genres = [str(g.get("description") or "").strip() for g in (d.get("genres") or []) if isinstance(g, dict) and g.get("description")]
                details = {
                    "description": _strip_html_text(str(d.get("short_description") or d.get("about_the_game") or "")),
                    "header_image": str(d.get("header_image") or _steam_header_url(sid)),
                    "developer": ", ".join(str(x) for x in (d.get("developers") or [])[:2]),
                    "publisher": ", ".join(str(x) for x in (d.get("publishers") or [])[:2]),
                    "genres": genres[:4],
                    "platforms": plats,
                    "linux_native": bool(plat_obj.get("linux")),
                    "release_date": str((d.get("release_date") or {}).get("date") or ""),
                    "metacritic": (d.get("metacritic") or {}).get("score"),
                }
                with _DETAILS_LOCK:
                    cache = _load_json_cache(cpath)
                    cache[sid] = {"ts": now, "data": details}
                    _save_json_cache(cpath, cache)
                return details
        except Exception:
            pass

    cur = _CURATED_BY_STEAM.get(sid)
    if cur:
        return {
            "description": str(cur["description"]),
            "header_image": _steam_header_url(sid),
            "developer": str(cur["developer"]),
            "publisher": str(cur["publisher"]),
            "genres": list(cur["genres"]),
            "platforms": list(cur["platforms"]),
            "linux_native": bool(cur["linux_native"]),
            "release_date": str(cur["release_date"]),
        }
    return {}


def _fetch_cheapshark_stores(cache_path: Path | None = None) -> dict[str, str]:
    cpath = cache_path or (cache_dir() / "cheapshark-stores.json")
    now = time.time()
    if cpath.is_file():
        try:
            cached = json.loads(cpath.read_text(encoding="utf-8"))
            if isinstance(cached, dict) and (now - float(cached.get("ts", 0))) < STORES_TTL_SECONDS:
                stores = cached.get("stores")
                if isinstance(stores, dict) and stores:
                    return {str(k): str(v) for k, v in stores.items()}
        except (OSError, json.JSONDecodeError, ValueError):
            pass

    mapping = {
        "1": "Steam",
        "2": "GamersGate",
        "3": "GreenManGaming",
        "7": "GOG",
        "8": "Origin",
        "11": "Humble Store",
        "13": "Ubisoft",
        "15": "Fanatical",
        "25": "Epic Games Store TR",
    }
    try:
        data = http_get_json("https://www.cheapshark.com/api/1.0/stores", timeout=8.0)
        if isinstance(data, list):
            fresh: dict[str, str] = {}
            for row in data:
                if not isinstance(row, dict):
                    continue
                sid = str(row.get("storeID") or "").strip()
                sname = canonical_store_name(str(row.get("storeName") or ""))
                if sid:
                    fresh[sid] = sname
            if fresh:
                mapping = fresh
                _save_json_cache(cpath, {"ts": now, "stores": mapping})
    except Exception:
        pass
    return mapping


def _fetch_steam_tr_offers(query: str, rates: dict[str, float]) -> list[dict[str, Any]]:
    offers: list[dict[str, Any]] = []
    q = query.strip()
    try:
        if q:
            data = http_get_json(
                "https://store.steampowered.com/api/storesearch/",
                params={"term": q, "l": "turkish", "cc": "tr"},
                timeout=9.0,
            )
            items = data.get("items") if isinstance(data, dict) else None
            if not isinstance(items, list):
                return []
            for it in items[:24]:
                if not isinstance(it, dict):
                    continue
                appid = str(it.get("id") or "").strip()
                name = str(it.get("name") or "").strip()
                if not appid or not name:
                    continue
                price_obj = it.get("price") or {}
                if not isinstance(price_obj, dict):
                    continue
                currency = str(price_obj.get("currency") or "USD").upper()
                final_orig = int(price_obj.get("final") or 0) / 100.0
                init_orig = int(price_obj.get("initial") or int(price_obj.get("final") or 0)) / 100.0
                price_try = convert_to_try(final_orig, currency, rates)
                normal_try = convert_to_try(init_orig, currency, rates)
                disc = int(price_obj.get("discount_percent") or 0)
                if disc <= 0 and normal_try > price_try and normal_try > 0:
                    disc = int(round((1.0 - (price_try / normal_try)) * 100))
                plat_obj = it.get("platforms") or {}
                linux_ok = bool(plat_obj.get("linux"))
                plats = [lbl for k, lbl in (("linux", "Linux"), ("windows", "Windows"), ("mac", "macOS")) if plat_obj.get(k)]
                offers.append(
                    {
                        "title": name,
                        "steam_app_id": appid,
                        "store": "Steam TR",
                        "price_try": price_try,
                        "normal_price_try": normal_try,
                        "discount_pct": max(0, min(99, disc)),
                        "orig_price": final_orig,
                        "orig_currency": currency,
                        "url": f"https://store.steampowered.com/app/{appid}/",
                        "thumb": _steam_header_url(appid) or str(it.get("tiny_image") or ""),
                        "linux_native": linux_ok,
                        "platforms": plats or (["Linux", "Windows"] if linux_ok else ["Windows (Proton)"]),
                        "source_api": "steam_tr",
                    }
                )
        else:
            data = http_get_json(
                "https://store.steampowered.com/api/featuredcategories/",
                params={"l": "turkish", "cc": "tr"},
                timeout=9.0,
            )
            if not isinstance(data, dict):
                return []
            seen: set[str] = set()
            for bucket in ("specials", "top_sellers"):
                items = (data.get(bucket) or {}).get("items") or []
                if not isinstance(items, list):
                    continue
                for it in items[:18]:
                    if not isinstance(it, dict):
                        continue
                    appid = str(it.get("id") or "").strip()
                    name = str(it.get("name") or "").strip()
                    if not appid or not name or appid in seen:
                        continue
                    seen.add(appid)
                    cur = str(it.get("currency") or "USD").upper()
                    final_orig = int(it.get("final_price") or 0) / 100.0
                    init_orig = int(it.get("original_price") or int(it.get("final_price") or 0)) / 100.0
                    price_try = convert_to_try(final_orig, cur, rates)
                    normal_try = convert_to_try(init_orig, cur, rates)
                    disc = int(it.get("discount_percent") or 0)
                    linux_ok = bool(it.get("linux_available"))
                    plats = []
                    if linux_ok:
                        plats.append("Linux")
                    if it.get("windows_available", True):
                        plats.append("Windows")
                    if it.get("mac_available"):
                        plats.append("macOS")
                    offers.append(
                        {
                            "title": name,
                            "steam_app_id": appid,
                            "store": "Steam TR",
                            "price_try": price_try,
                            "normal_price_try": normal_try,
                            "discount_pct": max(0, min(99, disc)),
                            "orig_price": final_orig,
                            "orig_currency": cur,
                            "url": f"https://store.steampowered.com/app/{appid}/",
                            "thumb": str(it.get("header_image") or _steam_header_url(appid)),
                            "linux_native": linux_ok,
                            "platforms": plats or ["Windows (Proton)"],
                            "source_api": "steam_tr",
                        }
                    )
    except Exception:
        pass
    return offers


def _fetch_gog_offers(query: str, rates: dict[str, float]) -> list[dict[str, Any]]:
    offers: list[dict[str, Any]] = []
    params: dict[str, Any] = {
        "limit": 24,
        "productType": "in:game,pack",
        "countryCode": "TR",
        "currencyCode": "USD",
        "order": "desc:trending",
    }
    if query.strip():
        params["query"] = f"like:{query.strip()}"
    try:
        data = http_get_json("https://catalog.gog.com/v1/catalog", params=params, timeout=9.0)
        products = data.get("products") if isinstance(data, dict) else None
        if not isinstance(products, list):
            return []
        for prod in products:
            if not isinstance(prod, dict):
                continue
            title = str(prod.get("title") or "").strip()
            slug = str(prod.get("slug") or "").strip()
            if not title or not slug:
                continue
            pobj = prod.get("price") or {}
            final_str = str(pobj.get("final") or pobj.get("base") or "0")
            base_str = str(pobj.get("base") or final_str)
            m_f = re.search(r"([0-9]+(?:\.[0-9]+)?)", final_str.replace(",", "."))
            m_b = re.search(r"([0-9]+(?:\.[0-9]+)?)", base_str.replace(",", "."))
            final_amt = float(m_f.group(1)) if m_f else 0.0
            base_amt = float(m_b.group(1)) if m_b else final_amt
            cur = str(pobj.get("currency") or "USD").upper()
            price_try = convert_to_try(final_amt, cur, rates)
            normal_try = convert_to_try(base_amt, cur, rates)
            disc_raw = str(pobj.get("discount") or "0")
            m_d = re.search(r"([0-9]+)", disc_raw)
            disc = int(m_d.group(1)) if m_d else 0
            if disc <= 0 and normal_try > price_try and normal_try > 0:
                disc = int(round((1.0 - (price_try / normal_try)) * 100))

            oses = [str(x).lower() for x in (prod.get("operatingSystems") or [])]
            linux_ok = "linux" in oses
            plats = []
            if "linux" in oses:
                plats.append("Linux")
            if "windows" in oses or not plats:
                plats.append("Windows")
            if "osx" in oses or "mac" in oses:
                plats.append("macOS")
            genres = [str(g.get("name") or "") for g in (prod.get("genres") or []) if isinstance(g, dict) and g.get("name")]
            devs = [str(x) for x in (prod.get("developers") or [])[:2]]
            pubs = [str(x) for x in (prod.get("publishers") or [])[:2]]
            cover = str(prod.get("coverHorizontal") or prod.get("coverVertical") or "")
            if cover.startswith("//"):
                cover = "https:" + cover
            desc = f"GOG DRM'siz sürüm. {', '.join(genres[:3]) + ' türünde oyun.' if genres else 'Kütüphaneye kalıcı ve DRM koruması olmadan eklenir.'}"
            offers.append(
                {
                    "title": title,
                    "steam_app_id": None,
                    "store": "GOG",
                    "price_try": price_try,
                    "normal_price_try": normal_try,
                    "discount_pct": max(0, min(99, disc)),
                    "orig_price": final_amt,
                    "orig_currency": cur,
                    "url": str(prod.get("storeLink") or f"https://www.gog.com/en/game/{slug}"),
                    "thumb": cover,
                    "description": desc,
                    "developer": ", ".join(devs),
                    "publisher": ", ".join(pubs),
                    "genres": genres[:4],
                    "release_date": str(prod.get("releaseDate") or "")[:10],
                    "linux_native": linux_ok,
                    "platforms": plats,
                    "source_api": "gog",
                }
            )
    except Exception:
        pass
    return offers


def _fetch_epic_offers(query: str, rates: dict[str, float]) -> list[dict[str, Any]]:
    offers: list[dict[str, Any]] = []
    qlow = query.strip().lower()
    try:
        data = http_get_json(
            "https://store-site-backend-static-ipv4.ak.epicgames.com/freeGamesPromotions",
            params={"locale": "tr", "country": "TR", "allowCountries": "TR"},
            timeout=9.0,
        )
        elements = (((data.get("data") or {}).get("Catalog") or {}).get("searchStore") or {}).get("elements") or []
        for el in elements:
            if not isinstance(el, dict):
                continue
            title = str(el.get("title") or "").strip()
            if not title:
                continue
            if qlow and qlow not in title.lower():
                continue
            total_price = ((el.get("price") or {}).get("totalPrice") or {})
            cur = str(total_price.get("currencyCode") or "TRY").upper()
            fmt_disc = float(total_price.get("discountPrice") or 0.0) / 100.0
            fmt_orig = float(total_price.get("originalPrice") or total_price.get("discountPrice") or 0.0) / 100.0
            price_try = convert_to_try(fmt_disc, cur, rates)
            normal_try = convert_to_try(fmt_orig, cur, rates)
            disc = 0
            if normal_try > price_try and normal_try > 0:
                disc = int(round((1.0 - (price_try / normal_try)) * 100))
            slug = str(el.get("productSlug") or el.get("urlSlug") or "").strip()
            if not slug:
                mappings = ((el.get("catalogNs") or {}).get("mappings") or [])
                if mappings and isinstance(mappings[0], dict):
                    slug = str(mappings[0].get("pageSlug") or "").strip()
            thumb = ""
            for img in el.get("keyImages") or []:
                if not isinstance(img, dict):
                    continue
                if img.get("type") in ("OfferImageWide", "DieselStoreFrontWide", "Thumbnail"):
                    thumb = str(img.get("url") or "")
                    if img.get("type") in ("OfferImageWide", "DieselStoreFrontWide"):
                        break
            seller = str((el.get("seller") or {}).get("name") or "")
            desc = _strip_html_text(str(el.get("description") or ""))
            offers.append(
                {
                    "title": title,
                    "steam_app_id": None,
                    "store": "Epic Games Store TR",
                    "price_try": price_try,
                    "normal_price_try": normal_try,
                    "discount_pct": max(0, min(99, disc)),
                    "orig_price": fmt_disc,
                    "orig_currency": cur,
                    "url": f"https://store.epicgames.com/tr/p/{slug}" if slug else "https://store.epicgames.com/tr/",
                    "thumb": thumb,
                    "description": desc,
                    "developer": seller,
                    "publisher": seller,
                    "platforms": ["Windows (Proton)"],
                    "linux_native": False,
                    "source_api": "epic",
                }
            )
    except Exception:
        pass
    offers.extend(_fetch_cheapshark_offers(query, rates, store_id="25", forced_store_name="Epic Games Store TR", page_size=24))
    return offers


def _fetch_humble_offers(query: str, rates: dict[str, float]) -> list[dict[str, Any]]:
    offers: list[dict[str, Any]] = []
    params: dict[str, Any] = {"sort": "bestselling", "filter": "all", "request": 1}
    if query.strip():
        params["search"] = query.strip()
    try:
        data = http_get_json("https://www.humblebundle.com/store/api/search", params=params, timeout=9.0)
        results = data.get("results") if isinstance(data, dict) else None
        if isinstance(results, list):
            for it in results[:20]:
                if not isinstance(it, dict):
                    continue
                title = str(it.get("human_name") or "").strip()
                hurl = str(it.get("human_url") or "").strip()
                if not title or not hurl:
                    continue
                cp = it.get("current_price") or {}
                fp = it.get("full_price") or {}
                cur = str(cp.get("currency") or "USD").upper()
                amt = float(cp.get("amount") or 0.0)
                norm_amt = float(fp.get("amount") or amt)
                price_try = convert_to_try(amt, cur, rates)
                normal_try = convert_to_try(norm_amt, cur, rates)
                disc = 0
                if normal_try > price_try and normal_try > 0:
                    disc = int(round((1.0 - (price_try / normal_try)) * 100))
                raw_plats = [str(x).lower() for x in (it.get("platforms") or [])]
                linux_ok = "linux" in raw_plats
                plats = []
                if linux_ok:
                    plats.append("Linux")
                if "windows" in raw_plats or not plats:
                    plats.append("Windows")
                if "mac" in raw_plats:
                    plats.append("macOS")
                thumb = str(it.get("standard_carousel_image") or it.get("large_capsule") or it.get("icon") or "")
                offers.append(
                    {
                        "title": title,
                        "steam_app_id": None,
                        "store": "Humble Store",
                        "price_try": price_try,
                        "normal_price_try": normal_try,
                        "discount_pct": max(0, min(99, disc)),
                        "orig_price": amt,
                        "orig_currency": cur,
                        "url": f"https://www.humblebundle.com/store/{hurl}",
                        "thumb": thumb,
                        "description": "Humble Store dijital mağaza teklifi (çoğu oyun Steam/DRM-free anahtar içerir).",
                        "linux_native": linux_ok,
                        "platforms": plats,
                        "source_api": "humble",
                    }
                )
    except Exception:
        pass
    offers.extend(_fetch_cheapshark_offers(query, rates, store_id="11", forced_store_name="Humble Store", page_size=24))
    return offers


def _fetch_fanatical_offers(query: str, rates: dict[str, float]) -> list[dict[str, Any]]:
    return _fetch_cheapshark_offers(query, rates, store_id="15", forced_store_name="Fanatical", page_size=28)


def _fetch_cheapshark_offers(
    query: str,
    rates: dict[str, float],
    store_id: str | None = None,
    forced_store_name: str | None = None,
    page_size: int = 60,
) -> list[dict[str, Any]]:
    stores = _fetch_cheapshark_stores()
    offers: list[dict[str, Any]] = []
    params: dict[str, Any] = {"pageSize": page_size}
    if store_id:
        params["storeID"] = store_id
    if query.strip():
        params["title"] = query.strip()
        params["sortBy"] = "Price"
    else:
        params["sortBy"] = "Deal Rating"
        params["onSale"] = "1"
    try:
        data = http_get_json("https://www.cheapshark.com/api/1.0/deals", params=params, timeout=10.0)
        if not isinstance(data, list):
            return []
        for row in data:
            if not isinstance(row, dict):
                continue
            title = str(row.get("title") or "").strip()
            deal_id = str(row.get("dealID") or "").strip()
            sid = str(row.get("storeID") or store_id or "").strip()
            if not title or not deal_id:
                continue
            sale_usd = float(row.get("salePrice") or 0.0)
            norm_usd = float(row.get("normalPrice") or sale_usd)
            savings = float(row.get("savings") or 0.0)
            price_try = convert_to_try(sale_usd, "USD", rates)
            normal_try = convert_to_try(norm_usd, "USD", rates)
            disc = int(round(savings))
            if disc <= 0 and normal_try > price_try and normal_try > 0:
                disc = int(round((1.0 - (price_try / normal_try)) * 100))
            steam_id = str(row.get("steamAppID") or "").strip() or None
            store_name = forced_store_name or stores.get(sid) or canonical_store_name(f"Store {sid}")
            thumb = _steam_header_url(steam_id) or str(row.get("thumb") or "")
            offers.append(
                {
                    "title": title,
                    "steam_app_id": steam_id,
                    "store": store_name,
                    "price_try": price_try,
                    "normal_price_try": normal_try,
                    "discount_pct": max(0, min(99, disc)),
                    "orig_price": sale_usd,
                    "orig_currency": "USD",
                    "url": f"https://www.cheapshark.com/redirect?dealID={urllib.parse.quote(deal_id)}",
                    "thumb": thumb,
                    "source_api": "cheapshark",
                }
            )
    except Exception:
        pass
    return offers


def _load_itad_api_key() -> str:
    env_key = os.environ.get("ITAD_API_KEY", "").strip()
    if env_key:
        return env_key
    cfg = store_config_path()
    if cfg.is_file():
        try:
            data = json.loads(cfg.read_text(encoding="utf-8"))
            if isinstance(data, dict):
                return str(data.get("itad_api_key") or "").strip()
        except (OSError, json.JSONDecodeError):
            pass
    return ""


def _fetch_itad_offers(query: str, rates: dict[str, float]) -> list[dict[str, Any]]:
    api_key = _load_itad_api_key()
    if not api_key or not query.strip():
        return []
    offers: list[dict[str, Any]] = []
    try:
        games = http_get_json(
            "https://api.isthereanydeal.com/games/search/v1",
            params={"key": api_key, "title": query.strip(), "results": 10},
            timeout=8.0,
        )
        if not isinstance(games, list) or not games:
            return []
        id_to_title = {str(g["id"]): str(g.get("title") or "") for g in games if isinstance(g, dict) and g.get("id")}
        if not id_to_title:
            return []
        prices = http_post_json(
            "https://api.isthereanydeal.com/games/prices/v2",
            payload=list(id_to_title.keys()),
            params={"key": api_key, "country": "TR"},
            timeout=10.0,
        )
        if not isinstance(prices, list):
            return []
        for gnode in prices:
            if not isinstance(gnode, dict):
                continue
            gid = str(gnode.get("id") or "")
            title = id_to_title.get(gid) or ""
            for deal in gnode.get("deals") or []:
                if not isinstance(deal, dict):
                    continue
                shop = canonical_store_name(str((deal.get("shop") or {}).get("name") or ""))
                pinfo = deal.get("price") or {}
                rinfo = deal.get("regular") or {}
                amount = float(pinfo.get("amount") or 0.0)
                cur = str(pinfo.get("currency") or "USD").upper()
                reg_amount = float(rinfo.get("amount") or amount)
                reg_cur = str(rinfo.get("currency") or cur).upper()
                price_try = convert_to_try(amount, cur, rates)
                normal_try = convert_to_try(reg_amount, reg_cur, rates)
                disc = int(deal.get("cut") or 0)
                url = str(deal.get("url") or "")
                if title and url:
                    offers.append(
                        {
                            "title": title,
                            "steam_app_id": None,
                            "store": shop,
                            "price_try": price_try,
                            "normal_price_try": normal_try,
                            "discount_pct": max(0, min(99, disc)),
                            "orig_price": amount,
                            "orig_currency": cur,
                            "url": url,
                            "thumb": "",
                            "source_api": "itad",
                        }
                    )
    except Exception:
        pass
    return offers


def build_curated_game_offers(query: str, rates: dict[str, float]) -> list[dict[str, Any]]:
    qlow = query.strip().lower()
    offers: list[dict[str, Any]] = []
    for game in CURATED_GAME_CATALOG:
        haystack = " ".join([game["title"], game["developer"], *game["genres"]]).lower()
        if qlow and qlow not in haystack:
            continue
        sid = str(game["steam_app_id"])
        for o in game["offers"]:
            price_try = convert_to_try(float(o["usd"]), "USD", rates)
            normal_try = convert_to_try(float(o["norm_usd"]), "USD", rates)
            disc = 0
            if normal_try > price_try and normal_try > 0:
                disc = int(round((1.0 - (price_try / normal_try)) * 100))
            offers.append(
                {
                    "title": game["title"],
                    "steam_app_id": sid,
                    "store": o["store"],
                    "price_try": price_try,
                    "normal_price_try": normal_try,
                    "discount_pct": max(0, min(99, disc)),
                    "orig_price": float(o["usd"]),
                    "orig_currency": "USD",
                    "url": o["url"],
                    "thumb": _steam_header_url(sid),
                    "description": game["description"],
                    "developer": game["developer"],
                    "publisher": game["publisher"],
                    "genres": list(game["genres"]),
                    "release_date": game["release_date"],
                    "linux_native": bool(game["linux_native"]),
                    "platforms": list(game["platforms"]),
                    "baseline_protondb": game["baseline_protondb"],
                    "source_api": "curated",
                }
            )
    return offers


def consolidate_game_offers(raw_offers: list[dict[str, Any]], sort_by: str = "best_price") -> list[dict[str, Any]]:
    """Collapse multi-store offers for the same game into ONE unified card with full metadata & ProtonDB."""
    groups: dict[str, dict[str, Any]] = {}
    steam_to_key: dict[str, str] = {}
    norm_to_key: dict[str, str] = {}

    for off in raw_offers:
        title = str(off.get("title") or "").strip()
        if not title:
            continue
        norm = normalize_game_title(title)
        if not norm:
            continue
        steam_id = str(off.get("steam_app_id") or "").strip() or None
        cur_match = (_CURATED_BY_STEAM.get(steam_id) if steam_id else None) or _CURATED_BY_NORM.get(norm)
        if not steam_id and cur_match and cur_match.get("steam_app_id"):
            steam_id = str(cur_match["steam_app_id"])

        gkey = None
        if steam_id and steam_id in steam_to_key:
            gkey = steam_to_key[steam_id]
        elif norm in norm_to_key:
            gkey = norm_to_key[norm]
        else:
            gkey = f"steam:{steam_id}" if steam_id else f"title:{norm}"
            groups[gkey] = {
                "game_id": gkey,
                "title": title,
                "norm_title": norm,
                "steam_app_id": steam_id,
                "thumb": str(off.get("thumb") or _steam_header_url(steam_id)),
                "description": str(off.get("description") or ""),
                "developer": str(off.get("developer") or ""),
                "publisher": str(off.get("publisher") or ""),
                "genres": list(off.get("genres") or []),
                "release_date": str(off.get("release_date") or ""),
                "linux_native": bool(off.get("linux_native", False)),
                "platforms": list(off.get("platforms") or []),
                "baseline_protondb": str(off.get("baseline_protondb") or ""),
                "stores_map": {},
            }
            norm_to_key[norm] = gkey
            if steam_id:
                steam_to_key[steam_id] = gkey

        grp = groups[gkey]
        if steam_id and not grp.get("steam_app_id"):
            grp["steam_app_id"] = steam_id
            steam_to_key[steam_id] = gkey
        if (not grp.get("thumb") or "capsule_sm_120" in grp["thumb"]) and off.get("thumb"):
            grp["thumb"] = str(off["thumb"])
        if not grp.get("thumb") and steam_id:
            grp["thumb"] = _steam_header_url(steam_id)
        for field in ("description", "developer", "publisher", "release_date", "baseline_protondb"):
            if not grp.get(field) and off.get(field):
                grp[field] = str(off[field])
        if not grp.get("genres") and off.get("genres"):
            grp["genres"] = list(off["genres"])
        if off.get("linux_native"):
            grp["linux_native"] = True
        if off.get("platforms"):
            merged = list(grp.get("platforms") or [])
            for p in off["platforms"]:
                if p not in merged:
                    merged.append(p)
            grp["platforms"] = merged

        if cur_match:
            for field in ("description", "developer", "publisher", "release_date", "baseline_protondb"):
                if not grp.get(field) and cur_match.get(field):
                    grp[field] = str(cur_match[field])
            if not grp.get("genres") and cur_match.get("genres"):
                grp["genres"] = list(cur_match["genres"])
            if cur_match.get("linux_native"):
                grp["linux_native"] = True
            if not grp.get("platforms") and cur_match.get("platforms"):
                grp["platforms"] = list(cur_match["platforms"])

        store_label = canonical_store_name(str(off.get("store") or "Mağaza"))
        store_key = store_label.lower()
        if store_key == "steam" and "steam tr" in grp["stores_map"]:
            store_key = "steam tr"
        elif store_key == "steam tr" and "steam" in grp["stores_map"]:
            existing_steam = grp["stores_map"].pop("steam")
            grp["stores_map"]["steam tr"] = existing_steam

        price_try = float(off.get("price_try") or 0.0)
        normal_try = float(off.get("normal_price_try") or price_try)
        disc = int(off.get("discount_pct") or 0)
        if disc <= 0 and normal_try > price_try and normal_try > 0:
            disc = int(round((1.0 - (price_try / normal_try)) * 100))

        candidate = {
            "store": store_label,
            "store_slug": store_slug(store_label),
            "price_try": round(price_try, 2),
            "normal_price_try": round(normal_try, 2),
            "discount_pct": max(0, min(99, disc)),
            "orig_price": float(off.get("orig_price") or 0.0),
            "orig_currency": str(off.get("orig_currency") or "TRY"),
            "url": str(off.get("url") or ""),
            "source_api": str(off.get("source_api") or "store"),
        }

        prev = grp["stores_map"].get(store_key)
        if prev is None or candidate["price_try"] < prev["price_try"] or (
            candidate["price_try"] == prev["price_try"] and candidate["source_api"] == "steam_tr"
        ):
            grp["stores_map"][store_key] = candidate

    cards: list[dict[str, Any]] = []
    for grp in groups.values():
        offers_sorted = sorted(
            grp["stores_map"].values(),
            key=lambda x: (x["price_try"], -x["discount_pct"], x["store"]),
        )
        if not offers_sorted:
            continue
        best = offers_sorted[0]
        plats = list(grp.get("platforms") or [])
        if not plats:
            plats = ["Linux", "Windows"] if grp["linux_native"] else ["Windows (Proton)"]
        elif grp["linux_native"] and "Linux" not in plats:
            plats.insert(0, "Linux")

        store_names_list = ", ".join(o["store"] for o in offers_sorted[:4])
        desc = grp.get("description") or f"{store_names_list} mağazalarında satışta. Linux uyumluluğu ProtonDB üzerinden denetlenir."
        pdb = normalize_protondb_tier(
            grp.get("baseline_protondb") or ("native" if grp["linux_native"] else "pending"),
            linux_native=grp["linux_native"],
            steam_app_id=grp.get("steam_app_id"),
            source="baseline" if grp.get("baseline_protondb") else "pending",
        )
        cards.append(
            {
                "game_id": grp["game_id"],
                "title": grp["title"],
                "norm_title": grp["norm_title"],
                "steam_app_id": grp.get("steam_app_id"),
                "thumb": grp.get("thumb") or "",
                "cover_url": grp.get("thumb") or "",
                "description": desc,
                "developer": grp.get("developer") or "",
                "publisher": grp.get("publisher") or "",
                "genres": list(grp.get("genres") or []),
                "release_date": grp.get("release_date") or "",
                "linux_native": bool(grp["linux_native"]),
                "platforms": plats,
                "best_price_try": best["price_try"],
                "normal_price_try": best["normal_price_try"],
                "discount_pct": best["discount_pct"],
                "best_store": best["store"],
                "best_store_slug": best["store_slug"],
                "best_url": best["url"],
                "offers": offers_sorted,
                "other_offers": offers_sorted[1:],
                "protondb": pdb,
            }
        )

    return sort_game_cards(cards, sort_by=sort_by)


def sort_game_cards(cards: list[dict[str, Any]], sort_by: str = "best_price") -> list[dict[str, Any]]:
    out = list(cards)
    if sort_by == "discount":
        out.sort(key=lambda c: (-c["discount_pct"], c["best_price_try"], c["title"]))
    elif sort_by == "protondb":
        out.sort(key=lambda c: (-(c.get("protondb") or {}).get("rank", 1), c["best_price_try"], c["title"]))
    else:
        out.sort(key=lambda c: (c["best_price_try"], -c["discount_pct"], c["title"]))
    return out


def filter_game_cards(
    cards: list[dict[str, Any]],
    store_filter: str = "all",
    proton_filter: str = "all",
) -> list[dict[str, Any]]:
    sf = str(store_filter or "all").strip().lower()
    pf = str(proton_filter or "all").strip().lower()
    out: list[dict[str, Any]] = []
    for c in cards:
        if sf != "all":
            offer_slugs = {o.get("store_slug") for o in (c.get("offers") or [])}
            if sf not in offer_slugs:
                continue
        if pf != "all":
            tier = str((c.get("protondb") or {}).get("tier") or "pending").lower()
            if pf == "native" and tier != "native":
                continue
            if pf == "platinum" and tier not in ("native", "platinum"):
                continue
            if pf == "linux_ready" and tier not in ("native", "platinum", "gold"):
                continue
        out.append(c)
    return out


def enrich_cards_with_protondb(
    cards: list[dict[str, Any]],
    max_live: int = 24,
    allow_network: bool = True,
) -> list[dict[str, Any]]:
    """Enrich game cards concurrently with live ProtonDB compatibility ratings."""
    if not cards:
        return cards
    targets = cards[:max_live]

    def _enrich_one(card: dict[str, Any]) -> None:
        sid = card.get("steam_app_id")
        if not sid and allow_network:
            sid = resolve_steam_app_id_for_title(card["title"], allow_network=True)
            if sid:
                card["steam_app_id"] = sid
                if not card.get("thumb"):
                    card["thumb"] = _steam_header_url(sid)
                    card["cover_url"] = card["thumb"]
        pdb = fetch_protondb_summary(
            sid,
            linux_native=bool(card.get("linux_native")),
            allow_network=allow_network,
        )
        card["protondb"] = pdb
        if pdb.get("linux_native"):
            card["linux_native"] = True
            if "Linux" not in card["platforms"]:
                card["platforms"].insert(0, "Linux")

    if allow_network and len(targets) > 1:
        with ThreadPoolExecutor(max_workers=6) as pool:
            futs = [pool.submit(_enrich_one, c) for c in targets]
            for f in as_completed(futs):
                try:
                    f.result()
                except Exception:
                    pass
    else:
        for c in targets:
            _enrich_one(c)
    return cards


def search_game_deals(
    query: str,
    sort_by: str = "best_price",
    store_filter: str = "all",
    proton_filter: str = "all",
    allow_network: bool = True,
) -> dict[str, Any]:
    fx = fetch_fx_rates_try() if allow_network else {"rates": {"USD": 38.50, "EUR": 41.80, "GBP": 48.90, "TRY": 1.0}, "source": "offline"}
    rates = fx["rates"]
    raw_offers: list[dict[str, Any]] = []
    store_counts: dict[str, int] = {}
    offline_fallback = False

    if allow_network:
        sf = str(store_filter or "all").strip().lower()
        tasks: list[tuple[str, Any]] = []
        if sf in ("all", "steam"):
            tasks.append(("steam", lambda: _fetch_steam_tr_offers(query, rates)))
        if sf in ("all", "epic"):
            tasks.append(("epic", lambda: _fetch_epic_offers(query, rates)))
        if sf in ("all", "gog"):
            tasks.append(("gog", lambda: _fetch_gog_offers(query, rates)))
        if sf in ("all", "humble"):
            tasks.append(("humble", lambda: _fetch_humble_offers(query, rates)))
        if sf in ("all", "fanatical"):
            tasks.append(("fanatical", lambda: _fetch_fanatical_offers(query, rates)))
        if sf == "all":
            tasks.append(("cheapshark", lambda: _fetch_cheapshark_offers(query, rates)))
            tasks.append(("itad", lambda: _fetch_itad_offers(query, rates)))

        with ThreadPoolExecutor(max_workers=len(tasks) or 1) as pool:
            fut_map = {pool.submit(fn): name for name, fn in tasks}
            for fut in as_completed(fut_map):
                try:
                    res = fut.result()
                    if isinstance(res, list):
                        raw_offers.extend(res)
                except Exception:
                    pass

    if not raw_offers:
        raw_offers.extend(build_curated_game_offers(query, rates))
        offline_fallback = True
    elif not query.strip():
        # Ensure all 5 requested stores have representation on the showcase
        present_slugs = {store_slug(o.get("store", "")) for o in raw_offers}
        for co in build_curated_game_offers("", rates):
            if store_slug(co["store"]) not in present_slugs:
                raw_offers.append(co)

    for off in raw_offers:
        sl = store_slug(off.get("store", ""))
        store_counts[sl] = store_counts.get(sl, 0) + 1

    cards = consolidate_game_offers(raw_offers, sort_by=sort_by)
    cards = enrich_cards_with_protondb(cards, max_live=24, allow_network=allow_network)
    cards = filter_game_cards(cards, store_filter=store_filter, proton_filter=proton_filter)
    cards = sort_game_cards(cards, sort_by=sort_by)

    return {
        "query": query,
        "fx": fx,
        "cards": cards,
        "raw_offer_count": len(raw_offers),
        "store_counts": store_counts,
        "offline_fallback": offline_fallback,
    }


def load_watchlist(path: Path | None = None) -> list[dict[str, Any]]:
    fp = path or watchlist_path()
    if fp.is_file():
        try:
            data = json.loads(fp.read_text(encoding="utf-8"))
            if isinstance(data, list):
                return [x for x in data if isinstance(x, dict)]
        except (OSError, json.JSONDecodeError):
            pass
    return []


def save_watchlist(items: list[dict[str, Any]], path: Path | None = None) -> Path:
    fp = path or watchlist_path()
    fp.parent.mkdir(parents=True, exist_ok=True)
    fp.write_text(json.dumps(items, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return fp


def add_watchlist_item(
    card: dict[str, Any],
    target_price_try: float,
    path: Path | None = None,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    items = load_watchlist(path)
    gid = str(card.get("game_id") or f"title:{normalize_game_title(card.get('title', ''))}")
    entry = {
        "game_id": gid,
        "title": str(card.get("title") or "Oyun"),
        "norm_title": normalize_game_title(str(card.get("title") or "")),
        "steam_app_id": card.get("steam_app_id"),
        "thumb": str(card.get("thumb") or card.get("cover_url") or ""),
        "protondb": dict(card.get("protondb") or {}),
        "target_price_try": round(max(0.0, float(target_price_try)), 2),
        "last_price_try": round(float(card.get("best_price_try") or 0.0), 2),
        "last_store": str(card.get("best_store") or "Mağaza"),
        "last_discount_pct": int(card.get("discount_pct") or 0),
        "best_url": str(card.get("best_url") or ""),
        "last_notified_price_try": None,
        "added_at": now_iso(),
    }
    items = [it for it in items if it.get("game_id") != gid]
    items.insert(0, entry)
    save_watchlist(items, path)
    return items, entry


def remove_watchlist_item(game_id: str, path: Path | None = None) -> list[dict[str, Any]]:
    items = [it for it in load_watchlist(path) if it.get("game_id") != game_id]
    save_watchlist(items, path)
    return items


def format_price_drop_card(
    title: str,
    current_price_try: float,
    target_price_try: float,
    store_name: str,
    discount_pct: int,
    url: str,
) -> str:
    return (
        f"[BörüStore Fiyat Alarmı] {title}\n"
        f"En Ucuz Mağaza: {store_name} | Güncel: {format_try(current_price_try)} (-%{discount_pct})\n"
        f"Hedef TL: {format_try(target_price_try)}\n"
        f"Bağlantı: {url}"
    )


def trigger_price_alert(
    item: dict[str, Any],
    current_price_try: float,
    store_name: str,
    discount_pct: int,
    url: str,
) -> dict[str, Any]:
    title = str(item.get("title") or "Oyun")
    target = float(item.get("target_price_try") or 0.0)
    card_text = format_price_drop_card(title, current_price_try, target, store_name, discount_pct, url)

    notified = False
    if shutil.which("notify-send"):
        rc, _, _ = run_cmd(
            [
                "notify-send",
                "-a",
                "BörüStore",
                f"{title} Hedef Fiyatta!",
                f"{store_name}: {format_try(current_price_try)} (-%{discount_pct})",
            ],
            timeout=4.0,
        )
        notified = rc == 0

    drop_ok, drop_msg = send_to_borudrop(text=card_text, source="boru-store")
    return {
        "game_id": item.get("game_id"),
        "title": title,
        "price_try": current_price_try,
        "target_price_try": target,
        "store": store_name,
        "discount_pct": discount_pct,
        "url": url,
        "desktop_notified": notified,
        "borudrop_sent": drop_ok,
        "borudrop_msg": drop_msg,
        "card_text": card_text,
    }


def evaluate_watchlist_alerts(
    watchlist: list[dict[str, Any]],
    current_cards_by_id: dict[str, dict[str, Any]],
    notify: bool = True,
    watchlist_file: Path | None = None,
) -> list[dict[str, Any]]:
    alerts: list[dict[str, Any]] = []
    changed = False

    by_norm: dict[str, dict[str, Any]] = {}
    for card in current_cards_by_id.values():
        nt = normalize_game_title(str(card.get("title") or ""))
        if nt:
            by_norm[nt] = card

    for item in watchlist:
        gid = str(item.get("game_id") or "")
        nt = normalize_game_title(str(item.get("title") or ""))
        card = current_cards_by_id.get(gid) or by_norm.get(nt)
        if not card:
            continue

        cur_price = float(card.get("best_price_try") or 0.0)
        target = float(item.get("target_price_try") or 0.0)
        store_name = str(card.get("best_store") or item.get("last_store") or "Mağaza")
        disc = int(card.get("discount_pct") or 0)
        url = str(card.get("best_url") or item.get("best_url") or "")

        item["last_price_try"] = cur_price
        item["last_store"] = store_name
        item["last_discount_pct"] = disc
        if url:
            item["best_url"] = url
        if card.get("thumb") and not item.get("thumb"):
            item["thumb"] = str(card["thumb"])
        if card.get("protondb"):
            item["protondb"] = dict(card["protondb"])
        changed = True

        prev_notified = item.get("last_notified_price_try")
        if cur_price <= target and (prev_notified is None or cur_price < float(prev_notified)):
            if notify:
                alert = trigger_price_alert(item, cur_price, store_name, disc, url)
            else:
                alert = {
                    "game_id": gid,
                    "title": item.get("title"),
                    "price_try": cur_price,
                    "target_price_try": target,
                    "store": store_name,
                    "discount_pct": disc,
                    "url": url,
                    "desktop_notified": False,
                    "borudrop_sent": False,
                    "card_text": format_price_drop_card(
                        str(item.get("title") or ""), cur_price, target, store_name, disc, url
                    ),
                }
            item["last_notified_price_try"] = cur_price
            alerts.append(alert)

    if changed and watchlist_file is not None:
        save_watchlist(watchlist, watchlist_file)
    elif changed and notify:
        save_watchlist(watchlist)
    return alerts


def check_watchlist_live(notify: bool = True, path: Path | None = None) -> list[dict[str, Any]]:
    items = load_watchlist(path)
    if not items:
        return []
    cards_map: dict[str, dict[str, Any]] = {}
    for item in items:
        title = str(item.get("title") or "").strip()
        if not title:
            continue
        res = search_game_deals(title)
        for c in res.get("cards") or []:
            cards_map[str(c["game_id"])] = c
    return evaluate_watchlist_alerts(items, cards_map, notify=notify, watchlist_file=path or watchlist_path())
