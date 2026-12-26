//! `rustcanvas dev`: rebuild, reinstall and relaunch in a running simulator / emulator / device.
//!
//! This is NOT hot reload: the Rust core is linked into the app binary, so new code needs a new install and a
//! relaunch (app state resets unless the app persists it). `--then` replays agent commands after launch to get
//! back to a state and returns the replies.

use crate::agent::{self, Target};
use crate::args::Args;
use crate::build::{self, Opts, Platform};
use crate::fail::{Done, Fail};
use crate::proc::{capture, cmd, Steps};
use crate::project::Project;
use serde_json::{json, Value};
use std::time::Duration;

pub const USAGE: &str = "\
rustcanvas dev [ios|android] [--device ID] [--then \"<commands>\"] [--release] [--timeout MS] [--project DIR] [--json]

  Rebuild + reinstall + relaunch the app (no hot reload: Rust is statically linked, so every change restarts the app).
  Platform may be omitted when the project has only one host.
  --device   simulator udid/name (booted on demand) or adb serial. Default: the ONLY booted simulator / attached
             device; with several, rustcanvas refuses to guess and lists them.
  --then     reflex commands sent through the agent inbox after launch (e.g. \"do Tab:Settings; ls\"); replies are returned.
             Debug builds only (not with --release).
  --timeout  ms to wait for the --then reply (default 8000).";

pub fn run(tokens: &[String]) -> Result<Done, Fail> {
    let a = Args::parse(
        tokens,
        &["device", "then", "timeout", "project"],
        &["release"],
    )?;
    let p = Project::find(a.value("project"))?;
    let platform =
        match a.pos.as_slice() {
            [x] => Platform::parse(x)?,
            [] => match p.platforms().as_slice() {
                ["ios"] => Platform::Ios,
                ["android"] => Platform::Android,
                _ => return Err(Fail::usage(
                    "project has both hosts: say `rustcanvas dev ios` or `rustcanvas dev android`",
                )),
            },
            _ => return Err(Fail::usage("expected at most one platform")),
        };
    let timeout = a
        .value("timeout")
        .map(|t| {
            t.parse::<u64>()
                .map_err(|_| Fail::usage("--timeout needs milliseconds"))
        })
        .transpose()?
        .unwrap_or(8000);
    if a.flag("release") && a.value("then").is_some() {
        return Err(Fail::usage(
            "--then needs a debug build: release builds have no agent inbox",
        ));
    }
    let o = Opts {
        release: a.flag("release"),
        device: false,
        team: None,
    };
    let mut steps = Steps::default();

    // Resolve the device first so a wrong target fails before a minute of compiling.
    let (target, device) = match platform {
        Platform::Ios => {
            let udid = ios_device(a.value("device"))?;
            (Target::Ios { udid: udid.clone() }, udid)
        }
        Platform::Android => {
            let serial = android_device(a.value("device"))?;
            (
                Target::Android {
                    serial: serial.clone(),
                },
                serial,
            )
        }
    };
    let artifact = build::build(&p, platform, &o, &mut steps)?;
    let bundle = match platform {
        Platform::Android => p.android_id(),
        Platform::Ios => &p.bundle_id,
    };
    let pid = match &target {
        Target::Ios { udid } => {
            let _ = capture(cmd("xcrun").args(["simctl", "terminate", udid, bundle]));
            let mut c = cmd("xcrun");
            c.args(["simctl", "install", udid]).arg(&artifact);
            steps.run("simctl install", c)?;
            let mut c = cmd("xcrun");
            c.args([
                "simctl",
                "launch",
                "--terminate-running-process",
                udid,
                bundle,
            ]);
            let out = steps.run("simctl launch", c)?;
            out.iter().find_map(|l| {
                l.rsplit(": ")
                    .next()
                    .and_then(|n| n.trim().parse::<u64>().ok())
            })
        }
        Target::Android { serial } => {
            let mut c = cmd("adb");
            c.args(["-s", serial, "install", "-r"]).arg(&artifact);
            steps.run("adb install", c)?;
            let _ = capture(cmd("adb").args(["-s", serial, "shell", "am", "force-stop", bundle]));
            let mut c = cmd("adb");
            c.args([
                "-s",
                serial,
                "shell",
                "am",
                "start",
                "-n",
                &format!("{bundle}/{bundle}.MainActivity"),
            ]);
            let out = steps.run("adb am start", c)?;
            if out.iter().any(|l| l.starts_with("Error")) {
                return Err(Fail::new("am start failed").step("adb am start").tail(out));
            }
            None
        }
    };
    let replies: Option<Vec<Value>> = match a.value("then") {
        Some(cmds) => Some(agent::send(
            &target,
            bundle,
            cmds,
            Duration::from_millis(timeout),
        )?),
        None => None,
    };
    let mut human = format!(
        "{} running on {device} ({} -> relaunched; state reset)",
        bundle,
        platform.name()
    );
    if let Some(r) = &replies {
        human.push('\n');
        human.push_str(
            &r.iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    Ok(Done {
        human,
        json: json!({ "platform": platform.name(), "device": device, "artifact": artifact, "bundle_id": bundle, "pid": pid,
                      "replies": replies, "steps": steps.to_json() }),
    })
}

struct Sim {
    udid: String,
    name: String,
    booted: bool,
}

fn simulators() -> Result<Vec<Sim>, Fail> {
    let out = capture(cmd("xcrun").args(["simctl", "list", "devices", "available", "-j"]))?;
    let v: Value =
        serde_json::from_str(&out).map_err(|e| Fail::new(format!("simctl list: {e}")))?;
    let mut sims = vec![];
    for list in v["devices"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        for d in list.as_array().into_iter().flatten() {
            sims.push(Sim {
                udid: d["udid"].as_str().unwrap_or_default().to_string(),
                name: d["name"].as_str().unwrap_or_default().to_string(),
                booted: d["state"] == "Booted",
            });
        }
    }
    Ok(sims)
}

/// `flag` (udid or exact name; booted on demand) or the only booted simulator.
pub fn ios_device(flag: Option<&str>) -> Result<String, Fail> {
    let sims = simulators()?;
    match flag {
        Some(f) => {
            let matches: Vec<&Sim> = sims.iter().filter(|s| s.udid == f || s.name == f).collect();
            let [s] = matches.as_slice() else {
                return Err(Fail::new(if matches.is_empty() {
                    format!("no simulator '{f}'")
                } else {
                    format!("'{f}' matches {} simulators; use the udid", matches.len())
                }));
            };
            if !s.booted {
                let mut st = Steps::default();
                st.run("simctl boot", {
                    let mut c = cmd("xcrun");
                    c.args(["simctl", "boot", &s.udid]);
                    c
                })?;
                st.run("simctl bootstatus", {
                    let mut c = cmd("xcrun");
                    c.args(["simctl", "bootstatus", &s.udid, "-b"]);
                    c
                })?;
            }
            Ok(s.udid.clone())
        }
        None => {
            let booted: Vec<&Sim> = sims.iter().filter(|s| s.booted).collect();
            match booted.as_slice() {
                [s] => Ok(s.udid.clone()),
                [] => Err(Fail::new("no booted simulator: boot one (`xcrun simctl boot <udid>`) or pass --device <udid|name>")),
                many => Err(Fail::new(format!(
                    "{} simulators are booted, pick one with --device: {}",
                    many.len(),
                    many.iter().map(|s| format!("{} ({})", s.name, s.udid)).collect::<Vec<_>>().join(", ")
                ))),
            }
        }
    }
}

/// `flag` (adb serial) or the only attached device/emulator.
pub fn android_device(flag: Option<&str>) -> Result<String, Fail> {
    let out = capture(cmd("adb").arg("devices"))?;
    let serials = parse_adb_devices(&out);
    match (flag, serials.as_slice()) {
        (Some(f), _) if serials.iter().any(|s| s == f) => Ok(f.to_string()),
        (Some(f), _) => Err(Fail::new(format!("device '{f}' is not attached (adb devices: {})", serials.join(", ")))),
        (None, [s]) => Ok(s.clone()),
        (None, []) => Err(Fail::new("no Android device attached: start an emulator or connect a phone, or pass --device <serial>")),
        (None, many) => Err(Fail::new(format!("{} Android devices attached, pick one with --device: {}", many.len(), many.join(", ")))),
    }
}

fn parse_adb_devices(out: &str) -> Vec<String> {
    out.lines()
        .skip(1)
        .filter_map(|l| l.split_once('\t'))
        .filter(|(_, st)| st.trim() == "device")
        .map(|(s, _)| s.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_devices_output() {
        let out = "List of devices attached\nR58M\tdevice\nemulator-5554\tdevice\nbad\toffline\n\n";
        assert_eq!(parse_adb_devices(out), ["R58M", "emulator-5554"]);
    }
}
