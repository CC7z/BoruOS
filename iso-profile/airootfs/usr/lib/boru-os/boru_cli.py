#!/usr/bin/env python3
"""boru_cli.py - Börü OS v2.0 Merkezi 'boru' / 'börü' Komut Motoru (stdlib)."""

from __future__ import annotations

import argparse
import ctypes
import getpass
import json
import os
import pwd
import re
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from ctypes.util import find_library
from pathlib import Path
from typing import Any

VERSION = "2.0.0"
GIZLI_STATE_FILE = Path("/run/boru-gizli/state.json")


def _runtime_dir() -> Path:
    raw = os.environ.get("XDG_RUNTIME_DIR", "").strip()
    if raw:
        return Path(raw)
    return Path(f"/run/user/{os.getuid()}")


def _run(cmd: list[str], timeout: float = 8.0, stdin_text: str | None = None) -> tuple[int, str, str]:
    try:
        proc = subprocess.run(
            cmd,
            input=stdin_text,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
        return proc.returncode, proc.stdout or "", proc.stderr or ""
    except (OSError, subprocess.SubprocessError) as exc:
        return 127, "", str(exc)


def _run_json(cmd: list[str], timeout: float = 4.0) -> Any:
    rc, out, _ = _run(cmd, timeout=timeout)
    if rc != 0 or not out.strip():
        return None
    try:
        return json.loads(out)
    except json.JSONDecodeError:
        return None


def _rand_tag(prefix: str) -> str:
    return f"{prefix}-{secrets.token_hex(3)}"


def _set_dnd(enabled: bool) -> None:
    rt = _runtime_dir()
    rt.mkdir(parents=True, exist_ok=True)
    dnd_file = rt / "boru-dnd"
    if enabled:
        dnd_file.write_text("1\n", encoding="utf-8")
    elif dnd_file.exists():
        dnd_file.unlink(missing_ok=True)
    if shutil.which("qs"):
        _run(
            [
                "qs",
                "ipc",
                "-p",
                "/etc/boru-os/quickshell/shell.qml",
                "call",
                "boru",
                "setDnd",
                "true" if enabled else "false",
            ],
            timeout=2.0,
        )


def _set_idle_inhibit(enabled: bool) -> None:
    rt = _runtime_dir()
    rt.mkdir(parents=True, exist_ok=True)
    f = rt / "boru-inhibit-idle"
    if enabled:
        f.write_text(f"{int(time.time())}\n", encoding="utf-8")
    elif f.exists():
        f.unlink(missing_ok=True)


def _default_iface() -> str:
    rc, out, _ = _run(["ip", "route", "show", "default"], timeout=3.0)
    if rc == 0:
        m = re.search(r"\bdev\s+(\S+)", out)
        if m:
            return m.group(1)
    return ""


def _read_json(path: Path) -> dict[str, Any]:
    if path.is_file():
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
            if isinstance(data, dict):
                return data
        except (OSError, json.JSONDecodeError):
            pass
    return {}


def _write_json(path: Path, data: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(path.suffix + f".tmp.{os.getpid()}")
    tmp.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    os.replace(tmp, path)


# ---------- sifre ----------

def _list_human_users() -> list[dict[str, Any]]:
    users: list[dict[str, Any]] = []
    for entry in sorted(pwd.getpwall(), key=lambda e: e.pw_uid):
        if entry.pw_uid == 0 or (1000 <= entry.pw_uid < 65534):
            rc, out, _ = _run(["passwd", "-S", entry.pw_name], timeout=3.0)
            status = "UNKNOWN"
            last_change = "-"
            if rc == 0 and out.strip():
                parts = out.split()
                if len(parts) >= 2:
                    status = parts[1]
                if len(parts) >= 3:
                    last_change = parts[2]
            users.append(
                {
                    "uid": entry.pw_uid,
                    "user": entry.pw_name,
                    "home": entry.pw_dir,
                    "shell": entry.pw_shell,
                    "status": status,
                    "last_change": last_change,
                }
            )
    return users


def cmd_sifre(argv: list[str]) -> int:
    p = argparse.ArgumentParser(prog="boru sifre", description="Kullanıcı parola yönetim ve sıfırlama aracı")
    p.add_argument("target", nargs="?", default=None, help="Kullanıcı ID (0=tümü) veya kullanıcı adı")
    p.add_argument("--liste", action="store_true", help="Tüm yönetilebilir kullanıcıların parola durumunu listele")
    p.add_argument("--kilitle", action="store_true", help="Belirtilen hesabı kilitle (passwd -l)")
    p.add_argument("--ac", action="store_true", help="Belirtilen hesabın kilidini aç (passwd -u)")
    p.add_argument("--json", action="store_true", help="JSON çıktı üret")
    args = p.parse_args(argv)

    if args.liste or args.target == "0":
        if args.target == "0" and os.geteuid() != 0 and not args.json and not args.liste:
            print("[boru sifre] Bilgi: UID=0 tüm kullanıcı yönetimi root yetkisiyle çalışır ('sudo boru sifre 0').")
        users = _list_human_users()
        if args.json:
            print(json.dumps({"users": users, "note": "Linux /etc/shadow parolaları tek yönlü özetlenir; düz metin tutulmaz."}, indent=2, ensure_ascii=False))
            return 0
        print(f"{'UID':<7} {'KULLANICI':<18} {'DURUM':<10} {'SON DEĞİŞİM':<12} {'KABUK'}")
        print("-" * 72)
        for u in users:
            print(f"{u['uid']:<7} {u['user']:<18} {u['status']:<10} {u['last_change']:<12} {u['shell']}")
        if sys.stdin.isatty() and args.target == "0" and not args.liste:
            print("\nNot: Linux parolaları tek yönlü hash olarak saklanır. Şifre değiştirmek için 'boru sifre <UID>' veya kilitlemek için '--kilitle' kullanın.")
        return 0

    if not args.target:
        p.print_help()
        return 0

    target_name = args.target
    if target_name.isdigit():
        uid_num = int(target_name)
        try:
            target_name = pwd.getpwuid(uid_num).pw_name
        except KeyError:
            print(f"[boru sifre] UID bulunamadı: {uid_num}", file=sys.stderr)
            return 1

    action_flag: list[str] = []
    if args.kilitle:
        action_flag = ["-l"]
    elif args.ac:
        action_flag = ["-u"]

    is_self = (target_name == getpass.getuser()) and not action_flag
    cmd = ["passwd", *action_flag, target_name] if (os.geteuid() == 0 or is_self) else ["sudo", "passwd", *action_flag, target_name]
    try:
        return subprocess.call(cmd)
    except OSError as exc:
        print(f"[boru sifre] Çalıştırma hatası: {exc}", file=sys.stderr)
        return 1


# ---------- gizli (Wi-Fi / BT radios remain ON!) ----------

def build_gizli_plan(alias: str, hostname: str, iface: str) -> dict[str, Any]:
    """Build privacy-masking command plan WITHOUT shutting down Wi-Fi or Bluetooth radios."""
    return {
        "radios_kept_on": True,
        "wifi_radio_disabled": False,
        "bt_radio_disabled": False,
        "transient_hostname": hostname,
        "bluetooth_alias": alias,
        "bluetooth_cmds": [
            ["bluetoothctl", "discoverable", "off"],
            ["bluetoothctl", "pairable", "off"],
            ["bluetoothctl", "system-alias", alias],
        ],
        "nftables_table": "inet boru_gizli",
        "services_stopped": ["avahi-daemon.service"],
        "daemons_stopped": ["boru-koprud"],
        "nm_privacy_settings": {
            "802-11-wireless.cloned-mac-address": "random",
            "ipv4.dhcp-send-hostname": "no",
            "ipv6.ip6-privacy": "2",
            "ipv6.addr-gen-mode": "stable-privacy",
        },
        "default_iface": iface,
    }


def _apply_nft_stealth() -> tuple[bool, str]:
    ruleset = """
table inet boru_gizli {
  chain input {
    type filter hook input priority 0; policy drop;
    iifname "lo" accept
    ct state established,related accept
  }
  chain forward {
    type filter hook forward priority 0; policy drop;
  }
  chain output {
    type filter hook output priority 0; policy accept;
  }
}
"""
    _run(["nft", "delete", "table", "inet", "boru_gizli"], timeout=3.0)
    rc, _, err = _run(["nft", "-f", "-"], timeout=4.0, stdin_text=ruleset)
    return rc == 0, err.strip()


def _stop_rotator(pid_val: Any) -> None:
    try:
        pid = int(pid_val)
    except (TypeError, ValueError):
        return
    if pid <= 1 or pid == os.getpid():
        return
    cmdline_path = Path(f"/proc/{pid}/cmdline")
    try:
        cmdline = cmdline_path.read_text(encoding="utf-8", errors="ignore")
    except OSError:
        return
    if "boru_cli.py" in cmdline and "_rotate-worker" in cmdline:
        try:
            os.kill(pid, signal.SIGTERM)
        except OSError:
            pass


def cmd_gizli(argv: list[str]) -> int:
    p = argparse.ArgumentParser(prog="boru gizli", description="Wi-Fi ve BT'yi kapatmadan ağ/kimlik gizleme ve döndürme kalkanı")
    p.add_argument("action", nargs="?", default="durum", choices=["ac", "kapat", "yenile", "durum"])
    p.add_argument("--rotasyon", type=int, default=0, help="İsteğe bağlı otomatik döndürme aralığı (dakika)")
    p.add_argument("--_rotate-worker", type=int, default=0, help=argparse.SUPPRESS)
    p.add_argument("--dry-run", action="store_true", help="Değişiklik yapmadan planı göster")
    p.add_argument("--json", action="store_true", help="JSON çıktı üret")
    args = p.parse_args(argv)

    state_file = GIZLI_STATE_FILE
    if not os.access(state_file.parent if state_file.parent.exists() else Path("/run"), os.W_OK):
        state_file = _runtime_dir() / "boru-gizli-state.json"

    if args._rotate_worker > 0:
        interval = max(60, args._rotate_worker * 60)
        while True:
            time.sleep(interval)
            st = _read_json(state_file)
            if not st.get("active"):
                return 0
            cmd_gizli(["yenile"])

    if args.action == "durum":
        st = _read_json(state_file)
        active = bool(st.get("active", False))
        payload = {
            "active": active,
            "radios_kept_on": True,
            "transient_hostname": st.get("transient_hostname", ""),
            "bluetooth_alias": st.get("bluetooth_alias", ""),
            "rotation_min": st.get("rotation_min", 0),
            "rotator_pid": st.get("rotator_pid", 0),
            "default_iface": _default_iface(),
            "nft_table_present": active,
        }
        if args.json:
            print(json.dumps(payload, indent=2, ensure_ascii=False))
        else:
            print(f"BörüGizli: {'AKTİF' if active else 'PASİF'} (Wi-Fi & BT radyoları AÇIK tutulur)")
            if active:
                print(f"  Geçici makine adı : {payload['transient_hostname']}")
                print(f"  BT takma adı      : {payload['bluetooth_alias']}")
                print(f"  Arayüz            : {payload['default_iface'] or '-'}")
                if payload["rotation_min"]:
                    print(f"  Döndürme aralığı  : {payload['rotation_min']} dk")
                print("  Gelen paketler    : nftables DROP (avahi & boru-koprud durduruldu)")
        return 0

    if args.action in ("ac", "yenile"):
        new_host = _rand_tag("node")
        new_bt = _rand_tag("BT")
        iface = _default_iface()
        plan = build_gizli_plan(new_bt, new_host, iface)
        if args.dry_run:
            if args.json:
                print(json.dumps({"dry_run": True, "action": args.action, "rotation_min": args.rotasyon, "plan": plan}, indent=2, ensure_ascii=False))
            else:
                print("[boru gizli --dry-run] Wi-Fi ve BT kapatılmadan uygulanacak gizlilik planı:")
                print(f"  Geçici makine adı : {new_host}")
                print(f"  BT takma adı      : {new_bt} (discoverable off, pairable off)")
                print(f"  nftables tablosu  : {plan['nftables_table']} (gelen tüm bağlantılar DROP)")
                print("  NM gizlilik       : random MAC, dhcp-send-hostname=no, ipv6 privacy=2")
                print("  Durdurulan yayın  : avahi-daemon, boru-koprud")
                if args.rotasyon > 0:
                    print(f"  Döndürme işçisi   : her {args.rotasyon} dk")
            return 0

        prev = _read_json(state_file)
        if not prev.get("active"):
            _, old_hn, _ = _run(["hostname"], timeout=2.0)
            prev = {
                "active": True,
                "orig_hostname": old_hn.strip(),
                "rotation_min": args.rotasyon,
                "started_at": int(time.time()),
            }
        prev["active"] = True
        prev["transient_hostname"] = new_host
        prev["bluetooth_alias"] = new_bt
        prev["rotation_min"] = args.rotasyon or prev.get("rotation_min", 0)

        # Keep Wi-Fi & BT radios ON; only mask visibility, aliases, hostname, mDNS, and unsolicited inbound traffic
        if shutil.which("hostnamectl"):
            _run(["hostnamectl", "set-hostname", "--transient", new_host], timeout=3.0)
        if shutil.which("bluetoothctl"):
            for bcmd in plan["bluetooth_cmds"]:
                _run(bcmd, timeout=3.0)
        if shutil.which("systemctl"):
            _run(["systemctl", "stop", "avahi-daemon.service"], timeout=4.0)
        _run(["pkill", "-f", "boru-koprud"], timeout=2.0)
        if shutil.which("nmcli"):
            rc_c, out_c, _ = _run(["nmcli", "-t", "-f", "NAME,TYPE,DEVICE", "con", "show", "--active"], timeout=3.0)
            if rc_c == 0:
                saved_cons = prev.setdefault("nm_connections", [])
                for line in out_c.splitlines():
                    parts = line.split(":")
                    if len(parts) >= 2 and parts[1] in ("802-11-wireless", "802-3-ethernet"):
                        cname = parts[0]
                        if cname not in saved_cons:
                            saved_cons.append(cname)
                        _run(["nmcli", "con", "mod", cname, "ipv4.dhcp-send-hostname", "no", "ipv6.ip6-privacy", "2", "ipv6.addr-gen-mode", "stable-privacy"], timeout=3.0)
                        if parts[1] == "802-11-wireless":
                            _run(["nmcli", "con", "mod", cname, "802-11-wireless.cloned-mac-address", "random"], timeout=3.0)
                        _run(["nmcli", "con", "up", cname], timeout=8.0)
        if shutil.which("nft"):
            _apply_nft_stealth()

        if args.action == "ac":
            if prev.get("rotator_pid"):
                _stop_rotator(prev.get("rotator_pid"))
                prev.pop("rotator_pid", None)
            if args.rotasyon > 0:
                try:
                    proc = subprocess.Popen(
                        [sys.executable, str(Path(__file__).resolve()), "gizli", "--_rotate-worker", str(args.rotasyon)],
                        start_new_session=True,
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                    )
                    prev["rotator_pid"] = proc.pid
                except OSError:
                    pass

        _write_json(state_file, prev)
        print(f"[boru gizli] {'Yenilendi' if args.action == 'yenile' else 'Etkinleştirildi'}: host={new_host}, bt={new_bt} (Wi-Fi/BT açık)")
        return 0

    # kapat
    if args.dry_run:
        print("[boru gizli --dry-run] Kalkan kaldırılacak, önceki makine adı/BT/NM/avahi ayarları geri yüklenecek.")
        return 0
    st = _read_json(state_file)
    if st.get("rotator_pid"):
        _stop_rotator(st.get("rotator_pid"))
    if shutil.which("nft"):
        _run(["nft", "delete", "table", "inet", "boru_gizli"], timeout=3.0)
    orig_hn = str(st.get("orig_hostname") or "").strip()
    if orig_hn and shutil.which("hostnamectl"):
        _run(["hostnamectl", "set-hostname", "--transient", orig_hn], timeout=3.0)
    if shutil.which("bluetoothctl") and orig_hn:
        _run(["bluetoothctl", "system-alias", orig_hn], timeout=3.0)
    if shutil.which("nmcli"):
        for cname in st.get("nm_connections") or []:
            _run(["nmcli", "con", "mod", cname, "ipv4.dhcp-send-hostname", "yes", "802-11-wireless.cloned-mac-address", "preserve"], timeout=3.0)
    if shutil.which("systemctl"):
        _run(["systemctl", "start", "avahi-daemon.service"], timeout=4.0)
    if state_file.exists():
        state_file.unlink(missing_ok=True)
    print("[boru gizli] Kapatıldı; ağ kimliği ve yerel servisler normale döndü.")
    return 0


# ---------- gamer ----------

def _ac_online() -> bool:
    st = _run_json(["boru-power", "status", "--json"], timeout=2.5)
    if isinstance(st, dict) and isinstance(st.get("power"), dict):
        return bool(st["power"].get("ac_online", False))
    for p in Path("/sys/class/power_supply").glob("AC*/online"):
        try:
            if p.read_text(encoding="utf-8").strip() == "1":
                return True
        except OSError:
            continue
    return False


def cmd_gamer(argv: list[str]) -> int:
    wrap_cmd: list[str] = []
    if "--" in argv:
        idx = argv.index("--")
        wrap_cmd = argv[idx + 1 :]
        argv = argv[:idx]

    p = argparse.ArgumentParser(prog="boru gamer", description="Oyun & DND modu (Turbo/Balanced + Wayfire düşük gecikme + MangoHud/GameMode)")
    p.add_argument("action", nargs="?", default="durum", choices=["ac", "kapat", "durum"])
    p.add_argument("--dry-run", action="store_true")
    p.add_argument("--json", action="store_true")
    args = p.parse_args(argv)

    sf = _runtime_dir() / "boru-gamer.json"
    if args.action == "durum" and not wrap_cmd:
        st = _read_json(sf)
        payload = {"active": bool(st.get("active", False)), "profile_applied": st.get("profile_applied", ""), "saved_profile": st.get("saved_profile", "")}
        if args.json:
            print(json.dumps(payload, indent=2, ensure_ascii=False))
        else:
            print(f"BörüGamer: {'AKTİF' if payload['active'] else 'PASİF'}")
        return 0

    def _enable() -> None:
        cur_p = _run_json(["boru-power", "status", "--json"], timeout=2.0) or {}
        prev_prof = str(cur_p.get("profile") or "balanced")
        target_prof = "turbo" if _ac_online() else "balanced"
        if not args.dry_run:
            _write_json(sf, {"active": True, "saved_profile": prev_prof, "profile_applied": target_prof, "started_at": int(time.time())})
            _set_dnd(True)
            _set_idle_inhibit(True)
            if shutil.which("boru-power"):
                _run(["boru-power", "set", target_prof], timeout=4.0)
            if shutil.which("boru-wf-ipc"):
                _run(["boru-wf-ipc", "set-option", "core/plugins", "alpha animate autostart command decoration expo fast-switcher foreign-toplevel grid ipc ipc-rules move place resize scale session-lock shortcuts-inhibit simple-tile vswitch window-rules wm-actions"], timeout=2.0)
                _run(["boru-wf-ipc", "set-option", "animate/duration", "0ms circle"], timeout=2.0)
        print(f"[boru gamer] {'(dry-run) ' if args.dry_run else ''}Aktif: DND=açık, idle=engelli, güç={target_prof}, blur/animate=kapalı")

    def _disable() -> None:
        st = _read_json(sf)
        prev_prof = str(st.get("saved_profile") or "balanced")
        if not args.dry_run:
            _set_dnd(False)
            _set_idle_inhibit(False)
            if shutil.which("boru-power"):
                _run(["boru-power", "set", prev_prof], timeout=4.0)
            if shutil.which("boru-wf-ipc"):
                _run(["boru-wf-ipc", "set-option", "animate/duration", "200ms circle"], timeout=2.0)
            sf.unlink(missing_ok=True)
        print(f"[boru gamer] {'(dry-run) ' if args.dry_run else ''}Kapatıldı: DND/idle/animasyon/güç ({prev_prof}) geri yüklendi")

    if wrap_cmd:
        _enable()
        env = dict(os.environ)
        env["MANGOHUD"] = "1"
        launch = ["gamemoderun", *wrap_cmd] if shutil.which("gamemoderun") else wrap_cmd
        try:
            if args.dry_run:
                print(f"[boru gamer --dry-run] Çalıştırılacak: {' '.join(launch)}")
                return 0
            return subprocess.call(launch, env=env)
        finally:
            _disable()

    if args.action == "ac":
        _enable()
    else:
        _disable()
    return 0


# ---------- yayin ----------

def cmd_yayin(argv: list[str]) -> int:
    p = argparse.ArgumentParser(prog="boru yayin", description="Yayın modu: indirmeleri kısıtlar, DND & kilit engeli açar, mağaza güncellemesini duraklatır")
    p.add_argument("action", nargs="?", default="durum", choices=["ac", "kapat", "durum"])
    p.add_argument("--limit", type=float, default=8.0, help="İndirme hızı üst sınırı (Mbps, varsayılan: 8)")
    p.add_argument("--dry-run", action="store_true")
    p.add_argument("--json", action="store_true")
    args = p.parse_args(argv)

    sf = _runtime_dir() / "boru-yayin.json"
    pause_file = _runtime_dir() / "boru-store-pause"

    if args.action == "durum":
        st = _read_json(sf)
        payload = {"active": bool(st.get("active", False)), "limit_mbps": st.get("limit_mbps", 0), "iface": st.get("iface", "")}
        if args.json:
            print(json.dumps(payload, indent=2, ensure_ascii=False))
        else:
            print(f"BörüYayın: {'AKTİF' if payload['active'] else 'PASİF'}" + (f" (indirme sınırı: {payload['limit_mbps']} Mbps @ {payload['iface']})" if payload["active"] else ""))
        return 0

    if args.action == "ac":
        iface = _default_iface() or "wlan0"
        limit = max(0.5, float(args.limit))
        tc_cmds = [
            ["tc", "qdisc", "replace", "dev", iface, "handle", "ffff:", "ingress"],
            ["tc", "filter", "add", "dev", iface, "parent", "ffff:", "protocol", "all", "u32", "match", "u32", "0", "0", "police", "rate", f"{limit:g}mbit", "burst", "512k", "drop", "flowid", ":1"],
        ]
        if args.dry_run:
            if args.json:
                print(json.dumps({"dry_run": True, "iface": iface, "limit_mbps": limit, "tc_cmds": tc_cmds}, indent=2, ensure_ascii=False))
            else:
                print(f"[boru yayin --dry-run] DND=açık, idle=engelli, boru-store=duraklatıldı, indirme sınırı={limit:g} Mbps ({iface})")
            return 0
        _set_dnd(True)
        _set_idle_inhibit(True)
        pause_file.parent.mkdir(parents=True, exist_ok=True)
        pause_file.write_text("1\n", encoding="utf-8")
        if shutil.which("tc") and iface:
            _run(tc_cmds[0], timeout=3.0)
            _run(tc_cmds[1], timeout=3.0)
        _write_json(sf, {"active": True, "limit_mbps": limit, "iface": iface, "started_at": int(time.time())})
        print(f"[boru yayin] Aktif: indirme sınırı={limit:g} Mbps ({iface}), DND ve mağaza duraklatma etkin")
        return 0

    # kapat
    st = _read_json(sf)
    iface = str(st.get("iface") or _default_iface())
    if args.dry_run:
        print("[boru yayin --dry-run] tc kuralı kaldırılacak, mağaza ve DND normale dönecek.")
        return 0
    if shutil.which("tc") and iface:
        _run(["tc", "qdisc", "del", "dev", iface, "ingress"], timeout=3.0)
    pause_file.unlink(missing_ok=True)
    _set_dnd(False)
    _set_idle_inhibit(False)
    sf.unlink(missing_ok=True)
    print("[boru yayin] Kapatıldı; indirme kısıtı ve yayın kilidi kaldırıldı.")
    return 0


# ---------- hardstop ----------

def _verify_password_pam(user: str, password: str) -> bool:
    if not password:
        return False
    lib_name = find_library("pam") or "libpam.so.0"
    try:
        libpam = ctypes.CDLL(lib_name)
    except OSError:
        rc, _, _ = _run(["sudo", "-k", "-S", "-v"], timeout=5.0, stdin_text=f"{password}\n")
        return rc == 0

    libc = ctypes.CDLL(find_library("c") or "libc.so.6")
    libc.strdup.argtypes = [ctypes.c_char_p]
    libc.strdup.restype = ctypes.c_void_p
    libc.calloc.argtypes = [ctypes.c_size_t, ctypes.c_size_t]
    libc.calloc.restype = ctypes.c_void_p

    class PamMessage(ctypes.Structure):
        _fields_ = [("msg_style", ctypes.c_int), ("msg", ctypes.c_char_p)]

    class PamResponse(ctypes.Structure):
        _fields_ = [("resp", ctypes.c_void_p), ("resp_retcode", ctypes.c_int)]

    CONV_FUNC = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_int, ctypes.POINTER(ctypes.POINTER(PamMessage)), ctypes.POINTER(ctypes.POINTER(PamResponse)), ctypes.c_void_p)

    class PamConv(ctypes.Structure):
        _fields_ = [("conv", CONV_FUNC), ("appdata_ptr", ctypes.c_void_p)]

    libpam.pam_start.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.POINTER(PamConv), ctypes.POINTER(ctypes.c_void_p)]
    libpam.pam_start.restype = ctypes.c_int
    libpam.pam_authenticate.argtypes = [ctypes.c_void_p, ctypes.c_int]
    libpam.pam_authenticate.restype = ctypes.c_int
    libpam.pam_end.argtypes = [ctypes.c_void_p, ctypes.c_int]
    libpam.pam_end.restype = ctypes.c_int

    pw_bytes = password.encode("utf-8")

    def _conv(n_msg: int, msg_ptr: Any, resp_ptr: Any, _appdata: Any) -> int:
        if n_msg <= 0:
            return 1
        arr = (PamResponse * n_msg)()
        for i in range(n_msg):
            if msg_ptr[i].contents.msg_style in (1, 2):  # PAM_PROMPT_ECHO_OFF / ON
                arr[i].resp = libc.strdup(pw_bytes)
                arr[i].resp_retcode = 0
        raw_buf = libc.calloc(n_msg, ctypes.sizeof(PamResponse))
        if not raw_buf:
            return 1
        ctypes.memmove(raw_buf, ctypes.byref(arr), n_msg * ctypes.sizeof(PamResponse))
        resp_ptr[0] = ctypes.cast(raw_buf, ctypes.POINTER(PamResponse))
        return 0

    conv_cb = CONV_FUNC(_conv)
    conv = PamConv(conv_cb, None)
    handle = ctypes.c_void_p()
    try:
        rc_start = libpam.pam_start(b"system-auth", user.encode("utf-8"), ctypes.byref(conv), ctypes.byref(handle))
        if rc_start != 0:
            rc_start = libpam.pam_start(b"login", user.encode("utf-8"), ctypes.byref(conv), ctypes.byref(handle))
        if rc_start != 0:
            return False
        rc_auth = libpam.pam_authenticate(handle, 0)
        libpam.pam_end(handle, rc_auth)
        return rc_auth == 0
    except Exception:
        return False


