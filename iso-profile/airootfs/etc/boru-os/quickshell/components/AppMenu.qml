import QtQuick
import QtQuick.Layouts
import ".."

PopupWindow {
    id: root

    required property var anchorWindow
    property int anchorX: 6
    property int anchorY: Theme.topBarHeight + 4

    implicitWidth: 236
    implicitHeight: mainCol.implicitHeight + 2
    color: "transparent"
    grabFocus: true

    anchor.window: anchorWindow
    anchor.rect.x: anchorX
    anchor.rect.y: anchorY

    Rectangle {
        anchors.fill: parent
        color: Theme.sheetBg
        border.width: 0
        radius: Theme.radiusSheet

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

                    Text {
                        text: "BÖRÜ OS // KABUK MENÜSÜ"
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
                Layout.margins: 10
                spacing: 6

                Repeater {
                    model: [
                        { id: "otag", label: "Otağ", hint: "Super+A" },
                        { id: "fast", label: "BörüFastTerminal", hint: "Super+Space" },
                        { id: "drop", label: "BörüDrop Pano Rafı", hint: "Super+V" },
                        { id: "web", label: "BörüWeb (Gecko)", hint: "Super+B" },
                        { id: "term", label: "Terminal (Foot)", hint: "Super+Enter" },
                        { id: "group", label: "Sekme Grubu Aç/Kapat", hint: "Super+G" },
                        { id: "shot", label: "Kesit", hint: "Print" },
                        { id: "theme", label: `Tema: ${Theme.themeName}`, hint: "Super+Shift+T" }
                    ]

                    delegate: Rectangle {
                        required property var modelData
                        Layout.fillWidth: true
                        Layout.preferredHeight: 32
                        radius: Theme.radiusRow
                        color: itemMa.containsMouse ? Theme.surfaceSubtle : Theme.surface
                        border.width: 0
                        scale: itemMa.pressed ? 0.985 : 1.0

                        Behavior on scale {
                            NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
                        }

                        RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 10
                            anchors.rightMargin: 10
                            spacing: 8

                            Text {
                                text: modelData.label
                                font.family: Theme.fontSans
                                font.pixelSize: 12
                                font.weight: Font.DemiBold
                                color: Theme.textPrimary
                                Layout.fillWidth: true
                                elide: Text.ElideRight
                            }

                            Text {
                                text: modelData.hint
                                font.family: Theme.fontMono
                                font.pixelSize: 9
                                color: Theme.textSecondary
                            }
                        }

                        MouseArea {
                            id: itemMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                root.visible = false;
                                if (modelData.id === "otag") {
                                    WayfireBridge.launchDetached(["boru-apps"]);
                                } else if (modelData.id === "fast") {
                                    ShellControl.openFastTerminal("", "");
                                } else if (modelData.id === "drop") {
                                    ShellControl.openDrop("");
                                } else if (modelData.id === "web") {
                                    WayfireBridge.launchDetached(["boru-web"]);
                                } else if (modelData.id === "term") {
                                    WayfireBridge.launchDetached(["foot"]);
                                } else if (modelData.id === "group") {
                                    WayfireBridge.toggleGroup();
                                } else if (modelData.id === "shot") {
                                    WayfireBridge.launchDetached(["boru-kesit"]);
                                } else if (modelData.id === "theme") {
                                    Theme.toggle();
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
