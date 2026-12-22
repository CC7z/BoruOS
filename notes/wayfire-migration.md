# Wayfire Migration Notes (for future compositor transition AI)

Börü OS is migrating its Wayland compositor from **Hyprland** to **Wayfire** in a separate task. Do **not** modify the legacy Hyprland configs (`hyprland.conf` / `hyprland.lua`) for the new v2.0 visual language — apps are already built for Wayfire's translucent matte surface & corner-rounding expectations.

## 1. Visual & Compositor Requirements (Börü OS v2.0 / Oxygen Labs Language)
References:
- https://www.phoronix.net/image.php?id=2026&image=oxygen_labs_2
- https://www.phoronix.net/image.php?id=2026&image=oxygen_labs_1

Native Börü OS apps (`boru-files` in Rust/GTK4, `boru-store` in Python/GTK4, and future `boru-ui-rs` / `boru_ui` apps) emit:
- **Outer window & sidebar shell background**: `rgba(242, 230, 216, 0.82)` (Kum Beji / light) and `rgba(43, 48, 51, 0.82)` (RAL 7016 / dark).
- **Floating right content sheet (`.boru-sheet`)**: `rgba(250, 244, 236, 0.96)` (light) and `rgba(56, 62, 66, 0.96)` (dark), `border-radius: 20px`.
- **Zero borders & zero drop shadows**: `0px` window border, no shadow passes, no CSS gradients.

### Required Wayfire Plugins & Settings
1. **`blur` plugin**:
   - Enable subtle matte frosted blur behind translucent `org.boruos.*` windows so the `82%` shell and sidebar look cohesive over wallpaper/desktop content without washing out contrast.
   - Example tuning to start from: `method = kawase`, `kawase_passes = 3`, `kawase_offset = 2.0`, `saturation = 0.95` (matte, not glossy neon).
   - Enable blur only for translucent app shells (`org.boruos.*`, Quickshell panels if desired) — keep fullscreen games/video (`steam_app_*`, `wine`, `umu-*`, `mpv`) unblurred for performance and battery life.
2. **`decoration` / `window-rules` (corner rounding & 0px border)**:
   - Window outer corner radius: **`20px`** for `org.boruos.*` (matching `.boru-sheet` geometry).
   - Border width / outline: **`0px`**.
   - Titlebar: **disabled / server-side decorations OFF** (all `boru_ui` and `boru-ui-rs` apps render their own `20px` flat CSD titlebar with `14px` top-right circular controls: `#5E8B7E`, `#D49B35`, `#C84B31`).
3. **`animate` plugin (physical motion curves)**:
   - Mirror Börü OS curves:
     - Spring: `cubic-bezier(0.22, 1.0, 0.36, 1.0)`
     - Snap: `cubic-bezier(0.34, 1.32, 0.64, 1.0)`
     - Settle: `cubic-bezier(0.16, 1.0, 0.3, 1.0)`
   - Keep durations snappy (`180ms`–`260ms`).
4. **Live Theme Switching (`boru-theme`)**:
   - Apps watch `$XDG_CONFIG_HOME/boru-os/theme` (`light` / `dark`) and reload Kum Beji ↔ RAL 7016 immediately. Wayfire background/shell color should update alongside `boru-theme`.
5. **Single-Pool Window Rules**:
   - `Waydroid` / `waydroid`: tile cleanly, unblurred, `0px` border.
   - `wine` / `steam_app_.*` / `umu-.*`: unblurred, no rounding when fullscreen.
   - `org.boruos.sozluk`: floating, pinned/always-on-top, centered (`480×320`).
   - `polkit-gnome-authentication-agent-1`: floating, centered.

