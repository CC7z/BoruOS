pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Services.Notifications
import "."

Singleton {
    id: store

    property var activeToasts: []
    property var history: []
    property int unreadCount: 0
    property bool dndEnabled: false
    property int nextSeq: 1

    NotificationServer {
        id: server
        bodySupported: true
        bodyMarkupSupported: false
        actionsSupported: true
        persistenceSupported: true

        onNotification: (notif) => {
            notif.tracked = true;
            const d = new Date();
            const hh = String(d.getHours()).padStart(2, "0");
            const mm = String(d.getMinutes()).padStart(2, "0");
            const item = {
                id: store.nextSeq++,
                appName: notif.appName && notif.appName.length > 0 ? notif.appName : "Börü OS",
                summary: notif.summary || "Bildirim",
                body: notif.body || "",
                urgency: Number(notif.urgency || 1),
                timeStr: `${hh}:${mm}`
            };

            const nextHist = [item].concat(store.history).slice(0, 40);
            store.history = nextHist;
            store.unreadCount += 1;

            if (!store.dndEnabled) {
                const nextToasts = [item].concat(store.activeToasts).slice(0, 4);
                store.activeToasts = nextToasts;
            }
        }
    }

    Timer {
        interval: 5000
        repeat: true
        running: store.activeToasts.length > 0
        onTriggered: {
            if (store.activeToasts.length > 0) {
                store.activeToasts = store.activeToasts.slice(0, store.activeToasts.length - 1);
            }
        }
    }

    function dismissToast(nid) {
        store.activeToasts = store.activeToasts.filter((it) => it.id !== nid);
    }

    function removeHistory(nid) {
        store.history = store.history.filter((it) => it.id !== nid);
    }

    function clearHistory() {
        store.history = [];
        store.activeToasts = [];
        store.unreadCount = 0;
    }

    function markAllRead() {
        store.unreadCount = 0;
    }

    function setDnd(enabled) {
        const next = Boolean(enabled);
        store.dndEnabled = next;
        if (next) {
            store.activeToasts = [];
        }
        const rtCmd = next
            ? "mkdir -p \"${XDG_RUNTIME_DIR:-/run/user/$(id -u)}\" && touch \"${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/boru-dnd\""
            : "rm -f \"${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/boru-dnd\"";
        Quickshell.execDetached(["sh", "-c", rtCmd]);
    }

    function toggleDnd() {
        store.setDnd(!store.dndEnabled);
    }

    Process {
        id: dndPollProc
        command: ["sh", "-c", "test -e \"${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/boru-dnd\" && echo 1 || echo 0"]
        stdout: StdioCollector {
            onStreamFinished: {
                const raw = (this.text || "").trim();
                if (raw === "1" || raw === "0") {
                    const want = (raw === "1");
                    if (store.dndEnabled !== want) {
                        store.dndEnabled = want;
                        if (want) {
                            store.activeToasts = [];
                        }
                    }
                }
            }
        }
    }

    Timer {
        interval: 2500
        repeat: true
        running: true
        onTriggered: {
            if (!dndPollProc.running) {
                dndPollProc.running = true;
            }
        }
    }
}