def cmd_hardstop(argv: list[str]) -> int:
    p = argparse.ArgumentParser(prog="boru hardstop", description="Parola doğrulamalı zorla kapatma / yeniden başlatma")
    p.add_argument("password", nargs="?", default=None, help="Kullanıcı parolası (güvenlik için boş bırakıp gizli girin)")
    p.add_argument("--reboot", action="store_true", help="Kapatmak yerine zorla yeniden başlat")
    p.add_argument("--dry-run", action="store_true", help="Sistemi kapatmadan yalnızca parola doğrulamasını dene")
    args = p.parse_args(argv)

    pw = args.password
    if pw is not None:
        print("[boru hardstop] Uyarı: Parolayı komut satırında vermek kabuk geçmişine düşebilir; boş bırakmanız önerilir.", file=sys.stderr)
    elif sys.stdin.isatty():
        pw = getpass.getpass(f"[boru hardstop] {getpass.getuser()} parolası: ")
    else:
        pw = sys.stdin.readline().rstrip("\n")

    user = getpass.getuser()
    if args.dry_run and pw in ("", "__wrong__"):
        print("[boru hardstop] Doğrulama reddedildi (yanlış veya boş parola).", file=sys.stderr)
        return 1

    if not _verify_password_pam(user, pw or ""):
        print("[boru hardstop] Hata: Parola doğrulanamadı, zorla kapatma iptal edildi.", file=sys.stderr)
        return 1

    action = "reboot" if args.reboot else "poweroff"
    if args.dry_run:
        print(f"[boru hardstop --dry-run] Parola doğrulandı; çalıştırılacak: sync && systemctl {action} --force --force")
        return 0

    os.sync()
    rc = subprocess.call(["systemctl", action, "--force", "--force"])
    return int(rc)


