//! Multi-store game price comparator (Steam TR, Epic, GOG, Humble, Fanatical),
//! ProtonDB Linux compatibility engine, Steam/Wine/Waydroid helpers, and watchlist.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::catalog::list_installed_protons;
use crate::http_cache::{
    build_url_with_query, convert_to_try, default_fx_rates, fetch_fx_rates_try, find_in_path,
    format_try, http_get_json, now_iso, protondb_cache_path, run_cmd_args, unix_now_secs,
    watchlist_path, write_atomic_json, FxRatesInfo,
};

pub const PROTONDB_TTL_SECONDS: u64 = 86_400;

pub const GAME_STORES: &[(&str, &str)] = &[
    ("all", "Tüm Mağazalar"),
    ("steam", "Steam TR"),
    ("epic", "Epic Games"),
    ("gog", "GOG"),
    ("humble", "Humble Store"),
    ("fanatical", "Fanatical"),
];

pub const PROTON_FILTERS: &[(&str, &str)] = &[
    ("all", "Tüm Uyumluluklar"),
    ("linux_ready", "Linux Hazır (Yerel/Plat/Gold)"),
    ("native", "Linux Yerel"),
    ("platinum", "Platinum+"),
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProtonDbInfo {
    pub tier: String,
    pub label: String,
    pub badge_text: String,
    pub detail: String,
    pub level: String,
    pub css_class: String,
    pub total_reports: u64,
    pub confidence: String,
    pub score: Option<f64>,
    pub linux_native: bool,
    pub rank: u8,
    pub steam_app_id: Option<String>,
    pub url: String,
    pub source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameOffer {
    pub title: String,
    pub steam_app_id: Option<String>,
    pub store: String,
    pub store_slug: String,
    pub price_try: f64,
    pub normal_price_try: f64,
    pub discount_pct: u32,
    pub orig_price: f64,
    pub orig_currency: String,
    pub url: String,
    pub thumb: String,
    pub description: String,
    pub developer: String,
    pub publisher: String,
    pub genres: Vec<String>,
    pub release_date: String,
    pub linux_native: bool,
    pub platforms: Vec<String>,
    pub source_api: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameCard {
    pub game_id: String,
    pub title: String,
    pub norm_title: String,
    pub steam_app_id: Option<String>,
    pub thumb: String,
    pub cover_url: String,
    pub description: String,
    pub developer: String,
    pub publisher: String,
    pub genres: Vec<String>,
    pub release_date: String,
    pub linux_native: bool,
    pub platforms: Vec<String>,
    pub best_store: String,
    pub best_store_slug: String,
    pub best_price_try: f64,
    pub normal_price_try: f64,
    pub discount_pct: u32,
    pub best_url: String,
    pub offers: Vec<GameOffer>,
    pub protondb: ProtonDbInfo,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameSearchResult {
    pub query: String,
    pub fx: FxRatesInfo,
    pub cards: Vec<GameCard>,
    pub raw_offer_count: usize,
    pub store_counts: BTreeMap<String, usize>,
    pub offline_fallback: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WatchlistItem {
    pub game_id: String,
    pub title: String,
    pub norm_title: String,
    pub steam_app_id: Option<String>,
    pub thumb: String,
    pub protondb: Option<ProtonDbInfo>,
    pub target_price_try: f64,
    pub last_price_try: f64,
    pub last_store: String,
    pub last_discount_pct: u32,
    pub best_url: String,
    pub last_notified_price_try: Option<f64>,
    pub added_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PriceAlert {
    pub game_id: String,
    pub title: String,
    pub price_try: f64,
    pub target_price_try: f64,
    pub store: String,
    pub discount_pct: u32,
    pub url: String,
    pub desktop_notified: bool,
    pub borudrop_sent: bool,
    pub card_text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SteamAppManifest {
    pub appid: String,
    pub name: String,
    pub last_played_ts: Option<i64>,
    pub size_on_disk: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GamingStackStatus {
    pub steam: bool,
    pub wine: bool,
    pub umu: bool,
    pub gamemode: bool,
    pub mangohud: bool,
    pub waydroid: bool,
    pub boru_win: bool,
    pub boru_vault: bool,
    pub proton_ge_count: usize,
}

struct CuratedOfferSeed {
    store: &'static str,
    usd: f64,
    norm_usd: f64,
    url: &'static str,
}

struct CuratedGameSeed {
    title: &'static str,
    steam_app_id: &'static str,
    developer: &'static str,
    publisher: &'static str,
    genres: &'static [&'static str],
    release_date: &'static str,
    linux_native: bool,
    baseline_protondb: &'static str,
    description: &'static str,
    offers: &'static [CuratedOfferSeed],
}

const CURATED_GAMES: &[CuratedGameSeed] = &[
    CuratedGameSeed {
        title: "Cyberpunk 2077",
        steam_app_id: "1091500",
        developer: "CD PROJEKT RED",
        publisher: "CD PROJEKT RED",
        genres: &["Aksiyon", "RYO", "Açık Dünya"],
        release_date: "2020-12-10",
        linux_native: false,
        baseline_protondb: "gold",
        description: "Night City'de geçen açık dünya aksiyon-RYO. Sibernetik geliştirmeler, derin hikâye ve geniş yan görev ağıyla yüksek tempolu bilimkurgu deneyimi.",
        offers: &[
            CuratedOfferSeed { store: "Steam TR", usd: 29.99, norm_usd: 44.99, url: "https://store.steampowered.com/app/1091500/" },
            CuratedOfferSeed { store: "GOG", usd: 26.99, norm_usd: 59.99, url: "https://www.gog.com/en/game/cyberpunk_2077" },
            CuratedOfferSeed { store: "Epic Games Store TR", usd: 24.99, norm_usd: 49.99, url: "https://store.epicgames.com/tr/p/cyberpunk-2077" },
        ],
    },
    CuratedGameSeed {
        title: "The Witcher 3: Wild Hunt",
        steam_app_id: "292030",
        developer: "CD PROJEKT RED",
        publisher: "CD PROJEKT RED",
        genres: &["RYO", "Açık Dünya", "Macera"],
        release_date: "2015-05-19",
        linux_native: false,
        baseline_protondb: "platinum",
        description: "Canavar avcısı Rivialı Geralt ile savaşın yorduğu fantastik dünyada geçen, zengin diyaloglara ve ödüllü görev tasarımına sahip efsanevi RYO.",
        offers: &[
            CuratedOfferSeed { store: "GOG", usd: 9.99, norm_usd: 39.99, url: "https://www.gog.com/en/game/the_witcher_3_wild_hunt_game_of_the_year_edition" },
            CuratedOfferSeed { store: "Steam TR", usd: 11.99, norm_usd: 29.99, url: "https://store.steampowered.com/app/292030/" },
            CuratedOfferSeed { store: "Epic Games Store TR", usd: 12.99, norm_usd: 39.99, url: "https://store.epicgames.com/tr/p/the-witcher-3-wild-hunt" },
        ],
    },
    CuratedGameSeed {
        title: "Baldur's Gate 3",
        steam_app_id: "1086940",
        developer: "Larian Studios",
        publisher: "Larian Studios",
        genres: &["RYO", "Strateji", "Eşli"],
        release_date: "2023-08-03",
        linux_native: false,
        baseline_protondb: "platinum",
        description: "Unutulmuş Diyarlar'da sıra tabanlı D&D 5e savaşları, devasa seçim özgürlüğü ve tek/çok oyunculu sinematik rol yapma başyapıtı.",
        offers: &[
            CuratedOfferSeed { store: "Steam TR", usd: 34.99, norm_usd: 34.99, url: "https://store.steampowered.com/app/1086940/" },
            CuratedOfferSeed { store: "GOG", usd: 47.99, norm_usd: 59.99, url: "https://www.gog.com/en/game/baldurs_gate_3" },
        ],
    },
    CuratedGameSeed {
        title: "Elden Ring",
        steam_app_id: "1245620",
        developer: "FromSoftware",
        publisher: "Bandai Namco",
        genres: &["Aksiyon RYO", "Souls-like", "Açık Dünya"],
        release_date: "2022-02-25",
        linux_native: false,
        baseline_protondb: "gold",
        description: "Aradaki Topraklar'da keşif özgürlüğünü ustalık isteyen dövüş mekanikleri ve görkemli boss karşılaşmalarıyla birleştiren aksiyon-RYO.",
        offers: &[
            CuratedOfferSeed { store: "Fanatical", usd: 35.99, norm_usd: 59.99, url: "https://www.fanatical.com/en/game/elden-ring" },
            CuratedOfferSeed { store: "Humble Store", usd: 41.99, norm_usd: 59.99, url: "https://www.humblebundle.com/store/elden-ring" },
            CuratedOfferSeed { store: "Steam TR", usd: 39.99, norm_usd: 39.99, url: "https://store.steampowered.com/app/1245620/" },
        ],
    },
    CuratedGameSeed {
        title: "Hades",
        steam_app_id: "1145360",
        developer: "Supergiant Games",
        publisher: "Supergiant Games",
        genres: &["Roguelike", "Aksiyon", "Bağımsız"],
        release_date: "2020-09-17",
        linux_native: false,
        baseline_protondb: "platinum",
        description: "Yunan mitolojisinin yeraltı dünyasından kaçmaya çalışan Zagreus'u yönettiğiniz, akıcı dövüşlü ve sürükleyici anlatılı ödüllü roguelike.",
        offers: &[
            CuratedOfferSeed { store: "Steam TR", usd: 4.99, norm_usd: 12.49, url: "https://store.steampowered.com/app/1145360/" },
            CuratedOfferSeed { store: "Epic Games Store TR", usd: 6.49, norm_usd: 14.99, url: "https://store.epicgames.com/tr/p/hades" },
        ],
    },
    CuratedGameSeed {
        title: "Hollow Knight",
        steam_app_id: "367520",
        developer: "Team Cherry",
        publisher: "Team Cherry",
        genres: &["Metroidvania", "Platform", "Bağımsız"],
        release_date: "2017-02-24",
        linux_native: true,
        baseline_protondb: "native",
        description: "El çizimi yeraltı krallığı Hallownest'i keşfettiğiniz, kusursuz kontrolleri ve atmosferik müzikleriyle öne çıkan yerel Linux metroidvania.",
        offers: &[
            CuratedOfferSeed { store: "Steam TR", usd: 3.99, norm_usd: 7.99, url: "https://store.steampowered.com/app/367520/" },
            CuratedOfferSeed { store: "GOG", usd: 7.49, norm_usd: 14.99, url: "https://www.gog.com/en/game/hollow_knight" },
            CuratedOfferSeed { store: "Humble Store", usd: 7.49, norm_usd: 14.99, url: "https://www.humblebundle.com/store/hollow-knight" },
        ],
    },
    CuratedGameSeed {
        title: "Stardew Valley",
        steam_app_id: "413150",
        developer: "ConcernedApe",
        publisher: "ConcernedApe",
        genres: &["Simülasyon", "RYO", "Eşli"],
        release_date: "2016-02-26",
        linux_native: true,
        baseline_protondb: "native",
        description: "Dedenizden kalan eski çiftliği yenileyip kasaba sakinleriyle bağ kurduğunuz, yerel Linux destekli sıcak çiftlik simülasyonu.",
        offers: &[
            CuratedOfferSeed { store: "Steam TR", usd: 5.99, norm_usd: 5.99, url: "https://store.steampowered.com/app/413150/" },
            CuratedOfferSeed { store: "GOG", usd: 11.99, norm_usd: 14.99, url: "https://www.gog.com/en/game/stardew_valley" },
            CuratedOfferSeed { store: "Humble Store", usd: 14.99, norm_usd: 14.99, url: "https://www.humblebundle.com/store/stardew-valley" },
        ],
    },
    CuratedGameSeed {
        title: "Disco Elysium - The Final Cut",
        steam_app_id: "632470",
        developer: "ZA/UM",
        publisher: "ZA/UM",
        genres: &["RYO", "Hikâye Odaklı", "Dedektif"],
        release_date: "2019-10-15",
        linux_native: false,
        baseline_protondb: "platinum",
        description: "Özgün beceri sistemi ve eksiksiz seslendirmesiyle hafızasını yitirmiş bir dedektifi yönettiğiniz, edebiyat tadında politik-polisiye RYO.",
        offers: &[
            CuratedOfferSeed { store: "Epic Games Store TR", usd: 8.99, norm_usd: 35.99, url: "https://store.epicgames.com/tr/p/disco-elysium" },
            CuratedOfferSeed { store: "Fanatical", usd: 9.49, norm_usd: 39.99, url: "https://www.fanatical.com/en/game/disco-elysium-the-final-cut" },
            CuratedOfferSeed { store: "GOG", usd: 9.99, norm_usd: 39.99, url: "https://www.gog.com/en/game/disco_elysium_the_final_cut" },
        ],
    },
    CuratedGameSeed {
        title: "Factorio",
        steam_app_id: "427520",
        developer: "Wube Software",
        publisher: "Wube Software",
        genres: &["Otomasyon", "Strateji", "İnşa"],
        release_date: "2020-08-14",
        linux_native: true,
        baseline_protondb: "native",
        description: "Yabancı bir gezegende kaynak toplayıp dev otomasyon fabrikaları kurduğunuz, kusursuz yerel Linux performansıyla efsaneleşen mühendislik oyunu.",
        offers: &[
            CuratedOfferSeed { store: "Steam TR", usd: 17.99, norm_usd: 17.99, url: "https://store.steampowered.com/app/427520/" },
            CuratedOfferSeed { store: "Humble Store", usd: 35.00, norm_usd: 35.00, url: "https://www.humblebundle.com/store/factorio" },
        ],
    },
    CuratedGameSeed {
        title: "Metro Exodus",
        steam_app_id: "412020",
        developer: "4A Games",
        publisher: "Deep Silver",
        genres: &["FPS", "Hayatta Kalma", "Hikâye"],
        release_date: "2019-02-15",
        linux_native: true,
        baseline_protondb: "native",
        description: "Aurora treniyle kıyamet sonrası Rusya'yı boydan boya kat ettiğiniz, yerel Linux destekli atmosferik birinci şahıs nişancı ve hayatta kalma oyunu.",
        offers: &[
            CuratedOfferSeed { store: "Steam TR", usd: 5.49, norm_usd: 22.99, url: "https://store.steampowered.com/app/412020/" },
            CuratedOfferSeed { store: "Fanatical", usd: 5.99, norm_usd: 29.99, url: "https://www.fanatical.com/en/game/metro-exodus" },
            CuratedOfferSeed { store: "GOG", usd: 6.99, norm_usd: 29.99, url: "https://www.gog.com/en/game/metro_exodus" },
        ],
    },
    CuratedGameSeed {
        title: "Deep Rock Galactic",
        steam_app_id: "548430",
        developer: "Ghost Ship Games",
        publisher: "Coffee Stain",
        genres: &["Eşli FPS", "Aksiyon", "Bilimkurgu"],
        release_date: "2020-05-13",
        linux_native: false,
        baseline_protondb: "gold",
        description: "Tamamen yok edilebilir mağaralarda 4 cüce madenciyle birlikte uzaylı sürülerine karşı maden çıkardığınız yüksek tempolu eşli aksiyon.",
        offers: &[
            CuratedOfferSeed { store: "Steam TR", usd: 4.94, norm_usd: 14.99, url: "https://store.steampowered.com/app/548430/" },
            CuratedOfferSeed { store: "Humble Store", usd: 9.89, norm_usd: 29.99, url: "https://www.humblebundle.com/store/deep-rock-galactic" },
        ],
    },
    CuratedGameSeed {
        title: "Red Dead Redemption 2",
        steam_app_id: "1174180",
        developer: "Rockstar Games",
        publisher: "Rockstar Games",
        genres: &["Aksiyon", "Açık Dünya", "Vahşi Batı"],
        release_date: "2019-12-05",
        linux_native: false,
        baseline_protondb: "gold",
        description: "Arthur Morgan ve Van der Linde çetesinin destansı hikâyesini benzersiz dünya detayıyla anlatan sinematik açık dünya klasiği.",
        offers: &[
            CuratedOfferSeed { store: "Fanatical", usd: 19.19, norm_usd: 59.99, url: "https://www.fanatical.com/en/game/red-dead-redemption-2" },
            CuratedOfferSeed { store: "Steam TR", usd: 19.79, norm_usd: 59.99, url: "https://store.steampowered.com/app/1174180/" },
            CuratedOfferSeed { store: "Epic Games Store TR", usd: 19.79, norm_usd: 59.99, url: "https://store.epicgames.com/tr/p/red-dead-redemption-2" },
            CuratedOfferSeed { store: "Humble Store", usd: 19.79, norm_usd: 59.99, url: "https://www.humblebundle.com/store/red-dead-redemption-2" },
        ],
    },
];

pub fn normalize_game_title(title: &str) -> String {
    let cleaned: String = title
        .to_lowercase()
        .chars()
        .map(|c| {
            if matches!(
                c,
                '™' | '®' | '©' | ':' | '–' | '—' | '-' | '\'' | '"' | '.' | ',' | '!' | '?'
            ) {
                ' '
            } else {
                c
            }
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn canonical_store_name(name: &str) -> String {
    let raw = name.trim();
    if raw.is_empty() {
        return "Mağaza".into();
    }
    match raw.to_ascii_lowercase().as_str() {
        "steam" => "Steam".into(),
        "steam tr" => "Steam TR".into(),
        "epic" | "epic games" | "epic games store" | "epic games store tr" => {
            "Epic Games Store TR".into()
        }
        "gog" | "gog.com" => "GOG".into(),
        "humble" | "humble store" | "humble bundle" => "Humble Store".into(),
        "fanatical" => "Fanatical".into(),
        "greenmangaming" => "GreenManGaming".into(),
        "gamersgate" => "GamersGate".into(),
        _ => raw.to_string(),
    }
}

pub fn store_slug(store_name: &str) -> String {
    let low = canonical_store_name(store_name).to_ascii_lowercase();
    if low.contains("steam") {
        "steam".into()
    } else if low.contains("epic") {
        "epic".into()
    } else if low.contains("gog") {
        "gog".into()
    } else if low.contains("humble") {
        "humble".into()
    } else if low.contains("fanatical") {
        "fanatical".into()
    } else {
        "other".into()
    }
}

pub fn steam_header_url(steam_app_id: Option<&str>) -> String {
    let sid = steam_app_id.unwrap_or("").trim();
    if !sid.is_empty() && sid.chars().all(|c| c.is_ascii_digit()) {
        format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{sid}/header.jpg")
    } else {
        String::new()
    }
}

fn format_count(n: u64) -> String {
    if n >= 1000 {
        format!("{:.1}B", (n as f64) / 1000.0).replace('.', ",")
    } else {
        n.to_string()
    }
}

pub fn normalize_protondb_tier(
    tier: Option<&str>,
    linux_native: bool,
    total_reports: u64,
    confidence: &str,
    score: Option<f64>,
    steam_app_id: Option<&str>,
    source: &str,
) -> ProtonDbInfo {
    let raw = tier.unwrap_or("").trim().to_ascii_lowercase();
    let (key, label, detail, level, css_class, rank) = if linux_native || raw == "native" {
        (
            "native",
            "Linux Yerel",
            "Doğrudan yerel Linux sürümü mevcut.",
            "ok",
            "boru-proton-native",
            6u8,
        )
    } else {
        match raw.as_str() {
            "platinum" => (
                "platinum",
                "ProtonDB: Platinum",
                "Kutudan çıktığı gibi kusursuz çalışır.",
                "ok",
                "boru-proton-platinum",
                5,
            ),
            "gold" => (
                "gold",
                "ProtonDB: Gold",
                "Küçük ayarlarla çok iyi çalışır.",
                "info",
                "boru-proton-gold",
                4,
            ),
            "silver" => (
                "silver",
                "ProtonDB: Silver",
                "Küçük sorunlarla oynanabilir.",
                "warn",
                "boru-proton-silver",
                3,
            ),
            "bronze" => (
                "bronze",
                "ProtonDB: Bronze",
                "Çalışır fakat çökmeler/hatalar görülebilir.",
                "warn",
                "boru-proton-bronze",
                2,
            ),
            "borked" => (
                "borked",
                "ProtonDB: Borked",
                "Şu an Linux/Proton üzerinde çalışmıyor.",
                "danger",
                "boru-proton-borked",
                0,
            ),
            _ => (
                "pending",
                "ProtonDB: Beklemede",
                "Henüz yeterli Linux topluluk raporu yok.",
                "neutral",
                "boru-proton-pending",
                1,
            ),
        }
    };

    let badge_text = if total_reports > 0 {
        format!("{label} ({})", format_count(total_reports))
    } else {
        label.to_string()
    };
    let clean_sid = steam_app_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let url = clean_sid
        .as_deref()
        .map(|s| format!("https://www.protondb.com/app/{s}"))
        .unwrap_or_default();

    ProtonDbInfo {
        tier: key.into(),
        label: label.into(),
        badge_text,
        detail: detail.into(),
        level: level.into(),
        css_class: css_class.into(),
        total_reports,
        confidence: confidence.to_string(),
        score,
        linux_native: linux_native || key == "native",
        rank,
        steam_app_id: clean_sid,
        url,
        source: source.into(),
    }
}

pub fn parse_protondb_summary_json(
    raw: &Value,
    steam_app_id: &str,
    linux_native: bool,
) -> Option<ProtonDbInfo> {
    let obj = raw.as_object()?;
    let tier = obj
        .get("tier")
        .or_else(|| obj.get("trendingTier"))
        .or_else(|| obj.get("bestReportedTier"))
        .and_then(|v| v.as_str())?;
    let total = obj.get("total").and_then(|v| v.as_u64()).unwrap_or(0);
    let confidence = obj
        .get("confidence")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let score = obj.get("score").and_then(|v| v.as_f64());
    Some(normalize_protondb_tier(
        Some(tier),
        linux_native,
        total,
        confidence,
        score,
        Some(steam_app_id),
        "protondb",
    ))
}

#[derive(Serialize, Deserialize)]
struct ProtonCacheRecord {
    ts: u64,
    tier: String,
    total: u64,
    confidence: String,
    score: Option<f64>,
}

pub fn fetch_protondb_summary(
    steam_app_id: Option<&str>,
    linux_native: bool,
    cache_path: Option<&Path>,
    allow_network: bool,
) -> ProtonDbInfo {
    let sid = steam_app_id.unwrap_or("").trim();
    if linux_native && sid.is_empty() {
        return normalize_protondb_tier(Some("native"), true, 0, "", None, None, "platform");
    }
    if sid.is_empty() || !sid.chars().all(|c| c.is_ascii_digit()) {
        return normalize_protondb_tier(
            Some("pending"),
            linux_native,
            0,
            "",
            None,
            None,
            "unavailable",
        );
    }

    let cpath = cache_path
        .map(PathBuf::from)
        .unwrap_or_else(protondb_cache_path);
    let now = unix_now_secs();

    let mut cache: BTreeMap<String, ProtonCacheRecord> = fs::read_to_string(&cpath)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();

    if let Some(hit) = cache.get(sid) {
        if now.saturating_sub(hit.ts) < PROTONDB_TTL_SECONDS {
            return normalize_protondb_tier(
                Some(&hit.tier),
                linux_native,
                hit.total,
                &hit.confidence,
                hit.score,
                Some(sid),
                "protondb-cache",
            );
        }
    }

    if allow_network {
        let url = format!("https://www.protondb.com/api/v1/reports/summaries/{sid}.json");
        if let Ok(raw) = http_get_json(&url, &[], 6) {
            if let Some(info) = parse_protondb_summary_json(&raw, sid, linux_native) {
                cache.insert(
                    sid.to_string(),
                    ProtonCacheRecord {
                        ts: now,
                        tier: info.tier.clone(),
                        total: info.total_reports,
                        confidence: info.confidence.clone(),
                        score: info.score,
                    },
                );
                let _ = write_atomic_json(&cpath, &cache);
                return info;
            }
        }
    }

    if let Some(cur) = CURATED_GAMES.iter().find(|g| g.steam_app_id == sid) {
        return normalize_protondb_tier(
            Some(cur.baseline_protondb),
            linux_native || cur.linux_native,
            0,
            "",
            None,
            Some(sid),
            "baseline",
        );
    }

    normalize_protondb_tier(Some("pending"), linux_native, 0, "", None, Some(sid), "pending")
}

pub fn build_curated_game_offers(query: &str, rates: &BTreeMap<String, f64>) -> Vec<GameOffer> {
    let qlow = query.trim().to_ascii_lowercase();
    let mut offers = Vec::new();
    for g in CURATED_GAMES {
        if !qlow.is_empty() {
            let hay = format!(
                "{} {} {} {}",
                g.title,
                g.developer,
                g.genres.join(" "),
                g.description
            )
            .to_ascii_lowercase();
            if !hay.contains(&qlow) {
                continue;
            }
        }
        let thumb = steam_header_url(Some(g.steam_app_id));
        let platforms = if g.linux_native {
            vec!["Linux".into(), "Windows".into(), "macOS".into()]
        } else {
            vec!["Windows (Proton)".into()]
        };
        for o in g.offers {
            let price_try = convert_to_try(o.usd, "USD", Some(rates));
            let normal_try = convert_to_try(o.norm_usd, "USD", Some(rates));
            let disc = if normal_try > price_try && normal_try > 0.0 {
                ((1.0 - (price_try / normal_try)) * 100.0).round().clamp(0.0, 99.0) as u32
            } else {
                0
            };
            let cname = canonical_store_name(o.store);
            let slug = store_slug(&cname);
            offers.push(GameOffer {
                title: g.title.into(),
                steam_app_id: Some(g.steam_app_id.into()),
                store: cname,
                store_slug: slug,
                price_try,
                normal_price_try: normal_try,
                discount_pct: disc,
                orig_price: o.usd,
                orig_currency: "USD".into(),
                url: o.url.into(),
                thumb: thumb.clone(),
                description: g.description.into(),
                developer: g.developer.into(),
                publisher: g.publisher.into(),
                genres: g.genres.iter().map(|s| (*s).to_string()).collect(),
                release_date: g.release_date.into(),
                linux_native: g.linux_native,
                platforms: platforms.clone(),
                source_api: "curated".into(),
            });
        }
    }
    offers
}

fn fetch_steam_tr_offers(query: &str, rates: &BTreeMap<String, f64>) -> Vec<GameOffer> {
    let q = query.trim();
    let mut offers = Vec::new();
    if !q.is_empty() {
        let Ok(url) = build_url_with_query(
            "https://store.steampowered.com/api/storesearch/",
            &[("term", q), ("l", "turkish"), ("cc", "tr")],
        ) else {
            return offers;
        };
        let Ok(data) = http_get_json(&url, &[], 8) else {
            return offers;
        };
        let Some(items) = data.get("items").and_then(|v| v.as_array()) else {
            return offers;
        };
        for it in items.iter().take(20) {
            let appid = it
                .get("id")
                .map(|v| v.to_string().trim_matches('"').to_string())
                .unwrap_or_default();
            let name = it.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            if appid.is_empty() || name.is_empty() {
                continue;
            }
            let Some(pobj) = it.get("price").and_then(|v| v.as_object()) else {
                continue;
            };
            let cur = pobj
                .get("currency")
                .and_then(|v| v.as_str())
                .unwrap_or("USD")
                .to_ascii_uppercase();
            let final_orig = pobj.get("final").and_then(|v| v.as_f64()).unwrap_or(0.0) / 100.0;
            let init_orig = pobj
                .get("initial")
                .and_then(|v| v.as_f64())
                .unwrap_or(final_orig * 100.0)
                / 100.0;
            let price_try = convert_to_try(final_orig, &cur, Some(rates));
            let normal_try = convert_to_try(init_orig, &cur, Some(rates));
            let mut disc = pobj
                .get("discount_percent")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32;
            if disc == 0 && normal_try > price_try && normal_try > 0.0 {
                disc = ((1.0 - price_try / normal_try) * 100.0).round() as u32;
            }
            let linux_ok = it
                .get("platforms")
                .and_then(|p| p.get("linux"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let platforms = if linux_ok {
                vec!["Linux".into(), "Windows".into()]
            } else {
                vec!["Windows (Proton)".into()]
            };
            offers.push(GameOffer {
                title: name.into(),
                steam_app_id: Some(appid.clone()),
                store: "Steam TR".into(),
                store_slug: "steam".into(),
                price_try,
                normal_price_try: normal_try,
                discount_pct: disc.min(99),
                orig_price: final_orig,
                orig_currency: cur,
                url: format!("https://store.steampowered.com/app/{appid}/"),
                thumb: steam_header_url(Some(&appid)),
                description: String::new(),
                developer: String::new(),
                publisher: String::new(),
                genres: Vec::new(),
                release_date: String::new(),
                linux_native: linux_ok,
                platforms,
                source_api: "steam_tr".into(),
            });
        }
    }
    offers
}

pub fn consolidate_game_offers(raw_offers: Vec<GameOffer>, sort_by: &str) -> Vec<GameCard> {
    let mut grouped: BTreeMap<String, Vec<GameOffer>> = BTreeMap::new();
    for off in raw_offers {
        let key = off
            .steam_app_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|sid| format!("steam:{sid}"))
            .unwrap_or_else(|| format!("title:{}", normalize_game_title(&off.title)));
        grouped.entry(key).or_default().push(off);
    }

    let mut cards = Vec::new();
    for (game_id, mut list) in grouped {
        list.sort_by(|a, b| {
            a.price_try
                .partial_cmp(&b.price_try)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.discount_pct.cmp(&a.discount_pct))
        });

        let Some(best) = list.first().cloned() else {
            continue;
        };
        let norm_title = normalize_game_title(&best.title);
        let curated = best
            .steam_app_id
            .as_deref()
            .and_then(|sid| CURATED_GAMES.iter().find(|g| g.steam_app_id == sid))
            .or_else(|| {
                CURATED_GAMES
                    .iter()
                    .find(|g| normalize_game_title(g.title) == norm_title)
            });

        let linux_native = list.iter().any(|o| o.linux_native)
            || curated.map(|c| c.linux_native).unwrap_or(false);
        let baseline = curated.map(|c| c.baseline_protondb).unwrap_or("pending");
        let pdb = normalize_protondb_tier(
            Some(baseline),
            linux_native,
            0,
            "",
            None,
            best.steam_app_id.as_deref(),
            if curated.is_some() {
                "baseline"
            } else {
                "pending"
            },
        );

        let desc = list
            .iter()
            .find(|o| !o.description.is_empty())
            .map(|o| o.description.clone())
            .or_else(|| curated.map(|c| c.description.to_string()))
            .unwrap_or_default();
        let dev = list
            .iter()
            .find(|o| !o.developer.is_empty())
            .map(|o| o.developer.clone())
            .or_else(|| curated.map(|c| c.developer.to_string()))
            .unwrap_or_default();
        let pub_name = list
            .iter()
            .find(|o| !o.publisher.is_empty())
            .map(|o| o.publisher.clone())
            .or_else(|| curated.map(|c| c.publisher.to_string()))
            .unwrap_or_default();
        let genres = list
            .iter()
            .find(|o| !o.genres.is_empty())
            .map(|o| o.genres.clone())
            .or_else(|| curated.map(|c| c.genres.iter().map(|s| (*s).to_string()).collect()))
            .unwrap_or_default();
        let rel_date = list
            .iter()
            .find(|o| !o.release_date.is_empty())
            .map(|o| o.release_date.clone())
            .or_else(|| curated.map(|c| c.release_date.to_string()))
            .unwrap_or_default();

        cards.push(GameCard {
            game_id,
            title: best.title.clone(),
            norm_title,
            steam_app_id: best.steam_app_id.clone(),
            thumb: best.thumb.clone(),
            cover_url: best.thumb.clone(),
            description: desc,
            developer: dev,
            publisher: pub_name,
            genres,
            release_date: rel_date,
            linux_native,
            platforms: best.platforms.clone(),
            best_store: best.store.clone(),
            best_store_slug: best.store_slug.clone(),
            best_price_try: best.price_try,
            normal_price_try: best.normal_price_try,
            discount_pct: best.discount_pct,
            best_url: best.url.clone(),
            offers: list,
            protondb: pdb,
        });
    }

    sort_game_cards(&mut cards, sort_by);
    cards
}

pub fn sort_game_cards(cards: &mut [GameCard], sort_by: &str) {
    match sort_by {
        "discount" => cards.sort_by(|a, b| {
            b.discount_pct
                .cmp(&a.discount_pct)
                .then_with(|| {
                    a.best_price_try
                        .partial_cmp(&b.best_price_try)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| a.title.cmp(&b.title))
        }),
        "protondb" => cards.sort_by(|a, b| {
            b.protondb
                .rank
                .cmp(&a.protondb.rank)
                .then_with(|| {
                    a.best_price_try
                        .partial_cmp(&b.best_price_try)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| a.title.cmp(&b.title))
        }),
        _ => cards.sort_by(|a, b| {
            a.best_price_try
                .partial_cmp(&b.best_price_try)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.discount_pct.cmp(&a.discount_pct))
                .then_with(|| a.title.cmp(&b.title))
        }),
    }
}

pub fn filter_game_cards(
    cards: Vec<GameCard>,
    store_filter: &str,
    proton_filter: &str,
) -> Vec<GameCard> {
    let sf = store_filter.trim().to_ascii_lowercase();
    let pf = proton_filter.trim().to_ascii_lowercase();

    cards
        .into_iter()
        .filter(|c| {
            if !sf.is_empty() && sf != "all" && !c.offers.iter().any(|o| o.store_slug == sf) {
                return false;
            }
            match pf.as_str() {
                "" | "all" => true,
                "native" => c.protondb.tier == "native",
                "platinum" => matches!(c.protondb.tier.as_str(), "native" | "platinum"),
                "linux_ready" => matches!(c.protondb.tier.as_str(), "native" | "platinum" | "gold"),
                _ => true,
            }
        })
        .collect()
}

pub fn search_game_deals(
    query: &str,
    sort_by: &str,
    store_filter: &str,
    proton_filter: &str,
    allow_network: bool,
) -> GameSearchResult {
    let fx = if allow_network {
        fetch_fx_rates_try(None, false, true)
    } else {
        FxRatesInfo {
            rates: default_fx_rates(),
            source: "offline".into(),
            fetched_ts: unix_now_secs(),
            updated_at: now_iso(),
        }
    };
    let mut raw_offers: Vec<GameOffer> = Vec::new();
    let mut offline_fallback = false;

    if allow_network && matches!(store_filter, "" | "all" | "steam") {
        raw_offers.extend(fetch_steam_tr_offers(query, &fx.rates));
    }

    if raw_offers.is_empty() {
        raw_offers.extend(build_curated_game_offers(query, &fx.rates));
        offline_fallback = true;
    } else if query.trim().is_empty() {
        raw_offers.extend(build_curated_game_offers("", &fx.rates));
    }

    let mut store_counts: BTreeMap<String, usize> = BTreeMap::new();
    for off in &raw_offers {
        *store_counts.entry(off.store_slug.clone()).or_insert(0) += 1;
    }

    let raw_offer_count = raw_offers.len();
    let mut cards = consolidate_game_offers(raw_offers, sort_by);
    for card in cards.iter_mut().take(12) {
        let pdb = fetch_protondb_summary(
            card.steam_app_id.as_deref(),
            card.linux_native,
            None,
            allow_network,
        );
        if pdb.linux_native {
            card.linux_native = true;
        }
        card.protondb = pdb;
    }
    let mut filtered = filter_game_cards(cards, store_filter, proton_filter);
    sort_game_cards(&mut filtered, sort_by);

    GameSearchResult {
        query: query.to_string(),
        fx,
        cards: filtered,
        raw_offer_count,
        store_counts,
        offline_fallback,
    }
}

/// Parse Steam `appmanifest_<appid>.acf` (Valve KeyValues format) without external deps.
pub fn parse_steam_acf(content: &str) -> Option<SteamAppManifest> {
    let mut kv: BTreeMap<String, String> = BTreeMap::new();
    for line in content.lines() {
        let mut tokens = Vec::new();
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '"' {
                let mut val = String::new();
                while let Some(ch) = chars.next() {
                    if ch == '\\' {
                        if let Some(esc) = chars.next() {
                            val.push(esc);
                        }
                    } else if ch == '"' {
                        break;
                    } else {
                        val.push(ch);
                    }
                }
                tokens.push(val);
            }
        }
        if tokens.len() >= 2 {
            kv.insert(tokens[0].to_ascii_lowercase(), tokens[1].clone());
        }
    }
    let appid = kv.get("appid")?.trim().to_string();
    let name = kv.get("name")?.trim().to_string();
    if appid.is_empty() || name.is_empty() {
        return None;
    }
    let last_played_ts = kv
        .get("lastplayed")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|t| *t > 0);
    let size_on_disk = kv.get("sizeondisk").cloned().unwrap_or_default();
    Some(SteamAppManifest {
        appid,
        name,
        last_played_ts,
        size_on_disk,
    })
}

pub fn detect_gaming_stack() -> GamingStackStatus {
    GamingStackStatus {
        steam: find_in_path("steam").is_some(),
        wine: find_in_path("wine").is_some(),
        umu: find_in_path("umu-run").is_some(),
        gamemode: find_in_path("gamemoderun").is_some(),
        mangohud: find_in_path("mangohud").is_some(),
        waydroid: find_in_path("waydroid").is_some(),
        boru_win: find_in_path("boru-win").is_some(),
        boru_vault: find_in_path("boru-vault").is_some(),
        proton_ge_count: list_installed_protons(None, None).len(),
    }
}

// --- Watchlist & Price Alerts ---

pub fn load_watchlist(path: Option<&Path>) -> Vec<WatchlistItem> {
    let fp = path.map(PathBuf::from).unwrap_or_else(watchlist_path);
    fs::read_to_string(fp)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<WatchlistItem>>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_watchlist(items: &[WatchlistItem], path: Option<&Path>) -> Result<PathBuf, String> {
    let fp = path.map(PathBuf::from).unwrap_or_else(watchlist_path);
    write_atomic_json(&fp, &items)?;
    Ok(fp)
}

pub fn add_watchlist_item(
    card: &GameCard,
    target_price_try: f64,
    path: Option<&Path>,
) -> Result<(Vec<WatchlistItem>, WatchlistItem), String> {
    let mut items = load_watchlist(path);
    let entry = WatchlistItem {
        game_id: card.game_id.clone(),
        title: card.title.clone(),
        norm_title: normalize_game_title(&card.title),
        steam_app_id: card.steam_app_id.clone(),
        thumb: card.thumb.clone(),
        protondb: Some(card.protondb.clone()),
        target_price_try: (target_price_try.max(0.0) * 100.0).round() / 100.0,
        last_price_try: (card.best_price_try * 100.0).round() / 100.0,
        last_store: card.best_store.clone(),
        last_discount_pct: card.discount_pct,
        best_url: card.best_url.clone(),
        last_notified_price_try: None,
        added_at: now_iso(),
    };
    items.retain(|it| it.game_id != entry.game_id);
    items.insert(0, entry.clone());
    save_watchlist(&items, path)?;
    Ok((items, entry))
}

pub fn remove_watchlist_item(game_id: &str, path: Option<&Path>) -> Result<Vec<WatchlistItem>, String> {
    let mut items = load_watchlist(path);
    items.retain(|it| it.game_id != game_id);
    save_watchlist(&items, path)?;
    Ok(items)
}

pub fn format_price_drop_card(
    title: &str,
    current_price_try: f64,
    target_price_try: f64,
    store_name: &str,
    discount_pct: u32,
    url: &str,
) -> String {
    format!(
        "[BörüStore Fiyat Alarmı] {title}\n\
         En Ucuz Mağaza: {store_name} | Güncel: {} (-%{discount_pct})\n\
         Hedef TL: {}\n\
         Bağlantı: {url}",
        format_try(Some(current_price_try)),
        format_try(Some(target_price_try))
    )
}

pub fn evaluate_watchlist_alerts(
    watchlist: &mut [WatchlistItem],
    cards: &[GameCard],
    notify: bool,
) -> Vec<PriceAlert> {
    let mut by_id: BTreeMap<&str, &GameCard> = BTreeMap::new();
    let mut by_norm: BTreeMap<String, &GameCard> = BTreeMap::new();
    for c in cards {
        by_id.insert(c.game_id.as_str(), c);
        by_norm.insert(normalize_game_title(&c.title), c);
    }

    let mut alerts = Vec::new();
    for item in watchlist.iter_mut() {
        let card = by_id
            .get(item.game_id.as_str())
            .copied()
            .or_else(|| by_norm.get(&normalize_game_title(&item.title)).copied());
        let Some(card) = card else {
            continue;
        };

        item.last_price_try = card.best_price_try;
        item.last_store = card.best_store.clone();
        item.last_discount_pct = card.discount_pct;
        if !card.best_url.is_empty() {
            item.best_url = card.best_url.clone();
        }
        item.protondb = Some(card.protondb.clone());

        let should_notify = card.best_price_try <= item.target_price_try
            && item
                .last_notified_price_try
                .map(|prev| card.best_price_try < prev)
                .unwrap_or(true);

        if should_notify {
            let card_text = format_price_drop_card(
                &item.title,
                card.best_price_try,
                item.target_price_try,
                &card.best_store,
                card.discount_pct,
                &card.best_url,
            );
            let mut desktop_notified = false;
            let mut borudrop_sent = false;
            if notify {
                if find_in_path("notify-send").is_some() {
                    let body = format!(
                        "{}: {} (-%{})",
                        card.best_store,
                        format_try(Some(card.best_price_try)),
                        card.discount_pct
                    );
                    if let Ok((0, _, _)) = run_cmd_args(
                        "notify-send",
                        &[
                            "-a".into(),
                            "BörüStore".into(),
                            format!("{} Hedef Fiyatta!", item.title),
                            body,
                        ],
                    ) {
                        desktop_notified = true;
                    }
                }
                borudrop_sent = boru_ui_rs::send_text_to_borudrop(&card_text, "boru-store").is_ok();
            }
            item.last_notified_price_try = Some(card.best_price_try);
            alerts.push(PriceAlert {
                game_id: item.game_id.clone(),
                title: item.title.clone(),
                price_try: card.best_price_try,
                target_price_try: item.target_price_try,
                store: card.best_store.clone(),
                discount_pct: card.discount_pct,
                url: card.best_url.clone(),
                desktop_notified,
                borudrop_sent,
                card_text,
            });
        }
    }
    alerts
}

pub fn check_watchlist_live(notify: bool, path: Option<&Path>) -> Vec<PriceAlert> {
    let mut items = load_watchlist(path);
    if items.is_empty() {
        return Vec::new();
    }
    let mut cards = Vec::new();
    for item in &items {
        if item.title.trim().is_empty() {
            continue;
        }
        let res = search_game_deals(&item.title, "best_price", "all", "all", true);
        cards.extend(res.cards);
    }
    let alerts = evaluate_watchlist_alerts(&mut items, &cards, notify);
    let _ = save_watchlist(&items, path);
    alerts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protondb_parser_and_tier_ranking() {
        let raw = serde_json::json!({
            "tier": "platinum",
            "total": 1420,
            "confidence": "strong",
            "score": 0.94
        });
        let info = parse_protondb_summary_json(&raw, "292030", false).expect("valid protondb");
        assert_eq!(info.tier, "platinum");
        assert_eq!(info.rank, 5);
        assert!(info.badge_text.contains("Platinum"));
        assert!(info.badge_text.contains("1,4B"));
        assert_eq!(info.url, "https://www.protondb.com/app/292030");

        let native = normalize_protondb_tier(Some("gold"), true, 50, "strong", None, Some("367520"), "test");
        assert_eq!(native.tier, "native");
        assert_eq!(native.rank, 6);
        assert!(native.linux_native);

        let borked = normalize_protondb_tier(Some("borked"), false, 12, "low", None, None, "test");
        assert_eq!(borked.rank, 0);
        assert_eq!(borked.level, "danger");
    }

    #[test]
    fn curated_game_search_consolidation_and_filters() {
        let res = search_game_deals("", "best_price", "all", "linux_ready", false);
        assert!(res.offline_fallback);
        assert!(!res.cards.is_empty());
        assert!(res
            .cards
            .iter()
            .all(|c| matches!(c.protondb.tier.as_str(), "native" | "platinum" | "gold")));

        let native_only = search_game_deals("", "protondb", "all", "native", false);
        assert!(!native_only.cards.is_empty());
        assert!(native_only.cards.iter().all(|c| c.protondb.tier == "native"));

        let gog_witcher = search_game_deals("Witcher", "best_price", "gog", "all", false);
        assert_eq!(gog_witcher.cards.len(), 1);
        assert_eq!(gog_witcher.cards[0].best_store_slug, "gog");
    }

    #[test]
    fn steam_acf_parser_extracts_appid_name_and_last_played() {
        let acf = r#""AppState"
{
	"appid"		"1091500"
	"name"		"Cyberpunk 2077"
	"LastPlayed"		"1733900000"
	"SizeOnDisk"		"65432100"
}
"#;
        let parsed = parse_steam_acf(acf).expect("valid acf");
        assert_eq!(parsed.appid, "1091500");
        assert_eq!(parsed.name, "Cyberpunk 2077");
        assert_eq!(parsed.last_played_ts, Some(1_733_900_000));
    }

    #[test]
    fn watchlist_alert_triggers_when_price_meets_target() {
        let res = search_game_deals("Hollow Knight", "best_price", "all", "all", false);
        let card = res.cards.first().expect("hollow knight");
        let td = crate::http_cache::TempDirGuard::new("boru-wl").expect("temp");
        let wl_path = td.path().join("watchlist.json");
        let (mut list, _) = add_watchlist_item(card, card.best_price_try + 50.0, Some(&wl_path))
            .expect("add watchlist");
        let alerts = evaluate_watchlist_alerts(&mut list, &res.cards, false);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "Hollow Knight");
        assert!(alerts[0].card_text.contains("BörüStore Fiyat Alarmı"));
    }
}
