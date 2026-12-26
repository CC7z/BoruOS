pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io

Singleton {
    id: root

    property bool wayfireActive: false
    property int workspaceCount: 5
    property string focusedOutput: ""
    property var activeWsByOutput: ({})
    property var occupiedWorkspaces: []
    property var fullscreenByOutput: ({})
    property string activeTitle: "Masaüstü"
    property string activeAppId: ""
    property int eventTick: 0

    function applyStateJson(rawText) {
        const clean = String(rawText || "").trim();
        if (clean.length === 0) {
            return;
        }
        try {
            const st = JSON.parse(clean);
            root.wayfireActive = Boolean(st.wayfire_active);
            root.workspaceCount = Math.max(1, Number(st.workspace_count || 5));
            root.focusedOutput = String(st.focused_output || "");
            root.activeWsByOutput = st.active_ws_by_output || ({});
            root.occupiedWorkspaces = Array.isArray(st.occupied_workspaces) ? st.occupied_workspaces : [];
            root.fullscreenByOutput = st.fullscreen_by_output || ({});
            root.activeTitle = (st.active_title && String(st.active_title).length > 0) ? String(st.active_title) : "Masaüstü";
            root.activeAppId = String(st.active_app_id || "");
            root.eventTick += 1;
        } catch (err) {
            // Ignore transient malformed chunk
        }
    }

    Process {
        id: watchProc
        command: ["boru-wf-ipc", "watch"]
        running: true
        stdout: SplitParser {
            onRead: (line) => {
                root.applyStateJson(line);
            }
        }
        onExited: (code, status) => {
            restartTimer.restart();
        }
    }

    Timer {
        id: restartTimer
        interval: 2000
        repeat: false
        onTriggered: {
            if (!watchProc.running) {
                watchProc.running = true;
            }
        }
    }

    function runIpc(args) {
        Quickshell.execDetached(["boru-wf-ipc"].concat(args));
    }

    function focusWorkspace(wsId) {
        const clamped = Math.max(1, Math.min(root.workspaceCount, Math.round(wsId)));
        runIpc(["focus-workspace", String(clamped)]);
    }

    function activeWorkspaceIdForScreen(screen) {
        void root.eventTick;
        if (screen && screen.name && root.activeWsByOutput[screen.name] !== undefined) {
            return Number(root.activeWsByOutput[screen.name]);
        }
        if (root.focusedOutput && root.activeWsByOutput[root.focusedOutput] !== undefined) {
            return Number(root.activeWsByOutput[root.focusedOutput]);
        }
        return 1;
    }

    function workspaceHasWindows(wsId) {
        void root.eventTick;
        return root.occupiedWorkspaces.indexOf(Number(wsId)) !== -1;
    }

    function isScreenFullscreen(screen) {
        void root.eventTick;
        if (screen && screen.name && root.fullscreenByOutput[screen.name] !== undefined) {
            return Boolean(root.fullscreenByOutput[screen.name]);
        }
        return false;
    }

    function isFocusedScreen(screen) {
        void root.eventTick;
        if (!screen || !screen.name || root.focusedOutput.length === 0) {
            return true;
        }
        return screen.name === root.focusedOutput;
    }

    function activeWindowTitle() {
        void root.eventTick;
        return root.activeTitle || "Masaüstü";
    }

    function toggleOverview() {
        runIpc(["toggle-expo"]);
    }

    function toggleScale() {
        runIpc(["toggle-scale"]);
    }

    function toggleGroup() {
        toggleOverview();
    }

    function nextGroupWindow() {
        toggleScale();
    }

    function prevGroupWindow() {
        toggleScale();
    }

    function closeActiveWindow() {
        runIpc(["close-active"]);
    }

    function toggleMaximize() {
        runIpc(["toggle-maximize"]);
    }

    function minimizeActiveWindow() {
        runIpc(["minimize-active"]);
    }

    function launchDetached(argv) {
        Quickshell.execDetached(argv);
    }
}
