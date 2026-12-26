import QtQuick
import QtQuick.Layouts
import ".."

PopupWindow {
    id: root

    required property var anchorWindow
    property int anchorX: 0
    property int anchorY: Theme.topBarHeight + 4

    implicitWidth: 350
    implicitHeight: Math.min(460, Math.max(170, mainCol.implicitHeight + 2))
    color: "transparent"
    grabFocus: true

    anchor.window: anchorWindow
    anchor.rect.x: anchorX
    anchor.rect.y: anchorY

    onVisibleChanged: {
        if (visible) {
            NotificationStore.markAllRead();
        }
    }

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
                    spacing: 6

                    Text {
                        text: "BÖRÜBİLDİRİM // GEÇMİŞ"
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
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.margins: 12
                spacing: 8

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 6

                    Rectangle {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 28
                        radius: Theme.radiusCard
                        color: NotificationStore.dndEnabled ? Theme.warn : Theme.surface
                        border.width: 0

                        Text {
                            anchors.centerIn: parent
                            text: NotificationStore.dndEnabled ? "Rahatsız Etme: AÇIK" : "Rahatsız Etme: KAPALI"
                            font.family: Theme.fontSans
                            font.pixelSize: 11
                            font.weight: Font.DemiBold
                            color: NotificationStore.dndEnabled ? Theme.accentContrast : Theme.textPrimary
                        }

                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: NotificationStore.toggleDnd()
                        }
                    }

                    Rectangle {
                        Layout.preferredWidth: 94
                        Layout.preferredHeight: 28
                        radius: Theme.radiusCard
                        color: Theme.surface
                        border.width: 0

                        Text {
                            anchors.centerIn: parent
                            text: "Tümünü Sil"
                            font.family: Theme.fontSans
                            font.pixelSize: 11
                            font.weight: Font.DemiBold
                            color: Theme.danger
                        }

                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: NotificationStore.clearHistory()
                        }
                    }
                }

                Text {
                    visible: NotificationStore.history.length === 0
                    Layout.fillWidth: true
                    Layout.topMargin: 16
                    Layout.bottomMargin: 16
                    horizontalAlignment: Text.AlignHCenter
                    text: "Bildirim geçmişi temiz."
                    font.family: Theme.fontSans
                    font.pixelSize: 12
                    color: Theme.textSecondary
                }

                Repeater {
                    model: NotificationStore.history.slice(0, 8)

                    delegate: Rectangle {
                        required property var modelData
                        Layout.fillWidth: true
                        Layout.preferredHeight: histCol.implicitHeight + 14
                        radius: Theme.radiusCard
                        color: Theme.surface
                        border.width: 0

                        ColumnLayout {
                            id: histCol
                            anchors.fill: parent
                            anchors.margins: 8
                            spacing: 3

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 6

                                Text {
                                    text: `${modelData.appName} · ${modelData.timeStr}`
                                    font.family: Theme.fontMono
                                    font.pixelSize: 10
                                    font.weight: Font.Bold
                                    color: Theme.textSecondary
                                    Layout.fillWidth: true
                                    elide: Text.ElideRight
                                }

                                Text {
                                    text: "×"
                                    font.family: Theme.fontMono
                                    font.pixelSize: 12
                                    font.weight: Font.Bold
                                    color: Theme.ctrlClose

                                    MouseArea {
                                        anchors.fill: parent
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: NotificationStore.removeHistory(modelData.id)
                                    }
                                }
                            }

                            Text {
                                text: modelData.summary
                                font.family: Theme.fontSans
                                font.pixelSize: 12
                                font.weight: Font.Bold
                                color: Theme.textPrimary
                                Layout.fillWidth: true
                                wrapMode: Text.WordWrap
                            }

                            Text {
                                visible: modelData.body.length > 0
                                text: modelData.body
                                font.family: Theme.fontSans
                                font.pixelSize: 11
                                color: Theme.textSecondary
                                Layout.fillWidth: true
                                wrapMode: Text.WordWrap
                                maximumLineCount: 2
                                elide: Text.ElideRight
                            }
                        }
                    }
                }
            }
        }
    }
}
