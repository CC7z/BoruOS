import QtQuick
import ".."

Item {
    id: root

    property real value: 50
    property real minValue: 0
    property real maxValue: 100
    property bool enabled: true
    property color fillColor: Theme.accent

    signal moved(real newValue)

    implicitHeight: 22
    implicitWidth: 160

    readonly property real ratio: {
        const span = Math.max(1, root.maxValue - root.minValue);
        return Math.max(0, Math.min(1, (root.value - root.minValue) / span));
    }

    function updateFromX(px) {
        if (!root.enabled || width <= 0) {
            return;
        }
        const r = Math.max(0, Math.min(1, px / width));
        const val = Math.round(root.minValue + r * (root.maxValue - root.minValue));
        root.moved(val);
    }

    Rectangle {
        id: track
        anchors.verticalCenter: parent.verticalCenter
        anchors.left: parent.left
        anchors.right: parent.right
        height: 6
        radius: 2
        color: Theme.canvas
        border.width: 0
        border.color: ma.containsMouse ? Theme.textSecondary : Theme.border

        Behavior on border.color {
            ColorAnimation { duration: Theme.durFast }
        }

        Rectangle {
            id: fill
            anchors.left: parent.left
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            width: Math.max(2, Math.round(parent.width * root.ratio))
            radius: 2
            color: root.enabled ? root.fillColor : Theme.border

            Behavior on width {
                enabled: !ma.pressed
                NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
            }
        }
    }

    Rectangle {
        id: handle
        width: 12
        height: 12
        radius: 6
        anchors.verticalCenter: parent.verticalCenter
        x: Math.max(0, Math.min(root.width - width, Math.round(root.width * root.ratio - width / 2)))
        color: Theme.surface
        border.width: 0
        border.color: root.enabled ? Theme.textPrimary : Theme.border
        scale: ma.pressed ? 1.18 : (ma.containsMouse ? 1.08 : 1.0)

        Behavior on scale {
            NumberAnimation { duration: 140; easing.type: Easing.OutBack; easing.overshoot: 1.3 }
        }
    }

    MouseArea {
        id: ma
        anchors.fill: parent
        hoverEnabled: true
        enabled: root.enabled
        cursorShape: root.enabled ? Qt.PointingHandCursor : Qt.ForbiddenCursor
        onPressed: (mouse) => root.updateFromX(mouse.x)
        onPositionChanged: (mouse) => {
            if (pressed) {
                root.updateFromX(mouse.x);
            }
        }
        onWheel: (wheel) => {
            const step = wheel.angleDelta.y > 0 ? 5 : -5;
            const next = Math.max(root.minValue, Math.min(root.maxValue, root.value + step));
            root.moved(next);
        }
    }
}
