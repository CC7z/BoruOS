-- Börü OS - Native Hyprland 0.57+ Lua Shell Configuration
-- Strict adherence to /etc/boru-os/theme/CONSTITUTION.md (Kum Beji / RAL 7016)
-- Zero shadows, zero blur, zero color ramps, 0px borderless surface separation, 20px flat groupbar.

local function read_theme_mode()
    local cfg_home = os.getenv("XDG_CONFIG_HOME")
    if not cfg_home or cfg_home == "" then
        local home = os.getenv("HOME") or ""
        cfg_home = home .. "/.config"
    end
    local candidates = {
        cfg_home .. "/boru-os/theme",
        "/etc/boru-os/theme/default-theme",
    }
    for _, path in ipairs(candidates) do
        local f = io.open(path, "r")
        if f then
            local raw = (f:read("*a") or ""):lower():gsub("%s+", "")
            f:close()
            if raw == "dark" or raw == "light" then
                return raw
            end
        end
    end
    return "light"
end

local is_dark = (read_theme_mode() == "dark")

local palette = is_dark and {
    canvas = "0xFF2B3033",
    surface = "rgb(383E42)",
    surface_alt = "rgb(2B3033)",
    border = "rgb(31373B)",
    active_border = "rgb(383E42)",
    locked_border = "rgb(D9A76A)",
    text_primary = "rgb(F2E6D8)",
    text_secondary = "rgb(BDB3A7)",
} or {
    canvas = "0xFFF2E6D8",
    surface = "rgb(FAF4EC)",
    surface_alt = "rgb(F2E6D8)",
    border = "rgb(E8DAC9)",
    active_border = "rgb(FAF4EC)",
    locked_border = "rgb(8C5A2B)",
    text_primary = "rgb(2B3033)",
    text_secondary = "rgb(5C6368)",
}

hl.monitor({
    output = "",
    mode = "preferred",
    position = "auto",
    scale = 1,
})

hl.config({
    general = {
        border_size = 0,
        gaps_in = 4,
        gaps_out = 10,
        layout = "dwindle",
        resize_on_border = true,
        allow_tearing = false,
        col = {
            active_border = palette.active_border,
            inactive_border = palette.border,
        },
    },
    decoration = {
        rounding = 0,
        active_opacity = 1.0,
        inactive_opacity = 1.0,
        fullscreen_opacity = 1.0,
        shadow = {
            enabled = false,
        },
        blur = {
            enabled = false,
        },
        glow = {
            enabled = false,
        },
        wobble = {
            enabled = false,
        },
    },
    animations = {
        enabled = true,
    },
    group = {
        auto_group = true,
        insert_after_current = true,
        focus_removed_window = true,
        drag_into_group = 1,
        merge_groups_on_drag = true,
        merge_groups_on_groupbar = true,
        col = {
            border_active = palette.active_border,
            border_inactive = palette.border,
            border_locked_active = palette.locked_border,
            border_locked_inactive = palette.border,
        },
        groupbar = {
            enabled = true,
            font_family = "IBM Plex Sans",
            font_size = 11,
            font_weight_active = "bold",
            font_weight_inactive = "normal",
            gradients = false,
            height = 20,
            indicator_height = 2,
            indicator_gap = 0,
            render_titles = true,
            scrolling = true,
            middle_click_close = true,
            rounding = 0,
            gaps_in = 1,
            gaps_out = 0,
            keep_upper_gap = false,
            blur = false,
            text_color = palette.text_primary,
            text_color_inactive = palette.text_secondary,
            col = {
                active = palette.surface,
                inactive = palette.surface_alt,
                locked_active = palette.border,
                locked_inactive = palette.surface_alt,
            },
        },
    },
    input = {
        kb_layout = "tr,us",
        kb_options = "grp:alt_shift_toggle",
        follow_mouse = 1,
        sensitivity = 0.0,
        touchpad = {
            natural_scroll = true,
            tap_to_click = true,
            disable_while_typing = true,
        },
    },
    misc = {
        disable_hyprland_logo = true,
        disable_splash_rendering = true,
        force_default_wallpaper = 0,
        font_family = "IBM Plex Sans",
        background_color = palette.canvas,
    },
    ecosystem = {
        no_update_news = true,
        no_donation_nag = true,
    },
})

-- Physical Acceleration Motion Curves
hl.curve("boruSpring", { type = "bezier", points = { { 0.22, 1.0 }, { 0.36, 1.0 } } })
hl.curve("boruSnap",   { type = "bezier", points = { { 0.34, 1.32 }, { 0.64, 1.0 } } })
hl.curve("boruSettle", { type = "bezier", points = { { 0.16, 1.0 }, { 0.30, 1.0 } } })