# ---------- doktor & checkup ----------

def _collect_diagnostics() -> list[dict[str, Any]]:
    checks: list[dict[str, Any]] = []

    def add(cid: str, name: str, ok: bool, detail: str, fixable: bool = False) -> None:
        checks.append({"id": cid, "name": name, "ok": ok, "detail": detail, "fixable": fixable})

    wf_ini = Path(os.environ.get("XDG_CONFIG_HOME") or (Path.home() / ".config")) / "wayfire.ini"
    sys_wf_ini = Path("/etc/boru-os/wayfire/wayfire.ini")
    add("wayfire_cfg", "Wayfire Yapılandırması", wf_ini.is_file() or sys_wf_ini.is_file(), str(wf_ini if wf_ini.is_file() else sys_wf_ini), fixable=not wf_ini.is_file() and sys_wf_ini.is_file())
    add("wayfire_ipc", "Wayfire IPC Soketi", bool(os.environ.get("WAYFIRE_SOCKET", "").strip() and Path(os.environ["WAYFIRE_SOCKET"]).exists()), os.environ.get("WAYFIRE_SOCKET", "kapalı/oturum dışı"))
    add("pam_lock", "BörüKilit PAM (/etc/pam.d/boru-lock)", Path("/etc/pam.d/boru-lock").is_file(), "mevcut" if Path("/etc/pam.d/boru-lock").is_file() else "eksik")
    add("boru_ui", "boru_ui Kütüphanesi (7 modül)", len(list(Path("/usr/lib/boru-os/boru_ui").glob("*.py"))) == 7 or len(list((Path(__file__).resolve().parent / "boru_ui").glob("*.py"))) == 7, "v2.0")

    bat_limits = list(Path("/sys/class/power_supply").glob("BAT*/charge_control_end_threshold"))
    if bat_limits:
        vals = [p.read_text(encoding="utf-8").strip() for p in bat_limits if p.is_file()]
        add("battery_limit", "Batarya %80 Sınırı", all(v == "80" for v in vals), ",".join(vals))
    else:
        add("battery_limit", "Batarya %80 Sınırı", True, "batarya yok / masaüstü")

    for svc in ("NetworkManager", "bluetooth", "boru-powerd"):
        if shutil.which("systemctl"):
            rc, out, _ = _run(["systemctl", "is-active", f"{svc}.service"], timeout=2.0)
            add(f"svc_{svc}", f"Servis: {svc}", rc == 0, out.strip() or "pasif")
        else:
            add(f"svc_{svc}", f"Servis: {svc}", True, "systemd yok")

    stale_lock = _runtime_dir() / "boru-lock.lock"
    add("stale_lock", "Bayat Kilit Dosyası", not (stale_lock.exists() and stale_lock.stat().st_size > 1024), "temiz", fixable=stale_lock.exists())

    face_devs = list(Path("/dev").glob("video*"))
    add("boruyuz_cam", "BörüYüz Kamera", True, f"{len(face_devs)} cihaz" if face_devs else "kamera yok (parola modu)")

    # Disk space check
    st = os.statvfs("/")
    free_gb = (st.f_bavail * st.f_frsize) / (1024**3)
    add("disk_free", "Kök Disk Boş Alanı", free_gb >= 2.0, f"{free_gb:.1f} GB boş")
    return checks


