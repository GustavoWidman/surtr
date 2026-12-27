//! Text, drawn from the outlines that `fonts/bake.py` makes.

use alloc::{vec, vec::Vec};

use super::canvas::{Canvas, Color};

/// The outlines are in this many units to the size of the font.
const UNITS: i32 = 1000;
/// Positions are in this many parts of a pixel.
pub(super) const ONE: i32 = 256;
/// The rows that each row of pixels is sampled in. Across, the coverage is exact.
const SAMPLES: i32 = 16;

const HEAD: usize = 10;
const CHARACTER: usize = 12;
const PAIR: usize = 4;

/// The font for text.
pub static REGULAR: Font = Font(include_bytes!("../../fonts/regular.font"));
/// The font for names.
pub static MEDIUM: Font = Font(include_bytes!("../../fonts/medium.font"));
/// The font for command lines, in which all characters are equally wide.
pub static MONO: Font = Font(include_bytes!("../../fonts/mono.font"));

/// A font made by `fonts/bake.py`, which describes the format.
pub struct Font(&'static [u8]);

struct Glyph {
    width: i32,
    outline: usize,
}

impl Font {
    fn half(&self, at: usize) -> i32 {
        i32::from(i16::from_le_bytes([self.0[at], self.0[at + 1]]))
    }

    fn count(&self, at: usize) -> usize {
        usize::from(u16::from_le_bytes([self.0[at], self.0[at + 1]]))
    }

    fn word(&self, at: usize) -> u32 {
        u32::from_le_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
    }

    /// The height of a small x, in pixels at `size`.
    pub fn x_height(&self, size: i32) -> i32 {
        self.half(4) * size / UNITS
    }

    fn glyph(&self, character: char) -> Glyph {
        self.find(character).or_else(|| self.find('\u{fffd}')).or_else(|| self.find('?')).unwrap_or(
            // No character has an outline here, so it's a space.
            Glyph { width: UNITS / 2, outline: usize::MAX },
        )
    }

    fn find(&self, character: char) -> Option<Glyph> {
        let (characters, pairs) = (self.count(6), self.count(8));
        let index = search(characters, |index| {
            self.word(HEAD + index * CHARACTER).cmp(&u32::from(character))
        })?;
        let at = HEAD + index * CHARACTER;
        let outlines = HEAD + characters * CHARACTER + pairs * PAIR;
        Some(Glyph {
            width: self.count(at + 4) as i32,
            outline: outlines + self.word(at + 8) as usize,
        })
    }

    /// How much closer together or further apart than usual two characters stand.
    fn kerning(&self, left: char, right: char) -> i32 {
        let (Ok(left), Ok(right)) = (u8::try_from(left), u8::try_from(right)) else {
            return 0;
        };
        let pairs = HEAD + self.count(6) * CHARACTER;
        search(self.count(8), |index| {
            let at = pairs + index * PAIR;
            (self.0[at], self.0[at + 1]).cmp(&(left, right))
        })
        .map_or(0, |index| self.half(pairs + index * PAIR + 2))
    }

    /// The width of `text`, in parts of a pixel.
    fn advance(&self, text: &str, size: i32) -> i32 {
        let mut width = 0i64;
        let mut last = None;
        for character in text.chars() {
            width += i64::from(self.glyph(character).width);
            width += last.map_or(0, |last| i64::from(self.kerning(last, character)));
            last = Some(character);
        }
        let width = width * i64::from(size * ONE) / i64::from(UNITS);
        width.try_into().unwrap_or(i32::MAX - ONE)
    }

    /// The width of `text` in pixels, rounded up.
    pub fn width(&self, text: &str, size: i32) -> i32 {
        (self.advance(text, size) + ONE - 1) / ONE
    }

    /// The longest start of `text` that fits in `width` pixels with an ellipsis behind it, and
    /// whether it needs that.
    pub fn fit<'a>(&self, text: &'a str, size: i32, width: i32) -> (&'a str, bool) {
        if self.width(text, size) <= width {
            return (text, false);
        }
        let room = width - self.width("…", size);
        let fits = |&end: &usize| self.width(text[..end].trim_end(), size) <= room;
        let end = text.char_indices().map(|(at, _)| at).take_while(fits).last().unwrap_or(0);
        (text[..end].trim_end(), true)
    }

    /// Draws `text` with its left end at `x` and its baseline at `y`. Gives back where it ends.
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        text: &str,
        size: i32,
        x: i32,
        y: i32,
        color: Color,
    ) -> i32 {
        let mut pen = x * ONE;
        let mut last = None;
        for character in text.chars() {
            let glyph = self.glyph(character);
            pen += last.map_or(0, |last| self.kerning(last, character)) * size * ONE / UNITS;
            if let Some(outline) = self.0.get(glyph.outline..) {
                Shape::read(outline, size, pen, y * ONE).fill(canvas, color);
            }
            pen += glyph.width * size * ONE / UNITS;
            last = Some(character);
        }
        (pen + ONE - 1) / ONE
    }
}