hl.animation({ leaf = "windows",     enabled = true, speed = 2.2, bezier = "boruSpring", style = "popin 92%" })
hl.animation({ leaf = "windowsOut",  enabled = true, speed = 1.8, bezier = "boruSettle", style = "popin 92%" })
hl.animation({ leaf = "windowsMove", enabled = true, speed = 2.2, bezier = "boruSpring" })
hl.animation({ leaf = "layers",      enabled = true, speed = 2.0, bezier = "boruSpring", style = "slide" })
hl.animation({ leaf = "fade",        enabled = true, speed = 1.8, bezier = "boruSettle" })
hl.animation({ leaf = "border",      enabled = true, speed = 1.5, bezier = "boruSettle" })
hl.animation({ leaf = "workspaces",  enabled = true, speed = 2.4, bezier = "boruSpring", style = "slide" })

-- Single-Pool Flow: Linux apps, Waydroid multi-window, BörüWin, and BörüWeb share workspaces cleanly
hl.window_rule({
    name = "boru-waydroid-pool",
    match = { class = "^(Waydroid|waydroid)$" },
    tile = true,
    no_blur = true,
    no_shadow = true,
    no_glow = true,
    no_wobble = true,
    rounding = 0,
})

hl.window_rule({
    name = "boru-win-pool",
    match = { class = "^(wine|steam_app_.*|umu-.*)$" },
    no_blur = true,
    no_shadow = true,
    no_glow = true,
    no_wobble = true,
    rounding = 0,
})

hl.window_rule({
    name = "boru-web-pool",
    match = { class = "^(boru-web|firefox)$" },
    no_blur = true,
    no_shadow = true,
    no_glow = true,
    no_wobble = true,
    rounding = 0,
})

hl.window_rule({
    name = "boru-apps-pool",
    match = { class = "^(org\\.boruos\\..*|boru-.*)$" },
    no_blur = true,
    no_shadow = true,
    no_glow = true,
    no_wobble = true,
    rounding = 0,
})

hl.window_rule({
    name = "boru-sozluk-capsule",
    match = { class = "^(org\\.boruos\\.sozluk)$" },
    float = true,
    pin = true,
    center = true,
    no_blur = true,
    no_shadow = true,
    rounding = 0,
})

hl.window_rule({
    name = "boru-polkit-float",
    match = { class = "^(polkit-gnome-authentication-agent-1)$" },
    float = true,
    center = true,
    no_blur = true,
    no_shadow = true,
})

-- Core Applications & Theme
hl.bind("SUPER + Return", hl.dsp.exec_cmd("boru-terminal"))
hl.bind("SUPER + SHIFT + Return", hl.dsp.exec_cmd("foot"))
hl.bind("SUPER + E", hl.dsp.exec_cmd("boru-files"))
hl.bind("SUPER + T", hl.dsp.exec_cmd("boru-sozluk --popup"))
hl.bind("ALT + F10", hl.dsp.exec_cmd("boru-golged save"))
hl.bind("SUPER + SHIFT + R", hl.dsp.exec_cmd("boru-golged save"))
hl.bind("SUPER + Space", hl.dsp.exec_cmd("qs ipc -p /etc/boru-os/quickshell/shell.qml call boru toggleFastTerminal"))
hl.bind("SUPER + V", hl.dsp.exec_cmd("qs ipc -p /etc/boru-os/quickshell/shell.qml call boru toggleDrop"))
hl.bind("SUPER + B", hl.dsp.exec_cmd("boru-web"))
hl.bind("SUPER + W", hl.dsp.exec_cmd("boru-web"))
hl.bind("SUPER + SHIFT + T", hl.dsp.exec_cmd("boru-theme toggle"))
hl.bind("Print", hl.dsp.exec_cmd("boru-shot area"))
hl.bind("SUPER + Print", hl.dsp.exec_cmd("boru-shot full"))
hl.bind("SUPER + L", hl.dsp.exec_cmd("hyprlock -c /etc/boru-os/hypr/hyprlock.conf"))

