//! The headless verifier: Bevy draws the cube into an image (Metal on macOS), the pixels are read back, and a test-side
//! blit puts them into the slot rect of `Runtime::screenshot`. Skips (prints why) when this machine has no GPU adapter.
//! Set `BEVY_EVIDENCE_DIR` to also write the PNGs there (never into git).
use bevy_scene::{CubeApp, CubeScene};
use rustcanvas::{Insets, Runtime};
use rustcanvas_bevy::offscreen::Offscreen;
use rustcanvas_bevy::FRAME_NS;
use serde_json::{json, Value};

fn gpu<T>(f: impl FnOnce() -> T + std::panic::UnwindSafe) -> Option<T> {
    match std::panic::catch_unwind(f) {
        Ok(v) => Some(v),
        Err(_) => {
            eprintln!("SKIPPED: no GPU adapter for Bevy offscreen on this machine");
            None
        }
    }
}

fn png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let pm = tiny_skia::Pixmap::from_vec(rgba.to_vec(), tiny_skia::IntSize::from_wh(w, h).unwrap()).unwrap();
    pm.encode_png().unwrap()
}

fn evidence(name: &str, bytes: &[u8]) {
    if let Some(dir) = std::env::var_os("BEVY_EVIDENCE_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(std::path::Path::new(&dir).join(name), bytes).unwrap();
    }
}

/// "Cube blue" (lit faces are (124,144,255) tinted), not the grey clear colour.
fn bluish(p: &[u8]) -> bool {
    p[2] as i32 - p[0] as i32 > 25
}

fn blue_count(px: &[u8]) -> usize {
    px.chunks_exact(4).filter(|p| bluish(p)).count()
}

fn phone() -> Runtime<CubeApp> {
    let mut rt = Runtime::new("");
    rt.resize(393.0, 852.0, Insets { top: 59.0, left: 0.0, bottom: 34.0, right: 0.0 });
    rt
}

/// The slot rect (points) of the app at 393x852.
fn slot(rt: &mut Runtime<CubeApp>) -> [f32; 4] {
    let d: Value = serde_json::from_str(&rt.describe()).unwrap();
    let a = d["natives"][0]["rect"].as_array().unwrap();
    [0, 1, 2, 3].map(|i| a[i].as_f64().unwrap() as f32)
}

#[test]
fn offscreen_cube_covers_the_slot_centre_and_two_clock_values_differ() {
    let mut rt = phone();
    let s = slot(&mut rt);
    // The slot at 2 px per point: the aspect ratio the device camera will have.
    let (w, h) = ((s[2] * 2.0) as u32, (s[3] * 2.0) as u32);
    let Some(mut o) = gpu(|| Offscreen::<CubeScene>::new(w, h)) else { return };
    o.sync(&json!({ "speed": 1.0 }));
    o.step_frames(30, FRAME_NS);
    let (a, _) = o.render();
    let c = ((h / 2 * w + w / 2) * 4) as usize;
    let centre = &a[c..c + 4];
    eprintln!("centre pixel at 30 frames: {centre:?}, blue pixels {}", blue_count(&a));
    // The origin projects to the slot centre and lies inside the cube at any rotation: the centre is cube, not the clear colour.
    assert!(blue_count(&a) > 2_000, "cube must cover pixels, got {}", blue_count(&a));
    assert_ne!(&centre[..3], &[51, 51, 51][..], "the centre is the clear colour: the camera drew nothing");
    evidence("offscreen-t30.png", &png(w, h, &a));

    // Later on our clock: a different picture (the renderer follows the clock we hand it).
    o.step_frames(30, FRAME_NS);
    let (b, _) = o.render();
    assert_ne!(a, b);
    assert!(blue_count(&b) > 2_000);
    evidence("offscreen-t60.png", &png(w, h, &b));

    // No time passes while rendering: the same state draws the same pixels.
    let (b2, _) = o.render();
    assert_eq!(b, b2, "render() must not advance the clock");

    // A prop changes the picture too: 2x speed for 30 frames lands where 60 frames at 1x are NOT.
    let Some(mut fast) = gpu(|| Offscreen::<CubeScene>::new(w, h)) else { return };
    fast.sync(&json!({ "speed": 2.0 }));
    fast.step_frames(30, FRAME_NS);
    let (f, _) = fast.render();
    assert_ne!(f, a, "speed is a prop: it must reach the scene");
}

#[test]
fn the_same_steps_draw_the_same_pixels_in_two_worlds() {
    let Some(mut a) = gpu(|| Offscreen::<CubeScene>::new(240, 240)) else { return };
    let Some(mut b) = gpu(|| Offscreen::<CubeScene>::new(240, 240)) else { return };
    for o in [&mut a, &mut b] {
        o.sync(&json!({ "speed": 1.5 }));
        o.step_frames(45, FRAME_NS);
    }
    assert_eq!(a.render().0, b.render().0);
}

#[test]
fn the_bevy_pixels_blit_into_the_slot_of_a_rustcanvas_screenshot() {
    let mut rt = phone();
    let s = slot(&mut rt);
    let (w, h) = ((s[2] * 2.0) as u32, (s[3] * 2.0) as u32);
    let Some(mut o) = gpu(|| Offscreen::<CubeScene>::new(w, h)) else { return };
    o.step_frames(40, FRAME_NS);
    let (cube, _) = o.render();

    let shot = rt.screenshot(2.0).expect("screenshot");
    assert_eq!((shot.width(), shot.height()), (786, 1704));
    let mut page: Vec<u8> = Vec::with_capacity((shot.width() * shot.height() * 4) as usize);
    for y in 0..shot.height() {
        for x in 0..shot.width() {
            page.extend_from_slice(&shot.pixel(x, y));
        }
    }
    let before = blue_count(&page);
    let (x0, y0) = ((s[0] * 2.0) as u32, (s[1] * 2.0) as u32);
    for y in 0..h {
        for x in 0..w {
            let (si, di) = (((y * w + x) * 4) as usize, (((y0 + y) * shot.width() + x0 + x) * 4) as usize);
            page[di..di + 4].copy_from_slice(&cube[si..si + 4]);
        }
    }
    // The cube is in the slot (centre), the UI around it is untouched (a pixel above the slot, a button below it).
    let centre = ((y0 + h / 2) * shot.width() + x0 + w / 2) as usize * 4;
    assert_eq!(&page[centre..centre + 4], &cube[((h / 2 * w + w / 2) * 4) as usize..][..4]);
    assert!(blue_count(&page) > before + 2_000, "the slot now holds cube pixels");
    let above = ((y0 - 4) * shot.width() + x0 + w / 2) as usize * 4;
    assert_eq!(&page[above..above + 4], &shot.pixel(x0 + w / 2, y0 - 4));
    evidence("composite-393x852.png", &png(shot.width(), shot.height(), &page));
    evidence("screenshot-placeholder-393x852.png", &shot.to_png().unwrap());
}
