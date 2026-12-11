import QtQuick
import QtQuick.Layouts
import ".."

PopupWindow {
    id: root

    required property var anchorWindow
    property int anchorX: 0
    property int anchorY: Theme.topBarHeight + 4

    implicitWidth: 320
    implicitHeight: Math.min(390, mainCol.implicitHeight + 2)
    color: "transparent"
    grabFocus: true

    anchor.window: anchorWindow
    anchor.rect.x: anchorX
    anchor.rect.y: anchorY

    onVisibleChanged: {
        if (visible) {
            SystemState.refreshNodes();
        }
    }

    function formatNodeRam(node) {
        const rt = node.runtime || {};
        if (rt.active_state === "active" && typeof rt.memory_bytes === "number" && rt.memory_bytes > 0) {
            const gb = rt.memory_bytes / (1024 * 1024 * 1024);
            if (gb >= 0.1) {
                return `${gb.toFixed(1)}G/${node.ram_gb || "?"}G`;
            }
            return `${Math.round(rt.memory_bytes / (1024 * 1024))}M/${node.ram_gb || "?"}G`;
        }
        return `${node.ram_gb || "?"}G Lim`;
    }

    Rectangle {
        anchors.fill: parent
        color: Theme.canvas
        border.width: 0
        border.color: Theme.border
        radius: 4

        ColumnLayout {
            id: mainCol
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            spacing: 0

            // 20px Flat Titlebar
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.titleBarHeight
                color: Theme.surface

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 8
                    anchors.rightMargin: 6
                    spacing: 6

                    Text {
                        text: "BÖRÜNODE // SUNUCU ANAHTARI"
                        font.family: Theme.fontMono
                        font.pixelSize: 10
                        font.weight: Font.Bold
                        color: Theme.textSecondary
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                    }

                    WindowControls {
                        showMinimize: false
                        showMaximize: false
                        showClose: true
                        onCloseClicked: root.visible = false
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

            ColumnLayout {
                Layout.fillWidth: true
                Layout.margins: 12
                spacing: 10

                // Summary Strip
                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 36
                    color: Theme.surface
                    border.width: 0
                    border.color: Theme.border
                    radius: 3

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 10
                        spacing: 8

                        Text {
                            text: `${SystemState.activeNodeCount} / ${SystemState.nodeCount} Aktif`
                            font.family: Theme.fontMono
                            font.pixelSize: 11
                            font.weight: Font.Bold
                            color: SystemState.activeNodeCount > 0 ? Theme.ok : Theme.textPrimary
                        }

                        Item { Layout.fillWidth: true }

                        Text {
                            text: `RAM ${SystemState.totalNodeRamLabel}`
                            font.family: Theme.fontMono
                            font.pixelSize: 11
                            font.weight: Font.Bold
                            color: Theme.info
                        }

                        Rectangle {
                            width: 56
                            height: 22
                            radius: 2
                            color: refreshMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                            border.width: 0
                            border.color: Theme.border

                            Text {
                                anchors.centerIn: parent
                                text: "Yenile"
                                font.family: Theme.fontSans
                                font.pixelSize: 10
                                font.weight: Font.DemiBold
                                color: Theme.textPrimary
                            }

                            MouseArea {
                                id: refreshMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: SystemState.refreshNodes()
                            }
                        }
                    }
                }

                // Error State Banner
                Rectangle {
                    visible: SystemState.nodeError.length > 0
                    Layout.fillWidth: true
                    Layout.preferredHeight: nErrTxt.implicitHeight + 12
                    color: Theme.surface
                    border.width: 0
                    border.color: Theme.danger
                    radius: 3

                    Text {
                        id: nErrTxt
                        anchors.fill: parent
                        anchors.margins: 6
                        text: SystemState.nodeError
                        font.family: Theme.fontSans
                        font.pixelSize: 11
                        color: Theme.danger
                        wrapMode: Text.WordWrap
                    }
                }

                // Empty State
                Rectangle {
                    visible: SystemState.nodes.length === 0
                    Layout.fillWidth: true
                    Layout.preferredHeight: 92
                    color: Theme.surface
                    border.width: 0
                    border.color: Theme.border
                    radius: 3

                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 10
                        spacing: 6

                        Text {
                            text: "Kayıtlı BörüNode sunucusu yok."
                            font.family: Theme.fontSans
                            font.pixelSize: 12
                            font.weight: Font.Bold
                            color: Theme.textPrimary
                        }

                        Text {
                            text: "Terminalden 'boru-node start <ad> --ram 4 --cpus 0-1 --cmd ...' ile oluşturun."
                            font.family: Theme.fontSans
                            font.pixelSize: 10
                            color: Theme.textSecondary
                            wrapMode: Text.WordWrap
                            Layout.fillWidth: true
                        }

                        Rectangle {
                            Layout.preferredWidth: 116
                            Layout.preferredHeight: 24
                            color: termMa.containsMouse ? Theme.surfaceSubtle : Theme.canvas
                            border.width: 0
                            border.color: Theme.border
                            radius: 2

                            Text {
                                anchors.centerIn: parent
                                text: "Terminalde Aç"
                                font.family: Theme.fontSans
                                font.pixelSize: 10
                                font.weight: Font.Bold
                                color: Theme.textPrimary
                            }

                            MouseArea {
                                id: termMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {
                                    root.visible = false;
                                    HyprBridge.launchDetached(["foot", "-e", "sh", "-c", "boru-node status; exec bash"]);
                                }
                            }
                        }
                    }
                }

                // Node List
                Flickable {
                    id: nodeFlick
                    visible: SystemState.nodes.length > 0
                    Layout.fillWidth: true
                    Layout.preferredHeight: Math.min(220, nodeListCol.implicitHeight)
                    contentWidth: nodeFlick.width
                    contentHeight: nodeListCol.implicitHeight
                    clip: true

                    ColumnLayout {
                        id: nodeListCol
                        width: nodeFlick.width
                        spacing: 6

                        Repeater {
                            model: SystemState.nodes

                            delegate: Rectangle {
                                required property var modelData
                                readonly property string activeState: String((modelData.runtime && modelData.runtime.active_state) || "inactive")
                                readonly property bool isRunning: (activeState === "active" || activeState === "activating")

                                Layout.fillWidth: true
                                Layout.preferredHeight: 46
                                color: Theme.surface
                                border.width: 0
                                border.color: isRunning ? Theme.ok : Theme.border
                                radius: 3

                                RowLayout {
                                    anchors.fill: parent
                                    anchors.leftMargin: 10
                                    anchors.rightMargin: 8
                                    spacing: 8

                                    Rectangle {
                                        width: 7
                                        height: 7
                                        radius: 4
                                        color: isRunning ? Theme.ok : Theme.textSecondary
                                    }

                                    ColumnLayout {
                                        spacing: 1
                                        Layout.fillWidth: true

                                        Text {
                                            text: String(modelData.name || "node")
                                            font.family: Theme.fontSans
                                            font.pixelSize: 12
                                            font.weight: Font.Bold
                                            color: Theme.textPrimary
                                            elide: Text.ElideRight
                                            Layout.fillWidth: true
                                        }

                                        Text {
                                            text: `${root.formatNodeRam(modelData)} · CPU ${modelData.cpus || "-"} · GPU İzole`
                                            font.family: Theme.fontMono
                                            font.pixelSize: 10
                                            color: Theme.textSecondary
                                            elide: Text.ElideRight
                                            Layout.fillWidth: true
                                        }
                                    }

                                    Rectangle {
                                        width: 66
                                        height: 26
                                        radius: 3
                                        color: actionMa.containsMouse
                                            ? (isRunning ? Theme.danger : Theme.ok)
                                            : Theme.canvas
                                        border.width: 0
                                        border.color: isRunning ? Theme.danger : Theme.ok
                                        scale: actionMa.pressed ? 0.94 : 1.0

                                        Behavior on scale {
                                            NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
                                        }
                                        Behavior on color {
                                            ColorAnimation { duration: Theme.durFast }
                                        }

                                        Text {
                                            anchors.centerIn: parent
                                            text: SystemState.nodeBusy ? "..." : (isRunning ? "Durdur" : "Başlat")
                                            font.family: Theme.fontSans
                                            font.pixelSize: 11
                                            font.weight: Font.Bold
                                            color: actionMa.containsMouse
                                                ? Theme.accentContrast
                                                : (isRunning ? Theme.danger : Theme.ok)
                                        }

                                        MouseArea {
                                            id: actionMa
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            enabled: !SystemState.nodeBusy
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: {
                                                if (isRunning) {
                                                    SystemState.stopNode(modelData);
                                                } else {
                                                    SystemState.startNode(modelData);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
