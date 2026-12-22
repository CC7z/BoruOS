"""Always-on opt-out auto-repair, auto-update, and background daemon for BörüStore."""

from __future__ import annotations

import json
import os
import re
import shutil
import signal
import time
from pathlib import Path
from typing import Any

from boru_ui.helpers import run_cmd, send_to_borudrop

from .catalog import (
    CURATED_FDROID,
    list_installed_protons,
    load_default_proton,
    parse_waydroid_apps,
    resolve_fdroid_apk,
    set_default_proton,
)
from .games import check_watchlist_live
from .http_cache import (
    cache_dir,
    maintenance_log_path,
    now_iso,
    proton_default_config_path,
    proton_env_dropin_path,
    proton_tools_dir,
    store_config_path,
    watchlist_path,
)

DEFAULT_MAINT_CONFIG: dict[str, Any] = {
    "auto_maintain_enabled": True,
    "auto_repair_enabled": True,
    "auto_update_enabled": True,
    "auto_check_watchlist": True,
    "interval_minutes": 60,
    "notify_on_action": True,
    "excluded_apps": [],
}

MAX_LOG_ENTRIES = 50


def _read_json_dict(path: Path) -> dict[str, Any]:
    if path.is_file():
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
            if isinstance(data, dict):
                return data
        except (OSError, json.JSONDecodeError):
            pass
    return {}


def load_maint_config(cfg_path: Path | None = None) -> dict[str, Any]:
    fp = cfg_path or store_config_path()
    raw = _read_json_dict(fp)
    cfg = dict(DEFAULT_MAINT_CONFIG)
    for k in DEFAULT_MAINT_CONFIG:
        if k in raw:
            cfg[k] = raw[k]
    cfg["auto_maintain_enabled"] = bool(cfg.get("auto_maintain_enabled", True))
    cfg["auto_repair_enabled"] = bool(cfg.get("auto_repair_enabled", True))
    cfg["auto_update_enabled"] = bool(cfg.get("auto_update_enabled", True))
    cfg["auto_check_watchlist"] = bool(cfg.get("auto_check_watchlist", True))
    cfg["notify_on_action"] = bool(cfg.get("notify_on_action", True))
    try:
        cfg["interval_minutes"] = max(15, min(720, int(cfg.get("interval_minutes") or 60)))
    except (TypeError, ValueError):
        cfg["interval_minutes"] = 60
    ex = cfg.get("excluded_apps")
    if isinstance(ex, list):
        cfg["excluded_apps"] = sorted({str(x).strip() for x in ex if str(x).strip()})
    else:
        cfg["excluded_apps"] = []
    return cfg