-- Window & Group (Unified Tabbing) Controls
hl.bind("SUPER + Q", hl.dsp.window.close())
hl.bind("SUPER + SHIFT + V", hl.dsp.window.float())
hl.bind("SUPER + F", hl.dsp.window.fullscreen({ mode = "fullscreen", action = "toggle" }))
hl.bind("SUPER + M", hl.dsp.window.fullscreen({ mode = "maximized", action = "toggle" }))
hl.bind("SUPER + G", hl.dsp.group.toggle())
hl.bind("SUPER + SHIFT + G", hl.dsp.group.lock({ action = "toggle" }))
hl.bind("SUPER + Tab", hl.dsp.group.next())
hl.bind("SUPER + SHIFT + Tab", hl.dsp.group.prev())
hl.bind("SUPER + CTRL + H", hl.dsp.window.move({ into_or_create_group = "l" }))
hl.bind("SUPER + CTRL + J", hl.dsp.window.move({ into_or_create_group = "d" }))
hl.bind("SUPER + CTRL + K", hl.dsp.window.move({ into_or_create_group = "u" }))
hl.bind("SUPER + CTRL + L", hl.dsp.window.move({ into_or_create_group = "r" }))
hl.bind("SUPER + CTRL + Left", hl.dsp.window.move({ into_or_create_group = "l" }))
hl.bind("SUPER + CTRL + Down", hl.dsp.window.move({ into_or_create_group = "d" }))
hl.bind("SUPER + CTRL + Up", hl.dsp.window.move({ into_or_create_group = "u" }))
hl.bind("SUPER + CTRL + Right", hl.dsp.window.move({ into_or_create_group = "r" }))
hl.bind("SUPER + CTRL + U", hl.dsp.window.move({ out_of_group = true }))

-- Directional Focus
hl.bind("SUPER + H", hl.dsp.focus({ direction = "l" }))
hl.bind("SUPER + K", hl.dsp.focus({ direction = "u" }))
hl.bind("SUPER + J", hl.dsp.focus({ direction = "d" }))
hl.bind("SUPER + Left", hl.dsp.focus({ direction = "l" }))
hl.bind("SUPER + Right", hl.dsp.focus({ direction = "r" }))
hl.bind("SUPER + Up", hl.dsp.focus({ direction = "u" }))
hl.bind("SUPER + Down", hl.dsp.focus({ direction = "d" }))

-- Workspaces 1..9
for i = 1, 9 do
    hl.bind("SUPER + " .. i, hl.dsp.focus({ workspace = tostring(i) }))
    hl.bind("SUPER + SHIFT + " .. i, hl.dsp.window.move({ workspace = tostring(i) }))
end

-- Mouse Drag & Resize
hl.bind("SUPER + mouse:272", hl.dsp.window.drag(), { mouse = true })
hl.bind("SUPER + mouse:273", hl.dsp.window.resize(), { mouse = true })

-- Hardware Audio, Brightness & Media Controls
hl.bind("XF86AudioRaiseVolume", hl.dsp.exec_cmd("pamixer -i 5"), { repeat_bind = true, locked = true })
hl.bind("XF86AudioLowerVolume", hl.dsp.exec_cmd("pamixer -d 5"), { repeat_bind = true, locked = true })
hl.bind("XF86AudioMute", hl.dsp.exec_cmd("pamixer -t"), { locked = true })
hl.bind("XF86MonBrightnessUp", hl.dsp.exec_cmd("brightnessctl set 5%+"), { repeat_bind = true, locked = true })
hl.bind("XF86MonBrightnessDown", hl.dsp.exec_cmd("brightnessctl set 5%-"), { repeat_bind = true, locked = true })
hl.bind("XF86AudioPlay", hl.dsp.exec_cmd("playerctl play-pause"), { locked = true })
hl.bind("XF86AudioNext", hl.dsp.exec_cmd("playerctl next"), { locked = true })
hl.bind("XF86AudioPrev", hl.dsp.exec_cmd("playerctl previous"), { locked = true })

-- Session Autostart
hl.on("hyprland.start", function()
    hl.exec_cmd("dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE")
    hl.exec_cmd("/usr/lib/polkit-gnome/polkit-gnome-authentication-agent-1")
    hl.exec_cmd("wl-paste --type text --watch cliphist store")
    hl.exec_cmd("wl-paste --type image --watch cliphist store")
    hl.exec_cmd("boru-dropd watch")
    hl.exec_cmd("boru-lofi-daemon")
    hl.exec_cmd("boru-kisad")
    hl.exec_cmd("boru-koprud")
    hl.exec_cmd("boru-store daemon")
    hl.exec_cmd("hypridle -c /etc/boru-os/hypr/hypridle.conf")
    hl.exec_cmd("quickshell -p /etc/boru-os/quickshell/shell.qml")
    hl.exec_cmd("boru-hosgeldin --if-first-boot")
end)