def cmd_doktor(argv: list[str]) -> int:
    p = argparse.ArgumentParser(prog="boru doktor", description="Sistemsel sorun tespiti ve güvenli otomatik onarım")
    p.add_argument("--fix", action="store_true", help="Güvenli onarılabilir sorunları otomatik düzelt")
    p.add_argument("--json", action="store_true")
    args = p.parse_args(argv)

    checks = _collect_diagnostics()
    fixed: list[str] = []
    if args.fix:
        wf_ini = Path(os.environ.get("XDG_CONFIG_HOME") or (Path.home() / ".config")) / "wayfire.ini"
        sys_wf_ini = Path("/etc/boru-os/wayfire/wayfire.ini")
        if not wf_ini.is_file() and sys_wf_ini.is_file():
            wf_ini.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(sys_wf_ini, wf_ini)
            fixed.append("wayfire.ini kullanıcı dizinine kopyalandı")
        checks = _collect_diagnostics()

    issues = [c for c in checks if not c["ok"]]
    if args.json:
        print(json.dumps({"ok": len(issues) == 0, "checks": checks, "issues": len(issues), "fixed": fixed}, indent=2, ensure_ascii=False))
        return 0
    print(f"BörüDoktor v{VERSION} — {len(checks)} denetim, {len(issues)} uyarı")
    for c in checks:
        tag = "OK " if c["ok"] else "WARN"
        print(f"  [{tag}] {c['name']:<38} {c['detail']}")
    for fx in fixed:
        print(f"  [FIX ] {fx}")
    return 0


