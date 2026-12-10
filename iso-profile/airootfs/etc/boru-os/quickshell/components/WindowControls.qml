import QtQuick
import ".."

Item {
    id: root

    property bool showMinimize: true
    property bool showMaximize: true
    property bool showClose: true

    signal minimizeClicked()
    signal maximizeClicked()
    signal closeClicked()

    property bool groupHovered: hoverHandler.hovered

    implicitWidth: row.implicitWidth
    implicitHeight: Theme.ctrlSize

    HoverHandler {
        id: hoverHandler
    }

    Row {
        id: row
        anchors.verticalCenter: parent.verticalCenter
        spacing: 6

        Rectangle {
            id: minBtn
            visible: root.showMinimize
            width: Theme.ctrlSize
            height: Theme.ctrlSize
            radius: Theme.ctrlSize / 2
            color: Theme.ctrlMin
            scale: minMa.pressed ? 0.88 : (minMa.containsMouse ? 1.12 : 1.0)

            Behavior on scale {
                NumberAnimation {
                    duration: 160
                    easing.type: Easing.OutBack
                    easing.overshoot: 1.4
                }
            }

            Text {
                anchors.centerIn: parent
                text: "−"
                font.family: Theme.fontMono
                font.pixelSize: 10
                font.weight: Font.Bold
                color: Theme.ctrlGlyph
                opacity: root.groupHovered || minMa.containsMouse ? 1.0 : 0.0
                scale: root.groupHovered || minMa.containsMouse ? 1.0 : 0.55

                Behavior on opacity {
                    NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                }
                Behavior on scale {
                    NumberAnimation { duration: 150; easing.type: Easing.OutBack; easing.overshoot: 1.3 }
                }
            }

            MouseArea {
                id: minMa
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: root.minimizeClicked()
            }
        }

        Rectangle {
            id: maxBtn
            visible: root.showMaximize
            width: Theme.ctrlSize
            height: Theme.ctrlSize
            radius: Theme.ctrlSize / 2
            color: Theme.ctrlMax
            scale: maxMa.pressed ? 0.88 : (maxMa.containsMouse ? 1.12 : 1.0)

            Behavior on scale {
                NumberAnimation {
                    duration: 160
                    easing.type: Easing.OutBack
                    easing.overshoot: 1.4
                }
            }

            Text {
                anchors.centerIn: parent
                text: "□"
                font.family: Theme.fontMono
                font.pixelSize: 9
                font.weight: Font.Bold
                color: Theme.ctrlGlyph
                opacity: root.groupHovered || maxMa.containsMouse ? 1.0 : 0.0
                scale: root.groupHovered || maxMa.containsMouse ? 1.0 : 0.55

                Behavior on opacity {
                    NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                }
                Behavior on scale {
                    NumberAnimation { duration: 150; easing.type: Easing.OutBack; easing.overshoot: 1.3 }
                }
            }

            MouseArea {
                id: maxMa
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: root.maximizeClicked()
            }
        }

        Rectangle {
            id: closeBtn
            visible: root.showClose
            width: Theme.ctrlSize
            height: Theme.ctrlSize
            radius: Theme.ctrlSize / 2
            color: Theme.ctrlClose
            scale: closeMa.pressed ? 0.88 : (closeMa.containsMouse ? 1.12 : 1.0)

            Behavior on scale {
                NumberAnimation {
                    duration: 160
                    easing.type: Easing.OutBack
                    easing.overshoot: 1.4
                }
            }

            Text {
                anchors.centerIn: parent
                text: "×"
                font.family: Theme.fontMono
                font.pixelSize: 10
                font.weight: Font.Bold
                color: Theme.ctrlGlyph
                opacity: root.groupHovered || closeMa.containsMouse ? 1.0 : 0.0
                scale: root.groupHovered || closeMa.containsMouse ? 1.0 : 0.55

                Behavior on opacity {
                    NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                }
                Behavior on scale {
                    NumberAnimation { duration: 150; easing.type: Easing.OutBack; easing.overshoot: 1.3 }
                }
            }

            MouseArea {
                id: closeMa
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: root.closeClicked()
            }
        }
    }
}
