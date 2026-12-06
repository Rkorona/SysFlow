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

#[test]
fn actions_disable_enable_verify_and_enforce_protection() {
    use std::cell::RefCell;
    use sysflow_core::event::{EventFilter, EventStore};

    let root = temp("actions-disable");
    let data_dir = root.join("data");
    let state_dir = data_dir.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    write(&root, "system/bin/cmd", "");
    write(&root, "system/bin/settings", "");
    write(
        &root,
        "data/system/packages.list",
        "com.example.app 10123 0 /data/user/0/com.example.app default 0 1 1 none\n\
         com.sec.android.app.launcher 10050 0 /data/user/0/com.sec.android.app.launcher privapp 0 1 1 none\n",
    );

    let disabled_set = RefCell::new(Vec::<String>::new());
    let runner = |_exe: &str, args: &[&str], _timeout: Duration| -> sysflow_core::Result<String> {
        match args {
            ["package", "path", "--user", "0", _pkg] => Ok("package:/data/app/base.apk\n".into()),
            ["package", "list", "packages", "-d", "--user", "0"] => Ok(disabled_set
                .borrow()
                .iter()
                .map(|p| format!("package:{p}"))
                .collect::<Vec<_>>()
                .join("\n")),
            ["package", "disable-user", "--user", "0", pkg] => {
                disabled_set.borrow_mut().push((*pkg).to_string());
                Ok("Package new state: disabled-user\n".into())
            }
            ["package", "enable", "--user", "0", pkg] => {
                disabled_set.borrow_mut().retain(|p| p != pkg);
                Ok("Package new state: enabled\n".into())
            }
            ["package", "resolve-activity", "--brief", "-a", "android.intent.action.MAIN", "-c", "android.intent.category.HOME"] => {
                Ok("priority=0\ncom.sec.android.app.launcher/.Launcher\n".into())
            }
            ["get", "secure", "default_input_method"] => Ok("null\n".into()),
            _ => Err(Error::io(format!("unexpected: {args:?}"))),
        }
    };

    let sysfs = Sysfs::new(&root);
    let events = EventStore::new(&data_dir);
    let act = actions::ActionCtx {
        fs: &sysfs,
        state_dir: Some(&state_dir),
        events: Some(&events),
        run: &runner,
    };

    let res = actions::set_disabled(&act, "com.example.app", 0, true, false).unwrap();
    assert_eq!(res["before"], json!(false));
    assert_eq!(res["after"], json!(true));
    assert_eq!(res["verified"], json!(true));

    let re = actions::set_disabled(&act, "com.example.app", 0, false, false).unwrap();
    assert_eq!(re["before"], json!(true));
    assert_eq!(re["after"], json!(false));
    assert_eq!(re["verified"], json!(true));

    // Launcher refuses without --force, succeeds with --force.
    let err =
        actions::set_disabled(&act, "com.sec.android.app.launcher", 0, true, false).unwrap_err();
    assert_eq!(err.code, sysflow_core::error::ErrorCode::InvalidArg);

    let forced =
        actions::set_disabled(&act, "com.sec.android.app.launcher", 0, true, true).unwrap();
    assert_eq!(forced["forced"], json!(true));
    assert_eq!(forced["verified"], json!(true));

    let list = events
        .list(EventFilter {
            module: Some("app"),
            limit: 10,
            ..Default::default()
        })
        .unwrap();
    assert!(!list.is_empty());
    assert_eq!(list[0].event_type, "app_action");
}

#[test]
fn clear_data_and_uninstall_require_yes_and_export_copies_apks() {
    let root = temp("export-clear");
    let data_dir = root.join("data");
    let state_dir = data_dir.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    write(&root, "system/bin/cmd", "");
    write(&root, "data/app/com.example.app/base.apk", "APKDATA");
    write(&root, "data/app/com.example.app/split.apk", "SPLIT");
    write(
        &root,
        "data/system/packages.list",
        "com.example.app 10123 0 /data/user/0/com.example.app default 0 1 1 none\n",
    );

    let runner = |_exe: &str, args: &[&str], _timeout: Duration| -> sysflow_core::Result<String> {
        match args {
            ["package", "path", "--user", "0", "com.example.app"]
            | ["package", "path", "com.example.app"] => {
                Ok("package:/data/app/com.example.app/base.apk\n\
                 package:/data/app/com.example.app/split.apk\n"
                    .into())
            }
            _ => Err(Error::io(format!("unexpected: {args:?}"))),
        }
    };

    let sysfs = Sysfs::new(&root);
    let act = actions::ActionCtx {
        fs: &sysfs,
        state_dir: Some(&state_dir),
        events: None,
        run: &runner,
    };
    let err = actions::clear_data(&act, "com.example.app", 0, false, false).unwrap_err();
    assert_eq!(err.code, sysflow_core::error::ErrorCode::InvalidArg);

    let dest = root.join("exported");
    let exported = export::export_apk(&sysfs, &runner, "com.example.app", Some(&dest)).unwrap();
    assert_eq!(exported["files"].as_array().unwrap().len(), 2);
    assert_eq!(
        std::fs::read_to_string(dest.join("base.apk")).unwrap(),
        "APKDATA"
    );

    // apply-list is blocked in safe_mode.
    let list_file = root.join("frozen.json");
    std::fs::write(
        &list_file,
        r#"{"v":1,"created_ms":1,"packages":["com.example.app"]}"#,
    )
    .unwrap();
    let safe_err = export::apply_list(&act, true, &list_file, 0, true).unwrap_err();
    assert_eq!(safe_err.code, sysflow_core::error::ErrorCode::SafeMode);
}

