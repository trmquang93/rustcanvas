//! Selectable painted text (opt-in, `Runtime::set_native_text`): a long press on a block the app marked with
//! `Ui::selectable_since` hands the block to the host, which shows the same lines in a real platform text view, so
//! the selection, the handles, the loupe and the edit menu are the system's own. Only what was painted is in it.

use crate::draw::{split_mono, Argb, DrawCmd};
use crate::geom::Rect;

/// One painted piece of a block, placed by its left edge.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub size: f32,
    pub bold: bool,
    pub mono: bool,
    pub color: Argb,
    /// The visual line, counted from the top of the block.
    pub line: u32,
    /// What stands between the run before and this one in copied text ("" for the first).
    pub join: String,
}

/// The block being selected in, for the host's text view (points).
#[derive(Clone, Debug, PartialEq)]
pub struct NativeText {
    pub id: String,
    pub rect: Rect,
    /// The part of `rect` on screen (scroll areas cut it).
    pub visible: Rect,
    /// In reading order: by line, then left to right.
    pub runs: Vec<TextRun>,
    /// Where the long press was, from the top left of `rect`: the word there starts out selected.
    pub at: (f32, f32),
    /// The selection colour.
    pub accent: Argb,
}

/// A block as `view()` marked it.
#[derive(Clone, Debug)]
pub(crate) struct TextSlot {
    pub id: String,
    pub rect: Rect,
    pub visible: Rect,
    pub runs: Vec<TextRun>,
    pub accent: Argb,
    /// The commands the block painted: its text among them is left out while the host shows it.
    pub cmds: std::ops::Range<usize>,
}

/// What `source` has between `a` and `b` where they stand next to each other in it, spacing and markup only.
/// Looked up pair by pair: the painting order is not the order of the text (a table is painted column by column).
fn between<'a>(source: &'a str, a: &str, b: &str) -> Option<&'a str> {
    source.match_indices(a).find_map(|(at, _)| {
        let rest = &source[at + a.len()..];
        let gap = &rest[..rest.find(b)?];
        (!gap.contains(char::is_alphanumeric)).then_some(gap)
    })
}

