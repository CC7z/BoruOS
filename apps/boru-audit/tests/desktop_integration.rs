//! Exercise the actual multicall launchers without opening a browser, running
//! Windows programs or writing to a user's profile.
use boru_audit::{gecko_dir, qs_dir, read_text, wayfire_dir, TempMulticallDir};
use serde_json::{json, Value};
use std::fs;
use std::process::Command;

fn browser(dir: &TempMulticallDir) -> Command {
    let mut cmd = Command::new(dir.link_applet("boru-web", "boru-core"));
    cmd.env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_RUNTIME_DIR", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .env("BORU_GECKO_TEMPLATE", gecko_dir())
        .arg("--dry-run");
    cmd
}

fn preview(cmd: &mut Command) -> String {
    let output = cmd.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn web_links_reuse_a_running_profile() {
    let dir = TempMulticallDir::new("web-tab");
    let mut cmd = browser(&dir);
    cmd.args(["--profile", "work", "example.org"]);
    let first = preview(&mut cmd);
    assert!(first.contains("--new-instance"));
    assert!(first.contains("--new-tab https://example.org"));
    let profile = dir.path().join("boru-os/gecko-app-work");
    fs::write(profile.join(".parentlock"), "").unwrap();
    let next = preview(&mut cmd);
    assert!(next.contains("--new-tab https://example.org"));
    assert!(!next.contains("--new-instance"));
    assert!(!next.contains("--no-remote"));
}

#[test]
fn web_explicit_window_and_isolation_do_not_share_a_profile() {
    let dir = TempMulticallDir::new("web-window");
    let window = preview(browser(&dir).args(["--new-window", "example.org"]));
    assert!(window.contains("--new-window https://example.org"));
    let isolated = preview(browser(&dir).arg("--isolated"));
    assert!(isolated.contains("boru-web-isolated-"));
    assert!(isolated.contains("--no-remote --new-instance --new-window"));
    assert!(!isolated.contains("/gecko-app "));
}

#[test]
fn web_invalid_arguments_do_not_stage_profiles() {
    let dir = TempMulticallDir::new("web-invalid");
    for args in [
        &["--new-window", "--new-tab"][..],
        &["--profile", "../invalid"],
        &["--profile"],
    ] {
        let output = browser(&dir).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
    assert!(!dir.path().join("boru-os").exists());
}

#[test]
fn web_profile_tracks_both_themes_and_stages_chrome() {
    let dir = TempMulticallDir::new("web-theme");
    let root = dir.path().join("boru-os");
    fs::create_dir(&root).unwrap();
    let chrome = root.join("gecko-app/chrome");
    for mode in ["light", "dark"] {
        fs::write(root.join("theme"), mode).unwrap();
        assert!(preview(browser(&dir).arg("--new-tab")).contains("--new-tab"));
        assert!(
            read_text(&chrome.join("boru-palette.css")).contains(&format!("color-scheme: {mode}"))
        );
        assert_eq!(
            read_text(&chrome.join("userChrome.css")),
            read_text(&gecko_dir().join("chrome/userChrome.css"))
        );
    }
}

#[test]
fn windows_dry_run_preserves_arguments_and_does_not_create_prefix() {
    let dir = TempMulticallDir::new("wine");
    let win = dir.link_applet("boru-win", "boru-core");
    let exe = dir.path().join("Sample App.exe");
    fs::write(&exe, []).unwrap();
    for (backend, runner) in [("wine", "wine"), ("umu", "umu-run")] {
        let output = preview(
            Command::new(&win)
                .env("BORU_WIN_ROOT", dir.path())
                .arg("run")
                .arg(&exe)
                .args([
                    "--prefix",
                    "demo",
                    "--backend",
                    backend,
                    "--dry-run",
                    "--",
                    "/quiet",
                    "a b",
                ]),
        );
        let plan: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(plan["dry_run"], true);
        assert_eq!(plan["backend"], runner);
        assert_eq!(plan["prefix"], json!(dir.path().join("prefixes/demo")));
        assert_eq!(plan["command"][1], json!(exe.canonicalize().unwrap()));
        assert_eq!(plan["command"][2], "/quiet");
        assert_eq!(plan["command"][3], "a b");
    }
    assert!(!dir.path().join("prefixes").exists());
}

#[test]
fn windows_dry_run_rejects_missing_files_and_unsupported_backends() {
    let dir = TempMulticallDir::new("win-invalid");
    let win = dir.link_applet("boru-win", "boru-core");
    for (backend, code) in [("wine", 1), ("invalid", 2)] {
        let out = Command::new(&win)
            .arg("run")
            .arg(dir.path().join("missing.exe"))
            .args(["--backend", backend, "--dry-run"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code));
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn panels_share_screen_and_fullscreen_geometry() {
    let shell = read_text(&qs_dir().join("shell.qml"));
    let top = read_text(&qs_dir().join("TopBar.qml"));
    let left = read_text(&qs_dir().join("LeftPanel.qml"));
    for (component, source) in [("TopBar", top.as_str()), ("LeftPanel", left.as_str())] {
        let instance = shell.split_once(&format!("{component} {{")).unwrap().1;
        assert!(instance
            .split('}')
            .next()
            .unwrap()
            .contains("modelData: screenScope.modelData"));
        assert!(source.contains("screen: modelData"));
        assert!(source.contains("WayfireBridge.isScreenFullscreen(root.screen)"));
    }
    assert!(top.contains("exclusiveZone: isFullscreen ? 0 : Theme.topBarHeight"));
    assert!(left.contains(
        "margins.top: WayfireBridge.isScreenFullscreen(root.screen) ? 0 : Theme.topBarHeight"
    ));
    let shortcuts = read_text(&wayfire_dir().join("wayfire.ini"));
    assert!(shortcuts.contains("command_web = boru-web --new-tab"));
    assert!(shortcuts.contains("command_web_alt = boru-web --new-window"));
}