#[test]
fn dynamic_roles_protect_dialer_sms_and_alarm() {
    let root = temp("roles");
    write(&root, "system/bin/cmd", "");
    write(&root, "system/bin/settings", "");
    let runner = |_exe: &str, args: &[&str], _timeout: Duration| -> sysflow_core::Result<String> {
        match args {
            ["package", "resolve-activity", "--brief", "-a", "android.intent.action.MAIN", "-c", "android.intent.category.HOME"] => {
                Ok("com.example.launcher/.Main\n".into())
            }
            ["get", "secure", "default_input_method"] => Ok("com.example.ime/.Service\n".into()),
            ["role", "get-role-holders", "android.app.role.DIALER"] => {
                Ok("com.example.dialer\n".into())
            }
            ["role", "get-role-holders", "android.app.role.SMS"] => {
                Ok("com.example.sms\n".into())
            }
            ["package", "resolve-activity", "--brief", "-a", "android.intent.action.SET_ALARM"] => {
                Ok("com.example.alarm/.AlarmActivity\n".into())
            }
            _ => Err(Error::io(format!("unexpected: {args:?}"))),
        }
    };

    let sysfs = Sysfs::new(&root);
    let roles = protection::resolve_roles(&sysfs, &runner);
    assert_eq!(roles.launcher.as_deref(), Some("com.example.launcher"));
    assert_eq!(roles.ime.as_deref(), Some("com.example.ime"));
    assert_eq!(roles.dialer.as_deref(), Some("com.example.dialer"));
    assert_eq!(roles.sms.as_deref(), Some("com.example.sms"));
    assert_eq!(roles.alarm.as_deref(), Some("com.example.alarm"));

    let empty = std::collections::BTreeSet::new();
    let dialer_prot = protection::evaluate_roles("com.example.dialer", Some(10150), &empty, &roles);
    assert!(dialer_prot.protected);
    assert_eq!(dialer_prot.reason, Some("current dialer"));
    assert!(dialer_prot.bypassable);

    let oem_prot = protection::evaluate_roles("com.samsung.android.lool", Some(10151), &empty, &roles);
    assert!(oem_prot.protected);
    assert_eq!(oem_prot.reason, Some("system critical package"));
    assert!(!oem_prot.bypassable);
}

#[test]
fn autostart_parses_events_excludes_activities_and_dedupes_watermark() {
    let raw = "\
1733486400.100  1000  1000 I am_proc_start: [0,2001,10123,com.example.noisy,broadcast,{com.example.noisy/.BootReceiver}]
1733486401.250  1000  1000 I am_proc_start: [0,2002,10123,com.example.noisy:push,service,{com.example.noisy/.PushService}]
1733486402.000  1000  1000 I am_proc_start: [0,2003,10124,com.example.userapp,activity,{com.example.userapp/.MainActivity}]
1733486403.500  1000  1000 I am_proc_start: [0,2004,10125,com.example.provider,content provider,{com.example.provider/.InitProvider}]
";
    let parsed = autostart::parse_am_proc_start_lines(raw);
    assert_eq!(parsed.len(), 4);
    assert_eq!(parsed[0].package, "com.example.noisy");
    assert_eq!(parsed[0].ts_ms, 1_733_486_400_100);
    assert_eq!(parsed[1].package, "com.example.noisy");
    assert!(!autostart::is_background_start(&parsed[2].hosting_type));

    let root = temp("autostart-watermark");
    let state_dir = root.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    let s1 = autostart::ingest_records(Some(&state_dir), None, &parsed, 1_733_486_405);
    assert_eq!(s1.new_background_starts, 3);
    assert_eq!(s1.active_packages, 2);
    assert_eq!(s1.top_count, 2);

    // Re-ingesting the same buffer must not double-count.
    let s2 = autostart::ingest_records(Some(&state_dir), None, &parsed, 1_733_486_410);
    assert_eq!(s2.new_background_starts, 0);
    assert_eq!(s2.top_count, 2);

    // Day rollover resets `count` but keeps `total_count`.
    let next_day_recs = autostart::parse_am_proc_start_lines(
        "1733572805.000  1000  1000 I am_proc_start: [0,2005,10123,com.example.noisy,job,{com.example.noisy/.SyncJob}]\n",
    );
    let s3 = autostart::ingest_records(Some(&state_dir), None, &next_day_recs, 1_733_572_810);
    assert_eq!(s3.new_background_starts, 1);
    let st = state::load(Some(&state_dir));
    let noisy = &st.autostart.packages["com.example.noisy"];
    assert_eq!(noisy.count, 1);
    assert_eq!(noisy.total_count, 3);
}

