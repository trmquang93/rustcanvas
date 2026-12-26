//! The Xcode script of the game template picks the Rust profile from what the configuration is, not from its name.
//! (The Android half needs Gradle: scripts/test-template-profile.sh.)
#![cfg(unix)]

use std::path::Path;
use std::process::Command;

/// The `script: |` block of project.yml.
fn build_script() -> String {
    let yml = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../skills/rustcanvas/templates/ios/project.yml"),
    )
    .unwrap();
    let (_, after) = yml.split_once("script: |\n").unwrap();
    after
        .lines()
        .take_while(|l| l.starts_with("          "))
        .map(|l| format!("{}\n", l.trim_start()))
        .collect()
}

#[test]
fn ios_profile_follows_the_debug_definition_not_the_configuration_name() {
    let tmp = std::env::temp_dir().join(format!("rc-profile-{}", std::process::id()));
    let ios = tmp.join("ios");
    std::fs::create_dir_all(&ios).unwrap();
    let stub = tmp.join("build-ios.sh");
    std::fs::write(&stub, "#!/bin/sh\necho \"$1\"\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

    // configuration name, GCC_PREPROCESSOR_DEFINITIONS, SWIFT_ACTIVE_COMPILATION_CONDITIONS, profile
    let cases = [
        ("Debug", " DEBUG=1", "DEBUG", "dev"),
        ("Beta-Debug", "DEBUG=1 FOO=1", "", "dev"),
        ("Dev", "", "STAGING DEBUG", "dev"),
        ("Release", "", "", "release"),
        ("Staging", "", "", "release"),
        (
            "AppStore",
            "NDEBUG=1 DEBUG=0",
            "NODEBUG DEBUG_MENU",
            "release",
        ),
    ];
    let script = build_script();
    let got: Vec<_> = cases
        .iter()
        .map(|(config, gcc, swift, _)| {
            let out = Command::new("sh")
                .args(["-c", &script])
                .env("SRCROOT", &ios)
                .env("CONFIGURATION", config)
                .env("GCC_PREPROCESSOR_DEFINITIONS", gcc)
                .env("SWIFT_ACTIVE_COMPILATION_CONDITIONS", swift)
                .output()
                .unwrap();
            assert!(out.status.success(), "{config}: {out:?}");
            (
                *config,
                String::from_utf8(out.stdout).unwrap().trim().to_string(),
            )
        })
        .collect();
    std::fs::remove_dir_all(&tmp).unwrap();
    let want: Vec<_> = cases.iter().map(|c| (c.0, c.3.to_string())).collect();
    assert_eq!(got, want);
}
