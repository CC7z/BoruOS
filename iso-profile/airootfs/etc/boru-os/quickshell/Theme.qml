pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io

Singleton {
    id: root

    property bool isDark: false
    readonly property string mode: isDark ? "dark" : "light"
    readonly property string themeName: isDark ? "RAL 7016" : "Kum Beji"

    // Surface & Typography Tokens (/etc/boru-os/theme/design-tokens.json v2.0)
    readonly property color canvas: isDark ? "#2B3033" : "#F2E6D8"
    readonly property color shellBg: isDark ? Qt.rgba(43 / 255.0, 48 / 255.0, 51 / 255.0, 0.82) : Qt.rgba(242 / 255.0, 230 / 255.0, 216 / 255.0, 0.82)
    readonly property color surface: isDark ? "#383E42" : "#FAF4EC"
    readonly property color sheetBg: isDark ? Qt.rgba(56 / 255.0, 62 / 255.0, 66 / 255.0, 0.96) : Qt.rgba(250 / 255.0, 244 / 255.0, 236 / 255.0, 0.96)
    readonly property color inputBg: isDark ? "#31373B" : "#E8DAC9"
    readonly property color border: isDark ? "#31373B" : "#E8DAC9"
    readonly property color surfaceSubtle: isDark ? "#31373B" : "#E8DAC9"
    readonly property color textPrimary: isDark ? "#F2E6D8" : "#2B3033"
    readonly property color textSecondary: isDark ? "#BDB3A7" : "#5C6368"
    readonly property color accent: isDark ? "#F2E6D8" : "#2B3033"
    readonly property color accentContrast: isDark ? "#2B3033" : "#FAF4EC"
    readonly property int cardRadius: 16
    readonly property int radiusWindow: 20
    readonly property int radiusSheet: 20
    readonly property int radiusCard: 16
    readonly property int radiusRow: 12
    readonly property int radiusPill: 9999
    readonly property int sliderHeight: 12

    // Matte Status Accents
    readonly property color ok: isDark ? "#7FB39E" : "#2E5E4E"
    readonly property color warn: isDark ? "#D9A76A" : "#8C5A2B"
    readonly property color danger: isDark ? "#D97A73" : "#8F342E"
    readonly property color info: isDark ? "#88AEC7" : "#35536B"

    // Window Decoration Lock (20px flat titlebar + top-right 14px circular buttons)
    readonly property int titleBarHeight: 20
    readonly property int ctrlSize: 14
    readonly property color ctrlMin: "#5E8B7E"
    readonly property color ctrlMax: "#D49B35"
    readonly property color ctrlClose: "#C84B31"
    readonly property color ctrlGlyph: "#FAF4EC"

    // Shell Dimensions & Gestalt Spacing
    readonly property int topBarHeight: 28
    readonly property int railWidth: 44
    readonly property int zenWidth: 260
    readonly property int edgeTriggerWidth: 4

    readonly property int spaceTight: 4
    readonly property int spaceRelated: 10
    readonly property int spaceGroup: 20

    // Local Technical Typography
    readonly property string fontSans: "IBM Plex Sans"
    readonly property string fontMono: "JetBrains Mono"

    // Physical Motion Durations (ms)
    readonly property int durFast: 90
    readonly property int durNormal: 180
    readonly property int durSlow: 260

    function setTheme(targetMode) {
        const clean = (targetMode === "dark") ? "dark" : "light";
        root.isDark = (clean === "dark");
        themeSetProc.exec(["boru-theme", "set", clean]);
    }

    function toggle() {
        setTheme(root.isDark ? "light" : "dark");
    }

    function refresh() {
        if (!themeReadProc.running) {
            themeReadProc.running = true;
        }
    }

    Process {
        id: themeReadProc
        command: ["boru-theme", "get"]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim().toLowerCase();
                if (raw === "dark" || raw === "light") {
                    root.isDark = (raw === "dark");
                }
            }
        }
    }

    Process {
        id: themeSetProc
        command: ["boru-theme", "get"]
        onExited: (code, status) => {
            root.refresh();
        }
    }

    Timer {
        interval: 2000
        repeat: true
        running: true
        onTriggered: root.refresh()
    }
}
