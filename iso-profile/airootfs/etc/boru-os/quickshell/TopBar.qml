import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Hyprland
import Quickshell.Wayland
import "."
import "components"

PanelWindow {
    id: root

    required property var modelData
    screen: modelData

    readonly property bool isFullscreen: HyprBridge.isScreenFullscreen(root.screen)
    readonly property int activeWsId: HyprBridge.activeWorkspaceIdForScreen(root.screen)

    anchors {
        top: true
        left: true
        right: true
    }

    implicitHeight: Theme.topBarHeight
    visible: !isFullscreen
    exclusionMode: isFullscreen ? ExclusionMode.Ignore : ExclusionMode.Auto
    exclusiveZone: isFullscreen ? 0 : Theme.topBarHeight
    color: "transparent"

    WlrLayershell.namespace: "boru-topbar"
    WlrLayershell.layer: WlrLayer.Top

    SystemClock {
        id: sysClock
        precision: SystemClock.Minutes
    }

    AppMenu {
        id: appMenu
        anchorWindow: root
        anchorX: 6
        anchorY: Theme.topBarHeight + 4
    }

    PowerMenu {
        id: powerMenu
        anchorWindow: root
        anchorX: Math.max(6, Math.min(root.width - implicitWidth - 6, rightRow.x + powerBox.x))
        anchorY: Theme.topBarHeight + 4
    }

    NodeMenu {
        id: nodeMenu
        anchorWindow: root
        anchorX: Math.max(6, Math.min(root.width - implicitWidth - 6, rightRow.x + nodeBox.x))
        anchorY: Theme.topBarHeight + 4
    }

    NotificationDrawer {
        id: notifDrawer
        anchorWindow: root
        anchorX: Math.max(6, Math.min(root.width - implicitWidth - 6, rightRow.x + notifBox.x))
        anchorY: Theme.topBarHeight + 4
    }

    Rectangle {
        anchors.fill: parent
        color: Theme.surface

        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: 1
            color: Theme.border
        }

        // LEFT ZONE: Emblem + Workspaces + Group + Active Title
        Row {
            id: leftRow
            anchors.left: parent.left
            anchors.leftMargin: 6
            anchors.verticalCenter: parent.verticalCenter
            spacing: 6

            // Börü OS Emblem & Menu Trigger
            Rectangle {
                id: brandBtn
                width: brandRow.implicitWidth + 12
                height: 20
                radius: 3
                color: appMenu.visible ? Theme.accent : (brandMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                border.width: 0
                border.color: appMenu.visible ? Theme.accent : Theme.border
                scale: brandMa.pressed ? 0.94 : 1.0

                Behavior on scale {
                    NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
                }

                Row {
                    id: brandRow
                    anchors.centerIn: parent
                    spacing: 5

                    Canvas {
                        id: wolfCanvas
                        width: 12
                        height: 12
                        anchors.verticalCenter: parent.verticalCenter
                        property color strokeCol: appMenu.visible ? Theme.accentContrast : Theme.textPrimary
                        onStrokeColChanged: requestPaint()
                        onPaint: {
                            const ctx = getContext("2d");
                            ctx.reset();
                            ctx.fillStyle = strokeCol;
                            // Geometric Crescent + Wolf Ears Mark
                            ctx.beginPath();
                            ctx.arc(6, 6.5, 4.8, 0.35 * Math.PI, 1.85 * Math.PI);
                            ctx.lineTo(8.5, 2.0);
                            ctx.lineTo(6.5, 4.2);
                            ctx.lineTo(4.0, 1.8);
                            ctx.closePath();
                            ctx.fill();
                        }
                    }

                    Text {
                        text: "BÖRÜ"
                        font.family: Theme.fontSans
                        font.pixelSize: 10
                        font.weight: Font.Bold
                        color: appMenu.visible ? Theme.accentContrast : Theme.textPrimary
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                MouseArea {
                    id: brandMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        powerMenu.visible = false;
                        nodeMenu.visible = false;
                        appMenu.visible = !appMenu.visible;
                    }
                }
            }

            // BörüFastTerminal Search Trigger (Super+Space)
            Rectangle {
                id: fastTermBtn
                Layout.preferredHeight: 20
                Layout.preferredWidth: fastBtnRow.implicitWidth + 12
                radius: 3
                color: ShellControl.fastTerminalOpen ? Theme.accent : (fastBtnMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                border.width: 0
                border.color: ShellControl.fastTerminalOpen ? Theme.accent : Theme.border

                Behavior on color {
                    ColorAnimation {
                        duration: Theme.durFast
                        easing.type: Easing.OutCubic
                    }
                }

                RowLayout {
                    id: fastBtnRow
                    anchors.centerIn: parent
                    spacing: 4

                    Text {
                        text: "⌕"
                        font.family: Theme.fontMono
                        font.pixelSize: 11
                        font.weight: Font.Bold
                        color: ShellControl.fastTerminalOpen ? Theme.accentContrast : Theme.accent
                    }

                    Text {
                        text: "ARA"
                        font.family: Theme.fontSans
                        font.pixelSize: 10
                        font.weight: Font.Bold
                        color: ShellControl.fastTerminalOpen ? Theme.accentContrast : Theme.textPrimary
                    }
                }

                MouseArea {
                    id: fastBtnMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        appMenu.visible = false;
                        powerMenu.visible = false;
                        nodeMenu.visible = false;
                        ShellControl.toggleFastTerminal(root.screen ? root.screen.name : "");
                    }
                }
            }

            // Workspaces Indicator
            Rectangle {
                height: 20
                width: wsRow.implicitWidth + 6
                radius: 3
                color: Theme.canvas
                border.width: 0
                border.color: Theme.border

                Row {
                    id: wsRow
                    anchors.centerIn: parent
                    spacing: 2

                    Repeater {
                        model: [1, 2, 3, 4, 5, 6]

                        delegate: Rectangle {
                            required property int modelData
                            readonly property bool isCurrent: root.activeWsId === modelData
                            readonly property bool isOccupied: HyprBridge.workspaceHasWindows(modelData)

                            width: 18
                            height: 16
                            radius: 2
                            color: isCurrent
                                ? Theme.accent
                                : (wsMa.containsMouse ? Theme.surfaceSubtle : "transparent")
                            scale: wsMa.pressed ? 0.90 : 1.0

                            Behavior on scale {
                                NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutBack; easing.overshoot: 1.3 }
                            }

                            Text {
                                anchors.centerIn: parent
                                text: String(modelData)
                                font.family: Theme.fontMono
                                font.pixelSize: 10
                                font.weight: isCurrent ? Font.Bold : Font.Medium
                                color: isCurrent
                                    ? Theme.accentContrast
                                    : (isOccupied ? Theme.textPrimary : Theme.textSecondary)
                            }

                            Rectangle {
                                visible: isOccupied && !isCurrent
                                width: 4
                                height: 2
                                anchors.horizontalCenter: parent.horizontalCenter
                                anchors.bottom: parent.bottom
                                anchors.bottomMargin: 1
                                color: Theme.info
                            }

                            MouseArea {
                                id: wsMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: HyprBridge.focusWorkspace(modelData)
                            }
                        }
                    }
                }

                MouseArea {
                    anchors.fill: parent
                    acceptedButtons: Qt.NoButton
                    onWheel: (wheel) => {
                        const next = wheel.angleDelta.y > 0
                            ? Math.max(1, root.activeWsId - 1)
                            : Math.min(9, root.activeWsId + 1);
                        HyprBridge.focusWorkspace(next);
                    }
                }
            }

            // Unified Tabbing / Hyprland Group Toggle
            Rectangle {
                height: 20
                width: 34
                radius: 3
                color: grpMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                border.width: 0
                border.color: Theme.border
                scale: grpMa.pressed ? 0.93 : 1.0

                Behavior on scale {
                    NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
                }

                Text {
                    anchors.centerIn: parent
                    text: "GRP"
                    font.family: Theme.fontMono
                    font.pixelSize: 9
                    font.weight: Font.Bold
                    color: Theme.textPrimary
                }

                MouseArea {
                    id: grpMa
                    anchors.fill: parent
                    hoverEnabled: true
                    acceptedButtons: Qt.LeftButton | Qt.RightButton
                    cursorShape: Qt.PointingHandCursor
                    onClicked: (mouse) => {
                        if (mouse.button === Qt.RightButton) {
                            HyprBridge.nextGroupWindow();
                        } else {
                            HyprBridge.toggleGroup();
                        }
                    }
                }
            }

            // Active Window Title
            Text {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.max(60, Math.min(220, centerBox.x - (x + leftRow.x) - 12))
                text: HyprBridge.activeWindowTitle()
                font.family: Theme.fontSans
                font.pixelSize: 11
                font.weight: Font.Medium
                color: Theme.textPrimary
                elide: Text.ElideRight
            }
        }

        // CENTER ZONE: Live Media Capsule (playerctl) or Compact Clock
        Rectangle {
            id: centerBox
            anchors.centerIn: parent
            height: 20
            width: SystemState.mediaActive
                ? Math.min(340, mediaRow.implicitWidth + 14)
                : (clockText.implicitWidth + 16)
            radius: 3
            color: Theme.canvas
            border.width: 0
            border.color: Theme.border

            // Media Capsule
            Row {
                id: mediaRow
                visible: SystemState.mediaActive
                anchors.centerIn: parent
                spacing: 6

                Rectangle {
                    width: 6
                    height: 6
                    radius: 3
                    anchors.verticalCenter: parent.verticalCenter
                    color: SystemState.mediaPlaying ? Theme.ok : Theme.warn
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(180, implicitWidth)
                    text: SystemState.mediaDisplay
                    font.family: Theme.fontSans
                    font.pixelSize: 11
                    font.weight: Font.DemiBold
                    color: Theme.textPrimary
                    elide: Text.ElideRight
                }

                Rectangle {
                    width: 16
                    height: 16
                    radius: 2
                    anchors.verticalCenter: parent.verticalCenter
                    color: prevMa.containsMouse ? Theme.surfaceSubtle : "transparent"
                    Text {
                        anchors.centerIn: parent
                        text: "‹"
                        font.family: Theme.fontMono
                        font.pixelSize: 11
                        font.weight: Font.Bold
                        color: Theme.textPrimary
                    }
                    MouseArea {
                        id: prevMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: SystemState.mediaPrev()
                    }
                }

                Rectangle {
                    width: 18
                    height: 16
                    radius: 2
                    anchors.verticalCenter: parent.verticalCenter
                    color: playMa.containsMouse ? Theme.surfaceSubtle : "transparent"
                    Text {
                        anchors.centerIn: parent
                        text: SystemState.mediaPlaying ? "❚❚" : "▶"
                        font.family: Theme.fontMono
                        font.pixelSize: 9
                        font.weight: Font.Bold
                        color: Theme.textPrimary
                    }
                    MouseArea {
                        id: playMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: SystemState.mediaPlayPause()
                    }
                }

                Rectangle {
                    width: 16
                    height: 16
                    radius: 2
                    anchors.verticalCenter: parent.verticalCenter
                    color: nextMa.containsMouse ? Theme.surfaceSubtle : "transparent"
                    Text {
                        anchors.centerIn: parent
                        text: "›"
                        font.family: Theme.fontMono
                        font.pixelSize: 11
                        font.weight: Font.Bold
                        color: Theme.textPrimary
                    }
                    MouseArea {
                        id: nextMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: SystemState.mediaNext()
                    }
                }
            }

            // Idle Clock Fallback
            Text {
                id: clockText
                visible: !SystemState.mediaActive
                anchors.centerIn: parent
                text: Qt.formatDateTime(sysClock.date, "HH:mm · dd MMM")
                font.family: Theme.fontMono
                font.pixelSize: 11
                font.weight: Font.Bold
                color: Theme.textPrimary
            }
        }

        // RIGHT ZONE: BörüPower + BörüNode + System Indicators (Net, Vol, Bat, Theme)
        Row {
            id: rightRow
            anchors.right: parent.right
            anchors.rightMargin: 6
            anchors.verticalCenter: parent.verticalCenter
            spacing: 5

            // BörüPower Inline Selector + Live Wattage
            Rectangle {
                id: powerBox
                height: 20
                width: powerRow.implicitWidth + 8
                radius: 3
                color: Theme.canvas
                border.width: 0
                border.color: powerMenu.visible ? Theme.accent : Theme.border

                Row {
                    id: powerRow
                    anchors.centerIn: parent
                    spacing: 4

                    Rectangle {
                        width: wattsTxt.implicitWidth + 8
                        height: 16
                        radius: 2
                        color: wattsMa.containsMouse ? Theme.surfaceSubtle : "transparent"

                        Text {
                            id: wattsTxt
                            anchors.centerIn: parent
                            text: SystemState.wattsLabel
                            font.family: Theme.fontMono
                            font.pixelSize: 10
                            font.weight: Font.Bold
                            color: SystemState.powerProfile === "arm"
                                ? Theme.ok
                                : (SystemState.powerProfile === "turbo" ? Theme.warn : Theme.textPrimary)
                        }

                        MouseArea {
                            id: wattsMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                appMenu.visible = false;
                                nodeMenu.visible = false;
                                powerMenu.visible = !powerMenu.visible;
                            }
                        }
                    }

                    Repeater {
                        model: [
                            { id: "arm", tag: "ARM" },
                            { id: "balanced", tag: "BAL" },
                            { id: "turbo", tag: "TRB" }
                        ]

                        delegate: Rectangle {
                            required property var modelData
                            readonly property bool isActive: SystemState.powerProfile === modelData.id
                            readonly property bool isLocked: (modelData.id === "turbo" && !SystemState.acOnline)

                            width: 28
                            height: 16
                            radius: 2
                            color: isActive
                                ? (modelData.id === "arm" ? Theme.ok : (modelData.id === "turbo" ? Theme.warn : Theme.accent))
                                : (pModeMa.containsMouse && !isLocked ? Theme.surfaceSubtle : "transparent")
                            opacity: isLocked ? 0.45 : 1.0
                            scale: pModeMa.pressed && !isLocked ? 0.92 : 1.0

                            Behavior on scale {
                                NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
                            }

                            Text {
                                anchors.centerIn: parent
                                text: isLocked ? "TRB!" : modelData.tag
                                font.family: Theme.fontMono
                                font.pixelSize: 9
                                font.weight: Font.Bold
                                color: isActive ? Theme.accentContrast : Theme.textSecondary
                            }

                            MouseArea {
                                id: pModeMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: isLocked ? Qt.ForbiddenCursor : Qt.PointingHandCursor
                                onClicked: SystemState.setPowerProfile(modelData.id)
                            }
                        }
                    }
                }
            }

            // BörüNode Server Switcher Pill
            Rectangle {
                id: nodeBox
                height: 20
                width: nodeTxt.implicitWidth + 12
                radius: 3
                color: nodeMenu.visible ? Theme.accent : (nodeMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                border.width: 0
                border.color: nodeMenu.visible ? Theme.accent : Theme.border
                scale: nodeMa.pressed ? 0.95 : 1.0

                Behavior on scale {
                    NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
                }

                Text {
                    id: nodeTxt
                    anchors.centerIn: parent
                    text: SystemState.activeNodeCount > 0
                        ? `NODE ${SystemState.activeNodeCount} · ${SystemState.totalNodeRamLabel}`
                        : `NODE ${SystemState.nodeCount}`
                    font.family: Theme.fontMono
                    font.pixelSize: 10
                    font.weight: Font.Bold
                    color: nodeMenu.visible
                        ? Theme.accentContrast
                        : (SystemState.activeNodeCount > 0 ? Theme.ok : Theme.textPrimary)
                }

                MouseArea {
                    id: nodeMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        appMenu.visible = false;
                        powerMenu.visible = false;
                        nodeMenu.visible = !nodeMenu.visible;
                    }
                }
            }

            // Network Indicator
            Rectangle {
                height: 20
                width: netTxt.implicitWidth + 10
                radius: 3
                color: Theme.canvas
                border.width: 0
                border.color: Theme.border

                Text {
                    id: netTxt
                    anchors.centerIn: parent
                    text: SystemState.netConnected ? SystemState.netType : "OFF"
                    font.family: Theme.fontMono
                    font.pixelSize: 10
                    font.weight: Font.Bold
                    color: SystemState.netConnected ? Theme.ok : Theme.danger
                }
            }

            // Audio Volume Indicator (click mute, wheel step)
            Rectangle {
                height: 20
                width: volTxt.implicitWidth + 10
                radius: 3
                color: volMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                border.width: 0
                border.color: Theme.border

                Text {
                    id: volTxt
                    anchors.centerIn: parent
                    text: SystemState.volumeMuted ? "SES M" : `SES ${SystemState.volumePercent}%`
                    font.family: Theme.fontMono
                    font.pixelSize: 10
                    font.weight: Font.Bold
                    color: SystemState.volumeMuted ? Theme.warn : Theme.textPrimary
                }

                MouseArea {
                    id: volMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: SystemState.toggleMute()
                    onWheel: (wheel) => SystemState.adjustVolume(wheel.angleDelta.y > 0 ? 5 : -5)
                }
            }

            // Battery & Charge Limit Indicator
            Rectangle {
                height: 20
                width: batTxt.implicitWidth + 10
                radius: 3
                color: Theme.canvas
                border.width: 0
                border.color: Theme.border

                Text {
                    id: batTxt
                    anchors.centerIn: parent
                    text: {
                        if (!SystemState.hasBattery || SystemState.batteryPercent < 0) {
                            return "AC";
                        }
                        const lim = SystemState.chargeLimitPercent > 0 ? `·L${SystemState.chargeLimitPercent}` : "";
                        return `${SystemState.batteryPercent}%${lim}`;
                    }
                    font.family: Theme.fontMono
                    font.pixelSize: 10
                    font.weight: Font.Bold
                    color: {
                        if (!SystemState.hasBattery || SystemState.batteryPercent < 0) {
                            return Theme.textPrimary;
                        }
                        if (SystemState.batteryPercent <= 15 && !SystemState.acOnline) {
                            return Theme.danger;
                        }
                        return SystemState.acOnline ? Theme.ok : Theme.textPrimary;
                    }
                }
            }

            // BörüBildirim Drawer Pill
            Rectangle {
                id: notifBox
                height: 20
                width: notifTxt.implicitWidth + 10
                radius: 3
                color: notifDrawer.visible ? Theme.accent : (notifMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas)
                border.width: 0

                Text {
                    id: notifTxt
                    anchors.centerIn: parent
                    text: NotificationStore.dndEnabled
                        ? "DND"
                        : (NotificationStore.unreadCount > 0 ? `BLD ${NotificationStore.unreadCount}` : "BLD")
                    font.family: Theme.fontMono
                    font.pixelSize: 10
                    font.weight: Font.Bold
                    color: notifDrawer.visible
                        ? Theme.accentContrast
                        : (NotificationStore.unreadCount > 0 ? Theme.ctrlClose : Theme.textPrimary)
                }

                MouseArea {
                    id: notifMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        appMenu.visible = false;
                        powerMenu.visible = false;
                        nodeMenu.visible = false;
                        notifDrawer.visible = !notifDrawer.visible;
                    }
                }
            }

            // Theme Toggle Pill (Kum Beji <-> RAL 7016)
            Rectangle {
                height: 20
                width: themeTxt.implicitWidth + 10
                radius: 3
                color: themeMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                border.width: 0
                border.color: Theme.border
                scale: themeMa.pressed ? 0.94 : 1.0

                Behavior on scale {
                    NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
                }

                Text {
                    id: themeTxt
                    anchors.centerIn: parent
                    text: Theme.isDark ? "RAL" : "KUM"
                    font.family: Theme.fontMono
                    font.pixelSize: 10
                    font.weight: Font.Bold
                    color: Theme.textPrimary
                }

                MouseArea {
                    id: themeMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: Theme.toggle()
                }
            }
        }
    }
}