## 2. Autostart Parity Checklist (must launch inside Wayfire `[autostart]`)
Copy all current session daemons from `iso-profile/airootfs/etc/boru-os/hypr/hyprland.conf`:
- `dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE`
- `/usr/lib/polkit-gnome/polkit-gnome-authentication-agent-1`
- `wl-paste --type text --watch cliphist store`
- `wl-paste --type image --watch cliphist store`
- `boru-dropd watch`
- `boru-lofi-daemon`
- `boru-kisad`
- `boru-koprud`
- `boru-store daemon` (always-on auto-repair & auto-update daemon)
- Idle / lock daemon (adapt `hypridle` / `hyprlock` or Wayfire equivalent)
- `quickshell -p /etc/boru-os/quickshell/shell.qml`
- `boru-hosgeldin --if-first-boot`

## 3. Core Keybinding Parity
- `Super+Return` → `boru-terminal` (now **native Rust + C11 + GTK4 + VTE4**, `app_id = org.boruos.terminal`)
- `Super+Shift+Return` → `foot`
- `Super+E` → `boru-files` (now **native Rust + GTK4**, `app_id = org.boruos.files`)
- `Super+T` → `boru-sozluk --popup`
- `Super+Space` → `qs ipc -p /etc/boru-os/quickshell/shell.qml call boru toggleFastTerminal`
- `Super+V` → `qs ipc -p /etc/boru-os/quickshell/shell.qml call boru toggleDrop`
- `Super+B` / `Super+W` → `boru-web`
- `Super+Shift+T` → `boru-theme toggle`
- `Alt+F10` / `Super+Shift+R` → `boru-golged save`
- `Print` / `Super+Print` → `boru-shot area` / `boru-shot full`
- `Super+L` → lock screen

## 4. Verification Script Notes
When migrating to Wayfire, update:
- `iso-profile/packages.x86_64` and `iso-profile/airootfs/usr/local/bin/boru-session`
- `iso-profile/airootfs/etc/greetd/config.toml`
- `scripts/verify-phase3c1.py`, `scripts/verify-phase3c2.py`, `scripts/verify-phase3d.py`, and `scripts/verify-phase4.py` (which currently grep `hyprland.conf` / `hyprland.lua` for `boru-store daemon`, `boru-kisad`, `boru-koprud`, `boru-sozluk --popup`, `boru-golged save`, etc.).

## 5. Additional Notes for Future AI
- `boru-files` (`org.boruos.files`), `boru-kurtgozu` (`org.boruos.kurtgozu`), `boru-pad` (`org.boruos.pad`), `boru-hesap` (`org.boruos.hesap`), `boru-terminal` (`org.boruos.terminal`, Rust + C11 VTE4 bridge), `boru-archive` (`org.boruos.archive`, XChaCha20-Poly1305/Argon2id + LUKS2), `boru-kesit` (`org.boruos.kesit`, native Wayfire IPC + wlroots + XDG Desktop Portal D-Bus), and `boru-ayar` (`org.boruos.ayar`, Rust + C11 V4L2/RFKill/`libpulse`/`statvfs` + native `gio` D-Bus + Wayfire IPC + atomic `wayfire.ini` Control Center) are rewritten in **Rust + GTK4** on top of the shared `apps/boru-ui-rs/` crate (`Workspace: apps/Cargo.toml`). Reuse `boru-ui-rs` when porting future Börü OS apps to Rust!
- Enable Wayfire **`ipc`** and **`ipc-rules`** plugins (exporting `WAYFIRE_SOCKET`) so `boru-kesit` and `boru-ayar` use native Wayfire window/output listing and live option updates (`window-rules/list-views`, `window-rules/list-outputs`, `wayfire/set-option`) with zero Hyprland dependency.
- All eight (`boru-files`, `boru-kurtgozu`, `boru-pad`, `boru-hesap`, `boru-terminal`, `boru-archive`, `boru-kesit`, `boru-ayar`) are built directly into `/usr/local/bin/` during ISO assembly (`.github/workflows/build-iso.yml`), and verified with `--check`.
- Both `boru_ui/css.py` (Python GTK4) and `apps/boru-ui-rs/src/css.rs` (Rust GTK4) implement the exact v2.0 visual tokens, including **`12px` knobless full-capsule bar sliders** and **flat matte capsule selectors**. Keep them synchronized whenever tokens change.
