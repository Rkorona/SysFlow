use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Map};

use sysflow_core::error::Error;
use sysflow_core::module::Module;
use sysflow_core::sysfs::Sysfs;

use super::*;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sysflow-app-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &std::path::Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn empty_root_marks_app_module_unsupported() {
    let root = temp("empty");
    let module = AppModule::new(Sysfs::new(&root));
    assert!(!module.probe().supported);
    assert!(!module.in_snapshot());
    assert!(module.schema().items.is_empty());
}

#[test]
fn module_is_verb_only_and_refuses_apply() {
    let root = temp("verb-only");
    write(&root, "system/bin/pm", "");
    write(&root, "system/bin/cmd", "");
    write(&root, "system/bin/dumpsys", "");
    let module = AppModule::new(Sysfs::new(&root));

    let caps = module.probe();
    assert!(caps.supported);
    assert!(caps.features.contains(&"list".to_string()));
    assert!(caps.features.contains(&"detail".to_string()));
    assert!(caps.features.contains(&"disable".to_string()));
    assert!(caps.features.contains(&"protection".to_string()));
    assert!(!module.in_snapshot());
    assert!(module.schema().items.is_empty());
    assert_eq!(module.collect(None).unwrap(), json!({}));

    let err = module.apply(&Map::new()).unwrap_err();
    assert_eq!(err.code, sysflow_core::error::ErrorCode::Unsupported);
}

#[test]
fn probe_collects_package_list_commands_and_capabilities() {
    let root = temp("probe");
    write(&root, "system/bin/pm", "");
    write(&root, "system/bin/cmd", "");
    write(&root, "system/bin/dumpsys", "");
    write(&root, "system/bin/settings", "");
    write(&root, "system/bin/du", "");
    write(
        &root,
        "data/system/packages.list",
        "com.android.settings 1000 0 /data/user/0/com.android.settings platform:privapp 0 0\n\
         com.example.app 10123 0 /data/user/0/com.example.app default:targetSdkVersion=35 none 0 0\n",
    );

    let runner = |_exe: &str, args: &[&str], _timeout: Duration| -> sysflow_core::Result<String> {
        match args {
            ["package", "list", "packages", "-f", "-U", "--user", "0"] => Ok(
                "package:/system/priv-app/Settings/Settings.apk=com.android.settings uid:1000\n\
                 package:/data/app/base.apk=com.example.app uid:10123\n"
                    .into(),
            ),
            ["package", "list", "packages", "-d"] => Ok("package:com.bloat.app\n".into()),
            ["package", "com.android.settings"] => {
                Ok("  versionCode=35 minSdk=35 targetSdk=35\n  versionName=15\n".into())
            }
            ["path", "com.android.settings"] => {
                Ok("package:/system/priv-app/Settings/Settings.apk\n".into())
            }
            ["-s", "/data/user/0/com.android.settings"] => {
                Ok("1024\t/data/user/0/com.android.settings\n".into())
            }
            ["package", "resolve-activity", "--brief", "-a", "android.intent.action.MAIN", "-c", "android.intent.category.HOME"] => {
                Ok("priority=0\ncom.sec.android.app.launcher/.Launcher\n".into())
            }
            ["get", "secure", "default_input_method"] => {
                Ok("com.google.android.inputmethod.latin/.LatinIME\n".into())
            }
            ["package", "help"] => Ok("disable-user\nhide\nuninstall\ninstall-existing\n".into()),
            _ => Err(Error::io(format!("unexpected args: {args:?}"))),
        }
    };

    let value = probe::run_with(&Sysfs::new(&root), &runner);
    assert_eq!(value["packages_list_lines"], json!(2));
    assert_eq!(value["list_count"], json!(2));
    assert_eq!(value["list_source"], json!("cmd package"));
    assert_eq!(value["supports"]["hide"], json!(true));
    assert_eq!(value["supports"]["suspend"], json!(false));
    assert_eq!(value["supports"]["uninstall_user"], json!(true));
    assert_eq!(value["supports"]["install_existing"], json!(true));
    assert_eq!(
        value["launcher"],
        json!("com.sec.android.app.launcher/.Launcher")
    );
    assert_eq!(
        value["ime"],
        json!("com.google.android.inputmethod.latin/.LatinIME")
    );
    assert!(value["notes"].as_array().unwrap().is_empty());
}

