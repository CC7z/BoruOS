import QtQuick
import QtQuick.Layouts
import ".."

PopupWindow {
    id: root

    required property var anchorWindow
    property int anchorX: Theme.zenWidth + 8
    property int anchorY: Theme.topBarHeight + 12

    implicitWidth: 320
    implicitHeight: 380
    color: "transparent"
    grabFocus: true

    anchor.window: anchorWindow
    anchor.rect.x: anchorX
    anchor.rect.y: anchorY

    onVisibleChanged: {
        if (visible) {
            SystemState.loadQuickNotes();
            SystemState.refreshClipboard();
            notesEdit.forceActiveFocus();
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Theme.canvas
        border.width: 1
        border.color: Theme.border
        radius: 4

        ColumnLayout {
            anchors.fill: parent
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
                        text: "BÖRÜDROP // HIZLI NOT"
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
                Layout.fillHeight: true
                Layout.margins: 10
                spacing: 8

                // Quick Notes Header + Actions
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 6

                    Text {
                        text: "HIZLI NOT"
                        font.family: Theme.fontSans
                        font.pixelSize: 10
                        font.weight: Font.Bold
                        color: Theme.textSecondary
                        Layout.fillWidth: true
                    }

                    Text {
                        visible: SystemState.notesStatus.length > 0
                        text: SystemState.notesStatus
                        font.family: Theme.fontMono
                        font.pixelSize: 9
                        color: Theme.ok
                    }

                    Rectangle {
                        width: 54
                        height: 22
                        radius: 2
                        color: saveMa.containsMouse ? Theme.accent : Theme.surface
                        border.width: 1
                        border.color: Theme.accent

                        Text {
                            anchors.centerIn: parent
                            text: "Kaydet"
                            font.family: Theme.fontSans
                            font.pixelSize: 10
                            font.weight: Font.Bold
                            color: saveMa.containsMouse ? Theme.accentContrast : Theme.textPrimary
                        }

                        MouseArea {
                            id: saveMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: SystemState.saveQuickNotes(notesEdit.text)
                        }
                    }

                    Rectangle {
                        width: 58
                        height: 22
                        radius: 2
                        color: copyMa.containsMouse ? Theme.surfaceSubtle : Theme.surface
                        border.width: 1
                        border.color: Theme.border

                        Text {
                            anchors.centerIn: parent
                            text: "Kopyala"
                            font.family: Theme.fontSans
                            font.pixelSize: 10
                            font.weight: Font.DemiBold
                            color: Theme.textPrimary
                        }

                        MouseArea {
                            id: copyMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: SystemState.copyTextToClipboard(notesEdit.text)
                        }
                    }
                }

                // Flat Matte Text Editor
                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 132
                    color: Theme.surface
                    border.width: 1
                    border.color: notesEdit.activeFocus ? Theme.textPrimary : Theme.border
                    radius: 3

                    Flickable {
                        id: notesFlick
                        anchors.fill: parent
                        anchors.margins: 8
                        contentWidth: notesFlick.width
                        contentHeight: Math.max(notesFlick.height, notesEdit.contentHeight)
                        clip: true

                        TextEdit {
                            id: notesEdit
                            width: notesFlick.width
                            text: SystemState.quickNotesText
                            color: Theme.textPrimary
                            font.family: Theme.fontSans
                            font.pixelSize: 12
                            wrapMode: TextEdit.Wrap
                            selectByMouse: true
                        }
                    }

                    Text {
                        visible: notesEdit.text.length === 0
                        anchors.left: parent.left
                        anchors.top: parent.top
                        anchors.margins: 8
                        text: "Buraya hızlı not yazın..."
                        font.family: Theme.fontSans
                        font.pixelSize: 12
                        color: Theme.textSecondary
                    }
                }

                // BörüDrop & Clipboard History
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 6

                    Text {
                        text: "BÖRÜDROP & PANO GEÇMİŞİ"
                        font.family: Theme.fontSans
                        font.pixelSize: 10
                        font.weight: Font.Bold
                        color: Theme.textSecondary
                        Layout.fillWidth: true
                    }

                    Rectangle {
                        width: 82
                        height: 22
                        radius: 2
                        color: dropMa.containsMouse ? Theme.surfaceSubtle : Theme.surface
                        border.width: 1
                        border.color: Theme.border

                        Text {
                            anchors.centerIn: parent
                            text: "BörüDrop Aç"
                            font.family: Theme.fontSans
                            font.pixelSize: 10
                            font.weight: Font.Bold
                            color: Theme.textPrimary
                        }

                        MouseArea {
                            id: dropMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                root.visible = false;
                                SystemState.openBoruDrop();
                            }
                        }
                    }
                }

                Rectangle {
                    visible: SystemState.clipboardItems.length === 0
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    color: Theme.surface
                    border.width: 1
                    border.color: Theme.border
                    radius: 3

                    Text {
                        anchors.centerIn: parent
                        text: "Pano geçmişi henüz boş."
                        font.family: Theme.fontSans
                        font.pixelSize: 11
                        color: Theme.textSecondary
                    }
                }

                Flickable {
                    id: clipFlick
                    visible: SystemState.clipboardItems.length > 0
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    contentWidth: clipFlick.width
                    contentHeight: clipCol.implicitHeight
                    clip: true

                    ColumnLayout {
                        id: clipCol
                        width: clipFlick.width
                        spacing: 4

                        Repeater {
                            model: SystemState.clipboardItems

                            delegate: Rectangle {
                                required property string modelData
                                Layout.fillWidth: true
                                Layout.preferredHeight: 28
                                color: cMa.containsMouse ? Theme.surfaceSubtle : Theme.surface
                                border.width: 1
                                border.color: Theme.border
                                radius: 2

                                Text {
                                    anchors.fill: parent
                                    anchors.leftMargin: 8
                                    anchors.rightMargin: 8
                                    verticalAlignment: Text.AlignVCenter
                                    text: modelData
                                    font.family: Theme.fontMono
                                    font.pixelSize: 10
                                    color: Theme.textPrimary
                                    elide: Text.ElideRight
                                }

                                MouseArea {
                                    id: cMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: SystemState.copyClipboardItem(modelData)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
