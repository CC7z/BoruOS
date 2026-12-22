"""HTTP helpers, TRY FX conversion, disk media cache, and matte SVG fallback logos for BörüStore."""

from __future__ import annotations

import hashlib
import html
import json
import os
import re
import threading
import time
import urllib.parse
import urllib.request
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Callable

try:
    import requests  # type: ignore
except ImportError:
    requests = None  # type: ignore

USER_AGENT = "BoruStore/2.0 (+https://boruos.local)"
DEFAULT_FX_RATES: dict[str, float] = {"USD": 38.50, "EUR": 41.80, "GBP": 48.90, "TRY": 1.0}
FX_TTL_SECONDS = 1800
STORES_TTL_SECONDS = 21600
MEDIA_TTL_SECONDS = 7 * 86400

_MEDIA_LOCKS: dict[str, threading.Lock] = {}
_MEDIA_LOCKS_GUARD = threading.Lock()

# Strict Boru OS matte palette for generated SVG fallback logos (no ramps, no shadows)
_SOURCE_ACCENTS: dict[str, str] = {
    "steam": "#35536B",
    "epic": "#2B3033",
    "gog": "#5E8B7E",
    "humble": "#C84B31",
    "fanatical": "#D49B35",
    "pacman": "#35536B",
    "core": "#35536B",
    "extra": "#5E8B7E",
    "multilib": "#D49B35",
    "flatpak": "#35536B",
    "fdroid": "#5E8B7E",
    "neostore": "#D49B35",
    "playstore": "#5E8B7E",
    "waydroid": "#5E8B7E",
    "proton": "#C84B31",
    "default": "#35536B",
}


def now_iso() -> str:
    return datetime.now(timezone.utc).isoformat()


def config_dir() -> Path:
    return Path(os.environ.get("XDG_CONFIG_HOME") or (Path.home() / ".config")) / "boru-os"


def cache_dir() -> Path:
    return Path(os.environ.get("XDG_CACHE_HOME") or (Path.home() / ".cache")) / "boru-store"


def media_cache_dir() -> Path:
    return cache_dir() / "media"


def watchlist_path() -> Path:
    env = os.environ.get("BORU_STORE_WATCHLIST", "").strip()
    if env:
        return Path(env)
    return config_dir() / "store-watchlist.json"


def store_config_path() -> Path:
    env = os.environ.get("BORU_STORE_CONFIG", "").strip()
    if env:
        return Path(env)
    return config_dir() / "store-config.json"


def maintenance_log_path() -> Path:
    env = os.environ.get("BORU_STORE_MAINT_LOG", "").strip()
    if env:
        return Path(env)
    return config_dir() / "store-maintenance-log.json"


def protondb_cache_path() -> Path:
    env = os.environ.get("BORU_STORE_PROTONDB_CACHE", "").strip()
    if env:
        return Path(env)
    return cache_dir() / "protondb-cache.json"


def proton_tools_dir() -> Path:
    env = os.environ.get("BORU_PROTON_TOOLS_DIR", "").strip()
    if env:
        return Path(env).expanduser()
    return Path.home() / ".local" / "share" / "Steam" / "compatibilitytools.d"


def proton_default_config_path() -> Path:
    env = os.environ.get("BORU_PROTON_CONFIG", "").strip()
    if env:
        return Path(env).expanduser()
    return config_dir() / "proton-default.json"


def proton_env_dropin_path() -> Path:
    env = os.environ.get("BORU_PROTON_ENV_DROPIN", "").strip()
    if env:
        return Path(env).expanduser()
    return Path(os.environ.get("XDG_CONFIG_HOME") or (Path.home() / ".config")) / "environment.d" / "60-boru-proton.conf"


def _is_http_url(url: str) -> bool:
    s = str(url or "").strip().lower()
    return s.startswith("https://") or s.startswith("http://")


def http_get_json(
    url: str,
    params: dict[str, Any] | None = None,
    headers: dict[str, str] | None = None,
    timeout: float = 12.0,
) -> Any:
    hdrs = {"User-Agent": USER_AGENT, "Accept": "application/json"}
    if headers:
        hdrs.update(headers)
    if requests is not None:
        resp = requests.get(url, params=params, headers=hdrs, timeout=timeout)
        resp.raise_for_status()
        return resp.json()
    full_url = url
    if params:
        qs = urllib.parse.urlencode(params)
        sep = "&" if "?" in url else "?"
        full_url = f"{url}{sep}{qs}"
    req = urllib.request.Request(full_url, headers=hdrs, method="GET")
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        raw = resp.read().decode("utf-8", errors="replace")
        return json.loads(raw)