#[test]
fn app_list_filters_sorts_and_caches() {
    use std::cell::Cell;

    let root = temp("list");
    let state_dir = root.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    write(&root, "system/bin/cmd", "");
    write(
        &root,
        "system/priv-app/Settings/Settings.apk",
        &"x".repeat(4096),
    );
    write(&root, "data/app/base.apk", &"y".repeat(2048));
    write(
        &root,
        "data/system/packages.list",
        "com.android.settings 1000 0 /data/user_de/0/com.android.settings platform 0 37 1 @system\n\
         com.example.app 10123 0 /data/user/0/com.example.app default 0 120 1 com.android.vending\n",
    );

    let calls = Cell::new(0u32);
    let runner = |_exe: &str, args: &[&str], _timeout: Duration| -> sysflow_core::Result<String> {
        calls.set(calls.get() + 1);
        match args {
            ["package", "list", "packages", "-f", "-U", "--user", "0"] => Ok(
                "package:/system/priv-app/Settings/Settings.apk=com.android.settings uid:1000\n\
                 package:/data/app/base.apk=com.example.app uid:10123\n"
                    .into(),
            ),
            ["package", "list", "packages", "-d", "--user", "0"] => {
                Ok("package:com.example.app\n".into())
            }
            _ => Err(Error::io(format!("unexpected: {args:?}"))),
        }
    };

    let sysfs = Sysfs::new(&root);
    let first = inventory::run_with(
        &sysfs,
        Some(&state_dir),
        &runner,
        &inventory::ListOptions {
            filter: inventory::Filter::User,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(first["cached"], json!(false));
    assert_eq!(first["count"], json!(1));
    assert_eq!(first["packages"][0]["package"], json!("com.example.app"));
    assert_eq!(first["packages"][0]["disabled"], json!(true));
    assert_eq!(first["packages"][0]["apk_kb"], json!(2));
    assert_eq!(calls.get(), 2);

    // Second call hits 60s cache (0 external calls).
    let second = inventory::run_with(
        &sysfs,
        Some(&state_dir),
        &runner,
        &inventory::ListOptions::default(),
    )
    .unwrap();
    assert_eq!(second["cached"], json!(true));
    assert_eq!(second["count"], json!(2));
    assert_eq!(calls.get(), 2);
}

#[test]
fn app_get_parses_dumpsys_du_and_protection_gates() {
    let root = temp("get");
    let state_dir = root.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    write(&root, "system/bin/cmd", "");
    write(&root, "system/bin/dumpsys", "");
    write(&root, "system/bin/settings", "");
    write(&root, "system/bin/du", "");
    write(&root, "data/app/base.apk", &"a".repeat(3072));
    write(
        &root,
        "data/system/packages.list",
        "com.example.app 10123 0 /data/user/0/com.example.app default 0 42 1 com.android.vending\n",
    );

    let runner = |_exe: &str, args: &[&str], _timeout: Duration| -> sysflow_core::Result<String> {
        match args {
            ["package", "path", "--user", "0", "com.example.app"] => {
                Ok("package:/data/app/base.apk\n".into())
            }
            ["package", "com.example.app"] => Ok("  versionCode=42 minSdk=26 targetSdk=35\n\
                 versionName=2.1.0\n\
                 installerPackageName=com.android.vending\n\
                 firstInstallTime=2026-01-01 00:00:00\n\
                 lastUpdateTime=2026-02-01 00:00:00\n\
                 pkgFlags=[ HAS_CODE ALLOW_CLEAR_USER_DATA ]\n\
                 User 0: installed=true hidden=false suspended=false stopped=true enabled=2\n\
                 requested permissions:\n\
                   android.permission.INTERNET\n\
                 runtime permissions:\n\
                   android.permission.CAMERA: granted=true\n\
                   android.permission.READ_SMS: granted=false\n"
                .into()),
            ["-s", "/data/user/0/com.example.app"] => {
                Ok("2048\t/data/user/0/com.example.app\n".into())
            }
            ["package", "resolve-activity", "--brief", "-a", "android.intent.action.MAIN", "-c", "android.intent.category.HOME"] => {
                Ok("priority=0\ncom.sec.android.app.launcher/.Launcher\n".into())
            }
            ["get", "secure", "default_input_method"] => {
                Ok("com.google.android.inputmethod.latin/.LatinIME\n".into())
            }
            _ => Err(Error::io(format!("unexpected: {args:?}"))),
        }
    };

    let sysfs = Sysfs::new(&root);
    let info = detail::get_with(&sysfs, Some(&state_dir), &runner, "com.example.app", 0).unwrap();
    assert_eq!(info["version"], json!("2.1.0"));
    assert_eq!(info["version_code"], json!(42));
    assert_eq!(info["target_sdk"], json!(35));
    assert_eq!(info["apk_kb"], json!(3));
    assert_eq!(info["data_kb"], json!(2048));
    assert_eq!(info["disabled"], json!(true));
    assert_eq!(info["stopped"], json!(true));
    assert_eq!(info["protection"]["protected"], json!(false));
    assert_eq!(
        info["permissions"]["granted"],
        json!(["android.permission.CAMERA"])
    );

    // Protecting the package marks it user-protected (non-bypassable even with force).
    state::protect(Some(&state_dir), "com.example.app", true);
    let protected_info =
        detail::get_with(&sysfs, Some(&state_dir), &runner, "com.example.app", 0).unwrap();
    assert_eq!(protected_info["protection"]["protected"], json!(true));
    assert_eq!(
        protected_info["protection"]["reason"],
        json!("user protected")
    );
    assert_eq!(protected_info["protection"]["needs_force"], json!(false));
}
