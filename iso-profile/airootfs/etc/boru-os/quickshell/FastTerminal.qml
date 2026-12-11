import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland
import "."
import "components"

PanelWindow {
    id: root

    required property var modelData
    screen: modelData

    readonly property bool isTargetScreen: {
        if (!ShellControl.fastTerminalOpen) {
            return false;
        }
        if (ShellControl.fastScreenName.length > 0) {
            return root.screen && root.screen.name === ShellControl.fastScreenName;
        }
        const mon = root.screen ? Hyprland.monitorFor(root.screen) : null;
        if (mon && mon.activeWorkspace && Hyprland.focusedWorkspace) {
            return mon.activeWorkspace.id === Hyprland.focusedWorkspace.id;
        }
        return Quickshell.screens.length > 0 && root.screen === Quickshell.screens[0];
    }

    property bool expanded: false
    property var pinnedDir: null
    property var unifiedItems: []
    property int selectedIndex: 0
    property var commandSuggestions: ["ls -la", "git status", "pwd", "boru-wincmd status"]

    property bool queryBusy: false
    property bool queryPending: false
    property bool execRunning: false
    property bool hasCmdOutput: false
    property bool cmdOk: true
    property int cmdExitCode: 0
    property int cmdDurationMs: 0
    property string cmdLastText: ""
    property string cmdOutput: ""
    property string statusToast: ""

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    visible: isTargetScreen
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"

    WlrLayershell.namespace: "boru-fastterminal"
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: isTargetScreen ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    onIsTargetScreenChanged: {
        if (isTargetScreen) {
            if (ShellControl.fastInitialQuery.length > 0) {
                searchInput.text = ShellControl.fastInitialQuery;
            }
            if (root.pinnedDir === null) {
                root.hasCmdOutput = false;
                root.cmdOutput = "";
            }
            cardSpringAnim.stop();
            cardContainer.opacity = 0.0;
            cardContainer.scale = 0.94;
            cardShift.y = -12;
            cardSpringAnim.start();
            runIndexQuery();
            Qt.callLater(function() {
                searchInput.forceActiveFocus();
                searchInput.cursorPosition = searchInput.text.length;
            });
        }
    }

    function runIndexQuery() {
        if (queryProc.running) {
            root.queryPending = true;
            return;
        }
        root.queryPending = false;
        const argv = ["boru-launcher-index", "query", searchInput.text];
        if (root.pinnedDir && root.pinnedDir.path) {
            argv.push("--cwd", root.pinnedDir.path);
        }
        root.queryBusy = true;
        queryProc.exec(argv);
    }

    function lockDirectory(dirObj) {
        if (!dirObj || !dirObj.path) {
            return;
        }
        root.pinnedDir = dirObj;
        root.hasCmdOutput = false;
        root.cmdOutput = "";
        root.statusToast = "";
        searchInput.text = "";
        root.selectedIndex = 0;
        recordDirProc.exec(["boru-launcher-index", "record-dir", String(dirObj.path)]);
        runIndexQuery();
        Qt.callLater(function() {
            searchInput.forceActiveFocus();
        });
    }

    function unlockDirectory() {
        if (!root.pinnedDir) {
            return;
        }
        root.pinnedDir = null;
        root.hasCmdOutput = false;
        root.cmdOutput = "";
        root.statusToast = "";
        root.selectedIndex = 0;
        runIndexQuery();
        Qt.callLater(function() {
            searchInput.forceActiveFocus();
        });
    }

    function openExternalTerminal(cwdPath, optionalCmd) {
        const hasCwd = Boolean(cwdPath && String(cwdPath).trim().length > 0);
        const cleanCwd = hasCwd ? String(cwdPath).trim() : "";
        const cleanCmd = (optionalCmd || "").trim();
        const argv = ["foot"];
        if (hasCwd) {
            argv.push("-D", cleanCwd);
        }
        if (cleanCmd.length > 0) {
            argv.push("sh", "-lc", `${cleanCmd}; echo ''; echo '[Tamamlandı — çıkmak için Enter]'; read -r _`);
        }
        Quickshell.execDetached(argv);
        ShellControl.closeFastTerminal();
    }

    function executeShellCommand(cmdStr, cwdPath) {
        const clean = (cmdStr || "").trim();
        if (clean.length === 0) {
            return;
        }
        if (root.execRunning) {
            return;
        }
        root.execRunning = true;
        root.hasCmdOutput = true;
        root.cmdLastText = clean;
        root.cmdOutput = "";
        root.statusToast = "";
        const argv = ["boru-launcher-index", "exec", "--cmd", clean];
        if (cwdPath && String(cwdPath).length > 0) {
            argv.push("--cwd", String(cwdPath));
        }
        execProc.exec(argv);
    }

    function firstDirectoryInResults() {
        for (let i = 0; i < root.unifiedItems.length; i++) {
            if (root.unifiedItems[i].kind === "directory") {
                return root.unifiedItems[i].raw;
            }
        }
        return null;
    }

    function handleTabKey() {
        if (root.pinnedDir) {
            if (searchInput.text.trim().length === 0 && root.commandSuggestions.length > 0) {
                searchInput.text = root.commandSuggestions[0];
                searchInput.cursorPosition = searchInput.text.length;
            }
            return;
        }
        const current = (root.selectedIndex >= 0 && root.selectedIndex < root.unifiedItems.length)
            ? root.unifiedItems[root.selectedIndex]
            : null;
        if (current && current.kind === "directory") {
            lockDirectory(current.raw);
            return;
        }
        const firstDir = firstDirectoryInResults();
        if (firstDir) {
            lockDirectory(firstDir);
        }
    }

    function activateItem(item) {
        if (!item) {
            return;
        }
        if (item.kind === "math") {
            SystemState.copyTextToClipboard(item.raw.copy_value || item.raw.result);
            root.statusToast = `Pano kopyalandı: ${item.raw.copy_value || item.raw.result}`;
            toastTimer.restart();
            return;
        }
        if (item.kind === "directory") {
            openExternalTerminal(item.raw.path, "");
            return;
        }
        if (item.kind === "command") {
            executeShellCommand(item.raw.cmd, item.raw.cwd);
            return;
        }
        if (item.kind === "web") {
            Quickshell.execDetached(item.raw.argv || ["boru-web", item.raw.query || ""]);
            ShellControl.closeFastTerminal();
            return;
        }
        if (item.kind === "app") {
            const cmdExec = String(item.raw.exec || "").trim();
            if (cmdExec.length > 0) {
                if (item.raw.terminal) {
                    Quickshell.execDetached(["foot", "sh", "-lc", cmdExec]);
                } else {
                    Quickshell.execDetached(["sh", "-lc", cmdExec]);
                }
            }
            ShellControl.closeFastTerminal();
        }
    }

    function handleReturnKey(shiftPressed) {
        if (root.pinnedDir) {
            const typed = searchInput.text.trim();
            if (shiftPressed) {
                openExternalTerminal(root.pinnedDir.path, typed);
                return;
            }
            if (typed.length > 0) {
                executeShellCommand(typed, root.pinnedDir.path);
            } else {
                executeShellCommand("ls -la", root.pinnedDir.path);
            }
            return;
        }

        const rawQuery = searchInput.text.trim();
        if (rawQuery.startsWith(">")) {
            const cmdText = rawQuery.slice(1).trim();
            if (shiftPressed) {
                openExternalTerminal("", cmdText);
            } else {
                executeShellCommand(cmdText, "");
            }
            return;
        }

        const current = (root.selectedIndex >= 0 && root.selectedIndex < root.unifiedItems.length)
            ? root.unifiedItems[root.selectedIndex]
            : null;
        if (shiftPressed && current && current.kind === "directory") {
            openExternalTerminal(current.raw.path, "");
            return;
        }
        if (current) {
            activateItem(current);
        }
    }

    Timer {
        id: queryDebounce
        interval: 35
        repeat: false
        onTriggered: root.runIndexQuery()
    }

    Timer {
        id: toastTimer
        interval: 2000
        repeat: false
        onTriggered: root.statusToast = ""
    }

    Process {
        id: queryProc
        stdout: StdioCollector {
            onStreamFinished: {
                root.queryBusy = false;
                const raw = (this.text || "").trim();
                if (!raw) {
                    return;
                }
                try {
                    const data = JSON.parse(raw);
                    if (data.command_action && Array.isArray(data.command_action.suggestions)) {
                        root.commandSuggestions = data.command_action.suggestions;
                    }

                    const built = [];
                    if (data.math) {
                        built.push({
                            kind: "math",
                            title: String(data.math.result || ""),
                            subtitle: `${data.math.expression || ""} · ${data.math.subtitle || ""}`,
                            badge: "KOPYALA",
                            raw: data.math
                        });
                    }
                    if (data.command_action && !data.pinned_cwd) {
                        const cmdTxt = String(data.command_action.cmd || "");
                        built.push({
                            kind: "command",
                            title: cmdTxt.length > 0 ? `$ ${cmdTxt}` : "Kabuk komutu yazın...",
                            subtitle: `Çalışma dizini: ${data.command_action.cwd || "~"} · Shift+Enter: Foot`,
                            badge: "ÇALIŞTIR",
                            raw: data.command_action
                        });
                    }
                    if (Array.isArray(data.directories)) {
                        for (let i = 0; i < data.directories.length; i++) {
                            const d = data.directories[i];
                            built.push({
                                kind: "directory",
                                title: String(d.label || d.display_path || d.path || ""),
                                subtitle: String(d.display_path || d.path || ""),
                                badge: d.badge ? `${d.badge} · TAB KİLİTLE` : "TAB KİLİTLE",
                                raw: d
                            });
                        }
                    }
                    if (Array.isArray(data.apps)) {
                        for (let i = 0; i < data.apps.length; i++) {
                            const a = data.apps[i];
                            built.push({
                                kind: "app",
                                title: String(a.name || a.id || ""),
                                subtitle: String(a.comment || a.generic_name || a.exec || ""),
                                badge: String(a.category || "Uygulama"),
                                raw: a
                            });
                        }
                    }
                    if (data.web_action) {
                        built.push({
                            kind: "web",
                            title: String(data.web_action.title || "BörüWeb ile Aç"),
                            subtitle: String(data.web_action.url || "DuckDuckGo Gecko Kapsayıcısı"),
                            badge: "GECKO WEB",
                            raw: data.web_action
                        });
                    }

                    root.unifiedItems = built;
                    if (root.selectedIndex >= built.length) {
                        root.selectedIndex = 0;
                    }
                } catch (err) {
                    root.unifiedItems = [];
                } finally {
                    if (root.queryPending) {
                        root.queryPending = false;
                        root.runIndexQuery();
                    }
                }
            }
        }
    }

    Process {
        id: execProc
        stdout: StdioCollector {
            onStreamFinished: {
                root.execRunning = false;
                const raw = (this.text || "").trim();
                if (!raw) {
                    root.cmdOk = false;
                    root.cmdExitCode = 1;
                    root.cmdOutput = "Komuttan çıktı alınamadı.";
                    return;
                }
                try {
                    const data = JSON.parse(raw);
                    root.cmdOk = Boolean(data.ok);
                    root.cmdExitCode = Number(data.exit_code || 0);
                    root.cmdDurationMs = Number(data.duration_ms || 0);
                    root.cmdOutput = String(data.output || "");
                } catch (err) {
                    root.cmdOk = false;
                    root.cmdExitCode = 1;
                    root.cmdOutput = raw;
                }
            }
        }
    }

    Process {
        id: recordDirProc
    }

    // Matte Scrim (No backdrop blur per Constitution)
    Rectangle {
        anchors.fill: parent
        color: Qt.rgba(Theme.canvas.r, Theme.canvas.g, Theme.canvas.b, Theme.isDark ? 0.62 : 0.44)

        MouseArea {
            anchors.fill: parent
            onClicked: ShellControl.closeFastTerminal()
        }
    }

    // Centered BörüFastTerminal Card
    Rectangle {
        id: cardContainer

        width: root.expanded ? Math.min(840, root.width - 48) : Math.min(680, root.width - 48)
        height: {
            const baseH = root.expanded ? 600 : 500;
            return Math.min(baseH, root.height - 64);
        }
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        anchors.topMargin: Math.max(40, Math.round((root.height - height) * 0.24))

        radius: 4
        color: Theme.surface
        border.width: 0
        border.color: Theme.border
        clip: true

        transform: Translate {
            id: cardShift
            y: 0
        }

        Behavior on width {
            NumberAnimation {
                duration: Theme.durNormal
                easing.type: Easing.OutCubic
            }
        }

        Behavior on height {
            NumberAnimation {
                duration: Theme.durNormal
                easing.type: Easing.OutCubic
            }
        }

        ParallelAnimation {
            id: cardSpringAnim

            NumberAnimation {
                target: cardContainer
                property: "opacity"
                from: 0.0
                to: 1.0
                duration: Theme.durFast
                easing.type: Easing.OutCubic
            }
            NumberAnimation {
                target: cardContainer
                property: "scale"
                from: 0.94
                to: 1.0
                duration: Theme.durNormal
                easing.type: Easing.OutBack
                easing.overshoot: 1.15
            }
            NumberAnimation {
                target: cardShift
                property: "y"
                from: -12
                to: 0
                duration: Theme.durNormal
                easing.type: Easing.OutCubic
            }
        }

        // Absorb clicks inside card so scrim doesn't close it
        MouseArea {
            anchors.fill: parent
            onClicked: function(mouse) {
                mouse.accepted = true;
                searchInput.forceActiveFocus();
            }
        }

        ColumnLayout {
            anchors.fill: parent
            spacing: 0

            // 1. 20px Flat Title Bar + Top-Right 14px Round Window Controls
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.titleBarHeight
                color: Theme.surfaceSubtle

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 10
                    anchors.rightMargin: 8
                    spacing: 8

                    Text {
                        text: "BörüFastTerminal"
                        font.family: Theme.fontSans
                        font.pixelSize: 11
                        font.weight: Font.Bold
                        color: Theme.textPrimary
                    }

                    Rectangle {
                        implicitWidth: modeTag.implicitWidth + 10
                        implicitHeight: 14
                        radius: 2
                        color: root.pinnedDir ? Theme.accent : Theme.canvas
                        border.width: 0
                        border.color: root.pinnedDir ? Theme.accent : Theme.border

                        Text {
                            id: modeTag
                            anchors.centerIn: parent
                            text: root.pinnedDir ? "KLASÖR KİLİTLİ" : "SÜPER ARAMA"
                            font.family: Theme.fontMono
                            font.pixelSize: 9
                            font.weight: Font.Bold
                            color: root.pinnedDir ? Theme.accentContrast : Theme.textSecondary
                        }
                    }

                    Item { Layout.fillWidth: true }

                    Text {
                        visible: root.statusToast.length > 0
                        text: root.statusToast
                        font.family: Theme.fontMono
                        font.pixelSize: 10
                        font.weight: Font.Bold
                        color: Theme.ok
                        elide: Text.ElideRight
                        Layout.maximumWidth: 220
                    }

                    WindowControls {
                        showMinimize: true
                        showMaximize: true
                        showClose: true
                        onMinimizeClicked: ShellControl.closeFastTerminal()
                        onMaximizeClicked: root.expanded = !root.expanded
                        onCloseClicked: ShellControl.closeFastTerminal()
                    }
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    height: 1
                    color: Theme.border
                }
            }

            // 2. Prompt / Pinned Directory Pill Bar
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 54
                color: Theme.surface

                Rectangle {
                    anchors.fill: parent
                    anchors.margins: 8
                    radius: 3
                    color: Theme.canvas
                    border.width: 0
                    border.color: searchInput.activeFocus ? Theme.accent : Theme.border

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 8
                        spacing: 8

                        Text {
                            text: root.pinnedDir ? ">_" : (searchInput.text.trim().startsWith(">") ? ">_" : "⌕")
                            font.family: Theme.fontMono
                            font.pixelSize: 13
                            font.weight: Font.Bold
                            color: (root.pinnedDir || searchInput.text.trim().startsWith(">")) ? Theme.accent : Theme.textSecondary
                        }

                        // Pinned Directory Pill (Tab Lock)
                        Rectangle {
                            id: dirPill
                            visible: root.pinnedDir !== null
                            Layout.maximumWidth: 250
                            implicitWidth: Math.min(250, pillRow.implicitWidth + 12)
                            implicitHeight: 24
                            radius: 3
                            color: Theme.accent
                            border.width: 0
                            border.color: Theme.accent

                            RowLayout {
                                id: pillRow
                                anchors.fill: parent
                                anchors.leftMargin: 6
                                anchors.rightMargin: 6
                                spacing: 5

                                Text {
                                    text: "DIR"
                                    font.family: Theme.fontMono
                                    font.pixelSize: 9
                                    font.weight: Font.Bold
                                    color: Theme.accentContrast
                                    opacity: 0.85
                                }

                                Text {
                                    Layout.fillWidth: true
                                    text: root.pinnedDir ? (root.pinnedDir.display_path || root.pinnedDir.label || "") : ""
                                    font.family: Theme.fontMono
                                    font.pixelSize: 11
                                    font.weight: Font.Bold
                                    color: Theme.accentContrast
                                    elide: Text.ElideMiddle
                                }

                                Text {
                                    text: "×"
                                    font.family: Theme.fontMono
                                    font.pixelSize: 12
                                    font.weight: Font.Bold
                                    color: Theme.accentContrast

                                    MouseArea {
                                        anchors.fill: parent
                                        anchors.margins: -3
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: root.unlockDirectory()
                                    }
                                }
                            }
                        }

                        // Command / Search TextInput
                        Item {
                            Layout.fillWidth: true
                            Layout.fillHeight: true

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                anchors.left: parent.left
                                anchors.right: parent.right
                                visible: searchInput.text.length === 0
                                text: root.pinnedDir
                                    ? "Komut yazın (git status, python3 ..., boru-wincmd ...) · Shift+Enter: Foot"
                                    : "Uygulama, klasör (Tab=Kilitle), C:, ? web, = hesap, > komut..."
                                font.family: root.pinnedDir ? Theme.fontMono : Theme.fontSans
                                font.pixelSize: 12
                                color: Theme.textSecondary
                                elide: Text.ElideRight
                            }

                            TextInput {
                                id: searchInput
                                anchors.verticalCenter: parent.verticalCenter
                                anchors.left: parent.left
                                anchors.right: parent.right
                                font.family: (root.pinnedDir || text.trim().startsWith(">")) ? Theme.fontMono : Theme.fontSans
                                font.pixelSize: 13
                                font.weight: Font.Medium
                                color: Theme.textPrimary
                                selectionColor: Theme.accent
                                selectedTextColor: Theme.accentContrast
                                clip: true
                                selectByMouse: true

                                onTextChanged: {
                                    if (root.pinnedDir === null) {
                                        root.selectedIndex = 0;
                                        if (root.hasCmdOutput && !text.trim().startsWith(">")) {
                                            root.hasCmdOutput = false;
                                        }
                                    }
                                    queryDebounce.restart();
                                }

                                Keys.onPressed: function(event) {
                                    if (event.key === Qt.Key_Escape) {
                                        event.accepted = true;
                                        ShellControl.closeFastTerminal();
                                        return;
                                    }
                                    if (event.key === Qt.Key_Tab) {
                                        event.accepted = true;
                                        root.handleTabKey();
                                        return;
                                    }
                                    if (event.key === Qt.Key_Backspace && root.pinnedDir !== null && text.length === 0) {
                                        event.accepted = true;
                                        root.unlockDirectory();
                                        return;
                                    }
                                    if (event.key === Qt.Key_Down) {
                                        event.accepted = true;
                                        if (root.unifiedItems.length > 0) {
                                            root.selectedIndex = (root.selectedIndex + 1) % root.unifiedItems.length;
                                        }
                                        return;
                                    }
                                    if (event.key === Qt.Key_Up) {
                                        event.accepted = true;
                                        if (root.unifiedItems.length > 0) {
                                            root.selectedIndex = (root.selectedIndex - 1 + root.unifiedItems.length) % root.unifiedItems.length;
                                        }
                                        return;
                                    }
                                    if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                                        event.accepted = true;
                                        const hasShift = Boolean(event.modifiers & Qt.ShiftModifier);
                                        root.handleReturnKey(hasShift);
                                        return;
                                    }
                                }
                            }
                        }
                    }
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    height: 1
                    color: Theme.border
                }
            }

            // 3A. Pinned Directory Controls & Quick Command Output Body
            ColumnLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                spacing: 8
                visible: root.pinnedDir !== null || root.hasCmdOutput || root.execRunning

                // Pinned Header Actions Row
                Rectangle {
                    visible: root.pinnedDir !== null
                    Layout.fillWidth: true
                    Layout.preferredHeight: 36
                    color: Theme.surfaceSubtle

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 10
                        spacing: 6

                        Repeater {
                            model: root.commandSuggestions

                            delegate: Rectangle {
                                required property string modelData
                                implicitWidth: chipText.implicitWidth + 12
                                implicitHeight: 22
                                radius: 3
                                color: chipMa.containsMouse ? Theme.accent : Theme.canvas
                                border.width: 0
                                border.color: chipMa.containsMouse ? Theme.accent : Theme.border

                                Text {
                                    id: chipText
                                    anchors.centerIn: parent
                                    text: modelData
                                    font.family: Theme.fontMono
                                    font.pixelSize: 10
                                    font.weight: Font.Medium
                                    color: chipMa.containsMouse ? Theme.accentContrast : Theme.textPrimary
                                }

                                MouseArea {
                                    id: chipMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: {
                                        searchInput.text = modelData;
                                        root.executeShellCommand(modelData, root.pinnedDir.path);
                                    }
                                }
                            }
                        }

                        Item { Layout.fillWidth: true }

                        Rectangle {
                            implicitWidth: footText.implicitWidth + 12
                            implicitHeight: 22
                            radius: 3
                            color: footMa.containsMouse ? Theme.accent : Theme.canvas
                            border.width: 0
                            border.color: footMa.containsMouse ? Theme.accent : Theme.border

                            Text {
                                id: footText
                                anchors.centerIn: parent
                                text: "Foot Terminal (Shift+Enter)"
                                font.family: Theme.fontSans
                                font.pixelSize: 10
                                font.weight: Font.Bold
                                color: footMa.containsMouse ? Theme.accentContrast : Theme.textPrimary
                            }

                            MouseArea {
                                id: footMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.openExternalTerminal(root.pinnedDir ? root.pinnedDir.path : "", searchInput.text)
                            }
                        }
                    }

                    Rectangle {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        height: 1
                        color: Theme.border
                    }
                }

                // Output Header Status Bar
                Rectangle {
                    visible: root.hasCmdOutput || root.execRunning
                    Layout.fillWidth: true
                    Layout.leftMargin: 10
                    Layout.rightMargin: 10
                    Layout.preferredHeight: 26
                    radius: 3
                    color: Theme.canvas
                    border.width: 0
                    border.color: Theme.border

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        spacing: 8

                        Rectangle {
                            width: 7
                            height: 7
                            radius: 4
                            color: root.execRunning ? Theme.warn : (root.cmdOk ? Theme.ok : Theme.danger)
                        }

                        Text {
                            Layout.fillWidth: true
                            text: root.execRunning
                                ? `$ ${root.cmdLastText} (çalıştırılıyor...)`
                                : `$ ${root.cmdLastText}`
                            font.family: Theme.fontMono
                            font.pixelSize: 11
                            font.weight: Font.Bold
                            color: Theme.textPrimary
                            elide: Text.ElideRight
                        }

                        Text {
                            visible: !root.execRunning
                            text: `exit ${root.cmdExitCode} · ${root.cmdDurationMs}ms`
                            font.family: Theme.fontMono
                            font.pixelSize: 10
                            color: root.cmdOk ? Theme.ok : Theme.danger
                        }

                        Text {
                            visible: !root.execRunning && root.cmdOutput.length > 0
                            text: "Kopyala"
                            font.family: Theme.fontSans
                            font.pixelSize: 10
                            font.weight: Font.Bold
                            color: copyOutMa.containsMouse ? Theme.accent : Theme.textSecondary

                            MouseArea {
                                id: copyOutMa
                                anchors.fill: parent
                                anchors.margins: -3
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {
                                    SystemState.copyTextToClipboard(root.cmdOutput);
                                    root.statusToast = "Komut çıktısı kopyalandı";
                                    toastTimer.restart();
                                }
                            }
                        }
                    }
                }

                // Scrollable JetBrains Mono Output Area
                Rectangle {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.leftMargin: 10
                    Layout.rightMargin: 10
                    Layout.bottomMargin: 10
                    radius: 3
                    color: Theme.canvas
                    border.width: 0
                    border.color: Theme.border
                    clip: true

                    Flickable {
                        id: outFlick
                        anchors.fill: parent
                        anchors.margins: 10
                        contentWidth: width
                        contentHeight: outText.implicitHeight
                        clip: true

                        Text {
                            id: outText
                            width: outFlick.width
                            text: {
                                if (root.execRunning) {
                                    return "Çalıştırılıyor...";
                                }
                                if (root.hasCmdOutput) {
                                    return root.cmdOutput.length > 0 ? root.cmdOutput : "(çıktı boş, exit " + root.cmdExitCode + ")";
                                }
                                return root.pinnedDir
                                    ? `Kilitli çalışma alanı: ${root.pinnedDir.path}\n\nBir kabuk komutu yazıp Enter'a basın (ör. git status, ls -la, python3 app.py, boru-wincmd status).\nHarici terminal için Shift+Enter, kilidi kaldırmak için Backspace kullanın.`
                                    : "";
                            }
                            font.family: Theme.fontMono
                            font.pixelSize: 12
                            color: root.hasCmdOutput && !root.cmdOk && !root.execRunning ? Theme.danger : Theme.textPrimary
                            wrapMode: Text.WrapAnywhere
                        }
                    }
                }
            }

            // 3B. Unified Search List (when not pinned and no inline command output shown)
            Item {
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: root.pinnedDir === null && !root.hasCmdOutput && !root.execRunning

                ListView {
                    id: resultsList
                    anchors.fill: parent
                    anchors.margins: 8
                    spacing: 4
                    clip: true
                    model: root.unifiedItems
                    currentIndex: root.selectedIndex

                    delegate: Rectangle {
                        id: rowItem
                        required property var modelData
                        required property int index

                        readonly property bool isSelected: index === root.selectedIndex

                        width: resultsList.width
                        height: 46
                        radius: 3
                        color: isSelected ? Theme.surfaceSubtle : (rowMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                        border.width: 0
                        border.color: isSelected ? Theme.accent : Theme.border

                        Behavior on color {
                            ColorAnimation {
                                duration: Theme.durFast
                                easing.type: Easing.OutCubic
                            }
                        }

                        MouseArea {
                            id: rowMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onEntered: root.selectedIndex = rowItem.index
                            onClicked: root.activateItem(rowItem.modelData)
                        }

                        RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 10
                            anchors.rightMargin: 10
                            spacing: 10

                            // Kind Indicator Pill
                            Rectangle {
                                implicitWidth: 42
                                implicitHeight: 24
                                radius: 3
                                color: {
                                    if (rowItem.modelData.kind === "math") return Theme.ok;
                                    if (rowItem.modelData.kind === "directory") return Theme.warn;
                                    if (rowItem.modelData.kind === "web") return Theme.info;
                                    if (rowItem.modelData.kind === "command") return Theme.accent;
                                    return rowItem.isSelected ? Theme.accent : Theme.surfaceSubtle;
                                }
                                border.width: 0
                                border.color: Theme.border

                                Text {
                                    anchors.centerIn: parent
                                    text: {
                                        if (rowItem.modelData.kind === "math") return "=";
                                        if (rowItem.modelData.kind === "directory") return "DIR";
                                        if (rowItem.modelData.kind === "web") return "WEB";
                                        if (rowItem.modelData.kind === "command") return ">_";
                                        return "APP";
                                    }
                                    font.family: Theme.fontMono
                                    font.pixelSize: 10
                                    font.weight: Font.Bold
                                    color: (rowItem.modelData.kind === "app" && !rowItem.isSelected) ? Theme.textPrimary : Theme.accentContrast
                                }
                            }

                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 1

                                Text {
                                    Layout.fillWidth: true
                                    text: rowItem.modelData.title
                                    font.family: rowItem.modelData.kind === "math" || rowItem.modelData.kind === "command"
                                        ? Theme.fontMono
                                        : Theme.fontSans
                                    font.pixelSize: 12
                                    font.weight: Font.Bold
                                    color: Theme.textPrimary
                                    elide: Text.ElideRight
                                }

                                Text {
                                    Layout.fillWidth: true
                                    text: rowItem.modelData.subtitle
                                    font.family: rowItem.modelData.kind === "directory" ? Theme.fontMono : Theme.fontSans
                                    font.pixelSize: 10
                                    color: Theme.textSecondary
                                    elide: Text.ElideMiddle
                                }
                            }

                            // Clickable Tab-Lock chip for directory rows, static badge otherwise
                            Rectangle {
                                implicitWidth: badgeLabel.implicitWidth + 12
                                implicitHeight: 20
                                radius: 2
                                color: (rowItem.modelData.kind === "directory" && tabChipMa.containsMouse)
                                    ? Theme.accent
                                    : Theme.surface
                                border.width: 0
                                border.color: rowItem.isSelected ? Theme.accent : Theme.border

                                Text {
                                    id: badgeLabel
                                    anchors.centerIn: parent
                                    text: rowItem.modelData.badge
                                    font.family: Theme.fontMono
                                    font.pixelSize: 9
                                    font.weight: Font.Bold
                                    color: (rowItem.modelData.kind === "directory" && tabChipMa.containsMouse)
                                        ? Theme.accentContrast
                                        : Theme.textSecondary
                                }

                                MouseArea {
                                    id: tabChipMa
                                    anchors.fill: parent
                                    enabled: rowItem.modelData.kind === "directory"
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: function(mouse) {
                                        mouse.accepted = true;
                                        root.lockDirectory(rowItem.modelData.raw);
                                    }
                                }
                            }
                        }
                    }
                }

                // Explicit Empty State
                ColumnLayout {
                    anchors.centerIn: parent
                    visible: root.unifiedItems.length === 0 && !root.queryBusy
                    spacing: 6
                    width: parent.width - 48

                    Text {
                        Layout.alignment: Qt.AlignHCenter
                        text: "Eşleşen uygulama veya dizin bulunamadı"
                        font.family: Theme.fontSans
                        font.pixelSize: 12
                        font.weight: Font.Bold
                        color: Theme.textPrimary
                    }

                    Text {
                        Layout.alignment: Qt.AlignHCenter
                        text: "? sorgu ile BörüWeb'de arayın, > komut ile çalıştırın veya = ifade ile hesaplayın"
                        font.family: Theme.fontSans
                        font.pixelSize: 11
                        color: Theme.textSecondary
                        horizontalAlignment: Text.AlignHCenter
                        wrapMode: Text.WordWrap
                    }
                }
            }

            // 4. Compact Keyboard Shortcut Footer
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 24
                color: Theme.surfaceSubtle

                Rectangle {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    height: 1
                    color: Theme.border
                }

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 10
                    anchors.rightMargin: 10
                    spacing: 12

                    Text {
                        text: root.pinnedDir
                            ? "Enter: Çalıştır  ·  Shift+Enter: Foot'ta Aç  ·  Tab: Öneri  ·  Backspace: Kilit Kaldır  ·  Esc: Kapat"
                            : "Enter: Başlat/Kopyala  ·  Tab: Klasör Kilitle  ·  Shift+Enter: Terminal  ·  Esc: Kapat"
                        font.family: Theme.fontMono
                        font.pixelSize: 9
                        color: Theme.textSecondary
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                    }
                }
            }
        }
    }
}