def http_post_json(
    url: str,
    payload: Any,
    params: dict[str, Any] | None = None,
    headers: dict[str, str] | None = None,
    timeout: float = 12.0,
) -> Any:
    hdrs = {"User-Agent": USER_AGENT, "Accept": "application/json", "Content-Type": "application/json"}
    if headers:
        hdrs.update(headers)
    if requests is not None:
        resp = requests.post(url, params=params, json=payload, headers=hdrs, timeout=timeout)
        resp.raise_for_status()
        return resp.json()
    full_url = url
    if params:
        qs = urllib.parse.urlencode(params)
        sep = "&" if "?" in url else "?"
        full_url = f"{url}{sep}{qs}"
    data = json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(full_url, data=data, headers=hdrs, method="POST")
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        raw = resp.read().decode("utf-8", errors="replace")
        return json.loads(raw)


def http_get_text(
    url: str,
    params: dict[str, Any] | None = None,
    headers: dict[str, str] | None = None,
    timeout: float = 15.0,
) -> str:
    hdrs = {"User-Agent": USER_AGENT}
    if headers:
        hdrs.update(headers)
    if requests is not None:
        resp = requests.get(url, params=params, headers=hdrs, timeout=timeout)
        resp.raise_for_status()
        return resp.text
    full_url = url
    if params:
        qs = urllib.parse.urlencode(params)
        sep = "&" if "?" in url else "?"
        full_url = f"{url}{sep}{qs}"
    req = urllib.request.Request(full_url, headers=hdrs, method="GET")
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return resp.read().decode("utf-8", errors="replace")


def http_get_bytes(
    url: str,
    max_bytes: int = 2_500_000,
    headers: dict[str, str] | None = None,
    timeout: float = 8.0,
) -> bytes:
    hdrs = {"User-Agent": USER_AGENT}
    if headers:
        hdrs.update(headers)
    if requests is not None:
        with requests.get(url, headers=hdrs, stream=True, timeout=timeout) as resp:
            resp.raise_for_status()
            chunks: list[bytes] = []
            total = 0
            for chunk in resp.iter_content(chunk_size=65536):
                if not chunk:
                    continue
                total += len(chunk)
                if total > max_bytes:
                    raise ValueError("Yanit boyutu siniri asildi")
                chunks.append(chunk)
            return b"".join(chunks)
    req = urllib.request.Request(url, headers=hdrs, method="GET")
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        data = resp.read(max_bytes + 1)
        if len(data) > max_bytes:
            raise ValueError("Yanit boyutu siniri asildi")
        return data


def http_download_file(
    url: str,
    dest: Path,
    on_progress: Callable[[int, int], None] | None = None,
    timeout: float = 120.0,
) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    hdrs = {"User-Agent": USER_AGENT}
    if requests is not None:
        with requests.get(url, headers=hdrs, stream=True, timeout=timeout) as resp:
            resp.raise_for_status()
            total = int(resp.headers.get("Content-Length") or 0)
            done = 0
            with dest.open("wb") as fh:
                for chunk in resp.iter_content(chunk_size=131072):
                    if not chunk:
                        continue
                    fh.write(chunk)
                    done += len(chunk)
                    if on_progress:
                        on_progress(done, total)
        return

    req = urllib.request.Request(url, headers=hdrs, method="GET")
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        total = int(resp.headers.get("Content-Length") or 0)
        done = 0
        with dest.open("wb") as fh:
            while True:
                chunk = resp.read(131072)
                if not chunk:
                    break
                fh.write(chunk)
                done += len(chunk)
                if on_progress:
                    on_progress(done, total)