def save_maint_config(updates: dict[str, Any], cfg_path: Path | None = None) -> dict[str, Any]:
    fp = cfg_path or store_config_path()
    existing = _read_json_dict(fp)
    merged = dict(existing)
    merged.update(updates)
    fp.parent.mkdir(parents=True, exist_ok=True)
    fp.write_text(json.dumps(merged, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return load_maint_config(fp)


def load_maintenance_log(log_path: Path | None = None) -> list[dict[str, Any]]:
    fp = log_path or maintenance_log_path()
    if fp.is_file():
        try:
            data = json.loads(fp.read_text(encoding="utf-8"))
            if isinstance(data, list):
                return [x for x in data if isinstance(x, dict)]
        except (OSError, json.JSONDecodeError):
            pass
    return []


def append_maintenance_log(entry: dict[str, Any], log_path: Path | None = None) -> Path:
    fp = log_path or maintenance_log_path()
    items = load_maintenance_log(fp)
    items.insert(0, entry)
    items = items[:MAX_LOG_ENTRIES]
    fp.parent.mkdir(parents=True, exist_ok=True)
    fp.write_text(json.dumps(items, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return fp


def _has_passwordless_sudo() -> bool:
    if os.geteuid() == 0:
        return True
    if not shutil.which("sudo"):
        return False
    rc, _, _ = run_cmd(["sudo", "-n", "true"], timeout=3.0)
    return rc == 0


def _pacman_running() -> bool:
    if not shutil.which("pgrep"):
        return False
    rc, out, _ = run_cmd(["pgrep", "-x", "pacman"], timeout=3.0)
    return rc == 0 and bool(out.strip())


def _repair_json_caches(
    cache_root: Path,
    wl_path: Path,
    dry_run: bool,
) -> dict[str, Any]:
    corrupt_files: list[str] = []
    repaired_files: list[str] = []
    targets: list[tuple[Path, str]] = []
    if cache_root.is_dir():
        for jf in cache_root.glob("*.json"):
            targets.append((jf, "{}\n"))
    if wl_path.is_file():
        targets.append((wl_path, "[]\n"))

    for fp, empty_json in targets:
        try:
            json.loads(fp.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError, ValueError):
            corrupt_files.append(fp.name)
            if not dry_run:
                try:
                    quarantine = fp.with_suffix(fp.suffix + ".corrupt")
                    if quarantine.exists():
                        quarantine.unlink()
                    fp.replace(quarantine)
                    fp.write_text(empty_json, encoding="utf-8")
                    repaired_files.append(fp.name)
                except OSError:
                    pass

    if not corrupt_files:
        return {"name": "Önbellek & JSON Bütünlüğü", "status": "ok", "repaired": False, "detail": "Tüm JSON önbellek ve takip dosyaları sağlıklı."}
    if dry_run:
        return {"name": "Önbellek & JSON Bütünlüğü", "status": "warn", "repaired": False, "detail": f"Bozuk JSON tespit edildi (onarılacak): {', '.join(corrupt_files)}"}
    return {"name": "Önbellek & JSON Bütünlüğü", "status": "repaired", "repaired": True, "detail": f"Karantinaya alınıp yenilendi: {', '.join(repaired_files)}"}


def _repair_proton_integrity(
    tools_dir: Path,
    proton_cfg: Path,
    proton_env: Path,
    dry_run: bool,
) -> dict[str, Any]:
    installed = [p for p in list_installed_protons(tools_dir=tools_dir, config_path=proton_cfg) if p.get("has_proton_bin")]
    cur = load_default_proton(proton_cfg)
    cur_path = Path(str(cur.get("proton_path") or "")) if cur.get("proton_path") else None
    cur_ok = bool(cur_path and cur_path.is_dir() and (cur_path / "proton").exists())
    env_ok = proton_env.is_file() and cur_ok and str(cur_path) in proton_env.read_text(encoding="utf-8", errors="ignore")

    if cur_ok and env_ok:
        return {"name": "Proton-GE / UMU Bütünlüğü", "status": "ok", "repaired": False, "detail": f"Varsayılan runtime sağlıklı: {cur.get('name')}"}
    if not installed:
        return {"name": "Proton-GE / UMU Bütünlüğü", "status": "ok", "repaired": False, "detail": "Henüz yerel GE-Proton kurulu değil (Proton-GE sekmesinden kurulabilir)."}

    candidate = installed[0]
    if dry_run:
        return {"name": "Proton-GE / UMU Bütünlüğü", "status": "warn", "repaired": False, "detail": f"Kırık/eksik PROTONPATH onarılacak -> {candidate['name']}"}
    set_default_proton(candidate["name"], Path(candidate["path"]), config_path=proton_cfg, env_dropin_path=proton_env)
    return {"name": "Proton-GE / UMU Bütünlüğü", "status": "repaired", "repaired": True, "detail": f"Varsayılan runtime onarıldı -> {candidate['name']}"}


def _repair_flatpak(dry_run: bool) -> dict[str, Any]:
    if not shutil.which("flatpak"):
        return {"name": "Flatpak / Flathub Onarımı", "status": "skip", "repaired": False, "detail": "flatpak bu ortamda bulunamadı."}
    rc_rem, out_rem, _ = run_cmd(["flatpak", "remotes", "--columns=name"], timeout=6.0)
    has_flathub = rc_rem == 0 and any(line.strip() == "flathub" for line in out_rem.splitlines())
    actions: list[str] = []
    if not has_flathub:
        if dry_run:
            return {"name": "Flatpak / Flathub Onarımı", "status": "warn", "repaired": False, "detail": "Flathub deposu eksik (otomatik eklenecek ve flatpak repair çalışacak)."}
        rc_add, _, _ = run_cmd(["flatpak", "remote-add", "--user", "--if-not-exists", "flathub", "https://dl.flathub.org/repo/flathub.flatpakrepo"], timeout=30.0)
        if rc_add == 0:
            actions.append("flathub deposu eklendi")
    if dry_run:
        return {"name": "Flatpak / Flathub Onarımı", "status": "ok", "repaired": False, "detail": "Flathub mevcut; gerçek çalışmada 'flatpak repair --user' uygulanır."}
    rc_rep, _, err_rep = run_cmd(["flatpak", "repair", "--user"], timeout=120.0)
    if rc_rep == 0:
        actions.append("flatpak repair --user tamamlandı")
        return {"name": "Flatpak / Flathub Onarımı", "status": "repaired" if "flathub deposu eklendi" in actions else "ok", "repaired": bool("flathub deposu eklendi" in actions), "detail": "; ".join(actions)}
    return {"name": "Flatpak / Flathub Onarımı", "status": "warn", "repaired": False, "detail": (err_rep or f"Kod: {rc_rep}").strip().splitlines()[-1]}


def _repair_pacman(excluded: set[str], dry_run: bool) -> dict[str, Any]:
    if not shutil.which("pacman"):
        return {"name": "Arch pacman Paket Onarımı", "status": "skip", "repaired": False, "detail": "pacman bu ortamda bulunamadı."}
    actions: list[str] = []
    lock_path = Path("/var/lib/pacman/db.lck")
    if lock_path.exists() and not _pacman_running():
        if dry_run:
            actions.append("Eski db.lck kilidi tespit edildi (kaldırılacak)")
        elif _has_passwordless_sudo():
            rm_cmd = ["rm", "-f", str(lock_path)] if os.geteuid() == 0 else ["sudo", "-n", "rm", "-f", str(lock_path)]
            rc, _, _ = run_cmd(rm_cmd, timeout=5.0)
            if rc == 0:
                actions.append("Eski db.lck kilidi temizlendi")
        else:
            actions.append("Eski db.lck kilidi bulundu (yetki gerekiyor)")

    rc_dk, out_dk, err_dk = run_cmd(["pacman", "-Dk"], timeout=15.0)
    dep_issues = rc_dk != 0
    if dep_issues:
        summary = (err_dk or out_dk or "").strip().splitlines()
        actions.append(f"Bağımlılık uyarısı: {summary[0] if summary else 'tespit edildi'}")

    broken_pkgs: list[str] = []
    rc_qk, out_qk, _ = run_cmd(["pacman", "-Qk"], timeout=45.0)
    if rc_qk != 0 or "missing" in out_qk.lower():
        for line in out_qk.splitlines():
            m = re.match(r"^([A-Za-z0-9@._+-]+):\s+.*?\b([1-9]\d*)\s+missing file", line, re.IGNORECASE)
            if m:
                pkg = m.group(1)
                if pkg not in excluded and pkg not in broken_pkgs:
                    broken_pkgs.append(pkg)

    repaired = False
    if broken_pkgs:
        subset = broken_pkgs[:12]
        if dry_run:
            actions.append(f"Eksik dosyalı paketler (yeniden kurulacak): {', '.join(subset)}")
        elif _has_passwordless_sudo():
            cmd = ["pacman", "-S", "--noconfirm", "--needed", *subset]
            if os.geteuid() != 0:
                cmd = ["sudo", "-n", *cmd]
            rc_fix, _, err_fix = run_cmd(cmd, timeout=300.0)
            if rc_fix == 0:
                actions.append(f"Yeniden kurularak onarıldı: {', '.join(subset)}")
                repaired = True
            else:
                actions.append(f"Onarım hatası: {(err_fix or '').strip().splitlines()[-1] if err_fix else rc_fix}")
        else:
            actions.append(f"Eksik dosyalı paketler (manuel/yetkili onarım bekliyor): {', '.join(subset)}")

    if not actions:
        return {"name": "Arch pacman Paket Onarımı", "status": "ok", "repaired": False, "detail": "Kilit yok, bağımlılıklar ve paket dosyaları sağlıklı."}
    status = "repaired" if repaired or "temizlendi" in " ".join(actions) else "warn"
    return {"name": "Arch pacman Paket Onarımı", "status": status, "repaired": status == "repaired", "detail": " • ".join(actions)}


def _repair_waydroid_props(dry_run: bool) -> dict[str, Any]:
    if not shutil.which("waydroid") or not Path("/var/lib/waydroid/waydroid.cfg").is_file():
        return {"name": "Waydroid Entegrasyon", "status": "skip", "repaired": False, "detail": "Waydroid henüz başlatılmamış."}
    compat_bin = shutil.which("boru-compat-init")
    if not compat_bin:
        return {"name": "Waydroid Entegrasyon", "status": "skip", "repaired": False, "detail": "boru-compat-init bulunamadı."}
    if dry_run:
        return {"name": "Waydroid Entegrasyon", "status": "ok", "repaired": False, "detail": "persist.waydroid.multi_windows=true doğrulaması hazır."}
    rc, _, _ = run_cmd([compat_bin, "apply-waydroid-props"], timeout=10.0)
    if rc == 0:
        return {"name": "Waydroid Entegrasyon", "status": "ok", "repaired": False, "detail": "Waydroid çoklu pencere ayarları doğrulandı."}
    return {"name": "Waydroid Entegrasyon", "status": "warn", "repaired": False, "detail": "Waydroid özellikleri uygulanamadı."}


def _repair_desktop_and_icon_caches(dry_run: bool) -> dict[str, Any]:
    user_apps = Path.home() / ".local" / "share" / "applications"
    user_icons = Path.home() / ".local" / "share" / "icons" / "hicolor"
    invalid_entries: list[str] = []
    if user_apps.is_dir():
        for df in user_apps.glob("*.desktop"):
            try:
                txt = df.read_text(encoding="utf-8", errors="ignore")
                if "[Desktop Entry]" not in txt:
                    invalid_entries.append(df.name)
            except OSError:
                invalid_entries.append(df.name)
    if dry_run:
        msg = "Kullanıcı .desktop ve ikon önbellekleri yenilenecek."
        if invalid_entries:
            msg = f"Hatalı .desktop girişleri: {', '.join(invalid_entries)}"
        return {"name": "Masaüstü & İkon Önbelleği", "status": "warn" if invalid_entries else "ok", "repaired": False, "detail": msg}
    refreshed: list[str] = []
    if user_apps.is_dir() and shutil.which("update-desktop-database"):
        rc, _, _ = run_cmd(["update-desktop-database", str(user_apps)], timeout=10.0)
        if rc == 0:
            refreshed.append("desktop-db")
    if user_icons.is_dir() and shutil.which("gtk-update-icon-cache"):
        rc, _, _ = run_cmd(["gtk-update-icon-cache", "-f", "-t", str(user_icons)], timeout=10.0)
        if rc == 0:
            refreshed.append("icon-cache")
    detail = f"Önbellekler tazelendi ({', '.join(refreshed)})" if refreshed else "Kullanıcı kısayol dizinleri sağlıklı."
    if invalid_entries:
        detail += f" • Geçersiz kayıt: {', '.join(invalid_entries)}"
    return {"name": "Masaüstü & İkon Önbelleği", "status": "warn" if invalid_entries else "ok", "repaired": False, "detail": detail}


def run_auto_repair(
    dry_run: bool = False,
    config: dict[str, Any] | None = None,
    tools_dir: Path | None = None,
    proton_cfg: Path | None = None,
    proton_env: Path | None = None,
    cache_root: Path | None = None,
    wl_path: Path | None = None,
) -> dict[str, Any]:
    cfg = config or load_maint_config()
    excluded = set(cfg.get("excluded_apps") or [])
    croot = cache_root or cache_dir()
    wpath = wl_path or watchlist_path()
    tdir = tools_dir or proton_tools_dir()
    pcfg = proton_cfg or proton_default_config_path()
    penv = proton_env or proton_env_dropin_path()

    checks = [
        _repair_json_caches(croot, wpath, dry_run),
        _repair_proton_integrity(tdir, pcfg, penv, dry_run),
        _repair_flatpak(dry_run),
        _repair_pacman(excluded, dry_run),
        _repair_waydroid_props(dry_run),
        _repair_desktop_and_icon_caches(dry_run),
    ]
    repaired_count = sum(1 for c in checks if c.get("repaired"))
    warning_count = sum(1 for c in checks if c.get("status") == "warn")
    return {
        "checks": checks,
        "repaired_count": repaired_count,
        "warning_count": warning_count,
    }


def run_auto_update(
    dry_run: bool = False,
    config: dict[str, Any] | None = None,
) -> dict[str, Any]:
    cfg = config or load_maint_config()
    excluded = set(cfg.get("excluded_apps") or [])
    actions: list[dict[str, Any]] = []
    updated_count = 0

    # 1. Flatpak updates
    if shutil.which("flatpak"):
        if dry_run:
            rc, out, _ = run_cmd(["flatpak", "remote-ls", "--updates", "--columns=application"], timeout=15.0)
            pending = [ln.strip() for ln in out.splitlines() if ln.strip() and ln.strip() not in excluded] if rc == 0 else []
            actions.append({"name": "Flatpak Güncellemeleri", "status": "warn" if pending else "ok", "updated": 0, "detail": f"{len(pending)} bekleyen Flatpak güncellemesi." if pending else "Flatpak uygulamaları güncel."})
        else:
            cmd = ["flatpak", "update", "-y", "--noninteractive"]
            rc, out, err = run_cmd(cmd, timeout=300.0)
            if rc == 0:
                changed = "Nothing to do" not in out and bool(out.strip())
                if changed:
                    updated_count += 1
                actions.append({"name": "Flatpak Güncellemeleri", "status": "updated" if changed else "ok", "updated": 1 if changed else 0, "detail": "Flatpak güncellemeleri uygulandı." if changed else "Flatpak uygulamaları zaten güncel."})
            else:
                actions.append({"name": "Flatpak Güncellemeleri", "status": "warn", "updated": 0, "detail": (err or out or f"Kod: {rc}").strip().splitlines()[-1]})
    else:
        actions.append({"name": "Flatpak Güncellemeleri", "status": "skip", "updated": 0, "detail": "flatpak bu ortamda bulunamadı."})

    # 2. Arch pacman updates
    if shutil.which("pacman"):
        rc_q, out_q, _ = run_cmd(["pacman", "-Qu"], timeout=15.0)
        pending_pkgs = []
        if rc_q == 0 and out_q.strip():
            for ln in out_q.splitlines():
                pkg = ln.split()[0] if ln.split() else ""
                if pkg and pkg not in excluded:
                    pending_pkgs.append(pkg)
        if not pending_pkgs:
            actions.append({"name": "Arch pacman Güncellemeleri", "status": "ok", "updated": 0, "detail": "Tüm Arch paketleri güncel."})
        elif dry_run:
            actions.append({"name": "Arch pacman Güncellemeleri", "status": "warn", "updated": 0, "detail": f"{len(pending_pkgs)} güncelleme bekliyor: {', '.join(pending_pkgs[:8])}"})
        elif _has_passwordless_sudo():
            cmd = ["pacman", "-Syu", "--noconfirm"]
            if excluded:
                cmd.extend(["--ignore", ",".join(sorted(excluded))])
            if os.geteuid() != 0:
                cmd = ["sudo", "-n", *cmd]
            rc_up, _, err_up = run_cmd(cmd, timeout=600.0)
            if rc_up == 0:
                updated_count += len(pending_pkgs)
                actions.append({"name": "Arch pacman Güncellemeleri", "status": "updated", "updated": len(pending_pkgs), "detail": f"{len(pending_pkgs)} paket otomatik güncellendi."})
            else:
                actions.append({"name": "Arch pacman Güncellemeleri", "status": "warn", "updated": 0, "detail": (err_up or f"Kod: {rc_up}").strip().splitlines()[-1]})
        else:
            actions.append({"name": "Arch pacman Güncellemeleri", "status": "warn", "updated": 0, "detail": f"{len(pending_pkgs)} güncelleme bekliyor (yetkili oturum gerekiyor)."})
    else:
        actions.append({"name": "Arch pacman Güncellemeleri", "status": "skip", "updated": 0, "detail": "pacman bu ortamda bulunamadı."})

    # 3. F-Droid / NeoStore installed Waydroid APKs
    if shutil.which("waydroid") and Path("/var/lib/waydroid/waydroid.cfg").is_file():
        rc_w, out_w, _ = run_cmd(["waydroid", "app", "list"], timeout=6.0)
        wd_apps = parse_waydroid_apps(out_w) if rc_w == 0 and out_w.strip() else []
        known_fdroid = {x["id"] for x in CURATED_FDROID}
        checked = 0
        found_updates = 0
        for app in wd_apps:
            pkg = app["id"]
            if pkg not in known_fdroid or pkg in excluded:
                continue
            checked += 1
            if not dry_run:
                vc, apk_url = resolve_fdroid_apk(pkg)
                if vc and apk_url:
                    found_updates += 1
        actions.append({"name": "Android (F-Droid / NeoStore) Kontrolü", "status": "ok", "updated": 0, "detail": f"{checked} bilinen Android paketi kontrol edildi ({found_updates} kaynak doğrulandı)."})
    else:
        actions.append({"name": "Android (F-Droid / NeoStore) Kontrolü", "status": "skip", "updated": 0, "detail": "Waydroid konteyneri etkin değil."})

    # 4. Watchlist price drop check
    alerts_count = 0
    if cfg.get("auto_check_watchlist", True) and not dry_run:
        try:
            alerts = check_watchlist_live(notify=True)
            alerts_count = len(alerts)
            actions.append({"name": "Oyun Fiyat Takibi", "status": "updated" if alerts_count else "ok", "updated": alerts_count, "detail": f"{alerts_count} oyun hedef TL fiyatına düştü!" if alerts_count else "Takip listesindeki fiyatlar güncel."})
        except Exception as exc:
            actions.append({"name": "Oyun Fiyat Takibi", "status": "warn", "updated": 0, "detail": str(exc)})

    return {
        "actions": actions,
        "updated_count": updated_count,
        "alerts_count": alerts_count,
    }


def run_maintenance_cycle(
    dry_run: bool = False,
    repair_only: bool = False,
    force: bool = False,
    cfg_path: Path | None = None,
    log_path: Path | None = None,
) -> dict[str, Any]:
    cfg = load_maint_config(cfg_path)
    if not force and not dry_run and not cfg.get("auto_maintain_enabled", True):
        return {
            "timestamp": now_iso(),
            "dry_run": dry_run,
            "skipped": True,
            "reason": "Otomatik bakım kullanıcı tarafından kapatılmış.",
            "config": cfg,
            "repair": {"checks": [], "repaired_count": 0, "warning_count": 0},
            "update": {"actions": [], "updated_count": 0, "alerts_count": 0},
        }

    repair_res = {"checks": [], "repaired_count": 0, "warning_count": 0}
    update_res = {"actions": [], "updated_count": 0, "alerts_count": 0}

    if cfg.get("auto_repair_enabled", True) or force or repair_only:
        repair_res = run_auto_repair(dry_run=dry_run, config=cfg)

    if not repair_only and (cfg.get("auto_update_enabled", True) or force):
        update_res = run_auto_update(dry_run=dry_run, config=cfg)

    record = {
        "timestamp": now_iso(),
        "dry_run": dry_run,
        "repair_only": repair_only,
        "skipped": False,
        "config": cfg,
        "repair": repair_res,
        "update": update_res,
    }

    if not dry_run:
        append_maintenance_log(record, log_path=log_path)
        rep_cnt = int(repair_res.get("repaired_count") or 0)
        upd_cnt = int(update_res.get("updated_count") or 0)
        if cfg.get("notify_on_action", True) and (rep_cnt > 0 or upd_cnt > 0):
            summary = f"BörüStore otomatik bakım: {rep_cnt} onarım, {upd_cnt} güncelleme tamamlandı."
            if shutil.which("notify-send"):
                run_cmd(["notify-send", "-a", "BörüStore", "Otomatik Bakım Tamamlandı", summary], timeout=4.0)
            send_to_borudrop(text=summary, source="boru-store")
    return record


def run_daemon(once: bool = False, initial_delay_sec: int = 45) -> int:
    pid_path = cache_dir() / "daemon.pid"
    pid_path.parent.mkdir(parents=True, exist_ok=True)
    if pid_path.is_file():
        try:
            old_pid = int(pid_path.read_text(encoding="utf-8").strip())
            if old_pid != os.getpid():
                os.kill(old_pid, 0)
                return 0
        except (OSError, ValueError):
            pass
    pid_path.write_text(f"{os.getpid()}\n", encoding="utf-8")

    stop_flag = {"stop": False}

    def _handle_sig(_sig, _frame) -> None:
        stop_flag["stop"] = True

    signal.signal(signal.SIGTERM, _handle_sig)
    signal.signal(signal.SIGINT, _handle_sig)

    try:
        if once:
            run_maintenance_cycle(dry_run=False, force=False)
            return 0

        waited = 0
        while not stop_flag["stop"] and waited < initial_delay_sec:
            time.sleep(2)
            waited += 2

        while not stop_flag["stop"]:
            cfg = load_maint_config()
            if cfg.get("auto_maintain_enabled", True):
                try:
                    run_maintenance_cycle(dry_run=False, force=False)
                except Exception:
                    pass
            interval_sec = max(15, int(cfg.get("interval_minutes") or 60)) * 60
            slept = 0
            while not stop_flag["stop"] and slept < interval_sec:
                time.sleep(5)
                slept += 5
        return 0
    finally:
        try:
            if pid_path.is_file() and pid_path.read_text(encoding="utf-8").strip() == str(os.getpid()):
                pid_path.unlink()
        except OSError:
            pass