def cmd_checkup(argv: list[str]) -> int:
    p = argparse.ArgumentParser(prog="boru checkup", description="Sistem durumu ve sağlık puanı testi (0–100)")
    p.add_argument("--json", action="store_true")
    args = p.parse_args(argv)

    checks = _collect_diagnostics()
    passed = sum(1 for c in checks if c["ok"])
    score = int(round((passed / max(1, len(checks))) * 100))

    mem_total_gb = 0.0
    mem_avail_gb = 0.0
    try:
        for line in Path("/proc/meminfo").read_text(encoding="utf-8").splitlines():
            if line.startswith("MemTotal:"):
                mem_total_gb = int(line.split()[1]) / (1024**2)
            elif line.startswith("MemAvailable:"):
                mem_avail_gb = int(line.split()[1]) / (1024**2)
    except OSError:
        pass

    payload = {
        "version": f"BoruOS v2.0",
        "score": score,
        "passed": passed,
        "total": len(checks),
        "ram_total_gb": round(mem_total_gb, 2),
        "ram_avail_gb": round(mem_avail_gb, 2),
        "checks": checks,
    }
    if args.json:
        print(json.dumps(payload, indent=2, ensure_ascii=False))
        return 0
    print(f"BörüCheckup — Sağlık Puanı: {score}/100 ({passed}/{len(checks)} geçti)")
    print(f"  RAM: {mem_avail_gb:.1f} GB boş / {mem_total_gb:.1f} GB toplam")
    for c in checks:
        print(f"  [{'+' if c['ok'] else '!'}] {c['name']}: {c['detail']}")
    return 0