def fetch_fx_rates_try(cache_path: Path | None = None, force: bool = False) -> dict[str, Any]:
    """Fetch live USD/EUR/GBP -> TRY exchange rates with local cache & offline fallback."""
    cpath = cache_path or (cache_dir() / "fx-cache.json")
    now = time.time()
    if not force and cpath.is_file():
        try:
            cached = json.loads(cpath.read_text(encoding="utf-8"))
            if isinstance(cached, dict) and (now - float(cached.get("fetched_ts", 0))) < FX_TTL_SECONDS:
                if isinstance(cached.get("rates"), dict) and cached["rates"].get("USD"):
                    return cached
        except (OSError, json.JSONDecodeError, ValueError):
            pass

    rates = dict(DEFAULT_FX_RATES)
    source = "fallback"

    try:
        data = http_get_json("https://open.er-api.com/v6/latest/USD", timeout=6.0)
        raw_rates = data.get("rates") if isinstance(data, dict) else None
        if isinstance(raw_rates, dict) and float(raw_rates.get("TRY") or 0) > 1.0:
            try_per_usd = float(raw_rates["TRY"])
            eur_per_usd = float(raw_rates.get("EUR") or 0.92)
            gbp_per_usd = float(raw_rates.get("GBP") or 0.79)
            rates = {
                "USD": round(try_per_usd, 4),
                "EUR": round(try_per_usd / eur_per_usd, 4) if eur_per_usd > 0 else DEFAULT_FX_RATES["EUR"],
                "GBP": round(try_per_usd / gbp_per_usd, 4) if gbp_per_usd > 0 else DEFAULT_FX_RATES["GBP"],
                "TRY": 1.0,
            }
            source = "open.er-api.com"
    except Exception:
        try:
            data = http_get_json(
                "https://api.frankfurter.app/latest",
                params={"from": "USD", "to": "TRY,EUR,GBP"},
                timeout=6.0,
            )
            raw_rates = data.get("rates") if isinstance(data, dict) else None
            if isinstance(raw_rates, dict) and float(raw_rates.get("TRY") or 0) > 1.0:
                try_per_usd = float(raw_rates["TRY"])
                eur_per_usd = float(raw_rates.get("EUR") or 0.92)
                gbp_per_usd = float(raw_rates.get("GBP") or 0.79)
                rates = {
                    "USD": round(try_per_usd, 4),
                    "EUR": round(try_per_usd / eur_per_usd, 4) if eur_per_usd > 0 else DEFAULT_FX_RATES["EUR"],
                    "GBP": round(try_per_usd / gbp_per_usd, 4) if gbp_per_usd > 0 else DEFAULT_FX_RATES["GBP"],
                    "TRY": 1.0,
                }
                source = "frankfurter.app"
        except Exception:
            pass

    result = {
        "rates": rates,
        "source": source,
        "fetched_ts": now,
        "updated_at": now_iso(),
    }
    if source != "fallback":
        try:
            cpath.parent.mkdir(parents=True, exist_ok=True)
            cpath.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        except OSError:
            pass
    return result


def convert_to_try(amount: float, currency: str, rates: dict[str, float] | None = None) -> float:
    if amount <= 0:
        return 0.0
    cur = (currency or "TRY").strip().upper()
    if cur == "TRY":
        return round(float(amount), 2)
    rmap = rates or DEFAULT_FX_RATES
    factor = float(rmap.get(cur) or rmap.get("USD") or DEFAULT_FX_RATES["USD"])
    return round(float(amount) * factor, 2)


def format_try(amount: float | None) -> str:
    if amount is None:
        return "—"
    val = float(amount)
    if val <= 0.0:
        return "Ücretsiz"
    formatted = f"{val:,.2f}".replace(",", "_").replace(".", ",").replace("_", ".")
    return f"₺{formatted}"


def _detect_image_ext(raw: bytes) -> str | None:
    if len(raw) < 12:
        return None
    if raw[:8] == b"\x89PNG\r\n\x1a\n":
        return ".png"
    if raw[:3] == b"\xff\xd8\xff":
        return ".jpg"
    if raw[:6] in (b"GIF87a", b"GIF89a"):
        return ".gif"
    if raw[:4] == b"RIFF" and raw[8:12] == b"WEBP":
        return ".webp"
    head = raw[:512].lstrip().lower()
    if head.startswith(b"<svg") or (head.startswith(b"<?xml") and b"<svg" in raw[:2048].lower()):
        return ".svg"
    return None


def _get_media_lock(key: str) -> threading.Lock:
    with _MEDIA_LOCKS_GUARD:
        lock = _MEDIA_LOCKS.get(key)
        if lock is None:
            lock = threading.Lock()
            _MEDIA_LOCKS[key] = lock
        return lock


