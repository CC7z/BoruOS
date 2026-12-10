pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Hyprland

Singleton {
    id: root

    property int eventTick: 0

    function dispatchCmd(luaExpr, classicCmd) {
        if (Hyprland.usingLua) {
            Hyprland.dispatch(luaExpr);
        } else {
            Hyprland.dispatch(classicCmd);
        }
    }

    function focusWorkspace(wsId) {
        const model = Hyprland.workspaces;
        if (model && model.values) {
            for (let i = 0; i < model.values.length; i++) {
                const ws = model.values[i];
                if (ws && ws.id === wsId) {
                    ws.activate();
                    return;
                }
            }
        }
        dispatchCmd(`hl.dsp.focus({ workspace = "${wsId}" })`, `workspace ${wsId}`);
    }

    function activeWorkspaceIdForScreen(screen) {
        void root.eventTick;
        if (screen) {
            const mon = Hyprland.monitorFor(screen);
            if (mon && mon.activeWorkspace) {
                return mon.activeWorkspace.id;
            }
        }
        if (Hyprland.focusedWorkspace) {
            return Hyprland.focusedWorkspace.id;
        }
        return 1;
    }

    function workspaceHasWindows(wsId) {
        void root.eventTick;
        const model = Hyprland.workspaces;
        if (!model || !model.values) {
            return false;
        }
        for (let i = 0; i < model.values.length; i++) {
            const ws = model.values[i];
            if (ws && ws.id === wsId) {
                if (ws.toplevels && ws.toplevels.values) {
                    return ws.toplevels.values.length > 0;
                }
                if (ws.lastIpcObject && ws.lastIpcObject.windows !== undefined) {
                    return ws.lastIpcObject.windows > 0;
                }
                return true;
            }
        }
        return false;
    }

    function isScreenFullscreen(screen) {
        void root.eventTick;
        if (!screen) {
            return false;
        }
        const mon = Hyprland.monitorFor(screen);
        if (mon && mon.activeWorkspace) {
            return Boolean(mon.activeWorkspace.hasFullscreen);
        }
        return false;
    }

    function activeWindowTitle() {
        void root.eventTick;
        const tl = Hyprland.activeToplevel;
        if (tl && tl.title && tl.title.length > 0) {
            return tl.title;
        }
        return "Masaüstü";
    }

    function toggleGroup() {
        dispatchCmd("hl.dsp.group.toggle()", "togglegroup");
    }

    function nextGroupWindow() {
        dispatchCmd("hl.dsp.group.next()", "changegroupactive f");
    }

    function prevGroupWindow() {
        dispatchCmd("hl.dsp.group.prev()", "changegroupactive b");
    }

    function closeActiveWindow() {
        dispatchCmd("hl.dsp.window.close()", "killactive");
    }

    function toggleMaximize() {
        dispatchCmd(
            'hl.dsp.window.fullscreen({ mode = "maximized", action = "toggle" })',
            "fullscreen 1"
        );
    }

    function minimizeActiveWindow() {
        dispatchCmd(
            'hl.dsp.workspace.toggle_special("minimized")',
            "movetoworkspacesilent special:minimized"
        );
    }

    function launchDetached(argv) {
        Quickshell.execDetached(argv);
    }

    Connections {
        target: Hyprland
        function onRawEvent(event) {
            if (!event) {
                return;
            }
            const name = event.name || "";
            if (
                name === "fullscreen" ||
                name === "workspace" ||
                name === "workspacev2" ||
                name === "focusedmon" ||
                name === "activewindow" ||
                name === "activewindowv2" ||
                name === "openwindow" ||
                name === "closewindow" ||
                name === "movewindow" ||
                name === "togglegroup"
            ) {
                Hyprland.refreshWorkspaces();
                Hyprland.refreshToplevels();
                root.eventTick += 1;
            }
        }
    }
}
