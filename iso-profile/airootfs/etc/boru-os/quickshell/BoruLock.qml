import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Services.Pam
import Quickshell.Wayland
import "."

ShellRoot {
    id: lockRoot

    property bool faceChecking: true
    property string statusText: "BörüYüz taranıyor…"
    property string statusTone: "info"
    property int failCount: 0
    property int cooldownRemaining: 0
    property string currentUser: ""
    property string kbLayout: "TR"
    property bool unlocking: false
    property string pendingPassword: ""
    property int shakeSeq: 0
    property bool capsLockOn: false

    function refreshCapsLock() {
        if (!capsLockProc.running) {
            capsLockProc.running = true;
        }
    }

    Process {
        id: userProc
        command: ["id", "-un"]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                const u = (this.text || "").trim();
                if (u.length > 0) {
                    lockRoot.currentUser = u;
                }
            }
        }
    }

    Process {
        id: capsLockProc
        command: ["sh", "-c", "for f in /sys/class/leds/*capslock*/brightness; do [ -r \"$f\" ] && cat \"$f\"; done 2>/dev/null"]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim();
                if (raw.length > 0) {
                    const parts = raw.split(/\s+/);
                    let active = false;
                    for (let i = 0; i < parts.length; i++) {
                        if (Number(parts[i]) > 0) {
                            active = true;
                            break;
                        }
                    }
                    lockRoot.capsLockOn = active;
                }
            }
        }
    }

    Timer {
        id: capsSyncTimer
        interval: 80
        repeat: false
        onTriggered: lockRoot.refreshCapsLock()
    }

    Timer {
        id: capsPollTimer
        interval: 1500
        repeat: true
        running: !lockRoot.unlocking
        onTriggered: lockRoot.refreshCapsLock()
    }

    PamContext {
        id: pam
        configDirectory: "/etc/pam.d"
        config: "boru-lock"

        onPamMessage: {
            if (pam.responseRequired) {
                lockRoot.faceChecking = false;
                if (lockRoot.pendingPassword.length > 0) {
                    const pw = lockRoot.pendingPassword;
                    lockRoot.pendingPassword = "";
                    pam.respond(pw);
                } else {
                    lockRoot.statusText = pam.message && pam.message.length > 0 ? pam.message : "Parola ile açın";
                    lockRoot.statusTone = "neutral";
                }
            } else if (pam.message && pam.message.length > 0) {
                lockRoot.statusText = pam.message;
                lockRoot.statusTone = pam.messageIsError ? "danger" : "info";
            }
        }

        onCompleted: (result) => {
            lockRoot.pendingPassword = "";
            if (result === PamResult.Success) {
                lockRoot.faceChecking = false;
                lockRoot.unlocking = true;
                lockRoot.statusText = "Doğrulandı";
                lockRoot.statusTone = "ok";
                sessionLock.locked = false;
                Qt.quit();
            } else {
                lockRoot.faceChecking = false;
                lockRoot.failCount += 1;
                lockRoot.shakeSeq += 1;
                if (lockRoot.failCount >= 3) {
                    const secs = lockRoot.failCount >= 5 ? 30 : (lockRoot.failCount === 4 ? 15 : 5);
                    lockRoot.cooldownRemaining = secs;
                    lockRoot.statusText = "Çok fazla hatalı deneme (" + secs + " sn)";
                    lockRoot.statusTone = "danger";
                    cooldownTimer.start();
                } else {
                    lockRoot.statusText = "Doğrulama başarısız (" + lockRoot.failCount + "/3)";
                    lockRoot.statusTone = "danger";
                }
            }
        }

        onError: (err) => {
            lockRoot.faceChecking = false;
            lockRoot.pendingPassword = "";
            lockRoot.statusText = "PAM hatası: parola ile tekrar deneyin";
            lockRoot.statusTone = "danger";
        }
    }

    Timer {
        id: cooldownTimer
        interval: 1000
        repeat: true
        onTriggered: {
            if (lockRoot.cooldownRemaining > 1) {
                lockRoot.cooldownRemaining -= 1;
                lockRoot.statusText = "Çok fazla hatalı deneme (" + lockRoot.cooldownRemaining + " sn)";
            } else {
                lockRoot.cooldownRemaining = 0;
                cooldownTimer.stop();
                lockRoot.statusText = "Parola ile açın";
                lockRoot.statusTone = "neutral";
            }
        }
    }

    function submitPassword(rawPw) {
        if (lockRoot.cooldownRemaining > 0 || lockRoot.unlocking) {
            return;
        }
        const pw = String(rawPw || "");
        if (pw.length === 0) {
            return;
        }
        lockRoot.statusText = "Doğrulanıyor…";
        lockRoot.statusTone = "info";
        if (pam.active && pam.responseRequired) {
            pam.respond(pw);
        } else {
            lockRoot.pendingPassword = pw;
            if (!pam.active) {
                pam.start();
            }
        }
    }

    function triggerFaceScan() {
        if (lockRoot.cooldownRemaining > 0 || lockRoot.unlocking) {
            return;
        }
        if (pam.active) {
            pam.abort();
        }
        lockRoot.pendingPassword = "";
        lockRoot.faceChecking = true;
        lockRoot.statusText = "BörüYüz taranıyor…";
        lockRoot.statusTone = "info";
        pam.start();
    }

    Component.onCompleted: {
        Qt.callLater(function() {
            lockRoot.triggerFaceScan();
        });
    }

    WlSessionLock {
        id: sessionLock
        locked: true

        WlSessionLockSurface {
            id: surface
            color: Theme.shellBg

            SystemClock {
                id: clock
                precision: SystemClock.Minutes
            }

            Rectangle {
                anchors.fill: parent
                color: Theme.shellBg
                border.width: 0

                // Top-right minimal capsule status bar (battery + layout + power)
                Rectangle {
                    anchors.top: parent.top
                    anchors.right: parent.right
                    anchors.topMargin: 20
                    anchors.rightMargin: 24
                    height: 36
                    width: topStrip.implicitWidth + 24
                    radius: 18
                    color: Theme.sheetBg
                    border.width: 0

                    Row {
                        id: topStrip
                        anchors.centerIn: parent
                        spacing: 10

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: SystemState.batteryPercent + "%" + (SystemState.acOnline ? " AC" : "")
                            font.family: Theme.fontMono
                            font.pixelSize: 12
                            font.weight: Font.Bold
                            color: SystemState.batteryPercent <= 20 && !SystemState.acOnline ? Theme.danger : Theme.textPrimary
                        }

                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 1
                            height: 14
                            color: Theme.inputBg
                            border.width: 0
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: lockRoot.kbLayout
                            font.family: Theme.fontMono
                            font.pixelSize: 11
                            font.weight: Font.Bold
                            color: Theme.textSecondary
                        }

                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            height: 24
                            width: sleepLbl.implicitWidth + 16
                            radius: 12
                            color: sleepMa.containsMouse ? Theme.surfaceSubtle : Theme.inputBg
                            border.width: 0

                            Text {
                                id: sleepLbl
                                anchors.centerIn: parent
                                text: "Uyku"
                                font.family: Theme.fontSans
                                font.pixelSize: 11
                                font.weight: Font.DemiBold
                                color: Theme.textPrimary
                            }

                            MouseArea {
                                id: sleepMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: Quickshell.execDetached(["systemctl", "suspend"])
                            }
                        }

                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            height: 24
                            width: rebLbl.implicitWidth + 16
                            radius: 12
                            color: rebMa.containsMouse ? Theme.danger : Theme.inputBg
                            border.width: 0

                            Text {
                                id: rebLbl
                                anchors.centerIn: parent
                                text: "Yeniden"
                                font.family: Theme.fontSans
                                font.pixelSize: 11
                                font.weight: Font.DemiBold
                                color: rebMa.containsMouse ? Theme.accentContrast : Theme.danger
                            }

                            MouseArea {
                                id: rebMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: Quickshell.execDetached(["systemctl", "reboot"])
                            }
                        }
                    }
                }

                // Centered Oxygen Labs v2.0 floating lock card (20px radius, 0px border)
                Rectangle {
                    id: lockCard
                    width: 420
                    height: cardCol.implicitHeight + 56
                    radius: Theme.radiusSheet
                    color: Theme.sheetBg
                    border.width: 0
                    anchors.verticalCenter: parent.verticalCenter
                    x: Math.round((parent.width - width) / 2) + shakeOffset

                    property real shakeOffset: 0

                    Connections {
                        target: lockRoot
                        function onShakeSeqChanged() {
                            shakeAnim.restart();
                        }
                    }

                    SequentialAnimation {
                        id: shakeAnim
                        NumberAnimation { target: lockCard; property: "shakeOffset"; to: -12; duration: 55; easing.type: Easing.OutQuad }
                        NumberAnimation { target: lockCard; property: "shakeOffset"; to: 12; duration: 65; easing.type: Easing.OutQuad }
                        NumberAnimation { target: lockCard; property: "shakeOffset"; to: -7; duration: 55; easing.type: Easing.OutQuad }
                        NumberAnimation { target: lockCard; property: "shakeOffset"; to: 4; duration: 50; easing.type: Easing.OutQuad }
                        NumberAnimation { target: lockCard; property: "shakeOffset"; to: 0; duration: 75; easing.type: Easing.OutBack }
                    }

                    Column {
                        id: cardCol
                        anchors.centerIn: parent
                        width: 356
                        spacing: 16

                        Text {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: "BÖRÜKİLİT // v2.0"
                            font.family: Theme.fontMono
                            font.pixelSize: 11
                            font.weight: Font.Bold
                            font.letterSpacing: 1.4
                            color: Theme.textSecondary
                        }

                        Text {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: Qt.formatTime(clock.date, "HH:mm")
                            font.family: Theme.fontMono
                            font.pixelSize: 64
                            font.weight: Font.Bold
                            color: Theme.textPrimary
                        }

                        Text {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: Qt.formatDate(clock.date, "dd MMMM yyyy • dddd")
                            font.family: Theme.fontSans
                            font.pixelSize: 14
                            font.weight: Font.Medium
                            color: Theme.textSecondary
                        }

                        // Live BörüYüz status capsule
                        Rectangle {
                            anchors.horizontalCenter: parent.horizontalCenter
                            height: 30
                            width: Math.min(340, faceRow.implicitWidth + 24)
                            radius: 15
                            color: Theme.inputBg
                            border.width: 0

                            Row {
                                id: faceRow
                                anchors.centerIn: parent
                                spacing: 8

                                Rectangle {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: 8
                                    height: 8
                                    radius: 4
                                    border.width: 0
                                    color: lockRoot.statusTone === "ok"
                                        ? Theme.ok
                                        : (lockRoot.statusTone === "danger"
                                            ? Theme.danger
                                            : (lockRoot.statusTone === "info" ? Theme.info : Theme.textSecondary))
                                }

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: lockRoot.statusText
                                    elide: Text.ElideRight
                                    font.family: Theme.fontMono
                                    font.pixelSize: 11
                                    font.weight: Font.DemiBold
                                    color: Theme.textPrimary
                                }
                            }
                        }

                        // Capsule password input
                        Rectangle {
                            width: parent.width
                            height: 44
                            radius: 22
                            color: Theme.inputBg
                            border.width: 0

                            TextInput {
                                id: pwInput
                                anchors.fill: parent
                                anchors.leftMargin: 18
                                anchors.rightMargin: 18
                                verticalAlignment: TextInput.AlignVCenter
                                echoMode: TextInput.Password
                                enabled: lockRoot.cooldownRemaining === 0 && !lockRoot.unlocking
                                focus: true
                                font.family: Theme.fontMono
                                font.pixelSize: 14
                                color: Theme.textPrimary
                                clip: true

                                onAccepted: {
                                    const val = pwInput.text;
                                    pwInput.text = "";
                                    lockRoot.submitPassword(val);
                                }

                                Keys.onPressed: (event) => {
                                    event.accepted = false;
                                    if (event.key === Qt.Key_CapsLock) {
                                        lockRoot.capsLockOn = !lockRoot.capsLockOn;
                                        capsSyncTimer.restart();
                                    } else {
                                        if (event.modifiers & Qt.CapsLock) {
                                            lockRoot.capsLockOn = true;
                                        }
                                        lockRoot.refreshCapsLock();
                                    }
                                }
                            }

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                anchors.left: parent.left
                                anchors.leftMargin: 18
                                visible: pwInput.text.length === 0
                                text: lockRoot.cooldownRemaining > 0
                                    ? ("Bekleyin: " + lockRoot.cooldownRemaining + " sn")
                                    : (lockRoot.currentUser.length > 0 ? lockRoot.currentUser + " parolası…" : "Parola girin…")
                                font.family: Theme.fontSans
                                font.pixelSize: 13
                                color: Theme.textSecondary
                            }
                        }

                        // Caps Lock matte warning capsule (0px borderless v2.0)
                        Rectangle {
                            id: capsWarnCapsule
                            visible: lockRoot.capsLockOn
                            anchors.horizontalCenter: parent.horizontalCenter
                            height: 28
                            width: Math.min(340, capsRow.implicitWidth + 24)
                            radius: 14
                            color: Theme.warn
                            border.width: 0

                            Row {
                                id: capsRow
                                anchors.centerIn: parent
                                spacing: 7

                                Rectangle {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: 6
                                    height: 6
                                    radius: 3
                                    border.width: 0
                                    color: Theme.accentContrast
                                }

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: "CAPS LOCK AÇIK"
                                    font.family: Theme.fontMono
                                    font.pixelSize: 11
                                    font.weight: Font.Bold
                                    font.letterSpacing: 0.6
                                    color: Theme.accentContrast
                                }
                            }
                        }

                        Row {
                            anchors.horizontalCenter: parent.horizontalCenter
                            spacing: 10

                            Rectangle {
                                width: 170
                                height: 38
                                radius: 19
                                border.width: 0
                                color: lockRoot.cooldownRemaining > 0 ? Theme.inputBg : Theme.accent
                                opacity: lockRoot.cooldownRemaining > 0 ? 0.5 : (unlockMa.pressed ? 0.85 : 1.0)

                                Text {
                                    anchors.centerIn: parent
                                    text: "Kilidi Aç"
                                    font.family: Theme.fontSans
                                    font.pixelSize: 13
                                    font.weight: Font.Bold
                                    color: lockRoot.cooldownRemaining > 0 ? Theme.textSecondary : Theme.accentContrast
                                }

                                MouseArea {
                                    id: unlockMa
                                    anchors.fill: parent
                                    cursorShape: lockRoot.cooldownRemaining > 0 ? Qt.ForbiddenCursor : Qt.PointingHandCursor
                                    enabled: lockRoot.cooldownRemaining === 0 && !lockRoot.unlocking
                                    onClicked: {
                                        const val = pwInput.text;
                                        pwInput.text = "";
                                        lockRoot.submitPassword(val);
                                    }
                                }
                            }

                            Rectangle {
                                width: 150
                                height: 38
                                radius: 19
                                border.width: 0
                                color: scanMa.containsMouse ? Theme.surfaceSubtle : Theme.inputBg

                                Text {
                                    anchors.centerIn: parent
                                    text: "BörüYüz Tara"
                                    font.family: Theme.fontSans
                                    font.pixelSize: 12
                                    font.weight: Font.DemiBold
                                    color: Theme.textPrimary
                                }

                                MouseArea {
                                    id: scanMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    enabled: lockRoot.cooldownRemaining === 0 && !lockRoot.unlocking
                                    onClicked: lockRoot.triggerFaceScan()
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