def fetch_image_cached(
    url: str,
    max_bytes: int = 2_500_000,
    timeout: float = 8.0,
    cache_root: Path | None = None,
) -> Path | None:
    """Download and cache an image/logo safely by SHA-256 hash; validate image magic bytes."""
    clean_url = str(url or "").strip()
    if not _is_http_url(clean_url):
        return None

    mroot = cache_root or media_cache_dir()
    digest = hashlib.sha256(clean_url.encode("utf-8")).hexdigest()[:24]
    now = time.time()

    for ext in (".png", ".jpg", ".webp", ".gif", ".svg"):
        cand = mroot / f"{digest}{ext}"
        if cand.is_file() and cand.stat().st_size > 16:
            try:
                if (now - cand.stat().st_mtime) < MEDIA_TTL_SECONDS:
                    return cand
            except OSError:
                pass

    lock = _get_media_lock(digest)
    with lock:
        for ext in (".png", ".jpg", ".webp", ".gif", ".svg"):
            cand = mroot / f"{digest}{ext}"
            if cand.is_file() and cand.stat().st_size > 16:
                try:
                    if (now - cand.stat().st_mtime) < MEDIA_TTL_SECONDS:
                        return cand
                except OSError:
                    pass
        try:
            raw = http_get_bytes(clean_url, max_bytes=max_bytes, timeout=timeout)
            ext = _detect_image_ext(raw)
            if not ext:
                return None
            mroot.mkdir(parents=True, exist_ok=True)
            target = mroot / f"{digest}{ext}"
            tmp = mroot / f".{digest}.tmp"
            tmp.write_bytes(raw)
            tmp.replace(target)
            return target
        except Exception:
            return None


def _monogram(name: str) -> str:
    cleaned = re.sub(r"[^A-Za-z0-9ÇĞİÖŞÜçğıöşü\s]+", " ", str(name or "").strip())
    words = [w for w in cleaned.split() if w]
    if not words:
        return "B"
    if len(words) == 1:
        return words[0][:2].upper()
    return (words[0][0] + words[1][0]).upper()


def render_fallback_logo_svg(
    name: str,
    source_key: str = "default",
    mode: str = "light",
    width: int = 64,
    height: int = 64,
    cache_root: Path | None = None,
) -> Path:
    """Generate and cache a crisp flat-matte Börü OS SVG emblem when a remote/local icon is unavailable."""
    is_dark = str(mode).strip().lower() == "dark"
    skey = str(source_key or "default").strip().lower()
    accent = _SOURCE_ACCENTS.get(skey, _SOURCE_ACCENTS["default"])
    if is_dark and accent == "#2B3033":
        accent = "#5E8B7E"

    bg = "#31373B" if is_dark else "#E8DAC9"
    fg = "#F2E6D8" if is_dark else "#2B3033"
    label_text = html.escape(_monogram(name))
    w = max(24, int(width))
    h = max(24, int(height))

    key = f"{label_text}|{accent}|{bg}|{fg}|{w}x{h}"
    digest = hashlib.sha256(key.encode("utf-8")).hexdigest()[:16]
    mroot = (cache_root or media_cache_dir()) / "fallback"
    out = mroot / f"emblem-{digest}.svg"
    if out.is_file() and out.stat().st_size > 40:
        return out

    mroot.mkdir(parents=True, exist_ok=True)
    font_size = max(12, int(min(w, h) * 0.38))
    bar_h = max(4, int(h * 0.12))
    rx = 10
    if w > h * 1.4:
        # Wide game cover fallback banner
        badge_w = min(w - 24, max(64, len(skey) * 9 + 18))
        tag_label = html.escape(skey.upper()[:14])
        svg = (
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">'
            f'<rect x="0" y="0" width="{w}" height="{h}" rx="{rx}" fill="{bg}"/>'
            f'<rect x="0" y="{h - bar_h}" width="{w}" height="{bar_h}" fill="{accent}"/>'
            f'<rect x="12" y="10" width="{badge_w}" height="20" rx="6" fill="{accent}"/>'
            f'<text x="{12 + badge_w / 2:.1f}" y="24" text-anchor="middle" '
            f'font-family="JetBrains Mono, monospace" font-size="10" font-weight="700" fill="#FAF4EC">{tag_label}</text>'
            f'<text x="{w / 2:.1f}" y="{h * 0.62:.1f}" text-anchor="middle" '
            f'font-family="IBM Plex Sans, sans-serif" font-size="{font_size}" font-weight="700" fill="{fg}">{label_text}</text>'
            f'</svg>\n'
        )
    else:
        svg = (
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">'
            f'<rect x="0" y="0" width="{w}" height="{h}" rx="{rx}" fill="{bg}"/>'
            f'<rect x="0" y="{h - bar_h}" width="{w}" height="{bar_h}" fill="{accent}"/>'
            f'<text x="{w / 2:.1f}" y="{(h - bar_h) / 2 + font_size * 0.36:.1f}" text-anchor="middle" '
            f'font-family="IBM Plex Sans, sans-serif" font-size="{font_size}" font-weight="700" fill="{fg}">{label_text}</text>'
            f'</svg>\n'
        )

    out.write_text(svg, encoding="utf-8")
    return out