fn search(count: usize, compare: impl Fn(usize) -> core::cmp::Ordering) -> Option<usize> {
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = (low + high) / 2;
        match compare(middle) {
            core::cmp::Ordering::Less => low = middle + 1,
            core::cmp::Ordering::Equal => return Some(middle),
            core::cmp::Ordering::Greater => high = middle,
        }
    }
    None
}

type Point = (i32, i32);

/// Closed lines, in parts of a pixel. What they go around is filled.
#[derive(Default)]
pub(super) struct Shape {
    lines: Vec<(Point, Point)>,
}

impl Shape {
    fn read(outline: &[u8], size: i32, x: i32, y: i32) -> Shape {
        let mut bytes = outline.iter().copied();
        let mut byte = move || bytes.next().unwrap_or(0);
        let mut shape = Shape::default();
        let place =
            |point: Point| (x + point.0 * size * ONE / UNITS, y - point.1 * size * ONE / UNITS);
        for _ in 0..byte() {
            let mut last = (0, 0);
            let points: Vec<(Point, bool)> = (0..byte())
                .map(|_| {
                    let (across, up) = (number(&mut byte), number(&mut byte));
                    last = (last.0 + (across >> 1), last.1 + up);
                    (place(last), across & 1 == 1)
                })
                .collect();
            shape.contour(&points);
        }
        shape
    }

    /// Adds a contour as TrueType has it. Between two control points is one on the curve.
    fn contour(&mut self, points: &[(Point, bool)]) {
        let Some(&(last, last_on)) = points.last() else { return };
        let (first, first_on) = points[0];
        let start = match (first_on, last_on) {
            (true, _) => first,
            (_, true) => last,
            _ => middle(first, last),
        };
        let mut at = start;
        let mut control = None;
        for &(point, on) in points.iter().skip(usize::from(first_on)) {
            match (control, on) {
                (None, true) => self.line(&mut at, point),
                (None, false) => control = Some(point),
                (Some(bend), true) => {
                    self.curve(&mut at, bend, point);
                    control = None;
                }
                (Some(bend), false) => {
                    self.curve(&mut at, bend, middle(bend, point));
                    control = Some(point);
                }
            }
        }
        match control {
            Some(bend) => self.curve(&mut at, bend, start),
            None => self.line(&mut at, start),
        }
    }

    pub(super) fn line(&mut self, at: &mut Point, to: Point) {
        self.lines.push((*at, to));
        *at = to;
    }

    pub(super) fn curve(&mut self, at: &mut Point, bend: Point, to: Point) {
        let from = *at;
        // How far the curve gets from a straight line decides how many of them it takes.
        let off = (from.0 - 2 * bend.0 + to.0).abs().max((from.1 - 2 * bend.1 + to.1).abs());
        let steps = (off / 32).isqrt() + 1;
        for step in 1..=steps {
            let (a, b) = (steps - step, step);
            let mix = |from: i32, bend: i32, to: i32| {
                (from * a * a + 2 * bend * a * b + to * b * b) / (steps * steps)
            };
            self.line(at, (mix(from.0, bend.0, to.0), mix(from.1, bend.1, to.1)));
        }
    }

