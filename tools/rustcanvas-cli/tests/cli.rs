//! Runs the real `rustcanvas` binary. No Xcode, Gradle or device needed: scaffold + usage errors only.

use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Output};

fn rustcanvas(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rustcanvas"))
        .args(args)
        .output()
        .unwrap()
}

fn json(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "stdout is not one JSON object ({e}): {}",
            String::from_utf8_lossy(&o.stdout)
        )
    })
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rustcanvas-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn new_scaffolds_a_project_with_all_placeholders_replaced() {
    let dest = tmp("new");
    let o = rustcanvas(&[
        "new",
        "my-app",
        "--bundle-id",
        "com.acme.myapp",
        "--dest",
        dest.to_str().unwrap(),
        "--no-android",
        "--json",
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v = json(&o);
    assert_eq!(
        (
            v["ok"].as_bool(),
            v["command"].as_str(),
            v["app"].as_str(),
            v["crate"].as_str()
        ),
        (Some(true), Some("new"), Some("MyApp"), Some("my_app"))
    );
    assert_eq!(v["platforms"], serde_json::json!(["ios"]));
    for f in [
        "build-ios.sh",
        "my_app/src/lib.rs",
        "my_app/tests/flows.rs",
        "ios/project.yml",
        "ios/MyApp/ContentView.swift",
    ] {
        assert!(dest.join(f).is_file(), "missing {f}");
    }
    assert!(!dest.join("android").exists());
    let leftovers = Command::new("grep")
        .args(["-rlE", "__(CRATE|APP_NAME|BUNDLE_ID|BUNDLE_PATH)__"])
        .arg(&dest)
        .output()
        .unwrap();
    assert!(
        leftovers.stdout.is_empty(),
        "placeholders left in: {}",
        String::from_utf8_lossy(&leftovers.stdout)
    );

    // a release build has no agent inbox: asking for a replay is refused before anything is built
    let o = rustcanvas(&[
        "dev",
        "ios",
        "--release",
        "--then",
        "ls",
        "--project",
        dest.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(o.status.code(), Some(2), "{}", json(&o));
    assert!(
        json(&o).to_string().contains("no agent inbox"),
        "{}",
        json(&o)
    );

    // the scaffolded project is recognised by the other commands (fails later on missing tools or targets, not on detection)
    let o = rustcanvas(&[
        "build",
        "android",
        "--project",
        dest.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        json(&o)["error"].as_str().unwrap(),
        "this project has no Android host (android/ and build-android.sh missing)"
    );
    std::fs::remove_dir_all(&dest).unwrap();
}

#[test]
fn new_refuses_a_non_empty_destination() {
    let dest = tmp("busy");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("x"), "").unwrap();
    let o = rustcanvas(&["new", "demo", "--dest", dest.to_str().unwrap(), "--json"]);
    assert_eq!(o.status.code(), Some(1));
    let v = json(&o);
    assert_eq!(v["ok"], false);
    assert!(v["log_tail"].to_string().contains("not empty"));
    std::fs::remove_dir_all(&dest).unwrap();
}

#[test]
fn usage_errors_exit_2_and_stay_machine_readable() {
    let o = rustcanvas(&["build", "windows", "--json"]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(json(&o)["exit_code"], 2);
    assert_eq!(rustcanvas(&["frobnicate"]).status.code(), Some(2));
    assert_eq!(rustcanvas(&["new"]).status.code(), Some(2));
    assert_eq!(rustcanvas(&["new", "rustcanvas"]).status.code(), Some(2));
    assert!(rustcanvas(&["dev", "--help"]).status.success());
}