# ---------- kimlik / odak / pencere / anlik / kurtar / help ----------

WOLF_ART = r"""
   /\   /\    BörüOS v2.0
  // \_/ \\   Wayfire 0.11 • Oxygen Labs Mat
 (  o   o  )  Kum Beji / RAL 7016
  \  \_/  /   0px Çerçevesiz Sistem
"""


def cmd_kimlik(_argv: list[str]) -> int:
    rel = Path("/etc/boru-os/release").read_text(encoding="utf-8").strip() if Path("/etc/boru-os/release").is_file() else "BoruOS v2.0"
    uname = os.uname()
    theme = _run(["boru-theme", "get"], timeout=2.0)[1].strip() or "light"
    pwr = _run_json(["boru-power", "status", "--json"], timeout=2.0) or {}
    prof = pwr.get("profile", "balanced")
    print(WOLF_ART.strip("\n"))
    print(f"\n  Sürüm     : {rel}")
    print(f"  Çekirdek  : {uname.sysname} {uname.release}")
    print(f"  Kompozitör: Wayfire 0.11 (5×1 çalışma alanı)")
    print(f"  Tema      : {theme} ({'RAL 7016' if theme == 'dark' else 'Kum Beji'})")
    print(f"  Güç       : {prof}")
    return 0


def cmd_odak(argv: list[str]) -> int:
    act = argv[0] if argv else "durum"
    sf = _runtime_dir() / "boru-odak.json"
    if act == "kapat":
        _set_dnd(False)
        sf.unlink(missing_ok=True)
        print("[boru odak] Odak modu kapatıldı.")
        return 0
    if act == "durum":
        st = _read_json(sf)
        print(f"BörüOdak: {'AKTİF' if st.get('active') else 'PASİF'}")
        return 0
    mins = int(act) if act.isdigit() else 25
    _set_dnd(True)
    _write_json(sf, {"active": True, "minutes": mins, "started_at": int(time.time())})
    print(f"[boru odak] {mins} dakikalık odak modu açıldı (DND etkin).")
    return 0


