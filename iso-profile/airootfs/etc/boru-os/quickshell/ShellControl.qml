pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io

Singleton {
    id: control

    property bool fastTerminalOpen: false
    property string fastScreenName: ""
    property string fastInitialQuery: ""

    property bool boruDropOpen: false
    property string dropScreenName: ""
    property int dropRefreshTick: 0

    function openFastTerminal(screenName, initialQuery) {
        control.boruDropOpen = false;
        control.fastScreenName = (screenName && screenName.length > 0) ? screenName : "";
        control.fastInitialQuery = (initialQuery !== undefined && initialQuery !== null) ? String(initialQuery) : "";
        control.fastTerminalOpen = true;
    }

    function closeFastTerminal() {
        control.fastTerminalOpen = false;
        control.fastInitialQuery = "";
    }

    function toggleFastTerminal(screenName) {
        if (control.fastTerminalOpen) {
            if (screenName && screenName.length > 0 && control.fastScreenName.length > 0 && control.fastScreenName !== screenName) {
                control.fastScreenName = screenName;
            } else {
                control.closeFastTerminal();
            }
        } else {
            control.openFastTerminal(screenName, "");
        }
    }

    function openDrop(screenName) {
        control.fastTerminalOpen = false;
        control.dropScreenName = (screenName && screenName.length > 0) ? screenName : "";
        control.dropRefreshTick += 1;
        control.boruDropOpen = true;
    }

    function closeDrop() {
        control.boruDropOpen = false;
    }

    function toggleDrop(screenName) {
        if (control.boruDropOpen) {
            if (screenName && screenName.length > 0 && control.dropScreenName.length > 0 && control.dropScreenName !== screenName) {
                control.dropScreenName = screenName;
                control.dropRefreshTick += 1;
            } else {
                control.closeDrop();
            }
        } else {
            control.openDrop(screenName);
        }
    }

    function refreshDrop() {
        control.dropRefreshTick += 1;
    }

    IpcHandler {
        target: "boru"

        function toggleFastTerminal(): void {
            control.toggleFastTerminal("");
        }

        function openFastTerminal(): void {
            control.openFastTerminal("", "");
        }

        function closeFastTerminal(): void {
            control.closeFastTerminal();
        }

        function toggleDrop(): void {
            control.toggleDrop("");
        }

        function openDrop(): void {
            control.openDrop("");
        }

        function closeDrop(): void {
            control.closeDrop();
        }

        function refreshDrop(): void {
            control.refreshDrop();
        }

        function setDnd(enabled: bool): void {
            NotificationStore.setDnd(enabled);
        }

        function toggleDnd(): void {
            NotificationStore.toggleDnd();
        }

        function getDnd(): bool {
            return NotificationStore.dndEnabled;
        }

        function lock(): void {
            Quickshell.execDetached(["boru-lock"]);
        }
    }
}
