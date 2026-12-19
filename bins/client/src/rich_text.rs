//! Text with the colour tags of the original scripts, broken into lines, and the slider of
//! the original scroll lists.

use bevy::prelude::*;

use crate::bitmap_font::{text_columns, BitmapText};
use crate::ui::Rect4;

/// `s_ColorTable` in `Engine/Src/Text.cpp`.
const COLORS: [(&str, [u8; 3]); 15] = [
    ("black", [0, 0, 0]),
    ("white", [255, 255, 255]),
    ("red", [255, 0, 0]),
    ("green", [0, 255, 0]),
    ("blue", [100, 100, 255]),
    ("yellow", [255, 255, 0]),
    ("pink", [255, 0, 255]),
    ("cyan", [0, 255, 255]),
    ("metal", [246, 255, 117]),
    ("wood", [0, 255, 120]),
    ("water", [78, 124, 255]),
    ("fire", [255, 90, 0]),
    ("earth", [254, 207, 179]),
    ("dblue", [120, 120, 120]),
    ("hblue", [100, 100, 255]),
];

/// Longest tag; a `<` with no `>` after it is a plain sign.
const TAG_MAX: usize = 40;

fn color_of(name: &str) -> Option<Color> {
    if let Some(hex) = name.strip_prefix("0x") {
        let v = u32::from_str_radix(hex, 16).ok()?;
        return Some(Color::srgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8));
    }
    let (_, [r, g, b]) = COLORS.iter().find(|(n, _)| *n == name)?;
    Some(Color::srgb_u8(*r, *g, *b))
}

/// One line with the colour of every character.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichLine(Vec<(char, Color)>);

impl RichLine {
    fn ended(mut line: Vec<(char, Color)>) -> Self {
        while line.last().is_some_and(|c| c.0 == ' ') {
            line.pop();
        }
        Self(line)
    }

    /// `None` colours keep those of the line.
    pub fn label(&self, size: u32, colors: Option<(Color, Color)>) -> BitmapText {
        let mut out = BitmapText { text: self.0.iter().map(|c| c.0).collect(), size, ..default() };
        if let Some((body, border)) = colors {
            (out.color, out.border) = (body, border);
            return out;
        }
        for (n, &(_, color)) in self.0.iter().enumerate() {
            if n == 0 {
                out.color = color;
            } else if self.0[n - 1].1 != color {
                out.spans.push((n, color));
            }
        }
        out
    }

    #[cfg(test)]
    pub fn text(&self) -> String {
        self.0.iter().map(|c| c.0).collect()
    }
}

/// `<color=X>` starts a colour, `<color>` goes back to `base`, `<enter>` is a new line. The
/// other tags have no picture here and are left out.
pub fn parse(raw: &str, base: Color) -> Vec<(char, Color)> {
    let raw = raw.replace("\\n", "\n").replace('\r', "");
    let mut out = Vec::with_capacity(raw.len());
    let mut color = base;
    let mut rest = raw.as_str();
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        let tag = (c == '<')
            .then(|| rest.char_indices().take(TAG_MAX).find(|(_, c)| matches!(c, '>' | '<')))
            .flatten()
            .filter(|(_, c)| *c == '>');
        let Some((end, _)) = tag else {
            out.push((c, color));
            continue;
        };
        let tag = rest[..end].trim().to_ascii_lowercase();
        rest = &rest[end + 1..];
        match tag.split_once('=') {
            Some(("color", name)) => color = color_of(name.trim()).unwrap_or(base),
            None if tag == "color" => color = base,
            None if tag == "enter" => out.push(('\n', color)),
            _ => {}
        }
    }
    out
}

/// Breaks at spaces so that no line is wider than `columns`; a longer word is cut, and
/// Chinese text breaks at any character.
pub fn wrap(chars: &[(char, Color)], columns: usize) -> Vec<RichLine> {
    let columns = columns.max(2);
    let width = |cs: &[(char, Color)]| text_columns(&cs.iter().map(|c| c.0).collect::<String>());
    let mut lines = Vec::new();
    for paragraph in chars.split(|c| c.0 == '\n') {
        let mut line: Vec<(char, Color)> = Vec::new();
        let mut used = 0;
        for word in paragraph.split_inclusive(|c| c.0 == ' ') {
            let end = word.iter().rposition(|c| c.0 != ' ').map_or(0, |i| i + 1);
            let wide = width(&word[..end]);
            if used > 0 && used + wide > columns && wide <= columns {
                lines.push(RichLine::ended(std::mem::take(&mut line)));
                used = 0;
            }
            for &c in word {
                let w = width(&[c]);
                if used + w > columns {
                    if c.0 == ' ' {
                        continue;
                    }
                    lines.push(RichLine::ended(std::mem::take(&mut line)));
                    used = 0;
                }
                line.push(c);
                used += w;
            }
        }
        lines.push(RichLine::ended(line));
    }
    lines
}