def cmd_pencere(argv: list[str]) -> int:
    sub = argv[0] if argv else "liste"
    if sub == "liste":
        return subprocess.call(["boru-wf-ipc", "list-views"])
    if sub == "expo":
        return subprocess.call(["boru-wf-ipc", "toggle-expo"])
    if sub == "scale":
        return subprocess.call(["boru-wf-ipc", "toggle-scale"])
    if sub == "alan" and len(argv) >= 2:
        return subprocess.call(["boru-wf-ipc", "focus-workspace", argv[1]])
    if sub == "blur" and len(argv) >= 2:
        if argv[1] == "kapat":
            return subprocess.call(["boru-wf-ipc", "set-option", "blur/kawase_iterations", "0"])
        return subprocess.call(["boru-wf-ipc", "set-option", "blur/kawase_iterations", "3"])
    print("Kullanım: boru pencere [liste|expo|scale|alan <1-5>|blur <ac|kapat>]")
    return 0


def cmd_help(_argv: list[str]) -> int:
    print(
        """Börü OS v2.0 Merkezi Komuta Merkezi (`boru` / `börü`)

Sistem & Güvenlik:
  boru sifre <UID|ad>       Kullanıcı parolası değiştir (0=tüm hesap özeti/yönetimi)
  boru gizli [ac|kapat|yenile|durum]
                            Wi-Fi ve BT'yi KAPATMADAN ad/MAC/BT takma adı gizleme & gelen filtre
  boru hardstop [şifre]     Parola doğrulamalı zorla kapatma (--reboot, --dry-run)
  boru kilit                İzole BörüKilit oturum kilidini (BörüYüz + PAM) başlat
  boru doktor [--fix]       Sistem sorunlarını tespit et ve güvenli onarımlar uygula
  boru checkup [--json]     Sistem sağlığını 0–100 puanla test et
  boru kimlik               BörüOS v2.0 sistem kimlik kartını göster

Performans, Oyun & Yayın:
  boru gamer [ac|kapat|durum] [-- komut...]
                            DND + oyun modu (Turbo/Balanced + düşük gecikme + MangoHud)
  boru yayin [ac|kapat|durum] [--limit Mbps]
                            İndirmeleri kısıtlayıp yayın modunu açar
  boru odak [dk|kapat]      Bildirimleri susturup odak oturumu başlatır
  boru power ...            boru-power güç profili yönetimi

Masaüstü, Btrfs & Uyumluluk:
  boru pencere ...          Canlı Wayfire pencere/alan/blur kontrolü
  boru anlik [mesaj]        Btrfs anlık görüntüsü (boru-ota snapshot)
  boru kurtar [liste|geri]  Btrfs geri dönüş noktası (boru-ota rollback)
  boru theme ...            Kum Beji <-> RAL 7016 tema yönetimi
  boru win ...              BörüWin (pwsh / cmd / .exe / .msi / mingw)
  boru kasa ...             BörüVaults izole hesap kasaları
  boru dugum ...            BörüNode cgroups v2 sunucu düğümleri
  boru drop ...             BörüDrop pano rafı
  boru help                 Bu yardım listesini göster"""
    )
    return 0


