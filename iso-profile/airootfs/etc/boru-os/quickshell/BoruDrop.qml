import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland
import "."
import "components"

Scope {
    id: root

    required property var modelData

    readonly property bool isTargetScreen: {
        if (!ShellControl.boruDropOpen) {
            return false;
        }
        if (ShellControl.dropScreenName.length > 0) {
            return root.modelData && root.modelData.name === ShellControl.dropScreenName;
        }
        const mon = root.modelData ? Hyprland.monitorFor(root.modelData) : null;
        if (mon && mon.activeWorkspace && Hyprland.focusedWorkspace) {
            return mon.activeWorkspace.id === Hyprland.focusedWorkspace.id;
        }
        return Quickshell.screens.length > 0 && root.modelData === Quickshell.screens[0];
    }

    property bool expanded: false
    property string activeFilter: "all"
    property var shelfItems: []
    property int maxLayers: 25
    property string errorMessage: ""
    property string toastMessage: ""

    readonly property var filteredItems: {
        const out = [];
        for (let i = 0; i < root.shelfItems.length; i++) {
            const it = root.shelfItems[i];
            if (!it) continue;
            if (root.activeFilter === "all") {
                out.push(it);
            } else if (root.activeFilter === "pinned" && it.pinned) {
                out.push(it);
            } else if (root.activeFilter === it.kind) {
                out.push(it);
            }
        }
        return out;
    }

    function refreshShelf() {
        if (!listProc.running) {
            listProc.exec(["boru-dropd", "list", "--json"]);
        }
    }

    function restoreItem(itemId) {
        if (!itemId) return;
        Quickshell.execDetached(["boru-dropd", "restore", String(itemId)]);
        ShellControl.closeDrop();
    }

    function togglePin(itemId) {
        if (!itemId) return;
        actionProc.exec(["boru-dropd", "toggle-pin", String(itemId)]);
    }

    function removeItem(itemId) {
        if (!itemId) return;
        actionProc.exec(["boru-dropd", "remove", String(itemId)]);
    }

    function clearUnpinned() {
        actionProc.exec(["boru-dropd", "clear"]);
    }

    function ingestDroppedUris(urlList) {
        const joined = urlList.map(u => String(u)).join("\n");
        if (joined.trim().length > 0) {
            actionProc.exec(["boru-dropd", "add-uris", joined, "--source", "drop"]);
            root.toastMessage = "Dosya rafa katman olarak eklendi";
            toastClearTimer.restart();
        }
    }

    function ingestDroppedText(txt) {
        if (txt && String(txt).trim().length > 0) {
            actionProc.exec(["boru-dropd", "add-text", String(txt), "--source", "drop"]);
            root.toastMessage = "Metin rafa eklendi";
            toastClearTimer.restart();
        }
    }

    Connections {
        target: ShellControl
        function onDropRefreshTickChanged() {
            if (root.isTargetScreen) {
                root.refreshShelf();
            }
        }
        function onBoruDropOpenChanged() {
            if (root.isTargetScreen) {
                root.refreshShelf();
            }
        }
    }

    Timer {
        id: pollTimer
        interval: 2200
        repeat: true
        running: root.isTargetScreen
        onTriggered: root.refreshShelf()
    }

    Timer {
        id: toastClearTimer
        interval: 2000
        repeat: false
        onTriggered: root.toastMessage = ""
    }

    Process {
        id: listProc
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim();
                if (!raw) {
                    return;
                }
                try {
                    const data = JSON.parse(raw);
                    root.maxLayers = Number(data.max_layers || 25);
                    root.shelfItems = Array.isArray(data.items) ? data.items : [];
                    root.errorMessage = "";
                } catch (err) {
                    root.errorMessage = "Raf verisi okunamadı.";
                }
            }
        }
    }

    Process {
        id: actionProc
        stdout: StdioCollector {
            onStreamFinished: {
                root.refreshShelf();
            }
        }
    }

    // 1. Top-Left 8x8px Hot-Corner Trigger
    PanelWindow {
        id: hotCornerWin
        screen: root.modelData

        anchors {
            top: true
            left: true
        }

        implicitWidth: 8
        implicitHeight: 8
        visible: !root.isTargetScreen && !HyprBridge.isScreenFullscreen(root.modelData)
        exclusionMode: ExclusionMode.Ignore
        color: "transparent"

        WlrLayershell.namespace: "boru-drop-hotcorner"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None

        Rectangle {
            anchors.top: parent.top
            anchors.left: parent.left
            width: hotCornerMa.containsMouse ? 6 : 3
            height: hotCornerMa.containsMouse ? 6 : 3
            radius: 1
            color: hotCornerMa.containsMouse ? Theme.accent : Qt.rgba(Theme.border.r, Theme.border.g, Theme.border.b, 0.55)

            Behavior on width {
                NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
            }
            Behavior on height {
                NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
            }
        }

        MouseArea {
            id: hotCornerMa
            anchors.fill: parent
            hoverEnabled: true
            onEntered: {
                ShellControl.openDrop(root.modelData ? root.modelData.name : "");
            }
            onClicked: {
                ShellControl.openDrop(root.modelData ? root.modelData.name : "");
            }
        }
    }

    // 2. Slide-Down Floating Shelf Drawer (Non-covering so outbound Drag & Drop reaches open apps)
    PanelWindow {
        id: drawerWin
        screen: root.modelData

        anchors {
            top: true
            left: true
        }

        margins {
            top: Theme.topBarHeight + 6
            left: 10
        }

        implicitWidth: root.expanded ? 460 : 376
        implicitHeight: {
            const avail = root.modelData ? (root.modelData.height - Theme.topBarHeight - 28) : 640;
            const target = root.expanded ? 620 : 510;
            return Math.max(300, Math.min(target, avail));
        }

        visible: root.isTargetScreen
        exclusionMode: ExclusionMode.Ignore
        color: "transparent"

        WlrLayershell.namespace: "boru-drop"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: root.isTargetScreen ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None

        Behavior on implicitWidth {
            NumberAnimation { duration: Theme.durNormal; easing.type: Easing.OutCubic }
        }
        Behavior on implicitHeight {
            NumberAnimation { duration: Theme.durNormal; easing.type: Easing.OutCubic }
        }

        onVisibleChanged: {
            if (visible) {
                drawerSpring.stop();
                drawerSurface.opacity = 0.0;
                drawerSurface.scale = 0.96;
                drawerSlide.y = -18;
                drawerSpring.start();
                root.refreshShelf();
            }
        }

        Rectangle {
            id: drawerSurface
            anchors.fill: parent
            radius: 4
            color: Theme.surface
            border.width: 0
            border.color: Theme.border
            clip: true
            focus: true

            Keys.onEscapePressed: ShellControl.closeDrop()

            transform: Translate {
                id: drawerSlide
                y: 0
            }

            ParallelAnimation {
                id: drawerSpring

                NumberAnimation {
                    target: drawerSurface
                    property: "opacity"
                    from: 0.0
                    to: 1.0
                    duration: Theme.durFast
                    easing.type: Easing.OutCubic
                }
                NumberAnimation {
                    target: drawerSurface
                    property: "scale"
                    from: 0.96
                    to: 1.0
                    duration: Theme.durNormal
                    easing.type: Easing.OutBack
                    easing.overshoot: 1.12
                }
                NumberAnimation {
                    target: drawerSlide
                    property: "y"
                    from: -18
                    to: 0
                    duration: Theme.durNormal
                    easing.type: Easing.OutCubic
                }
            }

            ColumnLayout {
                anchors.fill: parent
                spacing: 0

                // A. 20px Ultra-Thin Title Bar + Top-Right 14px Round Buttons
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
                            text: "BörüDrop"
                            font.family: Theme.fontSans
                            font.pixelSize: 11
                            font.weight: Font.Bold
                            color: Theme.textPrimary
                        }

                        Rectangle {
                            implicitWidth: countBadge.implicitWidth + 10
                            implicitHeight: 14
                            radius: 2
                            color: Theme.canvas
                            border.width: 0
                            border.color: Theme.border

                            Text {
                                id: countBadge
                                anchors.centerIn: parent
                                text: `${root.shelfItems.length}/${root.maxLayers}`
                                font.family: Theme.fontMono
                                font.pixelSize: 9
                                font.weight: Font.Bold
                                color: Theme.textSecondary
                            }
                        }

                        Text {
                            visible: root.toastMessage.length > 0
                            text: root.toastMessage
                            font.family: Theme.fontMono
                            font.pixelSize: 9
                            font.weight: Font.Bold
                            color: Theme.ok
                            elide: Text.ElideRight
                            Layout.fillWidth: true
                        }

                        Item {
                            visible: root.toastMessage.length === 0
                            Layout.fillWidth: true
                        }

                        WindowControls {
                            showMinimize: true
                            showMaximize: true
                            showClose: true
                            onMinimizeClicked: ShellControl.closeDrop()
                            onMaximizeClicked: root.expanded = !root.expanded
                            onCloseClicked: ShellControl.closeDrop()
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

                // B. Filter Tabs & Clear Bar
                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 34
                    color: Theme.surface

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        spacing: 4

                        Repeater {
                            model: [
                                { id: "all", label: "Tümü" },
                                { id: "pinned", label: "Sabit" },
                                { id: "image", label: "Görsel" },
                                { id: "files", label: "Dosya" },
                                { id: "text", label: "Metin" }
                            ]

                            delegate: Rectangle {
                                required property var modelData
                                readonly property bool isCurrent: root.activeFilter === modelData.id

                                implicitWidth: filterLbl.implicitWidth + 12
                                implicitHeight: 22
                                radius: 3
                                color: isCurrent ? Theme.accent : (fMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                                border.width: 0
                                border.color: isCurrent ? Theme.accent : Theme.border

                                Text {
                                    id: filterLbl
                                    anchors.centerIn: parent
                                    text: modelData.label
                                    font.family: Theme.fontSans
                                    font.pixelSize: 10
                                    font.weight: Font.Bold
                                    color: isCurrent ? Theme.accentContrast : Theme.textPrimary
                                }

                                MouseArea {
                                    id: fMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.activeFilter = modelData.id
                                }
                            }
                        }

                        Item { Layout.fillWidth: true }

                        Rectangle {
                            implicitWidth: clearLbl.implicitWidth + 10
                            implicitHeight: 22
                            radius: 3
                            color: clrMa.containsMouse ? Theme.danger : Theme.canvas
                            border.width: 0
                            border.color: clrMa.containsMouse ? Theme.danger : Theme.border

                            Text {
                                id: clearLbl
                                anchors.centerIn: parent
                                text: "Temizle"
                                font.family: Theme.fontSans
                                font.pixelSize: 10
                                font.weight: Font.Bold
                                color: clrMa.containsMouse ? Theme.accentContrast : Theme.textSecondary
                            }

                            MouseArea {
                                id: clrMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.clearUnpinned()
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

                // C. Inbound Drop Target Strip
                DropArea {
                    id: inboundDrop
                    Layout.fillWidth: true
                    Layout.preferredHeight: 32
                    Layout.margins: 8
                    Layout.bottomMargin: 4
                    keys: ["text/uri-list", "text/plain"]

                    onDropped: function(drop) {
                        if (drop.hasUrls && drop.urls.length > 0) {
                            root.ingestDroppedUris(drop.urls);
                            drop.acceptProposedAction();
                        } else if (drop.hasText && drop.text.length > 0) {
                            root.ingestDroppedText(drop.text);
                            drop.acceptProposedAction();
                        }
                    }

                    Rectangle {
                        anchors.fill: parent
                        radius: 3
                        color: inboundDrop.containsDrag ? Theme.surfaceSubtle : Theme.canvas
                        border.width: 0
                        border.color: inboundDrop.containsDrag ? Theme.accent : Theme.border

                        Text {
                            anchors.centerIn: parent
                            width: parent.width - 16
                            horizontalAlignment: Text.AlignHCenter
                            text: inboundDrop.containsDrag
                                ? "Bırakın — BörüDrop rafına katman olarak eklensin"
                                : "Dosya/metin sürükleyip bırakın veya kartı dışarı sürükleyin"
                            font.family: Theme.fontSans
                            font.pixelSize: 10
                            font.weight: inboundDrop.containsDrag ? Font.Bold : Font.Medium
                            color: inboundDrop.containsDrag ? Theme.accent : Theme.textSecondary
                            elide: Text.ElideRight
                        }
                    }
                }

                // Error Banner (when applicable)
                Rectangle {
                    visible: root.errorMessage.length > 0
                    Layout.fillWidth: true
                    Layout.leftMargin: 8
                    Layout.rightMargin: 8
                    Layout.preferredHeight: 26
                    radius: 3
                    color: Theme.surfaceSubtle
                    border.width: 0
                    border.color: Theme.danger

                    Text {
                        anchors.centerIn: parent
                        text: root.errorMessage
                        font.family: Theme.fontSans
                        font.pixelSize: 10
                        font.weight: Font.Bold
                        color: Theme.danger
                    }
                }

                // D. Chronological Stacked Layers
                Item {
                    Layout.fillWidth: true
                    Layout.fillHeight: true

                    ListView {
                        id: shelfList
                        anchors.fill: parent
                        anchors.margins: 8
                        anchors.topMargin: 4
                        spacing: 6
                        clip: true
                        boundsBehavior: Flickable.StopAtBounds
                        model: root.filteredItems

                        delegate: Rectangle {
                            id: layerCard
                            required property var modelData
                            required property int index

                            width: shelfList.width
                            height: cardCol.implicitHeight + 14
                            radius: 4
                            color: cardArea.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                            border.width: 0
                            border.color: layerCard.modelData.pinned
                                ? Theme.accent
                                : (cardArea.containsMouse ? Theme.textSecondary : Theme.border)

                            Behavior on color {
                                ColorAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
                            }

                            // Invisible carrier item enabling native Wayland Drag & Drop out of BörüDrop
                            Item {
                                id: dragCarrier
                                width: 1
                                height: 1
                                Drag.active: cardArea.drag.active
                                Drag.dragType: Drag.Automatic
                                Drag.supportedActions: Qt.CopyAction
                                Drag.mimeData: {
                                    const item = layerCard.modelData;
                                    if (!item) return ({});
                                    if ((item.kind === "files" || item.kind === "image") && Array.isArray(item.uris) && item.uris.length > 0) {
                                        return {
                                            "text/uri-list": item.uris.join("\r\n") + "\r\n",
                                            "text/plain": item.uris.join("\n")
                                        };
                                    }
                                    return {
                                        "text/plain": String(item.content || item.color_hex || item.preview || item.title || "")
                                    };
                                }
                                Drag.onDragFinished: function() {
                                    dragCarrier.x = 0;
                                    dragCarrier.y = 0;
                                }
                            }

                            MouseArea {
                                id: cardArea
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                drag.target: dragCarrier
                                drag.threshold: 6
                                onClicked: root.restoreItem(layerCard.modelData.id)
                                onReleased: {
                                    dragCarrier.x = 0;
                                    dragCarrier.y = 0;
                                }
                            }

                            ColumnLayout {
                                id: cardCol
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.top: parent.top
                                anchors.margins: 7
                                spacing: 5

                                // Top Metadata Strip
                                RowLayout {
                                    Layout.fillWidth: true
                                    spacing: 6

                                    Rectangle {
                                        implicitWidth: kindBadgeTxt.implicitWidth + 8
                                        implicitHeight: 16
                                        radius: 2
                                        color: {
                                            const k = layerCard.modelData.kind;
                                            if (k === "color") return Theme.accent;
                                            if (k === "image") return Theme.info;
                                            if (k === "files") return Theme.warn;
                                            return Theme.surfaceSubtle;
                                        }
                                        border.width: 0
                                        border.color: Theme.border

                                        Text {
                                            id: kindBadgeTxt
                                            anchors.centerIn: parent
                                            text: {
                                                const k = layerCard.modelData.kind;
                                                if (k === "color") return "RENK";
                                                if (k === "image") return "GÖRSEL";
                                                if (k === "files") return "DOSYA";
                                                return "METİN";
                                            }
                                            font.family: Theme.fontMono
                                            font.pixelSize: 8
                                            font.weight: Font.Bold
                                            color: layerCard.modelData.kind === "text" ? Theme.textPrimary : Theme.accentContrast
                                        }
                                    }

                                    Text {
                                        text: `#${layerCard.index + 1}`
                                        font.family: Theme.fontMono
                                        font.pixelSize: 9
                                        color: Theme.textSecondary
                                    }

                                    Text {
                                        visible: Boolean(layerCard.modelData.source)
                                        text: String(layerCard.modelData.source || "")
                                        font.family: Theme.fontMono
                                        font.pixelSize: 9
                                        color: Theme.textSecondary
                                        elide: Text.ElideRight
                                        Layout.fillWidth: true
                                    }

                                    Item {
                                        visible: !layerCard.modelData.source
                                        Layout.fillWidth: true
                                    }

                                    // Pin Layer Button
                                    Rectangle {
                                        implicitWidth: pinLbl.implicitWidth + 8
                                        implicitHeight: 16
                                        radius: 2
                                        color: layerCard.modelData.pinned ? Theme.accent : (pinMa.containsMouse ? Theme.surfaceSubtle : Theme.surface)
                                        border.width: 0
                                        border.color: layerCard.modelData.pinned ? Theme.accent : Theme.border

                                        Text {
                                            id: pinLbl
                                            anchors.centerIn: parent
                                            text: layerCard.modelData.pinned ? "SABİT" : "Sabitle"
                                            font.family: Theme.fontSans
                                            font.pixelSize: 8
                                            font.weight: Font.Bold
                                            color: layerCard.modelData.pinned ? Theme.accentContrast : Theme.textSecondary
                                        }

                                        MouseArea {
                                            id: pinMa
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: function(mouse) {
                                                mouse.accepted = true;
                                                root.togglePin(layerCard.modelData.id);
                                            }
                                        }
                                    }

                                    // Remove Layer Button
                                    Rectangle {
                                        implicitWidth: 16
                                        implicitHeight: 16
                                        radius: 2
                                        color: delMa.containsMouse ? Theme.danger : Theme.surface
                                        border.width: 0
                                        border.color: delMa.containsMouse ? Theme.danger : Theme.border

                                        Text {
                                            anchors.centerIn: parent
                                            text: "×"
                                            font.family: Theme.fontMono
                                            font.pixelSize: 10
                                            font.weight: Font.Bold
                                            color: delMa.containsMouse ? Theme.accentContrast : Theme.textSecondary
                                        }

                                        MouseArea {
                                            id: delMa
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: function(mouse) {
                                                mouse.accepted = true;
                                                root.removeItem(layerCard.modelData.id);
                                            }
                                        }
                                    }
                                }

                                // Card Content: Color Swatch
                                RowLayout {
                                    visible: layerCard.modelData.kind === "color"
                                    Layout.fillWidth: true
                                    spacing: 8

                                    Rectangle {
                                        width: 30
                                        height: 30
                                        radius: 3
                                        color: layerCard.modelData.color_hex || Theme.accent
                                        border.width: 0
                                        border.color: Theme.border
                                    }

                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: 1

                                        Text {
                                            Layout.fillWidth: true
                                            text: String(layerCard.modelData.color_display || layerCard.modelData.color_hex || "")
                                            font.family: Theme.fontMono
                                            font.pixelSize: 12
                                            font.weight: Font.Bold
                                            color: Theme.textPrimary
                                            elide: Text.ElideRight
                                        }

                                        Text {
                                            Layout.fillWidth: true
                                            text: "Tıkla: Panoya al · Sürükle: Bırak"
                                            font.family: Theme.fontSans
                                            font.pixelSize: 9
                                            color: Theme.textSecondary
                                            elide: Text.ElideRight
                                        }
                                    }
                                }

                                // Card Content: Image / Screenshot
                                RowLayout {
                                    visible: layerCard.modelData.kind === "image"
                                    Layout.fillWidth: true
                                    spacing: 8

                                    Rectangle {
                                        width: 58
                                        height: 40
                                        radius: 3
                                        color: Theme.surfaceSubtle
                                        border.width: 0
                                        border.color: Theme.border
                                        clip: true

                                        Image {
                                            anchors.fill: parent
                                            source: layerCard.modelData.kind === "image"
                                                ? String(layerCard.modelData.image_uri || ("file://" + (layerCard.modelData.image_path || "")))
                                                : ""
                                            fillMode: Image.PreserveAspectCrop
                                            asynchronous: true
                                            cache: false
                                        }
                                    }

                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: 2

                                        Text {
                                            Layout.fillWidth: true
                                            text: String(layerCard.modelData.title || layerCard.modelData.preview || "Görsel")
                                            font.family: Theme.fontSans
                                            font.pixelSize: 11
                                            font.weight: Font.Bold
                                            color: Theme.textPrimary
                                            elide: Text.ElideRight
                                        }

                                        Text {
                                            Layout.fillWidth: true
                                            text: {
                                                const w = Number(layerCard.modelData.width || 0);
                                                const h = Number(layerCard.modelData.height || 0);
                                                const sz = String(layerCard.modelData.size_label || "");
                                                return (w > 0 && h > 0) ? `${w}×${h} · ${sz}` : sz;
                                            }
                                            font.family: Theme.fontMono
                                            font.pixelSize: 10
                                            color: Theme.textSecondary
                                            elide: Text.ElideRight
                                        }
                                    }
                                }

                                // Card Content: Files Stack
                                ColumnLayout {
                                    visible: layerCard.modelData.kind === "files"
                                    Layout.fillWidth: true
                                    spacing: 2

                                    RowLayout {
                                        Layout.fillWidth: true
                                        spacing: 6

                                        Text {
                                            Layout.fillWidth: true
                                            text: String(layerCard.modelData.title || `${layerCard.modelData.file_count || 1} dosya`)
                                            font.family: Theme.fontSans
                                            font.pixelSize: 11
                                            font.weight: Font.Bold
                                            color: Theme.textPrimary
                                            elide: Text.ElideRight
                                        }

                                        Text {
                                            text: String(layerCard.modelData.size_label || "")
                                            font.family: Theme.fontMono
                                            font.pixelSize: 10
                                            color: Theme.textSecondary
                                        }
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        text: String(layerCard.modelData.preview || "")
                                        font.family: Theme.fontMono
                                        font.pixelSize: 10
                                        color: Theme.textSecondary
                                        elide: Text.ElideMiddle
                                        maximumLineCount: 2
                                        wrapMode: Text.WrapAnywhere
                                    }
                                }

                                // Card Content: Text / Code Snippet
                                ColumnLayout {
                                    visible: layerCard.modelData.kind === "text"
                                    Layout.fillWidth: true
                                    spacing: 2

                                    Text {
                                        Layout.fillWidth: true
                                        text: String(layerCard.modelData.preview || layerCard.modelData.content || "")
                                        font.family: Theme.fontMono
                                        font.pixelSize: 11
                                        color: Theme.textPrimary
                                        maximumLineCount: 3
                                        elide: Text.ElideRight
                                        wrapMode: Text.WrapAnywhere
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        text: `${layerCard.modelData.line_count || 1} satır · ${layerCard.modelData.char_count || 0} karakter`
                                        font.family: Theme.fontMono
                                        font.pixelSize: 9
                                        color: Theme.textSecondary
                                    }
                                }
                            }
                        }
                    }

                    // Explicit Empty State
                    ColumnLayout {
                        anchors.centerIn: parent
                        visible: root.filteredItems.length === 0
                        width: parent.width - 40
                        spacing: 6

                        Text {
                            Layout.alignment: Qt.AlignHCenter
                            text: "BörüDrop Rafı Boş"
                            font.family: Theme.fontSans
                            font.pixelSize: 12
                            font.weight: Font.Bold
                            color: Theme.textPrimary
                        }

                        Text {
                            Layout.alignment: Qt.AlignHCenter
                            width: parent.width
                            text: "Kopyalanan metinler, renk kodları, dosyalar veya ekran kesitleri (Print) kronolojik katmanlar halinde burada birikir."
                            font.family: Theme.fontSans
                            font.pixelSize: 10
                            color: Theme.textSecondary
                            horizontalAlignment: Text.AlignHCenter
                            wrapMode: Text.WordWrap
                        }
                    }
                }
            }
        }
    }
}
