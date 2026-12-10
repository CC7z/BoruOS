pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io

Singleton {
    id: root

    // BörüPower Telemetry
    property string powerProfile: "balanced"
    property real powerWatts: -1
    property string powerSource: "unavailable"
    property bool acOnline: true
    property bool hasBattery: false
    property int batteryPercent: -1
    property string batteryStatus: ""
    property int chargeLimitPercent: -1
    property real cpuTemp: -1
    property int onlineCores: 0
    property int totalCores: 0
    property string cpuGovernor: ""
    property bool powerDaemonRunning: false
    property bool powerBusy: false
    property string powerError: ""

    readonly property string wattsLabel: powerWatts >= 0 ? `${powerWatts.toFixed(1)}W` : "--W"

    // BörüNode Telemetry
    property var nodes: []
    property int nodeCount: 0
    property int activeNodeCount: 0
    property string totalNodeRamLabel: "0G"
    property bool nodeBusy: false
    property string nodeError: ""

    // Media Telemetry (playerctl)
    property bool mediaActive: false
    property bool mediaPlaying: false
    property string mediaArtist: ""
    property string mediaTitle: ""
    readonly property string mediaDisplay: {
        if (!mediaActive) {
            return "";
        }
        if (mediaArtist.length > 0 && mediaTitle.length > 0) {
            return `${mediaArtist} — ${mediaTitle}`;
        }
        return mediaTitle.length > 0 ? mediaTitle : "Medya Oynatılıyor";
    }

    // Audio & Brightness Telemetry
    property int volumePercent: 50
    property bool volumeMuted: false
    property int brightnessPercent: 80
    property bool brightnessAvailable: false

    // Network Telemetry
    property bool netConnected: false
    property string netType: "OFF"
    property string netName: "Bağlı değil"

    // Quick Notes & Clipboard History (for Zen LeftPanel sheet)
    property string quickNotesText: ""
    property string notesStatus: ""
    property var clipboardItems: []

    function refreshPower() {
        if (!powerStatusProc.running) {
            powerStatusProc.running = true;
        }
    }

    function setPowerProfile(profile) {
        if (profile === "turbo" && !root.acOnline) {
            root.powerError = "Turbo modu yalnızca AC adaptör bağlıyken etkinleştirilebilir.";
            return;
        }
        if (powerSetProc.running) {
            return;
        }
        root.powerBusy = true;
        root.powerError = "";
        powerSetProc.exec(["boru-power", "set", profile, "--json"]);
    }

    function refreshNodes() {
        if (!nodeStatusProc.running) {
            nodeStatusProc.running = true;
        }
    }

    function startNode(node) {
        if (!node || nodeActionProc.running) {
            return;
        }
        root.nodeBusy = true;
        root.nodeError = "";
        const args = [
            "start",
            String(node.name || ""),
            "--ram",
            String(node.ram_gb || 4),
            "--cpus",
            String(node.cpus || "0-1"),
            "--cmd",
            String(node.command || "sleep infinity"),
            "--json"
        ];
        if (node.workdir) {
            args.push("--workdir", String(node.workdir));
        }
        if (node.cpu_quota_percent) {
            args.push("--cpu-quota", String(node.cpu_quota_percent));
        }
        if (node.user_scope) {
            args.push("--user-scope");
            nodeActionProc.exec(["boru-node"].concat(args));
        } else {
            nodeActionProc.exec(["sudo", "-n", "boru-node"].concat(args));
        }
    }

    function stopNode(node) {
        if (!node || nodeActionProc.running) {
            return;
        }
        root.nodeBusy = true;
        root.nodeError = "";
        const args = ["stop", String(node.name || ""), "--json"];
        if (node.user_scope) {
            args.push("--user-scope");
            nodeActionProc.exec(["boru-node"].concat(args));
        } else {
            nodeActionProc.exec(["sudo", "-n", "boru-node"].concat(args));
        }
    }

    function refreshMedia() {
        if (!mediaProc.running) {
            mediaProc.running = true;
        }
    }

    function mediaPlayPause() {
        mediaCtrlProc.exec(["playerctl", "play-pause"]);
    }

    function mediaNext() {
        mediaCtrlProc.exec(["playerctl", "next"]);
    }

    function mediaPrev() {
        mediaCtrlProc.exec(["playerctl", "previous"]);
    }

    function refreshAudio() {
        if (!audioProc.running) {
            audioProc.running = true;
        }
    }

    function setVolume(val) {
        const clamped = Math.max(0, Math.min(100, Math.round(val)));
        root.volumePercent = clamped;
        audioSetProc.exec(["pamixer", "--set-volume", String(clamped)]);
    }

    function adjustVolume(delta) {
        setVolume(root.volumePercent + delta);
    }

    function toggleMute() {
        root.volumeMuted = !root.volumeMuted;
        audioSetProc.exec(["pamixer", "-t"]);
    }

    function refreshBrightness() {
        if (!brightnessProc.running) {
            brightnessProc.running = true;
        }
    }

    function setBrightness(val) {
        const clamped = Math.max(5, Math.min(100, Math.round(val)));
        root.brightnessPercent = clamped;
        brightnessSetProc.exec(["brightnessctl", "set", `${clamped}%`]);
    }

    function refreshNetwork() {
        if (!netProc.running) {
            netProc.running = true;
        }
    }

    function refreshClipboard() {
        if (!clipProc.running) {
            clipProc.running = true;
        }
    }

    function copyClipboardItem(entryLine) {
        if (!entryLine) {
            return;
        }
        clipCopyProc.exec([
            "sh",
            "-c",
            "printf '%s' \"$1\" | cliphist decode | wl-copy",
            "boru-clip",
            String(entryLine)
        ]);
    }

    function loadQuickNotes() {
        if (!notesLoadProc.running) {
            notesLoadProc.running = true;
        }
    }

    function saveQuickNotes(content) {
        root.quickNotesText = content;
        root.notesStatus = "Kaydediliyor...";
        notesSaveProc.exec([
            "python3",
            "-c",
            "import os, sys; from pathlib import Path; p = Path(os.environ.get('XDG_DATA_HOME') or Path.home() / '.local/share') / 'boru-os' / 'quick-notes.txt'; p.parent.mkdir(parents=True, exist_ok=True); p.write_text(sys.argv[1], encoding='utf-8')",
            String(content)
        ]);
    }

    function copyTextToClipboard(text) {
        textCopyProc.exec([
            "python3",
            "-c",
            "import subprocess, sys; subprocess.run(['wl-copy'], input=sys.argv[1].encode('utf-8'), check=False)",
            String(text)
        ]);
    }

    function openBoruDrop() {
        Quickshell.execDetached([
            "sh",
            "-c",
            "mkdir -p \"$HOME/BoruDrop\" && exec foot -D \"$HOME/BoruDrop\""
        ]);
    }

    // --- Processes ---

    Process {
        id: powerStatusProc
        command: ["boru-power", "status", "--json"]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim();
                if (!raw) {
                    return;
                }
                try {
                    const data = JSON.parse(raw);
                    root.powerProfile = String(data.profile || "balanced");
                    root.powerDaemonRunning = Boolean(data.daemon_running);
                    const pwr = data.power || {};
                    root.powerWatts = (pwr.watts !== null && pwr.watts !== undefined) ? Number(pwr.watts) : -1;
                    root.powerSource = String(pwr.source || "unavailable");
                    root.acOnline = (pwr.ac_online !== undefined) ? Boolean(pwr.ac_online) : true;
                    root.hasBattery = Boolean(pwr.has_battery);
                    root.batteryPercent = (pwr.battery_percent !== null && pwr.battery_percent !== undefined)
                        ? Math.round(Number(pwr.battery_percent))
                        : -1;
                    root.batteryStatus = String(pwr.battery_status || "");
                    root.chargeLimitPercent = (pwr.charge_limit_percent !== null && pwr.charge_limit_percent !== undefined)
                        ? Math.round(Number(pwr.charge_limit_percent))
                        : -1;
                    const cpu = data.cpu || {};
                    root.cpuTemp = (cpu.temp_c !== null && cpu.temp_c !== undefined) ? Number(cpu.temp_c) : -1;
                    root.onlineCores = Number(cpu.online_cores || 0);
                    root.totalCores = Number(cpu.total_cores || 0);
                    root.cpuGovernor = String(cpu.governor || "");
                } catch (e) {
                    root.powerError = "BörüPower JSON ayrıştırılamadı.";
                }
            }
        }
    }

    Process {
        id: powerSetProc
        command: ["boru-power", "status", "--json"]
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim();
                if (!raw) {
                    return;
                }
                try {
                    const resp = JSON.parse(raw);
                    if (!resp.ok) {
                        root.powerError = String(resp.error || resp.message || "Profil değiştirilemedi.");
                    } else {
                        root.powerError = "";
                    }
                } catch (e) {
                }
            }
        }
        onExited: (code, status) => {
            root.powerBusy = false;
            if (code !== 0 && root.powerError.length === 0) {
                root.powerError = "Güç profili uygulanamadı (yetki veya daemon hatası).";
            }
            root.refreshPower();
        }
    }

    Process {
        id: nodeStatusProc
        command: ["boru-node", "status", "--json"]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim();
                if (!raw) {
                    return;
                }
                try {
                    const data = JSON.parse(raw);
                    const list = Array.isArray(data.nodes) ? data.nodes : [];
                    root.nodes = list;
                    root.nodeCount = list.length;
                    let active = 0;
                    let memBytes = 0;
                    for (let i = 0; i < list.length; i++) {
                        const rt = list[i].runtime || {};
                        if (rt.active_state === "active") {
                            active += 1;
                            if (typeof rt.memory_bytes === "number" && rt.memory_bytes > 0) {
                                memBytes += rt.memory_bytes;
                            }
                        }
                    }
                    root.activeNodeCount = active;
                    if (memBytes > 0) {
                        const gb = memBytes / (1024 * 1024 * 1024);
                        root.totalNodeRamLabel = gb >= 0.1 ? `${gb.toFixed(1)}G` : `${Math.round(memBytes / (1024 * 1024))}M`;
                    } else {
                        root.totalNodeRamLabel = "0G";
                    }
                } catch (e) {
                    root.nodeError = "BörüNode durumu okunamadı.";
                }
            }
        }
    }

    Process {
        id: nodeActionProc
        command: ["boru-node", "status", "--json"]
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim();
                if (!raw) {
                    return;
                }
                try {
                    const resp = JSON.parse(raw);
                    if (resp.ok === false) {
                        root.nodeError = String(resp.error || "Sunucu işlemi başarısız.");
                    } else {
                        root.nodeError = "";
                    }
                } catch (e) {
                }
            }
        }
        onExited: (code, status) => {
            root.nodeBusy = false;
            if (code !== 0 && root.nodeError.length === 0) {
                root.nodeError = "BörüNode işlemi başarısız oldu.";
            }
            root.refreshNodes();
        }
    }

    Process {
        id: mediaProc
        command: [
            "sh",
            "-c",
            "playerctl metadata --format '{{status}}\t{{artist}}\t{{title}}' 2>/dev/null || true"
        ]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim();
                if (!raw) {
                    root.mediaActive = false;
                    root.mediaPlaying = false;
                    root.mediaArtist = "";
                    root.mediaTitle = "";
                    return;
                }
                const parts = raw.split("\t");
                const st = (parts[0] || "").trim();
                if (!st || st === "Stopped") {
                    root.mediaActive = false;
                    root.mediaPlaying = false;
                    root.mediaArtist = "";
                    root.mediaTitle = "";
                    return;
                }
                root.mediaActive = true;
                root.mediaPlaying = (st === "Playing");
                root.mediaArtist = (parts[1] || "").trim();
                root.mediaTitle = (parts[2] || "").trim();
            }
        }
    }

    Process {
        id: mediaCtrlProc
        command: ["playerctl", "status"]
        onExited: (code, status) => root.refreshMedia()
    }

    Process {
        id: audioProc
        command: [
            "sh",
            "-c",
            "printf '%s|%s\n' \"$(pamixer --get-volume 2>/dev/null || echo 50)\" \"$(pamixer --get-mute 2>/dev/null || echo false)\""
        ]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim();
                const parts = raw.split("|");
                if (parts.length >= 2) {
                    const v = parseInt(parts[0], 10);
                    if (!isNaN(v)) {
                        root.volumePercent = Math.max(0, Math.min(100, v));
                    }
                    root.volumeMuted = (parts[1].trim() === "true");
                }
            }
        }
    }

    Process {
        id: audioSetProc
        command: ["pamixer", "--get-volume"]
        onExited: (code, status) => root.refreshAudio()
    }

    Process {
        id: brightnessProc
        command: ["sh", "-c", "brightnessctl -m 2>/dev/null || true"]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim();
                if (!raw) {
                    root.brightnessAvailable = false;
                    return;
                }
                const cols = raw.split(",");
                if (cols.length >= 4) {
                    const pct = parseInt(cols[3].replace("%", ""), 10);
                    if (!isNaN(pct)) {
                        root.brightnessAvailable = true;
                        root.brightnessPercent = Math.max(0, Math.min(100, pct));
                        return;
                    }
                }
                root.brightnessAvailable = false;
            }
        }
    }

    Process {
        id: brightnessSetProc
        command: ["brightnessctl", "-m"]
        onExited: (code, status) => root.refreshBrightness()
    }

    Process {
        id: netProc
        command: ["sh", "-c", "nmcli -t -f TYPE,STATE,CONNECTION dev status 2>/dev/null || true"]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                const lines = (this.text || "").trim().split("\n");
                let connected = false;
                let nType = "OFF";
                let nName = "Bağlı değil";
                for (let i = 0; i < lines.length; i++) {
                    const parts = lines[i].split(":");
                    if (parts.length >= 3 && parts[1] === "connected") {
                        connected = true;
                        nType = (parts[0] === "wifi") ? "WiFi" : (parts[0] === "ethernet" ? "ETH" : parts[0].toUpperCase());
                        nName = parts[2] || nType;
                        break;
                    }
                }
                root.netConnected = connected;
                root.netType = nType;
                root.netName = nName;
            }
        }
    }

    Process {
        id: clipProc
        command: ["sh", "-c", "cliphist list 2>/dev/null | head -n 8 || true"]
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim();
                if (!raw) {
                    root.clipboardItems = [];
                    return;
                }
                root.clipboardItems = raw.split("\n").filter(line => line.trim().length > 0);
            }
        }
    }

    Process {
        id: clipCopyProc
        command: ["true"]
    }

    Process {
        id: notesLoadProc
        command: [
            "python3",
            "-c",
            "import os; from pathlib import Path; p = Path(os.environ.get('XDG_DATA_HOME') or Path.home() / '.local/share') / 'boru-os' / 'quick-notes.txt'; print(p.read_text(encoding='utf-8') if p.is_file() else '', end='')"
        ]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                root.quickNotesText = this.text || "";
            }
        }
    }

    Process {
        id: notesSaveProc
        command: ["true"]
        onExited: (code, status) => {
            root.notesStatus = (code === 0) ? "Kaydedildi" : "Kayıt hatası";
        }
    }

    Process {
        id: textCopyProc
        command: ["true"]
    }

    // --- Timers ---

    Timer {
        interval: 2000
        repeat: true
        running: true
        onTriggered: {
            root.refreshMedia();
            root.refreshAudio();
        }
    }

    Timer {
        interval: 3000
        repeat: true
        running: true
        onTriggered: {
            root.refreshPower();
            root.refreshBrightness();
        }
    }

    Timer {
        interval: 4000
        repeat: true
        running: true
        onTriggered: root.refreshNodes()
    }

    Timer {
        interval: 5000
        repeat: true
        running: true
        onTriggered: root.refreshNetwork()
    }
}