    pub(super) fn fill(&self, canvas: &mut Canvas, color: Color) {
        let points = || self.lines.iter().map(|&(from, _)| from);
        let (Some(left), Some(right)) =
            (points().map(|point| point.0).min(), points().map(|point| point.0).max())
        else {
            return;
        };
        let top = points().map(|point| point.1).min().unwrap_or(0).div_euclid(ONE);
        let bottom = points().map(|point| point.1).max().unwrap_or(0).div_euclid(ONE) + 1;
        let left = left.div_euclid(ONE);
        let width = (right.div_euclid(ONE) + 2 - left) as usize;

        // Each line changes how much of the pixels to its right is covered. Their sum from the
        // left is the coverage.
        let mut changes = vec![0i32; width * (bottom - top) as usize];
        for &(from, to) in &self.lines {
            let (upper, lower, winding) =
                if from.1 < to.1 { (from, to, 1) } else { (to, from, -1) };
            let height = lower.1 - upper.1;
            if height == 0 {
                continue;
            }
            const STEP: i32 = ONE / SAMPLES;
            let first = (upper.1 - STEP / 2 + STEP - 1).div_euclid(STEP);
            let end = (lower.1 - STEP / 2 + STEP - 1).div_euclid(STEP);
            for sample in first..end {
                let y = sample * STEP + STEP / 2;
                let along = i64::from(lower.0 - upper.0) * i64::from(y - upper.1);
                let x = upper.0 + (along / i64::from(height)) as i32 - left * ONE;
                let row = (sample.div_euclid(SAMPLES) - top) as usize * width;
                let (pixel, part) = ((x / ONE) as usize, x % ONE);
                changes[row + pixel] += winding * (ONE - part);
                changes[row + pixel + 1] += winding * part;
            }
        }
        for (y, changes) in (top..bottom).zip(changes.chunks_exact(width)) {
            let mut covered = 0;
            for (x, change) in (left..).zip(changes) {
                covered += change;
                let coverage = (covered.abs() / SAMPLES).min(ONE);
                canvas.blend(x, y, color, coverage as u32);
            }
        }
    }
}

fn middle(a: Point, b: Point) -> Point {
    ((a.0 + b.0) / 2, (a.1 + b.1) / 2)
}

fn number(byte: &mut impl FnMut() -> u8) -> i32 {
    let mut value = 0;
    for shift in [0, 7, 14, 21] {
        let next = byte();
        value |= i32::from(next & 0x7f) << shift;
        if next & 0x80 == 0 {
            break;
        }
    }
    (value >> 1) ^ -(value & 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character of every font, at a small and a huge size.
    #[test]
    fn draws_every_character_within_its_canvas() {
        for font in [&REGULAR, &MEDIUM, &MONO] {
            for index in 0..font.count(6) {
                let code = font.word(HEAD + index * CHARACTER);
                let text = alloc::string::String::from(char::from_u32(code).unwrap());
                for size in [9, 300] {
                    let mut canvas = Canvas::new(40, 40);
                    font.draw(&mut canvas, &text, size, 10, 30, Color(0xffffff));
                }
            }
        }
    }

    #[test]
    fn covers_as_much_as_the_shape_does() {
        let mut shape = Shape::default();
        let mut at = (2 * ONE + 128, 2 * ONE);
        for to in [
            (5 * ONE + 64, 2 * ONE),
            (5 * ONE + 64, 4 * ONE + 128),
            (2 * ONE + 128, 4 * ONE + 128),
            (2 * ONE + 128, 2 * ONE),
        ] {
            shape.line(&mut at, to);
        }
        let mut canvas = Canvas::new(8, 8);
        shape.fill(&mut canvas, Color(0xffffff));
        let row = |y: usize| [1, 2, 3, 4, 5, 6].map(|x| canvas.pixels()[y * 8 + x] & 0xff);
        assert_eq!(row(1), [0; 6]);
        assert_eq!(row(2), [0, 127, 255, 255, 63, 0]);
        assert_eq!(row(4), [0, 63, 127, 127, 31, 0]);
        assert_eq!(row(5), [0; 6]);
    }

    #[test]
    fn shortens_what_does_not_fit() {
        let text = "Generation 142";
        let width = REGULAR.width(text, 20);
        assert_eq!(REGULAR.fit(text, 20, width), (text, false));
        let (short, shortened) = REGULAR.fit(text, 20, width - 1);
        assert!(shortened && text.starts_with(short) && short.len() > 5);
        assert_eq!(REGULAR.fit(text, 20, 0), ("", true));
        assert!(MEDIUM.width("AV", 100) < MEDIUM.width("A", 100) + MEDIUM.width("V", 100));
        assert_eq!(REGULAR.width("\u{4e16}", 50), REGULAR.width("\u{fffd}", 50));
    }
}