/// The text runs painted by `cmds`, in reading order. `source` is the text the block was made from (it may hold
/// markup and line breaks the painting does not): it tells a wrapped line from a new one.
pub(crate) fn runs(cmds: &[DrawCmd], source: &str) -> Vec<TextRun> {
    let mut found: Vec<TextRun> = Vec::new();
    // the clips the block opens itself (a table that scrolls sideways); what is around it is `visible`
    let mut clips: Vec<Rect> = Vec::new();
    for c in cmds {
        match c {
            DrawCmd::PushClip { x, y, w, h } => {
                let r = Rect::new(*x, *y, *w, *h);
                clips.push(match clips.last() {
                    Some(c) => r.intersect(c).unwrap_or_default(),
                    None => r,
                });
            }
            DrawCmd::PopClip => {
                clips.pop();
            }
            _ => {}
        }
        let DrawCmd::Text {
            text,
            x,
            y,
            w,
            h,
            size,
            bold,
            color,
            align,
        } = c
        else {
            continue;
        };
        let (mono, text) = split_mono(text);
        if text.trim().is_empty() {
            continue;
        }
        let measure = |s: &str| {
            if mono {
                crate::text::measure_code(s, *size, *bold)
            } else {
                crate::text::measure(s, *size, *bold)
            }
        };
        let mut wide = measure(text);
        let mut left = match align {
            crate::draw::TextAlign::Left => *x,
            crate::draw::TextAlign::Center => x + (w - wide) / 2.0,
            crate::draw::TextAlign::Right => x + w - wide,
        };
        let mut text = text;
        if let Some(clip) = clips.last() {
            if !clip.contains(clip.x, y + h / 2.0) {
                continue;
            }
            // only the characters that show: the view cannot cut a glyph in half
            while left + 1.0 < clip.x {
                let Some(c) = text.chars().next() else { break };
                left += measure(&text[..c.len_utf8()]);
                text = &text[c.len_utf8()..];
            }
            while !text.is_empty() && left + measure(text) > clip.x + clip.w + 1.0 {
                let last = text.chars().next_back().map_or(0, char::len_utf8);
                text = &text[..text.len() - last];
            }
            if text.trim().is_empty() {
                continue;
            }
            wide = measure(text);
        }
        found.push(TextRun {
            text: text.to_string(),
            x: left,
            y: *y,
            w: wide,
            h: *h,
            size: *size,
            bold: *bold,
            mono,
            color: *color,
            line: 0,
            join: String::new(),
        });
    }
    // lines: runs whose boxes mostly overlap share one
    found.sort_by(|a, b| (a.y + a.h / 2.0).total_cmp(&(b.y + b.h / 2.0)));
    let mut line = 0;
    let mut middle = None::<f32>;
    for run in &mut found {
        let mid = run.y + run.h / 2.0;
        if middle.is_some_and(|m| mid - m > run.h / 2.0) {
            line += 1;
            middle = Some(mid);
        }
        middle = middle.or(Some(mid));
        run.line = line;
    }
    found.sort_by(|a, b| a.line.cmp(&b.line).then(a.x.total_cmp(&b.x)));
    for i in 1..found.len() {
        let (before, run) = (&found[i - 1], &found[i]);
        // by their words next to each other: markup may sit inside a run
        let gap = match (
            before.text.split_whitespace().last(),
            run.text.split_whitespace().next(),
        ) {
            (Some(a), Some(b)) => between(source, a, b),
            _ => None,
        };
        let join = if before.line == run.line {
            let space = run.x - (before.x + before.w);
            if gap.is_some_and(|g| g.contains('|')) || space > run.size * 2.0 {
                "\t"
            } else if space < 1.5 {
                ""
            } else {
                " "
            }
            .to_string()
        } else {
            match gap {
                Some(g) if g.contains('\n') => "\n".repeat(g.matches('\n').count().min(2)),
                // a word cut to fit, or a wrapped line
                Some("") => String::new(),
                Some(_) => " ".to_string(),
                None => "\n".to_string(),
            }
        };
        found[i].join = join;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_clip_of_the_block_hides_is_not_in_it() {
        let text = |s: &str, x: f32| DrawCmd::Text {
            text: s.into(),
            x,
            y: 0.0,
            w: 400.0,
            h: 20.0,
            size: 16.0,
            bold: false,
            color: 0xff000000,
            align: crate::draw::TextAlign::Left,
        };
        // a table that shows 80 points of its width
        let cmds = [
            DrawCmd::PushClip {
                x: 0.0,
                y: 0.0,
                w: 80.0,
                h: 20.0,
            },
            text("cell", 0.0),
            text("a much longer cell that runs out", 40.0),
            text("off screen", 200.0),
            DrawCmd::PopClip,
        ];
        let got = runs(&cmds, "");
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[1].x + got[1].w <= 81.0, "{got:?}");
    }
    #[test]
    fn copy_follows_the_text_not_the_painting_order() {
        let word = |s: &str, x: f32, y: f32| DrawCmd::Text {
            text: s.into(),
            x,
            y,
            w: 0.0,
            h: 20.0,
            size: 16.0,
            bold: false,
            color: 0xff000000,
            align: crate::draw::TextAlign::Left,
        };
        let wide = |s: &str| crate::text::measure(s, 16.0, false) + 4.0;
        // a table painted column by column, then a sentence that wraps
        let cmds = [
            word("a", 0.0, 0.0),
            word("it", 0.0, 30.0),
            word("b", 100.0, 0.0),
            word("is", 100.0, 30.0),
            word("goes", 0.0, 60.0),
            word("by", wide("goes"), 60.0),
            word("itself.", 0.0, 90.0),
        ];
        let got: String = runs(&cmds, "| a | b |\n| it | is |\n\ngoes by itself.")
            .iter()
            .map(|r| format!("{}{}", r.join, r.text))
            .collect();
        assert_eq!(got, "a\tb\nit\tis\n\ngoes by itself.");
    }
}
