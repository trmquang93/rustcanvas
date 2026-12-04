#!/usr/bin/env python3
"""Touch latency of the todo app on an iOS device/simulator, rustcanvas vs native: one round (30 taps) per call.

  touch_ios.py todo <rustcanvas|native> --udid UDID --run N [--out bench/results] [--dd DERIVED_DATA]

XCUITest (`PerfTests.testW6Touch`) taps the Active / All filter chips 30 times with the TouchProbe compiled into
both apps (`-touchprobe 1`, see bench/native-ios/Sources/TouchProbe.swift). The probe measures, inside the app,
the time from the touch-up UIEvent's timestamp to the end of the first Core Animation commit that contains the
change, and hands the list to the test as an accessibility label; the test reports `TOUCHPROBE <impl> <ms,...>` as its failure message.
The tap loop's own timing (XCUITest, usleep) is not part of the number. Run rustcanvas and native interleaved with
`ab-touch-ios.sh` (same reason as on Android: one implementation must not get all the warm or all the hot rounds).
"""
import argparse, json, os, re, signal, statistics, subprocess, sys

CACHE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".cache")  # build output of the repo: .cache/ (see docs/testing-guide.md)

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("app", choices=["todo"]); ap.add_argument("impl", choices=["rustcanvas", "native"])
    ap.add_argument("--udid", required=True); ap.add_argument("--run", type=int, default=1)
    ap.add_argument("--out", default="bench/results"); ap.add_argument("--dd", default=None)
    a = ap.parse_args()
    sim = "-" in a.udid and len(a.udid) == 36 and a.udid.count("-") == 4
    if a.dd is None:
        a.dd = f"{CACHE}/xcode-dd/touch-ios/perf-dd" if sim else f"{CACHE}/xcode-dd/touch-ios/perf-dd-device"
    env = dict(os.environ, TEST_RUNNER_RUSTCANVAS_APP=a.app, TEST_RUNNER_RUSTCANVAS_IMPL=a.impl)
    cmd = ["xcodebuild", "test-without-building", "-project", "bench/ios-perf/PerfHarness.xcodeproj", "-scheme", "PerfHarness",
           "-destination", f"id={a.udid}", "-derivedDataPath", a.dd, "-only-testing:PerfUITests/PerfTests/testW6Touch"]
    # A run takes about 45 s; XCUITest sometimes hangs launching the app, so a run is killed after 150 s and retried
    # (only this run's process group is killed: other sessions may be running xcodebuild too).
    m, log = None, ""
    for attempt in range(3):
        p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env=env, start_new_session=True)
        try:
            log, _ = p.communicate(timeout=150)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            p.communicate()
            print(f"attempt {attempt + 1}: timed out, retrying", file=sys.stderr)
            continue
        m = re.search(r"TOUCHPROBE (\w+) ([\d.,]+|DIAG[^\n]*)", log)
        if m: break
    if not m:
        print(log[-3000:])
        sys.exit("NO TOUCHPROBE LINE (exit code 74 = the phone is in use or locked)")
    if m.group(2).startswith("DIAG"):
        sys.exit("probe recorded no samples: " + m.group(2))
    ms = [float(x) for x in m.group(2).split(",") if x]
    dev = subprocess.run(["xcrun", "simctl", "list", "devices"], capture_output=True, text=True).stdout
    name = re.search(r"([^\n(]+)\(" + a.udid + r"\)", dev)
    kind = "simulator"
    if not name:
        kind = "device"
        dev = subprocess.run(["xcrun", "devicectl", "list", "devices"], capture_output=True, text=True).stdout
        line = next((l for l in dev.splitlines() if a.udid in l), "")
        name = re.search(r".*\s{2,}([^()\s][^()]*?) \(iP\w+,\d+\)", line)
    device = (name.group(1).strip() if name else a.udid).replace(" ", "_") + "-" + kind
    s = sorted(ms)
    summ = {"median_ms": round(statistics.median(ms), 1), "mean_ms": round(statistics.mean(ms), 1), "p90_ms": s[int(0.9 * (len(s) - 1))],
            "min_ms": s[0], "max_ms": s[-1], "n": len(ms), "misses": 0}
    d = os.path.join(a.out, "runs", "ios", device)
    os.makedirs(d, exist_ok=True)
    rec = {"app": a.app, "impl": a.impl, "platform": "ios", "device": device, "workload": "W6", "run": a.run,
           "touch": {**summ, "taps": [{"latency_ms": x} for x in ms]}}
    with open(os.path.join(d, f"{a.app}-{a.impl}-W6-{a.run}.json"), "w") as f:
        json.dump(rec, f, indent=1)
    print(a.app, a.impl, "W6", a.run, json.dumps(summ))

main()
