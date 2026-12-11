import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Wayland
import "."
import "components"

PanelWindow {
    id: root

    required property var modelData
    screen: modelData

    // 0 = hidden (4px left edge trigger), 1 = slim icon rail (44px), 2 = full Zen panel (260px)
    property int panelStage: 0

    anchors {
        left: true
        top: true
        bottom: true
    }

    margins.top: HyprBridge.isScreenFullscreen(root.screen) ? 0 : Theme.topBarHeight
    exclusionMode: ExclusionMode.Ignore
    exclusiveZone: 0
    color: "transparent"

    implicitWidth: panelStage === 2 ? Theme.zenWidth : (panelStage === 1 ? Theme.railWidth : Theme.edgeTriggerWidth)

    WlrLayershell.namespace: "boru-leftpanel"
    WlrLayershell.layer: WlrLayer.Overlay

    Timer {
        id: collapseTimer
        interval: 450
        repeat: false
        onTriggered: {
            if (root.panelStage === 1 && !panelHover.hovered && !notesSheet.visible) {
                root.panelStage = 0;
            }
        }
    }

    QuickNotesSheet {
        id: notesSheet
        anchorWindow: root
        anchorX: (root.panelStage === 2 ? Theme.zenWidth : Theme.railWidth) + 6
        anchorY: 16
    }

    HoverHandler {
        id: panelHover
        onHoveredChanged: {
            if (hovered) {
                collapseTimer.stop();
                if (root.panelStage === 0) {
                    root.panelStage = 1;
                }
            } else if (root.panelStage === 1) {
                collapseTimer.restart();
            }
        }
    }

    // Stage 0: Invisible 4px Left Edge Trigger
    MouseArea {
        visible: root.panelStage === 0
        anchors.fill: parent
        hoverEnabled: true
        onEntered: {
            collapseTimer.stop();
            root.panelStage = 1;
        }
    }

    // Animated Panel Container (Stage 1: 44px Rail <-> Stage 2: 260px Zen Panel)
    Rectangle {
        id: panelBody
        visible: root.panelStage > 0
        anchors.left: parent.left
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        width: root.panelStage === 2 ? Theme.zenWidth : Theme.railWidth
        color: Theme.surface
        clip: true

        Behavior on width {
            NumberAnimation {
                duration: Theme.durSlow
                easing.type: Easing.OutCubic
            }
        }

        Rectangle {
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            anchors.right: parent.right
            width: 1
            color: Theme.border
        }

        // STAGE 1: 44px Slim Icon Rail
        ColumnLayout {
            visible: root.panelStage === 1
            anchors.fill: parent
            anchors.margins: 5
            spacing: 6

            // Expand to 260px Zen Panel
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 32
                radius: 3
                color: expandMa.containsMouse ? Theme.accent : Theme.canvas
                border.width: 0
                border.color: expandMa.containsMouse ? Theme.accent : Theme.border
                scale: expandMa.pressed ? 0.92 : 1.0

                Behavior on scale {
                    NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutBack; easing.overshoot: 1.3 }
                }

                Text {
                    anchors.centerIn: parent
                    text: "›"
                    font.family: Theme.fontMono
                    font.pixelSize: 16
                    font.weight: Font.Bold
                    color: expandMa.containsMouse ? Theme.accentContrast : Theme.textPrimary
                }

                MouseArea {
                    id: expandMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.panelStage = 2
                }
            }

            Rectangle {
                Layout.fillWidth: true
                height: 1
                color: Theme.border
            }

            // Vertical Workspaces Rail
            Repeater {
                model: [1, 2, 3, 4, 5, 6]

                delegate: Rectangle {
                    required property int modelData
                    readonly property bool isCurrent: HyprBridge.activeWorkspaceIdForScreen(root.screen) === modelData

                    Layout.fillWidth: true
                    Layout.preferredHeight: 26
                    radius: 3
                    color: isCurrent ? Theme.accent : (rWsMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                    border.width: 0
                    border.color: isCurrent ? Theme.accent : Theme.border

                    Text {
                        anchors.centerIn: parent
                        text: String(modelData)
                        font.family: Theme.fontMono
                        font.pixelSize: 11
                        font.weight: Font.Bold
                        color: isCurrent ? Theme.accentContrast : Theme.textPrimary
                    }

                    MouseArea {
                        id: rWsMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: HyprBridge.focusWorkspace(modelData)
                    }
                }
            }

            Item { Layout.fillHeight: true }

            // Quick Brightness Rail Shortcut (expands Zen Panel)
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 30
                radius: 3
                color: rBriMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                border.width: 0
                border.color: Theme.border

                Text {
                    anchors.centerIn: parent
                    text: "☀"
                    font.pixelSize: 13
                    color: Theme.textPrimary
                }

                MouseArea {
                    id: rBriMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.panelStage = 2
                }
            }

            // Quick Volume Rail Shortcut (click mute, wheel volume)
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 30
                radius: 3
                color: rVolMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                border.width: 0
                border.color: Theme.border

                Text {
                    anchors.centerIn: parent
                    text: SystemState.volumeMuted ? "M" : String(SystemState.volumePercent)
                    font.family: Theme.fontMono
                    font.pixelSize: 10
                    font.weight: Font.Bold
                    color: SystemState.volumeMuted ? Theme.warn : Theme.textPrimary
                }

                MouseArea {
                    id: rVolMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: SystemState.toggleMute()
                    onWheel: (wheel) => SystemState.adjustVolume(wheel.angleDelta.y > 0 ? 5 : -5)
                }
            }

            // Theme Toggle Rail Shortcut
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 30
                radius: 3
                color: rThmMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                border.width: 0
                border.color: Theme.border

                Rectangle {
                    width: 12
                    height: 12
                    radius: 6
                    anchors.centerIn: parent
                    color: Theme.isDark ? "#2B3033" : "#F2E6D8"
                    border.width: 0
                    border.color: Theme.textPrimary
                }

                MouseArea {
                    id: rThmMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: Theme.toggle()
                }
            }

            // Screenshot Rail Trigger
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 30
                radius: 3
                color: rShotMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                border.width: 0
                border.color: Theme.border

                Text {
                    anchors.centerIn: parent
                    text: "✂"
                    font.pixelSize: 13
                    color: Theme.textPrimary
                }

                MouseArea {
                    id: rShotMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        root.panelStage = 0;
                        HyprBridge.launchDetached(["boru-shot", "area"]);
                    }
                }
            }

            // BörüDrop Shelf Drawer Rail Trigger
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 30
                radius: 3
                color: ShellControl.boruDropOpen ? Theme.accent : (rShelfMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                border.width: 0
                border.color: ShellControl.boruDropOpen ? Theme.accent : Theme.border

                Text {
                    anchors.centerIn: parent
                    text: "▤"
                    font.pixelSize: 13
                    color: ShellControl.boruDropOpen ? Theme.accentContrast : Theme.textPrimary
                }

                MouseArea {
                    id: rShelfMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: ShellControl.toggleDrop(root.screen ? root.screen.name : "")
                }
            }

            // BörüDrop / Quick Notes Rail Trigger
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 30
                radius: 3
                color: notesSheet.visible ? Theme.accent : (rDropMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                border.width: 0
                border.color: notesSheet.visible ? Theme.accent : Theme.border

                Text {
                    anchors.centerIn: parent
                    text: "✎"
                    font.pixelSize: 13
                    color: notesSheet.visible ? Theme.accentContrast : Theme.textPrimary
                }

                MouseArea {
                    id: rDropMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        root.panelStage = 2;
                        notesSheet.visible = !notesSheet.visible;
                    }
                }
            }
        }

        // STAGE 2: 260px Full Zen Panel (Workspaces, Brightness, Volume, Theme, Screenshot, BörüDrop/Quick Notes)
        ColumnLayout {
            visible: root.panelStage === 2
            anchors.fill: parent
            anchors.rightMargin: 1
            spacing: 0

            // 20px Flat Titlebar with Top-Right 14px Circular Controls
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.titleBarHeight
                color: Theme.canvas

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 10
                    anchors.rightMargin: 6

                    Text {
                        text: "ZEN PANEL"
                        font.family: Theme.fontMono
                        font.pixelSize: 10
                        font.weight: Font.Bold
                        color: Theme.textSecondary
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                    }

                    WindowControls {
                        showMinimize: true
                        showMaximize: false
                        showClose: true
                        onMinimizeClicked: root.panelStage = 1
                        onCloseClicked: {
                            notesSheet.visible = false;
                            root.panelStage = 0;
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

            Flickable {
                id: zenFlick
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: zenFlick.width
                contentHeight: zenContent.implicitHeight + 24
                clip: true

                ColumnLayout {
                    id: zenContent
                    width: zenFlick.width - 24
                    x: 12
                    y: 12
                    spacing: 16

                    // 1. Workspaces Quick Switch
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 6

                        Text {
                            text: "ÇALIŞMA ALANLARI"
                            font.family: Theme.fontSans
                            font.pixelSize: 10
                            font.weight: Font.Bold
                            color: Theme.textSecondary
                        }

                        Grid {
                            columns: 3
                            columnSpacing: 6
                            rowSpacing: 6
                            Layout.fillWidth: true

                            Repeater {
                                model: [1, 2, 3, 4, 5, 6]

                                delegate: Rectangle {
                                    required property int modelData
                                    readonly property bool isCurrent: HyprBridge.activeWorkspaceIdForScreen(root.screen) === modelData

                                    width: Math.floor((zenContent.width - 12) / 3)
                                    height: 30
                                    radius: 3
                                    color: isCurrent ? Theme.accent : (zWsMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                                    border.width: 0
                                    border.color: isCurrent ? Theme.accent : Theme.border

                                    Text {
                                        anchors.centerIn: parent
                                        text: `Alan ${modelData}`
                                        font.family: Theme.fontMono
                                        font.pixelSize: 10
                                        font.weight: Font.Bold
                                        color: isCurrent ? Theme.accentContrast : Theme.textPrimary
                                    }

                                    MouseArea {
                                        id: zWsMa
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: HyprBridge.focusWorkspace(modelData)
                                    }
                                }
                            }
                        }
                    }

                    // 2. Brightness Slider (brightnessctl)
                    Rectangle {
                        Layout.fillWidth: true
                        Layout.preferredHeight: briCol.implicitHeight + 16
                        color: Theme.canvas
                        border.width: 0
                        border.color: Theme.border
                        radius: 3

                        ColumnLayout {
                            id: briCol
                            anchors.fill: parent
                            anchors.margins: 8
                            spacing: 6

                            RowLayout {
                                Layout.fillWidth: true

                                Text {
                                    text: "PARLAKLIK"
                                    font.family: Theme.fontSans
                                    font.pixelSize: 10
                                    font.weight: Font.Bold
                                    color: Theme.textSecondary
                                    Layout.fillWidth: true
                                }

                                Text {
                                    text: SystemState.brightnessAvailable ? `%${SystemState.brightnessPercent}` : "Harici / N/A"
                                    font.family: Theme.fontMono
                                    font.pixelSize: 11
                                    font.weight: Font.Bold
                                    color: Theme.textPrimary
                                }
                            }

                            FlatSlider {
                                Layout.fillWidth: true
                                value: SystemState.brightnessPercent
                                minValue: 5
                                maxValue: 100
                                enabled: SystemState.brightnessAvailable
                                fillColor: Theme.accent
                                onMoved: (val) => SystemState.setBrightness(val)
                            }
                        }
                    }

                    // 3. Volume Slider (pamixer)
                    Rectangle {
                        Layout.fillWidth: true
                        Layout.preferredHeight: volCol.implicitHeight + 16
                        color: Theme.canvas
                        border.width: 0
                        border.color: Theme.border
                        radius: 3

                        ColumnLayout {
                            id: volCol
                            anchors.fill: parent
                            anchors.margins: 8
                            spacing: 6

                            RowLayout {
                                Layout.fillWidth: true

                                Text {
                                    text: "SES DÜZEYİ"
                                    font.family: Theme.fontSans
                                    font.pixelSize: 10
                                    font.weight: Font.Bold
                                    color: Theme.textSecondary
                                    Layout.fillWidth: true
                                }

                                Rectangle {
                                    width: muteTxt.implicitWidth + 10
                                    height: 18
                                    radius: 2
                                    color: SystemState.volumeMuted ? Theme.warn : Theme.surface
                                    border.width: 0
                                    border.color: SystemState.volumeMuted ? Theme.warn : Theme.border

                                    Text {
                                        id: muteTxt
                                        anchors.centerIn: parent
                                        text: SystemState.volumeMuted ? "SESSİZ" : `%${SystemState.volumePercent}`
                                        font.family: Theme.fontMono
                                        font.pixelSize: 10
                                        font.weight: Font.Bold
                                        color: SystemState.volumeMuted ? Theme.accentContrast : Theme.textPrimary
                                    }

                                    MouseArea {
                                        anchors.fill: parent
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: SystemState.toggleMute()
                                    }
                                }
                            }

                            FlatSlider {
                                Layout.fillWidth: true
                                value: SystemState.volumePercent
                                minValue: 0
                                maxValue: 100
                                enabled: true
                                fillColor: SystemState.volumeMuted ? Theme.warn : Theme.accent
                                onMoved: (val) => SystemState.setVolume(val)
                            }
                        }
                    }

                    // 4. Theme Switcher (Kum Beji / RAL 7016)
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 6

                        Text {
                            text: "GÖRÜNÜM TEMASI"
                            font.family: Theme.fontSans
                            font.pixelSize: 10
                            font.weight: Font.Bold
                            color: Theme.textSecondary
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 32
                                radius: 3
                                color: !Theme.isDark ? Theme.accent : (lightMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                                border.width: 0
                                border.color: !Theme.isDark ? Theme.accent : Theme.border

                                Text {
                                    anchors.centerIn: parent
                                    text: "Kum Beji"
                                    font.family: Theme.fontSans
                                    font.pixelSize: 11
                                    font.weight: Font.Bold
                                    color: !Theme.isDark ? Theme.accentContrast : Theme.textPrimary
                                }

                                MouseArea {
                                    id: lightMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: Theme.setTheme("light")
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 32
                                radius: 3
                                color: Theme.isDark ? Theme.accent : (darkMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                                border.width: 0
                                border.color: Theme.isDark ? Theme.accent : Theme.border

                                Text {
                                    anchors.centerIn: parent
                                    text: "RAL 7016"
                                    font.family: Theme.fontSans
                                    font.pixelSize: 11
                                    font.weight: Font.Bold
                                    color: Theme.isDark ? Theme.accentContrast : Theme.textPrimary
                                }

                                MouseArea {
                                    id: darkMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: Theme.setTheme("dark")
                                }
                            }
                        }
                    }

                    // 5. Screenshot / Snipping Triggers
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 6

                        Text {
                            text: "EKRAN KESİTİ"
                            font.family: Theme.fontSans
                            font.pixelSize: 10
                            font.weight: Font.Bold
                            color: Theme.textSecondary
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 32
                                radius: 3
                                color: areaShotMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                                border.width: 0
                                border.color: Theme.border

                                Text {
                                    anchors.centerIn: parent
                                    text: "Alan Kesiti"
                                    font.family: Theme.fontSans
                                    font.pixelSize: 11
                                    font.weight: Font.DemiBold
                                    color: Theme.textPrimary
                                }

                                MouseArea {
                                    id: areaShotMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: {
                                        root.panelStage = 0;
                                        HyprBridge.launchDetached(["boru-shot", "area"]);
                                    }
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 32
                                radius: 3
                                color: fullShotMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                                border.width: 0
                                border.color: Theme.border

                                Text {
                                    anchors.centerIn: parent
                                    text: "Tam Ekran"
                                    font.family: Theme.fontSans
                                    font.pixelSize: 11
                                    font.weight: Font.DemiBold
                                    color: Theme.textPrimary
                                }

                                MouseArea {
                                    id: fullShotMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: {
                                        root.panelStage = 0;
                                        HyprBridge.launchDetached(["boru-shot", "full"]);
                                    }
                                }
                            }
                        }
                    }

                    // 6. BörüDrop & Quick Notes Access
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 6

                        Text {
                            text: "BÖRÜDROP & HIZLI NOT"
                            font.family: Theme.fontSans
                            font.pixelSize: 10
                            font.weight: Font.Bold
                            color: Theme.textSecondary
                        }

                        Rectangle {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 34
                            radius: 3
                            color: ShellControl.boruDropOpen ? Theme.accent : (dropDrawerMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                            border.width: 0
                            border.color: ShellControl.boruDropOpen ? Theme.accent : Theme.border

                            Text {
                                anchors.centerIn: parent
                                text: "BörüDrop Pano Rafı (Super+V)"
                                font.family: Theme.fontSans
                                font.pixelSize: 11
                                font.weight: Font.Bold
                                color: ShellControl.boruDropOpen ? Theme.accentContrast : Theme.textPrimary
                            }

                            MouseArea {
                                id: dropDrawerMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: ShellControl.toggleDrop(root.screen ? root.screen.name : "")
                            }
                        }

                        Rectangle {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 34
                            radius: 3
                            color: notesSheet.visible ? Theme.accent : (qNoteMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                            border.width: 0
                            border.color: notesSheet.visible ? Theme.accent : Theme.border

                            Text {
                                anchors.centerIn: parent
                                text: "Hızlı Not & Pano Geçmişi"
                                font.family: Theme.fontSans
                                font.pixelSize: 11
                                font.weight: Font.Bold
                                color: notesSheet.visible ? Theme.accentContrast : Theme.textPrimary
                            }

                            MouseArea {
                                id: qNoteMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: notesSheet.visible = !notesSheet.visible
                            }
                        }

                        Rectangle {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 32
                            radius: 3
                            color: dropDirMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                            border.width: 0
                            border.color: Theme.border

                            Text {
                                anchors.centerIn: parent
                                text: "BörüDrop Klasörünü Aç"
                                font.family: Theme.fontSans
                                font.pixelSize: 11
                                font.weight: Font.DemiBold
                                color: Theme.textPrimary
                            }

                            MouseArea {
                                id: dropDirMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: SystemState.openBoruDrop()
                            }
                        }
                    }
                }
            }
        }
    }
}
