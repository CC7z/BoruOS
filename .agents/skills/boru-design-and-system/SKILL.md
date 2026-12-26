---
name: boru-design-and-system
description: Börü OS v2.0 Design Constitution and System UI guidelines (Kum Beji / RAL 7016 matte palettes, Oxygen Labs-inspired translucent shell + 20px floating rounded sheet + connected active sidebar tab, 0px borderless surfaces, 20px titlebar, 14px circular window controls, 12px knobless full-capsule bar sliders, flat matte capsule selectors, IBM Plex Sans & JetBrains Mono typography, and boru_ui / boru-ui-rs conventions). Use whenever designing, reviewing, creating, or modifying any Börü OS app, UI component, CSS, Rust/GTK4, Python/GTK4, QML, compositor config, icon, or Android companion screen.
---
# Börü OS Design & System Skill (`boru-design-and-system` — v2.0)

Source of truth in repository:
- `/etc/boru-os/theme/CONSTITUTION.md` (`iso-profile/airootfs/etc/boru-os/theme/CONSTITUTION.md`)
- `/etc/boru-os/theme/design-tokens.json` (`iso-profile/airootfs/etc/boru-os/theme/design-tokens.json`)
- `/etc/boru-os/theme/boru-theme.css` & `/etc/boru-os/theme/boru-gtk3.css`
- Shared Python GTK4 UI library: `iso-profile/airootfs/usr/lib/boru-os/boru_ui/`
- Shared Rust GTK4 UI library: `apps/boru-ui-rs/`
- Future compositor migration notes: `notes/wayfire-migration.md`

## Visual Direction References (Oxygen Labs Form & Translucency Language)
Use these references for **window geometry, corner softening, sheet layering, and translucency proportions** while strictly preserving Börü OS's **Kum Beji / RAL 7016** matte colors, **0px borderless rules**, **zero shadows/gradients**, and **custom knobless sliders / flat matte capsule selectors**:
- https://www.phoronix.net/image.php?id=2026&image=oxygen_labs_2
- https://www.phoronix.net/image.php?id=2026&image=oxygen_labs_1

## 1. Color Palettes & Translucency (Dual Matte Themes)

| Role | Light — **Kum Beji** | Dark — **RAL 7016** |
| :--- | :--- | :--- |
| Canvas | `#F2E6D8` | `#2B3033` |
| Translucent Shell / Sidebar (`82%`) | `rgba(242, 230, 216, 0.82)` | `rgba(43, 48, 51, 0.82)` |
| Surface / Card / Panel | `#FAF4EC` | `#383E42` |
| Floating Content Sheet (`96%`) | `rgba(250, 244, 236, 0.96)` | `rgba(56, 62, 66, 0.96)` |
| Input / Subtle / Pill | `#E8DAC9` | `#31373B` |
| Primary Text & Icons | `#2B3033` | `#F2E6D8` |
| Secondary Text | `#5C6368` | `#BDB3A7` |
| Accent | `#2B3033` (on `#FAF4EC`) | `#F2E6D8` (on `#2B3033`) |
| OK | `#2E5E4E` | `#7FB39E` |
| Warn | `#8C5A2B` | `#D9A76A` |
| Danger | `#8F342E` | `#D97A73` |
| Info | `#35536B` | `#88AEC7` |

> **Translucency Rule**: Shell translucency uses **pure matte alpha** (`shellAlpha: 0.82`, `sheetAlpha: 0.96`). Compositor-side frosted blur belongs in **Wayfire** (see `notes/wayfire-migration.md`); CSS `backdrop-filter` / `backdrop-blur` remains strictly forbidden inside app stylesheets.

## 2. Typography
- **Sans-Serif**: `'IBM Plex Sans', 'Liberation Sans', 'DejaVu Sans', sans-serif` (`ttf-ibm-plex`).
- **Monospace**: `'JetBrains Mono', 'IBM Plex Mono', 'DejaVu Sans Mono', monospace` (`ttf-jetbrains-mono`, **mandatory** `tabular-nums` for numbers/metrics).
- **Banned fonts**: `Inter`, `Roboto`, `Open Sans`, `Plus Jakarta Sans`.
- **Scale**:
  - Display: `28px` / `700` / `-0.025em`
  - Heading: `18px` / `700` / `-0.015em`
  - Section: `11px` / `700` / `uppercase` / `0.08em`
  - Metric: `22px` / `700` / mono `tabular-nums`
  - Body: `14px` / `400` / `1.5`
  - Caption: `12px` / `500`

