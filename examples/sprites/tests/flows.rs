//! Flow tests for colour sprites and lines: the scene carries `Sprite` / `Line` commands (atlas frames
//! already pointed at their atlas), `Spin` turns one sprite through `describe` / `perform`, and the
//! pixels of the headless PNG keep the picture's own colours, at a normal, a small and a landscape size.
use rustcanvas::{DrawCmd, Insets, Rect, Runtime};
use serde_json::Value;
use sprites::Sprites;

const SIZES: [(f32, f32, Insets); 3] = [
    (
        393.0,
        852.0,
        Insets {
            top: 59.0,
            left: 0.0,
            bottom: 34.0,
            right: 0.0,
        },
    ),
    (
        320.0,
        480.0,
        Insets {
            top: 20.0,
            left: 0.0,
            bottom: 0.0,
            right: 0.0,
        },
    ),
    (
        852.0,
        393.0,
        Insets {
            top: 0.0,
            left: 59.0,
            bottom: 21.0,
            right: 59.0,
        },
    ),
];

fn at(w: f32, h: f32, i: Insets) -> Runtime<Sprites> {
    let mut rt = Runtime::<Sprites>::new("");
    rt.resize(w, h, i);
    rt.frame();
    rt
}

fn ls(rt: &mut Runtime<Sprites>) -> Value {
    serde_json::from_str(&rt.describe()).unwrap()
}

fn sprites(rt: &mut Runtime<Sprites>) -> Vec<DrawCmd> {
    rt.frame()
        .cmds
        .into_iter()
        .filter(|c| matches!(c, DrawCmd::Sprite { .. }))
        .collect()
}

#[test]
fn the_scene_has_sprites_lines_and_a_template_image_at_every_size() {
    for (w, h, i) in SIZES {
        let mut rt = at(w, h, i);
        let cmds = rt.frame().cmds;
        let count = |f: fn(&DrawCmd) -> bool| cmds.iter().filter(|c| f(c)).count();
        assert_eq!(count(|c| matches!(c, DrawCmd::Image { .. })), 1, "{w}x{h}");
        assert_eq!(count(|c| matches!(c, DrawCmd::Sprite { .. })), 9, "{w}x{h}");
        assert_eq!(count(|c| matches!(c, DrawCmd::Line { .. })), 2, "{w}x{h}");
        assert_eq!(count(|c| matches!(c, DrawCmd::Path { .. })), 2, "{w}x{h}");
        let view = Rect::new(0.0, 0.0, w, h);
        for c in &cmds {
            if let Some(r) = c.bounds() {
                // Rotated and cropped sprites may poke a few points out of their card, never out of the screen.
                assert!(
                    r.x >= -1.0 && r.right() <= view.right() + 1.0,
                    "{c:?} sticks out of {w}x{h}"
                );
            }
        }
        let spin = ls(&mut rt)["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == "Spin")
            .cloned()
            .expect("Spin is on screen");
        assert!(spin["rect"].is_array(), "{w}x{h}");
    }
}

#[test]
fn spin_turns_one_sprite_a_quarter_turn_each_time() {
    let mut rt = at(393.0, 852.0, SIZES[0].2);
    let rot = |rt: &mut Runtime<Sprites>| -> f32 {
        let spin = sprites(rt)
            .into_iter()
            .filter_map(|c| match c {
                DrawCmd::Sprite { rot, name, .. } if name == "hero" && rot != 0.0 => Some(rot),
                _ => None,
            })
            .collect::<Vec<_>>();
        // The fixed "rot 45" and "rot 90" cells are always there; the spinning one is the third.
        spin.get(2).copied().unwrap_or(0.0)
    };
    assert_eq!(rot(&mut rt), 0.0, "not spun yet");
    for turn in 1..=3u32 {
        let r: Value = serde_json::from_str(&rt.perform("Spin")).unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(ls(&mut rt)["state"]["turns"], turn);
        let want = turn as f32 * std::f32::consts::FRAC_PI_2;
        assert!((rot(&mut rt) - want).abs() < 1e-4, "turn {turn}");
    }
    rt.perform("Spin");
    assert_eq!(
        ls(&mut rt)["state"]["turns"],
        0,
        "four turns come back around"
    );
}

#[test]
fn atlas_frames_are_pointed_at_their_atlas_and_cropped_to_the_frame() {
    let mut rt = at(393.0, 852.0, SIZES[0].2);
    let frames: Vec<(String, Option<[f32; 4]>)> = sprites(&mut rt)
        .into_iter()
        .filter_map(|c| match c {
            DrawCmd::Sprite { name, src, .. } if name == "gems" => Some((name, src)),
            _ => None,
        })
        .collect();
    assert_eq!(
        frames.iter().map(|f| f.1).collect::<Vec<_>>(),
        [Some([0.0, 0.0, 32.0, 32.0]), Some([32.0, 0.0, 32.0, 32.0])],
        "gem_red and gem_blue become the atlas plus their frame rect"
    );
}

#[test]
fn the_png_keeps_the_pictures_own_colours() {
    let mut rt = at(393.0, 852.0, SIZES[0].2);
    let hero: Vec<(f32, f32, f32, f32)> = sprites(&mut rt)
        .into_iter()
        .filter_map(|c| match c {
            DrawCmd::Sprite {
                name,
                x,
                y,
                w,
                h,
                src: None,
                rot,
                flip_x: false,
                tint: 0xFFFF_FFFF,
                ..
            } if name == "hero" && rot == 0.0 => Some((x, y, w, h)),
            _ => None,
        })
        .collect();
    let (x, y, w, h) = hero[0];
    let img = rt.screenshot(2.0).unwrap();
    let at = |fx: f32, fy: f32| img.pixel(((x + w * fx) * 2.0) as u32, ((y + h * fy) * 2.0) as u32);
    assert_eq!(at(0.1, 0.5), [250, 200, 40, 255], "yellow body");
    assert_eq!(at(0.25, 0.8), [40, 170, 70, 255], "green quadrant");
    assert_eq!(at(0.75, 0.8), [40, 90, 220, 255], "blue quadrant");
    // The template image next to it only has its alpha: one flat colour, none of those.
    let img_cmd = rt
        .frame()
        .cmds
        .into_iter()
        .find_map(|c| match c {
            DrawCmd::Image { x, y, w, h, .. } => Some((x, y, w, h)),
            _ => None,
        })
        .unwrap();
    let flat = img.pixel(
        ((img_cmd.0 + img_cmd.2 * 0.25) * 2.0) as u32,
        ((img_cmd.1 + img_cmd.3 * 0.8) * 2.0) as u32,
    );
    assert_ne!(flat, [40, 170, 70, 255], "ui.image paints a silhouette");
}