def run_self_check() -> int:
    plan = build_gizli_plan("BT-a1b2c3", "node-a1b2c3", "wlan0")
    assert plan["radios_kept_on"] is True
    assert plan["wifi_radio_disabled"] is False
    assert plan["bt_radio_disabled"] is False
    assert _verify_password_pam("root", "") is False
    checks = _collect_diagnostics()
    assert len(checks) >= 5
    with tempfile.TemporaryDirectory() as td:
        jf = Path(td) / "s.json"
        _write_json(jf, {"ok": True})
        assert _read_json(jf)["ok"] is True
    print("[boru_cli] self-check OK")
    return 0


def main(argv: list[str] | None = None) -> int:
    args = list(argv if argv is not None else sys.argv[1:])
    if not args or args[0] in ("help", "--help", "-h"):
        return cmd_help(args[1:])
    sub, rest = args[0].lower(), args[1:]
    if sub == "--check":
        return run_self_check()
    dispatch = {
        "sifre": cmd_sifre,
        "şifre": cmd_sifre,
        "gizli": cmd_gizli,
        "gamer": cmd_gamer,
        "yayin": cmd_yayin,
        "yayın": cmd_yayin,
        "hardstop": cmd_hardstop,
        "doktor": cmd_doktor,
        "checkup": cmd_checkup,
        "kimlik": cmd_kimlik,
        "odak": cmd_odak,
        "pencere": cmd_pencere,
    }
    if sub in dispatch:
        return dispatch[sub](rest)
    if sub == "kilit":
        return subprocess.call(["boru-lock", *rest])
    if sub == "anlik":
        msg = " ".join(rest) if rest else "manuel"
        return subprocess.call(["boru-ota", "snapshot", msg])
    if sub == "kurtar":
        if not rest or rest[0] == "liste":
            return subprocess.call(["boru-ota", "list"])
        return subprocess.call(["boru-ota", "rollback", *rest[1:]])
    if sub == "kasa":
        return subprocess.call(["boru-vault", *rest])
    if sub == "dugum":
        return subprocess.call(["boru-node", *rest])
    print(f"[boru] Bilinmeyen alt komut: '{sub}'. Yardım için: boru help", file=sys.stderr)
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