## 3. Surfaces, Connected Sheet Geometry, Spacing & Motion
- **Borders & Elevation**: **`0px` borders (`border: none`)**, no `box-shadow`, no `drop-shadow`, no gradients, no CSS `backdrop-blur` / glassmorphism borders. Separate layers purely via matte surface tone contrast, rounded geometry, and padding.
- **v2.0 Corner Radii**:
  - Outer window & floating content sheet (`.boru-sheet`): `20px`
  - Nested cards inside sheets (`.boru-card`, `.boru-store-card`, `.boru-store-hero`): `16px`
  - Rows, list items, text inputs: `12px`
  - Compact badges (legacy compat): `10px` (or `8px` for tight mono tags)
  - Buttons, pills, tabs, segmented selectors, switches, sliders: `9999px` (full-capsule)
- **Connected Active Sidebar Tab** (Oxygen Labs Photo 2 pattern):
  - The left sidebar sits on the translucent shell (`rgba(..., 0.82)`).
  - The active navigation item uses the exact **sheet** background (`rgba(..., 0.96)`) with `border-radius: 9999px 0px 0px 9999px` and `margin-right: 0px`, connecting seamlessly into the floating `20px` content sheet on the right.
- **Gestalt Spacing**: `tight: 4px`, `related: 10px`, `group: 20px`, `section: 36px`, `viewport: 28px`.
- **Motion Curves**:
  - Spring: `cubic-bezier(0.22, 1.0, 0.36, 1.0)`
  - Snap: `cubic-bezier(0.34, 1.32, 0.64, 1.0)`
  - Settle: `cubic-bezier(0.16, 1.0, 0.3, 1.0)`
  - Durations: `fast: 90ms`, `normal: 180ms`, `slow: 260ms`.

## 4. Custom Börü OS Sliders & Selectors (Strictly Locked)
- **12px Knobless Bar Slider**:
  - **NEVER** draw a thin line with a large circular thumb/knob at the active end.
  - Both trough and active fill bar are **`12px` high**, full-capsule (`border-radius: 9999px`), `0px` borderless, flat matte fill (`input` trough → `accent` highlight).
  - In GTK4 CSS: set `scale trough` and `scale highlight` to `min-height: 12px; border-radius: 9999px;`, and hide `scale slider` (`min-width: 0px; min-height: 0px; padding: 0; margin: 0; background-color: transparent; background-image: none; border: none;`).
- **Flat Matte Capsule Selectors & Switches**:
  - Switches, segmented toggles (`Liste | Izgara`, mode pickers), and filter pills use `border-radius: 9999px`, `border: none`, and indicate active/checked state **purely via solid matte fill color change** (no outlines, no glows, no gradients, no drop shadows).

## 5. Window Decoration Lock
- **Titlebar height**: `20px` flat, `0px` border, shadowless, seamless transparent over translucent shell.
- **Controls (`top-right`)**: `14px × 14px` circular matte buttons, left to right:
  - Minimize: `#5E8B7E` (`−`)
  - Maximize: `#D49B35` (`□`)
  - Close: `#C84B31` (`×`)
- **Micro-interaction**: Clean matte circles by default; subtle geometric glyphs appear on hover using `snap` curve.

## 6. 12 Anti-Patterns (Strictly Forbidden)
1. Shadow & border clutter (`box-shadow`, `drop-shadow`, `1px` borders).
2. Default web fonts (`Inter`, `Roboto`, `Open Sans`, `Plus Jakarta Sans`).
3. Color gradients (`linear-gradient` / `radial-gradient`).
4. Contextless glassmorphism (CSS `backdrop-blur`, translucent white borders).
5. Flat/uniform font weights.
6. Arbitrary fixed spacing (ignoring Gestalt scale).
7. Cliché bento grids.
8. Disproportionate/decorative icons.
9. Icon-in-a-box (colored rounded square behind an icon in top-left).
10. Inconsistent illustrations / 3D abstract shapes.
11. Happy-path-only design (must handle overflow, empty state, and error state).
12. Mechanical opacity-only transitions (must use physical `cubic-bezier` curves).

## 7. Architecture & Verification Checklist
- **Python GTK4 apps** import `boru_ui` (`iso-profile/airootfs/usr/lib/boru-os/boru_ui/` — keep exactly 7 `.py` files inside `boru_ui/`).
- **Native Rust GTK4 apps** live in `apps/` Cargo workspace and import `boru-ui-rs` (`apps/boru-ui-rs/`).
- Shell modules live in `iso-profile/airootfs/etc/boru-os/quickshell/` (QML); Wayfire migration requirements are tracked in `notes/wayfire-migration.md`.
- Custom icons go in `iso-profile/airootfs/usr/share/icons/BoruOS/scalable/apps/` (SVG).
- After any UI or system change, run `python3 scripts/verify-all.py` (and `cargo test --manifest-path apps/Cargo.toml` when Rust crates are touched) to verify `0px` borderless compliance, anti-pattern scans, `.desktop` bindings, and `profiledef.sh` permission parity.