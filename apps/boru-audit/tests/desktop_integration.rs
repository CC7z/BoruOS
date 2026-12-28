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

fn library_command(dir: &TempMulticallDir) -> Command {
    let mut cmd = Command::new(dir.link_applet("boru-apps", "boru-store-suite"));
    let root = dir.path();
    cmd.env("PATH", root)
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root)
        .env("XDG_DATA_HOME", root)
        .env("XDG_CACHE_HOME", root)
        .env("BORU_WIN_ROOT", root)
        .env("BORU_VAULTS_DIR", root.join("vaults"))
        .env("BORU_APPS_LIBRARY", root.join("library.json"))
        .env("BORU_APPS_USAGE", root.join("usage.json"));
    cmd
}

#[test]
fn apps_discovers_android_packages_and_previews_the_selected_one() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempMulticallDir::new("android-library");
    let helper = dir.path().join("waydroid");
    fs::write(
        &helper,
        r#"#!/bin/sh
if [ "$*" != "app list" ]; then
    echo "$*" > "$HOME/unexpected-action"
    exit 1
fi
printf 'Name: Notlar\npackageName: org.example.notes\nName: Saat\npackageName: org.example.clock\n'
"#,
    )
    .unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();

    let list = preview(library_command(&dir).args(["list", "--source", "android", "--json"]));
    let list: Value = serde_json::from_str(&list).unwrap();
    assert_eq!(list["count"], 2);
    let plan =
        preview(library_command(&dir).args(["launch", "android:org.example.clock", "--dry-run"]));
    let plan: Value = serde_json::from_str(&plan).unwrap();
    assert_eq!(plan["name"], "Saat");
    assert_eq!(
        plan["argv"],
        json!(["waydroid", "app", "launch", "org.example.clock"])
    );
    assert!(!dir.path().join("unexpected-action").exists());
    assert!(!dir.path().join("usage.json").exists());
}

#[test]
fn apps_windows_plan_round_trips_through_boru_win() {
    let dir = TempMulticallDir::new("win-library");
    let prefix = dir.path().join("Windows Apps");
    let exe = prefix.join("drive_c/Program Files/Example/Example App.exe");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, []).unwrap();
    let record = json!([{
        "slug":"sample", "product_name":"Example App",
        "primary_executable":exe, "prefix":prefix
    }]);
    fs::write(dir.path().join("installed.json"), record.to_string()).unwrap();

    let preview_json =
        preview(library_command(&dir).args(["launch", "boruwin:sample", "--dry-run"]));
    let plan: Value = serde_json::from_str(&preview_json).unwrap();
    let argv: Vec<String> = serde_json::from_value(plan["argv"].clone()).unwrap();
    assert_eq!(argv[0], "boru-win");
    let launcher = dir.link_applet("boru-win", "boru-core");
    let result = preview(
        Command::new(launcher)
            .env("PATH", dir.path())
            .args(&argv[1..])
            .arg("--dry-run"),
    );
    let result: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(
        result["command"],
        json!(["umu-run", exe.canonicalize().unwrap()])
    );
    assert_eq!(result["prefix"], json!(prefix.canonicalize().unwrap()));
    assert_eq!(result["dry_run"], true);
    assert!(!dir.path().join("usage.json").exists());
}

#[test]
fn iso_launchers_resolve_against_the_staged_binary_layout() {
    use boru_audit::{
        all_multicall_mappings, discover_desktop_files, require_rust_binary, RUST_BINARIES,
    };
    use std::os::unix::fs::symlink;

    let dir = TempMulticallDir::new("iso-launchers");
    for binary in RUST_BINARIES {
        dir.link(&require_rust_binary(binary), binary);
    }
    for (applet, target) in all_multicall_mappings() {
        let entry = dir.path().join(applet);
        symlink(target, &entry).unwrap();
        let output = Command::new(&entry).arg("--help").output().unwrap();
        assert!(output.status.success(), "{applet}: {output:?}");
        assert!(
            !output.stdout.is_empty() || !output.stderr.is_empty(),
            "{applet}"
        );
    }
    let mut checked = 0;
    for file in discover_desktop_files() {
        let desktop = read_text(&file);
        for exec in desktop
            .lines()
            .filter_map(|l| l.strip_prefix("Exec=/usr/local/bin/"))
        {
            let name = exec.split_whitespace().next().unwrap();
            let entry = dir.path().join(name);
            assert!(entry.is_file(), "{}: {name} missing", file.display());
            checked += 1;
        }
    }
    assert!(checked >= 27, "only {checked} desktop actions checked");
}