/// Vertical slider (`KWndScrollBar`): the thumb moves between `SlideBegin` and `SlideEnd`,
/// and the art draws a step button above and below.
#[derive(Clone, Copy, Debug)]
pub struct Slider {
    pub bar: Rect4,
    pub begin: f32,
    pub end: f32,
    pub thumb: Vec2,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SliderPart {
    Up,
    Down,
    Track,
}

impl Slider {
    fn travel(&self) -> f32 {
        (self.end - self.begin - self.thumb.y).max(0.0)
    }

    /// Top of the thumb for line `top` of `0..=max`.
    pub fn thumb_y(&self, top: usize, max: usize) -> f32 {
        let part = if max == 0 { 0.0 } else { top.min(max) as f32 / max as f32 };
        (self.bar.y + self.begin + self.travel() * part).round()
    }

    /// First line for a thumb whose middle is at `y`.
    pub fn top_at(&self, y: f32, max: usize) -> usize {
        let part = (y - self.bar.y - self.begin - self.thumb.y / 2.0) / self.travel().max(1.0);
        (part.clamp(0.0, 1.0) * max as f32).round() as usize
    }

    pub fn part_at(&self, p: Vec2) -> Option<SliderPart> {
        if !self.bar.contains(p) {
            return None;
        }
        let y = p.y - self.bar.y;
        Some(if y < self.begin {
            SliderPart::Up
        } else if y > self.end {
            SliderPart::Down
        } else {
            SliderPart::Track
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_tags_colour_the_text_and_the_other_tags_are_left_out() {
        let red = Color::srgb_u8(255, 0, 0);
        let chars = parse("<#>Đi tìm <color=Red>Dã Tẩu<color>, 3 < 5<enter>nhé<npc>", Color::WHITE);
        let lines = wrap(&chars, 60);
        assert_eq!(lines.iter().map(RichLine::text).collect::<Vec<_>>(), ["Đi tìm Dã Tẩu, 3 < 5", "nhé"]);
        let label = lines[0].label(14, None);
        assert_eq!((label.color, label.spans), (Color::WHITE, vec![(7, red), (13, Color::WHITE)]));
        // An unknown colour name must not hide the text.
        assert_eq!(parse("<color=Hong>a", Color::WHITE), [('a', Color::WHITE)]);
    }

    #[test]
    fn lines_break_at_spaces_and_long_words_are_cut() {
        let text = |s: &str, n| -> Vec<String> {
            wrap(&parse(s, Color::WHITE), n).iter().map(RichLine::text).collect()
        };
        assert_eq!(text("mot hai ba bon", 7), ["mot hai", "ba bon"]);
        assert_eq!(text("abcdefgh ij", 5), ["abcde", "fgh", "ij"]);
        assert_eq!(text("先去磨练磨练吧", 6), ["先去磨", "练磨练", "吧"]);
        assert_eq!(text("a\n\nb", 5), ["a", "", "b"]);
    }

    #[test]
    fn the_slider_reaches_the_first_and_the_last_line() {
        let s = Slider {
            bar: Rect4 { x: 415.0, y: 19.0, w: 14.0, h: 202.0 },
            begin: 14.0,
            end: 188.0,
            thumb: Vec2::new(13.0, 27.0),
        };
        assert_eq!((s.thumb_y(0, 9), s.thumb_y(9, 9), s.thumb_y(0, 0)), (33.0, 180.0, 33.0));
        for top in 0..=9 {
            assert_eq!(s.top_at(s.thumb_y(top, 9) + 13.5, 9), top);
        }
        assert_eq!((s.top_at(-50.0, 9), s.top_at(900.0, 9)), (0, 9));
        assert_eq!(s.part_at(Vec2::new(420.0, 25.0)), Some(SliderPart::Up));
        assert_eq!(s.part_at(Vec2::new(420.0, 215.0)), Some(SliderPart::Down));
        assert_eq!(s.part_at(Vec2::new(420.0, 100.0)), Some(SliderPart::Track));
        assert_eq!(s.part_at(Vec2::new(400.0, 100.0)), None);
    }
}
