pragma Singleton

import QtQuick
import Quickshell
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

    function toggleDnd() {
        store.dndEnabled = !store.dndEnabled;
        if (store.dndEnabled) {
            store.activeToasts = [];
        }
    }
}
