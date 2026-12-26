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

    implicitHeight: 20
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

    // Börü OS v2.0: 12px knobless full-capsule bar slider (0px borderless, flat matte fill)
    Rectangle {
        id: track
        anchors.verticalCenter: parent.verticalCenter
        anchors.left: parent.left
        anchors.right: parent.right
        height: 12
        radius: 6
        color: Theme.inputBg
        border.width: 0
        clip: true

        Rectangle {
            id: fill
            anchors.left: parent.left
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            width: Math.max(root.ratio > 0 ? 12 : 0, Math.round(parent.width * root.ratio))
            radius: 6
            color: root.enabled ? root.fillColor : Theme.textSecondary
            border.width: 0

            Behavior on width {
                enabled: !ma.pressed
                NumberAnimation { duration: Theme.durFast; easing.type: Easing.OutCubic }
            }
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