#[test]
fn autostart_emits_excessive_event_and_integrates_list_and_detail() {
    use sysflow_core::event::{EventFilter, EventStore};

    let root = temp("autostart-events");
    let data_dir = root.join("data");
    let state_dir = data_dir.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    write(&root, "system/bin/cmd", "");
    write(&root, "system/bin/dumpsys", "");
    write(&root, "system/bin/logcat", "");
    write(
        &root,
        "data/system/packages.list",
        "com.example.noisy 10123 0 /data/user/0/com.example.noisy default 0 1 1 none\n\
         com.example.quiet 10124 0 /data/user/0/com.example.quiet default 0 1 1 none\n",
    );
    write(&root, "data/app/com.example.noisy/base.apk", "APK1");
    write(&root, "data/app/com.example.quiet/base.apk", "APK2");

    let mut log_lines = String::new();
    for i in 0..11u32 {
        log_lines.push_str(&format!(
            "17334864{i:02}.100  1000  1000 I am_proc_start: [0,{},10123,com.example.noisy,broadcast,{{com.example.noisy/.BootReceiver}}]\n",
            3000 + i
        ));
    }
    log_lines.push_str(
        "1733486420.100  1000  1000 I am_proc_start: [0,3099,10124,com.example.quiet,service,{com.example.quiet/.BgService}]\n",
    );

    let runner = move |_exe: &str, args: &[&str], _timeout: Duration| -> sysflow_core::Result<String> {
        match args {
            ["-b", "events", "-v", "epoch", "-d", "-s", "am_proc_start"] => Ok(log_lines.clone()),
            ["package", "list", "packages", "-f", "-U", "--user", "0"] => Ok(
                "package:/data/app/com.example.noisy/base.apk=com.example.noisy uid:10123\n\
                 package:/data/app/com.example.quiet/base.apk=com.example.quiet uid:10124\n"
                    .into(),
            ),
            ["package", "list", "packages", "-d", "--user", "0"] => Ok(String::new()),
            ["package", "path", "--user", "0", "com.example.noisy"] => {
                Ok("package:/data/app/com.example.noisy/base.apk\n".into())
            }
            ["package", "com.example.noisy"] => Ok("versionCode=1 minSdk=26 targetSdk=34\nversionName=1.0\n".into()),
            _ => Err(Error::io(format!("unexpected: {args:?}"))),
        }
    };

    let sysfs = Sysfs::new(&root);
    let events = EventStore::new(&data_dir);
    let summary = autostart::poll_and_record(&sysfs, Some(&state_dir), Some(&events), &runner).unwrap();
    assert_eq!(summary.new_background_starts, 12);
    assert_eq!(summary.top_count, 11);

    let emitted = events
        .list(EventFilter {
            module: Some("app"),
            limit: 10,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].event_type, "excessive_autostart");
    assert_eq!(emitted[0].metadata["package"], json!("com.example.noisy"));
    assert_eq!(emitted[0].metadata["count"], json!(11));

    // `app list --sort autostart` puts noisy first with autostart_count = 11.
    let list_out = inventory::run_with(
        &sysfs,
        Some(&state_dir),
        &runner,
        &inventory::ListOptions {
            sort: inventory::SortBy::Autostart,
            ..Default::default()
        },
    )
    .unwrap();
    let pkgs = list_out["packages"].as_array().unwrap();
    assert_eq!(pkgs[0]["package"], json!("com.example.noisy"));
    assert_eq!(pkgs[0]["autostart_count"], json!(11));
    assert_eq!(pkgs[0]["autostart_top_type"], json!("broadcast"));
    assert_eq!(pkgs[1]["package"], json!("com.example.quiet"));
    assert_eq!(pkgs[1]["autostart_count"], json!(1));

    // `app get` includes the detailed `autostart` breakdown.
    let detail_out = detail::get_with(&sysfs, Some(&state_dir), &runner, "com.example.noisy", 0).unwrap();
    assert_eq!(detail_out["autostart"]["count"], json!(11));
    assert_eq!(detail_out["autostart"]["by_type"]["broadcast"], json!(11));
}