#[test]
fn shell_routes_overlays_and_keeps_services_out_of_the_app_grid() {
    let shortcuts = read_text(&wayfire_dir().join("wayfire.ini"));
    for binding in [
        "binding_otag = <super> KEY_A",
        "command_otag = boru-apps",
        "binding_kesit = KEY_PRINT",
        "command_kesit = boru-kesit",
    ] {
        assert!(shortcuts.lines().any(|l| l == binding), "{binding}");
    }
    for (id, name) in [
        ("files", "Dizin"),
        ("ayar", "Kurultay"),
        ("apps", "Otağ"),
        ("kurtgozu", "Görü"),
    ] {
        let entry = read_text(&boru_audit::apps_desktop_dir().join(format!("boru-{id}.desktop")));
        assert!(entry.lines().any(|l| l == format!("Name={name}")));
    }
    for id in ["archive", "apps", "kesit", "kur"] {
        let entry = read_text(&boru_audit::apps_desktop_dir().join(format!("boru-{id}.desktop")));
        assert!(entry.lines().any(|l| l == "NoDisplay=true"));
    }
}

#[test]
fn archive_actions_round_trip_and_refuse_conflicting_destinations() {
    let dir = TempMulticallDir::new("archive-actions");
    let source = dir.path().join("photo 1.txt");
    let packed = dir.path().join("photo 1.txt.zip");
    fs::write(&source, "original").unwrap();
    let run = |op: &str, p: &std::path::Path| {
        Command::new(boru_audit::require_rust_binary("boru-archive"))
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .arg(op)
            .arg(p)
            .output()
            .unwrap()
    };
    let result = run("--pack", &source);
    assert!(result.status.success(), "{result:?}");
    fs::write(&source, "changed").unwrap();
    assert!(!run("--pack", &source).status.success());
    let result = run("--unpack", &packed);
    assert!(result.status.success(), "{result:?}");
    let target = dir.path().join("photo 1.txt (çıkarılan)/photo 1.txt");
    assert_eq!(fs::read_to_string(&target).unwrap(), "original");
    assert!(!run("--unpack", &packed).status.success());
    assert_eq!(fs::read_to_string(&source).unwrap(), "changed");
}

#[test]
fn mykey_refuses_redirection_before_creating_a_secret() {
    let dir = TempMulticallDir::new("private-key");
    let result = Command::new(dir.link_applet("boru", "boru-core"))
        .env("XDG_CONFIG_HOME", dir.path())
        .arg("mykey")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert!(!dir.path().join("boru-os/boru.key").exists());
}

#[test]
fn hidden_native_app_is_filtered_even_with_a_warm_search_cache() {
    let dir = TempMulticallDir::new("otag-search");
    let root = dir.path();
    let mut cmd = Command::new(dir.link_applet("boru-launcher-index", "boru-core"));
    cmd.env("BORU_APPS_DIRS", root)
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root)
        .env("XDG_CACHE_HOME", root)
        .args(["query", "UniqueViewer"]);
    fs::write(
        root.join("test.desktop"),
        "[Desktop Entry]\nType=Application\nName=UniqueViewer\nExec=/bin/true\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("boru-os")).unwrap();
    let count = |c: &mut Command| {
        serde_json::from_str::<Value>(&preview(c)).unwrap()["apps"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(count(&mut cmd), 1);
    fs::write(root.join("boru-os/otag.json"), r#"{"ids":["native:test"]}"#).unwrap();
    assert_eq!(count(&mut cmd), 0);
}
