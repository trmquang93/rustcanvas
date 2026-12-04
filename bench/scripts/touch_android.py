#!/usr/bin/env python3
"""Touch-to-pixel latency of the todo app on an Android device, rustcanvas vs native, from one screen recording.

  touch_android.py <todo|game2048> <rustcanvas|native> --run N [--taps 24] [--hold 100] [--out bench/results] [--keep DIR]
  touch_android.py --analyze clip.mp4          (re-analyse a kept recording, prints the per-tap numbers)

Method (same for both implementations, nothing is patched in the apps):
  * Developer option `pointer_location` is on. The system draws a cross-hair on the screen at DOWN and
    removes it at UP, as an ordinary view in system_server. That overlay is the reference clock: it lands
    in the same screen recording as the app, so the recording's own frame timestamps are the only clock
    (no adb or host/device clock sync, no injection jitter).
  * `input swipe x y x y HOLD` taps a filter chip (Active, then All, alternating). The recording
    (`screenrecord`, frame timestamps = when SurfaceFlinger composed the frame) is decoded; per tap
        U = frame where the cross-hair disappears (the UP event, as seen on screen)
        F = first frame where the tapped chip is drawn in the accent colour (the change, as seen on screen)
    latency = F - U in ms. Negative means the app showed the change before the overlay updated.
  * What it is: touch latency *relative to the system overlay*, in whole frames (16.7 ms), so one tap has +-1
    frame of quantisation noise and the overlay has its own jitter. Both cancel in the rustcanvas - native
    difference, which is what the limit "native + 1 frame" needs. The absolute figure is not claimed.
Each call runs `taps` taps in one recording and writes one record (a round); run rustcanvas and native
interleaved with ab-touch-android.sh.
"""
import argparse, json, os, re, statistics, subprocess, sys, time

CACHE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".cache")  # build output of the repo: .cache/ (see docs/testing-guide.md)
import numpy as np

W, H = 360, 780            # recording size (half the A20's 720x1560, so full-res px / 2)
CHIP_PX = {"active": (270, 322), "all": (60, 322)}                  # tap points, device px (top-left corner of the chip)
CHIP_RGN = {"active": (165, 185, 207, 227), "all": (165, 185, 88, 118)}  # y0, y1, x0, x1 in recording px, clear of the label
LIST_RGN = (210, 600, 0, 360)  # the cross-hair crosses this area; the apps do not change here during a tap
MARK_THRESH = 30000
TOP_THRESH = 1500
# 2048: the tapped control is the "New game" button; the change is the board redrawn (rows 228-560, the cross-hair column masked).
GAME_TAP = (360, 1205)
BOARD_RGN = (228, 560, 14, 346)
BOARD_T = 100000
LOW_RGN = (640, 730, 150, 210)  # below the button: only the cross-hair's vertical line moves here
LOW_T = 6000

def adb(*a):
    return subprocess.run(["adb", *a], capture_output=True, text=True).stdout

def decode(path):
    pts = [float(x) for x in subprocess.run(["ffprobe", "-v", "error", "-show_entries", "frame=pts_time", "-of", "csv=p=0", path],
                                            capture_output=True, text=True).stdout.split()]
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
                         capture_output=True).stdout
    fr = np.frombuffer(raw, np.uint8).reshape(-1, H, W, 3)
    return np.array(pts), fr

def analyse(path, app="todo"):
    if app == "game2048":
        return analyse_game(path)
    pts, fr = decode(path)
    y0, y1, x0, x1 = LIST_RGN
    gray = (fr[:, y0:y1, x0:x1].astype(np.int32) * [299, 587, 114]).sum(-1) // 1000
    top = fr[:, 0:16].astype(np.int32).sum(-1)
    marker = [i for i in range(1, len(fr))
              if np.abs(gray[i] - gray[i - 1]).sum() > MARK_THRESH or np.abs(top[i] - top[i - 1]).sum() > TOP_THRESH]
    def orange(j, chip):
        a, b, c, e = CHIP_RGN[chip]
        m = fr[j, a:b, c:e].reshape(-1, 3).mean(0)
        return bool(m[0] > 200 and m[2] < 130)
    # Change frames: the tapped chip turns accent. Taps alternate Active, All, so the state flips Active <-> All.
    taps, state = [], None
    for j in range(len(fr)):
        cur = "active" if orange(j, "active") else "all" if orange(j, "all") else None
        if cur and state and cur != state:
            near = [m for m in marker if -0.07 <= pts[m] - pts[j] <= 0.07 or -0.07 <= pts[j] - pts[m] <= 0.07]
            if near:
                u = min(near, key=lambda m: abs(pts[m] - pts[j]))
                taps.append({"chip": cur, "latency_ms": round(float(1000 * (pts[j] - pts[u])), 1)})
            else:
                taps.append({"chip": cur, "miss": True})
        if cur:
            state = cur
    return taps

