import QtQuick
import Quickshell
import "."

ShellRoot {
    id: root

    Variants {
        model: Quickshell.screens

        delegate: Scope {
            id: screenScope
            required property var modelData

            TopBar {
                modelData: screenScope.modelData
            }

            LeftPanel {
                modelData: screenScope.modelData
            }

            FastTerminal {
                modelData: screenScope.modelData
            }

            BoruDrop {
                modelData: screenScope.modelData
            }

            NotificationPopup {
                modelData: screenScope.modelData
            }
        }
    }
}
