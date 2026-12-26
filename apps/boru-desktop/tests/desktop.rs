//! No display, hardware or real user settings required.
use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn profile_launch_and_hud_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = dir.path().join("profiles.json");
    fs::write(&profiles, r#"[{"id":"test","name":"Deneme","command":"/usr/bin/printenv DXVK_FRAME_RATE WINE_FULLSCREEN_FSR","auto_turbo":false,"fps_limit":75,"fsr_enabled":true}]"#).unwrap();
    let game = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_boru-game"))
            .args(args)
            .env("XDG_CONFIG_HOME", dir.path())
            .env("BORU_GAME_PROFILES", &profiles)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    game(&["hud", "off"]);
    let status = || serde_json::from_str::<Value>(&game(&["hud", "status"])).unwrap();
    assert_eq!(status()["enabled"], false);
    assert_eq!(game(&["launch", "test"]), "75\n1\n");
    assert_eq!(
        game(&["launch", "Deneme", "--", "/usr/bin/printf", "%s", "a b"]),
        "a b"
    );
    game(&["hud", "on"]);
    assert_eq!(status()["enabled"], true);
}

#[test]
fn welcome_skips_completed_user() {
    let dir = tempfile::tempdir().unwrap();
    assert!(Command::new(env!("CARGO_BIN_EXE_boru-hosgeldin"))
        .arg("--if-first-boot")
        .env("XDG_CONFIG_HOME", dir.path())
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .status()
        .unwrap()
        .success());
}

#[test]
fn desktop_entries_match_native_launchers() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let iso = root.join("../../iso-profile/airootfs");
    let permissions = fs::read_to_string(root.join("../../iso-profile/profiledef.sh")).unwrap();
    for file in fs::read_dir(root.join("src/bin")).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        assert!(permissions.contains(&format!("[\"/usr/local/bin/{name}\"]=\"0:0:755\"")));
        if name == "boru-kopru-overlay" {
            continue;
        }
        let desktop =
            fs::read_to_string(iso.join(format!("usr/share/applications/{name}.desktop"))).unwrap();
        assert!(
            desktop.lines().any(|line| line.split_whitespace().next()
                == Some(format!("Exec=/usr/local/bin/{name}").as_str())),
            "{name}"
        );
        let id = name.trim_start_matches("boru-").replace('-', "");
        assert!(
            desktop
                .lines()
                .any(|l| l == format!("StartupWMClass=org.boruos.{id}")),
            "{name}"
        );
    }
}
