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

    visible: !NotificationStore.dndEnabled && NotificationStore.activeToasts.length > 0
    color: "transparent"

    anchors {
        top: true
        right: true
    }

    margins {
        top: Theme.topBarHeight + 8
        right: 10
    }

    implicitWidth: 340
    implicitHeight: Math.max(10, toastCol.implicitHeight + 4)

    WlrLayershell.namespace: "boru-notifications"
    WlrLayershell.layer: WlrLayer.Overlay
    exclusionMode: ExclusionMode.Ignore

    ColumnLayout {
        id: toastCol
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        spacing: 8

        Repeater {
            model: NotificationStore.activeToasts

            delegate: Rectangle {
                required property var modelData
                Layout.fillWidth: true
                Layout.preferredHeight: innerCol.implicitHeight + 2
                radius: Theme.radiusCard
                color: Theme.sheetBg
                border.width: 0

                ColumnLayout {
                    id: innerCol
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    spacing: 0

                    Rectangle {
                        Layout.fillWidth: true
                        Layout.preferredHeight: Theme.titleBarHeight
                        color: "transparent"

                        RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 8
                            anchors.rightMargin: 6
                            spacing: 6

                            Rectangle {
                                width: 6
                                height: 6
                                radius: Theme.radiusRow
                                color: modelData.urgency >= 2 ? Theme.ctrlClose : Theme.ctrlMin
                            }

                            Text {
                                text: `${modelData.appName} · ${modelData.timeStr}`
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
                                onCloseClicked: NotificationStore.dismissToast(modelData.id)
                            }
                        }
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.margins: 10
                        spacing: 4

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
                            maximumLineCount: 4
                            elide: Text.ElideRight
                        }
                    }
                }
            }
        }
    }
}
