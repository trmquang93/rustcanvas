//! Colour art: one 64x64 picture drawn eight ways (as a template image, then with `ui.sprite` whole, turned,
//! flipped, cropped, half transparent and as an atlas frame), plus `ui.line` and `ui.path`. The app the sprite device
//! evidence is taken from. No platform code at all.
use rustcanvas::{
    App, AtlasAsset, ButtonKind, Cx, Env, ImageAsset, PathOpts, Rect, SpriteOpts, Ui,
};
use serde_json::{json, Value};
use std::f32::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Turns the "spinning" sprite a quarter turn.
    Spin,
}

pub struct Sprites {
    /// Quarter turns the last cell was spun.
    turns: u32,
}

const HERO: &[u8] = include_bytes!("art/hero.png");
const ATLAS: &[u8] = include_bytes!("art/atlas.png");
const CELL: f32 = 80.0;

impl App for Sprites {
    type Action = Action;

    fn new(_env: &Env) -> Self {
        Sprites { turns: 0 }
    }

    fn images() -> Vec<ImageAsset> {
        vec![ImageAsset {
            name: "hero".into(),
            png: HERO.to_vec(),
        }]
    }

    fn atlases() -> Vec<AtlasAsset> {
        vec![AtlasAsset {
            name: "gems".into(),
            png: ATLAS.to_vec(),
            frames: vec![
                ("gem_red".into(), [0, 0, 32, 32]),
                ("gem_blue".into(), [32, 0, 32, 32]),
            ],
        }]
    }

    fn view(&self, ui: &mut Ui<Action>) {
        let (card, text) = (ui.theme.card, ui.theme.text);
        let area = ui.safe.inset(16.0);
        ui.label(
            "Sprites",
            Rect::new(area.x, area.y, area.w, 32.0),
            24.0,
            true,
        );
        let cols = ((area.w / (CELL + 8.0)) as usize).max(1);
        let opts = |f: fn(&mut SpriteOpts)| {
            let mut o = SpriteOpts::default();
            f(&mut o);
            o
        };
        let spin = self.turns as f32 * FRAC_PI_2;
        let cells: [(&str, Option<SpriteOpts>); 8] = [
            ("image", None),
            ("sprite", Some(SpriteOpts::default())),
            ("rot 45", Some(opts(|o| o.rot = FRAC_PI_2 / 2.0))),
            ("rot 90", Some(opts(|o| o.rot = FRAC_PI_2))),
            ("flip_x", Some(opts(|o| o.flip_x = true))),
            (
                "src crop",
                Some(opts(|o| o.src = Some([34.0, 36.0, 24.0, 24.0]))),
            ),
            ("tint 50%", Some(opts(|o| o.tint = Some(0x80FF_FFFF)))),
            ("spin", Some(opts(|o| o.rot = 0.0))),
        ];
        for (i, (label, o)) in cells.iter().enumerate() {
            let (col, row) = (i % cols, i / cols);
            let cell = Rect::new(
                area.x + col as f32 * (CELL + 8.0),
                area.y + 44.0 + row as f32 * (CELL + 36.0),
                CELL,
                CELL + 28.0,
            );
            ui.fill(cell, 10.0, card);
            let pic = Rect::new(cell.x + 8.0, cell.y + 4.0, CELL - 16.0, CELL - 16.0);
            match o {
                None => ui.image("hero", pic, text),
                Some(o) if *label == "spin" => {
                    ui.sprite_with("hero", pic, SpriteOpts { rot: spin, ..*o })
                }
                Some(o) => ui.sprite_with("hero", pic, *o),
            }
            ui.muted(
                label,
                Rect::new(cell.x, cell.bottom() - 28.0, cell.w, 24.0),
                13.0,
            );
        }
        let rows = cells.len().div_ceil(cols) as f32;
        let y = area.y + 44.0 + rows * (CELL + 36.0);
        // Atlas frames (one decode of gems.png), drawn by name.
        ui.sprite("gem_red", Rect::new(area.x, y, 48.0, 48.0));
        ui.sprite_with(
            "gem_blue",
            Rect::new(area.x + 56.0, y, 48.0, 48.0),
            SpriteOpts {
                flip_x: true,
                rot: 0.3,
                ..SpriteOpts::default()
            },
        );
        // A bow string and an aim line, round caps.
        let (a, b) = ((area.x + 130.0, y + 40.0), (area.x + 220.0, y + 6.0));
        ui.line(a, b, 8.0, 0xFFD0_3030);
        ui.line(b, (b.0 + 30.0, b.1 + 30.0), 4.0, 0xFF30_60D0);
        // A hill (filled and outlined) and a hand-drawn stroke over it, one command each.
        let hill = [(256.0, 34.0), (264.0, 12.0), (274.0, 22.0), (284.0, 34.0)];
        let at = |p: &[(f32, f32)]| -> Vec<(f32, f32)> {
            p.iter().map(|p| (area.x + p.0, y + p.1)).collect()
        };
        ui.path(
            &at(&hill),
            PathOpts {
                closed: true,
                fill: 0xFF92_400E,
                stroke: 0xFF17_1717,
                width: 2.0,
            },
        );
        ui.path(
            &at(&[(256.0, 8.0), (264.0, 3.0), (274.0, 10.0), (284.0, 4.0)]),
            PathOpts {
                stroke: 0x8030_60D0,
                width: 5.0,
                ..PathOpts::default()
            },
        );
        ui.button(
            Rect::new(area.x, y + 64.0, area.w, 48.0),
            "Spin",
            ButtonKind::Primary,
            Action::Spin,
        );
    }

    fn update(&mut self, action: Action, _cx: &mut Cx) {
        match action {
            Action::Spin => self.turns = (self.turns + 1) % 4,
        }
    }

    fn action_id(a: &Action) -> String {
        match a {
            Action::Spin => "Spin".into(),
        }
    }

    fn parse_action(id: &str) -> Option<Action> {
        id.trim()
            .eq_ignore_ascii_case("spin")
            .then_some(Action::Spin)
    }

    fn state(&self) -> Value {
        json!({ "turns": self.turns })
    }
}

rustcanvas::host!(Sprites);
