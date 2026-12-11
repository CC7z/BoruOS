import QtQuick
import QtQuick.Layouts
import ".."

PopupWindow {
    id: root

    required property var anchorWindow
    property int anchorX: 0
    property int anchorY: Theme.topBarHeight + 4

    implicitWidth: 292
    implicitHeight: mainCol.implicitHeight + 2
    color: "transparent"
    grabFocus: true

    anchor.window: anchorWindow
    anchor.rect.x: anchorX
    anchor.rect.y: anchorY

    onVisibleChanged: {
        if (visible) {
            SystemState.refreshPower();
        }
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
                        text: "BÖRÜPOWER // GÜÇ MOTORU"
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

            // Content Body
            ColumnLayout {
                Layout.fillWidth: true
                Layout.margins: 12
                spacing: 10

                // Telemetry Hero Strip
                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 54
                    color: Theme.surface
                    border.width: 0
                    border.color: Theme.border
                    radius: 3

                    RowLayout {
                        anchors.fill: parent
                        anchors.margins: 10
                        spacing: 10

                        ColumnLayout {
                            spacing: 2
                            Layout.fillWidth: true

                            Text {
                                text: "ANLIK TÜKETİM"
                                font.family: Theme.fontSans
                                font.pixelSize: 9
                                font.weight: Font.Bold
                                color: Theme.textSecondary
                            }

                            Text {
                                text: SystemState.wattsLabel
                                font.family: Theme.fontMono
                                font.pixelSize: 18
                                font.weight: Font.Bold
                                color: SystemState.powerProfile === "arm"
                                    ? Theme.ok
                                    : (SystemState.powerProfile === "turbo" ? Theme.warn : Theme.textPrimary)
                            }
                        }

                        ColumnLayout {
                            spacing: 2
                            Layout.alignment: Qt.AlignRight

                            Text {
                                text: SystemState.acOnline ? "AC ADAPTÖR" : "PİL MODU"
                                font.family: Theme.fontMono
                                font.pixelSize: 10
                                font.weight: Font.Bold
                                color: SystemState.acOnline ? Theme.ok : Theme.warn
                                Layout.alignment: Qt.AlignRight
                            }

                            Text {
                                text: SystemState.hasBattery && SystemState.batteryPercent >= 0
                                    ? `%${SystemState.batteryPercent} ${SystemState.chargeLimitPercent > 0 ? `(L${SystemState.chargeLimitPercent})` : ""}`
                                    : "Masaüstü / AC"
                                font.family: Theme.fontMono
                                font.pixelSize: 10
                                color: Theme.textSecondary
                                Layout.alignment: Qt.AlignRight
                            }
                        }
                    }
                }

                // Error State Banner
                Rectangle {
                    visible: SystemState.powerError.length > 0
                    Layout.fillWidth: true
                    Layout.preferredHeight: errTxt.implicitHeight + 12
                    color: Theme.surface
                    border.width: 0
                    border.color: Theme.danger
                    radius: 3

                    Text {
                        id: errTxt
                        anchors.fill: parent
                        anchors.margins: 6
                        text: SystemState.powerError
                        font.family: Theme.fontSans
                        font.pixelSize: 11
                        color: Theme.danger
                        wrapMode: Text.WordWrap
                    }
                }

                // Mode Selector Buttons
                Text {
                    text: "PROFİL SEÇİMİ"
                    font.family: Theme.fontSans
                    font.pixelSize: 10
                    font.weight: Font.Bold
                    color: Theme.textSecondary
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 6

                    Repeater {
                        model: [
                            { id: "arm", label: "ARM", desc: "~7.5W · 2 Çekirdek · dGPU D3cold" },
                            { id: "balanced", label: "Balanced", desc: "Dengeli · Tüm Çekirdekler · Schedutil" },
                            { id: "turbo", label: "Turbo", desc: "Maksimum Performans · Sadece AC" }
                        ]

                        delegate: Rectangle {
                            required property var modelData
                            readonly property bool isActive: SystemState.powerProfile === modelData.id
                            readonly property bool isLocked: (modelData.id === "turbo" && !SystemState.acOnline)

                            Layout.fillWidth: true
                            Layout.preferredHeight: 42
                            radius: 3
                            color: isActive ? Theme.accent : (modeMa.containsMouse && !isLocked ? Theme.surfaceSubtle : Theme.surface)
                            border.width: 0
                            border.color: isActive ? Theme.accent : Theme.border
                            opacity: isLocked ? 0.55 : 1.0
                            scale: modeMa.pressed && !isLocked ? 0.985 : 1.0

                            Behavior on scale {
                                NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
                            }
                            Behavior on color {
                                ColorAnimation { duration: Theme.durFast }
                            }

                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 10
                                anchors.rightMargin: 10
                                spacing: 8

                                ColumnLayout {
                                    spacing: 1
                                    Layout.fillWidth: true

                                    Text {
                                        text: modelData.label + (isLocked ? " [PİLDE KİLİTLİ]" : "")
                                        font.family: Theme.fontSans
                                        font.pixelSize: 12
                                        font.weight: Font.Bold
                                        color: isActive ? Theme.accentContrast : Theme.textPrimary
                                        elide: Text.ElideRight
                                        Layout.fillWidth: true
                                    }

                                    Text {
                                        text: modelData.desc
                                        font.family: Theme.fontSans
                                        font.pixelSize: 10
                                        color: isActive ? Theme.accentContrast : Theme.textSecondary
                                        elide: Text.ElideRight
                                        Layout.fillWidth: true
                                    }
                                }

                                Text {
                                    visible: isActive
                                    text: "AKTİF"
                                    font.family: Theme.fontMono
                                    font.pixelSize: 9
                                    font.weight: Font.Bold
                                    color: Theme.accentContrast
                                }
                            }

                            MouseArea {
                                id: modeMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: isLocked ? Qt.ForbiddenCursor : Qt.PointingHandCursor
                                onClicked: {
                                    if (!isLocked) {
                                        SystemState.setPowerProfile(modelData.id);
                                    } else {
                                        SystemState.setPowerProfile("turbo");
                                    }
                                }
                            }
                        }
                    }
                }

                // Hardware Summary Footer
                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 30
                    color: Theme.surface
                    border.width: 0
                    border.color: Theme.border
                    radius: 3

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8

                        Text {
                            text: `${SystemState.onlineCores}/${SystemState.totalCores} Çekirdek`
                            font.family: Theme.fontMono
                            font.pixelSize: 10
                            color: Theme.textSecondary
                        }

                        Item { Layout.fillWidth: true }

                        Text {
                            text: SystemState.cpuTemp >= 0 ? `${SystemState.cpuTemp.toFixed(0)}°C` : "N/A"
                            font.family: Theme.fontMono
                            font.pixelSize: 10
                            font.weight: Font.Bold
                            color: SystemState.cpuTemp >= 85 ? Theme.danger : Theme.textPrimary
                        }

                        Text {
                            text: "·"
                            color: Theme.textSecondary
                            font.pixelSize: 10
                        }

                        Text {
                            text: SystemState.cpuGovernor.length > 0 ? SystemState.cpuGovernor : "auto"
                            font.family: Theme.fontMono
                            font.pixelSize: 10
                            color: Theme.textSecondary
                            elide: Text.ElideRight
                        }
                    }
                }
            }
        }
    }
}