def analyse_game(path):
    pts, fr = decode(path)
    a, b, c, e = BOARD_RGN
    g = (fr.astype(np.int32) * [299, 587, 114]).sum(-1) // 1000
    board = g[:, a:b, c:e].copy()
    board[:, :, 164 - c:196 - c] = 0  # the cross-hair's vertical line (x = 180) crosses the board
    top = fr[:, 0:16].astype(np.int32).sum(-1)
    la, lb, lc, ld = LOW_RGN
    low = g[:, la:lb, lc:ld]
    marker = [i for i in range(1, len(fr)) if np.abs(top[i] - top[i - 1]).sum() > TOP_THRESH or np.abs(low[i] - low[i - 1]).sum() > LOW_T]
    change = [i for i in range(1, len(fr)) if np.abs(board[i] - board[i - 1]).sum() > BOARD_T]
    taps, last = [], -9.0
    for j in change:
        if pts[j] - last < 0.5:  # later frames of the same move / animation
            last = pts[j]; continue
        last = pts[j]
        near = [m for m in marker if abs(pts[m] - pts[j]) <= 0.07]
        if near:
            u = min(near, key=lambda m: abs(pts[m] - pts[j]))
            taps.append({"latency_ms": round(float(1000 * (pts[j] - pts[u])), 1)})
        else:
            taps.append({"miss": True})
    return taps

def summary(taps):
    v = [t["latency_ms"] for t in taps if "latency_ms" in t]
    if not v:
        return {}
    s = sorted(v)
    return {"median_ms": round(float(statistics.median(v)), 1), "mean_ms": round(float(statistics.mean(v)), 1), "p90_ms": float(s[int(0.9 * (len(s) - 1))]),
            "min_ms": float(s[0]), "max_ms": float(s[-1]), "n": len(v), "misses": sum(1 for t in taps if t.get("miss"))}

def run(args):
    pkg = "io.github.trmquang93.rustcanvas.bench.nativeapp" if args.impl == "native" else f"io.github.trmquang93.rustcanvas.bench.{args.app}"
    adb("shell", "settings", "put", "system", "pointer_location", "1")
    try:
        adb("shell", f"am force-stop {pkg}")
        extra = "--ei rows 40" if args.app == "todo" else ("--es screen game" if args.impl == "native" else "")
        adb("shell", f"am start -W -n {pkg}/.MainActivity {extra}")
        time.sleep(2.5)
        limit = int(args.taps * 2.1 + 8)
        rec = subprocess.Popen(["adb", "shell", f"screenrecord --size {W}x{H} --bit-rate 6M --time-limit {limit} /sdcard/touch.mp4"])
        time.sleep(1.5)
        if args.app == "todo":
            ax, ay = CHIP_PX["active"]; lx, ly = CHIP_PX["all"]
            loop = f"i=0; while [ $i -lt {args.taps // 2} ]; do input swipe {ax} {ay} {ax} {ay} {args.hold}; sleep 0.7; input swipe {lx} {ly} {lx} {ly} {args.hold}; sleep 0.7; i=$((i+1)); done"
        else:
            gx, gy = GAME_TAP
            loop = f"i=0; while [ $i -lt {args.taps} ]; do input swipe {gx} {gy} {gx} {gy} {args.hold}; sleep 1.2; i=$((i+1)); done"
        adb("shell", loop)
        time.sleep(1.0)
        adb("shell", "pkill -INT screenrecord")
        rec.wait(timeout=30)
        time.sleep(0.5)
    finally:
        adb("shell", "settings", "put", "system", "pointer_location", "0")
    os.makedirs(args.keep, exist_ok=True)
    clip = os.path.join(args.keep, f"touch-{args.impl}-{args.run}.mp4")
    adb("pull", "/sdcard/touch.mp4", clip)
    taps = analyse(clip, args.app)
    s = summary(taps)
    model = adb("shell", "getprop ro.product.model").strip(); rel = adb("shell", "getprop ro.build.version.release").strip()
    kind = "emulator" if adb("get-serialno").startswith("emulator") else "device"
    device = f"{model}-{rel}-{kind}".replace(" ", "_")
    d = os.path.join(args.out, "runs", "android", device)
    os.makedirs(d, exist_ok=True)
    rec_json = {"app": args.app, "impl": args.impl, "platform": "android", "device": device, "workload": "W6", "run": args.run,
                "touch": {**s, "taps": taps}}
    with open(os.path.join(d, f"{args.app}-{args.impl}-W6-{args.run}.json"), "w") as f:
        json.dump(rec_json, f, indent=1)
    print(args.app, args.impl, "W6", args.run, json.dumps(s))

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("app", nargs="?", choices=["todo", "game2048"]); ap.add_argument("impl", nargs="?", choices=["rustcanvas", "native"])
    ap.add_argument("--run", type=int, default=1); ap.add_argument("--taps", type=int, default=24); ap.add_argument("--hold", type=int, default=100)
    ap.add_argument("--out", default="bench/results"); ap.add_argument("--keep", default=os.path.join(CACHE, "bench", "touchlat-clips"))
    ap.add_argument("--analyze"); ap.add_argument("--app-kind", default="todo", choices=["todo", "game2048"], help="with --analyze")
    args = ap.parse_args()
    if args.analyze:
        taps = analyse(args.analyze, args.app_kind)
        for t in taps: print(t)
        print(summary(taps)); return
    if not args.impl:
        ap.error("<todo|game2048> <rustcanvas|native> required")
    run(args)

main()
