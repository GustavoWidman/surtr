//! The picture beside the menu: a sword in the ground, and the fire that climbs it while the
//! menu waits.

use alloc::{vec, vec::Vec};
use core::ops::Range;

use super::{
    Canvas, Color, MARKS_BOLD, MONO,
    marks::{ACROSS, Cell, DOWN, MARKS, Marks, marks},
};

/// The most that can burn.
pub const FULL: i32 = 1024;

/// What `testbed/src/bin/engrave.rs` makes.
const SWORD: &str = include_str!("../../art/sword.txt");
const COLUMNS: usize = 78;
const ROWS: usize = 80;

/// The colors of the picture, and whether their characters are bold. The first eight are those
/// that the file of the sword names.
const INKS: [(Color, bool); 15] = [
    (Color(0x000000), false),
    // Steel, from the dark side to the bright one.
    (Color(0x57504c), false),
    (Color(0xa39a94), false),
    (Color(0xf7f1ec), true),
    // Brass.
    (Color(0x9a6a35), false),
    (Color(0xf0bf74), true),
    // Leather and the ground.
    (Color(0x4a3a33), false),
    (Color(0x84695b), false),
    // Steel that glows.
    (Color(0xb0502a), false),
    (Color(0xff9a55), false),
    // Fire.
    (Color(0x6b2415), false),
    (Color(0xb23c18), false),
    (Color(0xe8692a), false),
    (Color(0xffa350), true),
    (Color(0xffe0ad), true),
];

const GLOWING: u8 = 8;
const FIRE: u8 = 10;

/// Where the sword stands in the ground, in samples.
const FOOT: (i32, i32) = (106, 354);
/// How far the fire gets up at most: to the guard.
const HILT: i32 = 250;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Inked {
    mark: u8,
    ink: u8,
}

const BLANK: Inked = Inked { mark: 0, ink: 0 };

/// The picture for a screen of one size.
pub struct Blaze {
    ground: Color,
    marks: Marks,
    /// How much of each pixel a mark covers, first for all regular ones and then for the bold.
    masks: Vec<u8>,
    /// A cell in pixels.
    cell: (i32, i32),
    /// The upper left corner, in pixels.
    corner: (i32, i32),
    sword: Vec<Inked>,
    shown: Vec<Inked>,
    noise: Vec<u8>,
}

impl Blaze {
    /// The picture for a screen of these pixels, at its right end.
    pub fn new(width: i32, height: i32, ground: Color) -> Blaze {
        // The rest of the screen is for text.
        let widest = width * 9 / 20 / COLUMNS as i32;
        let cell_height = (height / ROWS as i32).min(widest * 5 / 3);
        let cell = ((cell_height * 3 + 2) / 5, cell_height);
        let corner = (
            width - cell.0 * COLUMNS as i32 - (width - height * 4 / 3).max(0) / 5,
            height - cell.1 * ROWS as i32,
        );
        let index = |mark: char| MARKS.chars().position(|other| other == mark).unwrap_or(0) as u8;
        let mut sword = Vec::with_capacity(COLUMNS * ROWS);
        for line in SWORD.lines() {
            let (marks, inks) = line.split_once('\t').unwrap_or_default();
            let inks = inks.bytes().map(|ink| ink.saturating_sub(b'0') & 7);
            sword.extend(
                marks.chars().zip(inks).map(|(mark, ink)| Inked { mark: index(mark), ink }),
            );
        }
        sword.resize(COLUMNS * ROWS, BLANK);
        Blaze {
            ground,
            marks: marks(),
            masks: masks(cell),
            cell,
            corner,
            sword,
            shown: vec![BLANK; COLUMNS * ROWS],
            noise: noise(),
        }
    }

    /// The first column of pixels that the picture may use.
    pub fn left(&self) -> i32 {
        self.corner.0
    }

    /// Draws the picture as it is after `time` milliseconds, with a fire of `heat` in
    /// [`FULL`] parts. Gives back the rows of pixels that changed.
    pub fn draw(&mut self, canvas: &mut Canvas, time: u32, heat: i32) -> Range<i32> {
        let mut changed = 0..0;
        // Characters of fewer pixels than this are dirt.
        if self.cell.1 < 5 {
            return changed;
        }
        for row in 0..ROWS {
            for column in 0..COLUMNS {
                let index = row * COLUMNS + column;
                let inked = self.look(column as i32, row as i32, time as i32, heat);
                if inked != self.shown[index] {
                    self.shown[index] = inked;
                    let y = self.corner.1 + row as i32 * self.cell.1;
                    self.set(canvas, self.corner.0 + column as i32 * self.cell.0, y, inked);
                    changed = if changed.is_empty() { y } else { changed.start }..y + self.cell.1;
                }
            }
        }
        changed
    }

    fn look(&self, column: i32, row: i32, time: i32, heat: i32) -> Inked {
        let still = self.sword[(row * COLUMNS as i32 + column) as usize];
        // The fire's tongues are at most this high now.
        let reach = 34 + (HILT - 34) * heat / FULL;
        let above = FOOT.1 - (row * DOWN as i32 + 2);
        if !(-18..reach * 5 / 4 + 10).contains(&above) {
            return still;
        }
        let mut cell: Cell = [0; ACROSS * DOWN];
        for (at, sample) in cell.iter_mut().enumerate() {
            let x = column * ACROSS as i32 + (at % ACROSS) as i32;
            let y = row * DOWN as i32 + (at / ACROSS) as i32;
            *sample = self.fire(x, FOOT.1 - y, time, reach);
        }
        let mean = cell.iter().sum::<i32>() / cell.len() as i32;
        let steel = still.mark != 0;
        if mean < if steel { 120 } else { 8 } {
            return match still.ink {
                1..=5 if mean > 60 => Inked { ink: GLOWING + 1, ..still },
                1..=5 if mean > 14 => Inked { ink: GLOWING, ..still },
                _ => still,
            };
        }
        let mark = self.marks.pick(&cell);
        let ink = FIRE
            + match mean {
                ..36 => 0,
                36..84 => 1,
                84..150 => 2,
                150..218 => 3,
                _ => 4,
            };
        Inked { mark: MARKS.chars().position(|other| other == mark).unwrap_or(0) as u8, ink }
    }

    /// How hot it is, from 0 to 255, `up` samples above the ground.
    fn fire(&self, x: i32, up: i32, time: i32, reach: i32) -> i32 {
        // The blade leans to the left, and the fire with it. Tongues sway more at their tips.
        let axis = FOOT.0 - up * 33 / 256;
        let sway = (self.sample(x / 3, up * 3 / 4 - time / 9) - 128) * up.max(0) / 1400;
        let lane = x + sway;
        let wide = 20 + 36 * (reach + 60) / (HILT + 60);
        let aside = ((lane - axis) * 256 / wide).clamp(-512, 512);
        // Each lane burns as high as it likes at the moment, those in the middle highest.
        let wish = self.sample(lane * 3, time / 24) * 3 + self.sample(lane * 7 + 90, time / 11);
        let tall = reach * (300 - aside * aside / 256).max(0) / 256 * (wish / 4 + 90) / 256;
        if tall <= 0 {
            return 0;
        }
        // It's rooted a little below the ground, less so at its sides.
        let left = if up < 0 { 256 + up * 16 - aside.abs() / 2 } else { 256 - up * 256 / tall };
        // Gaps and lights in it rise.
        let rough = self.sample(lane * 4, up * 3 / 2 - time / 4) - 128;
        (left - 30 - aside.abs() / 6 + rough * 3 / 2).clamp(0, 255)
    }

    fn sample(&self, x: i32, y: i32) -> i32 {
        i32::from(self.noise[(y & (SIDE - 1)) as usize * SIDE as usize + (x & (SIDE - 1)) as usize])
    }

    fn set(&self, canvas: &mut Canvas, x: i32, y: i32, inked: Inked) {
        let (width, height) = self.cell;
        let (color, bold) = INKS[usize::from(inked.ink)];
        let size = (width * height) as usize;
        let mask = usize::from(inked.mark) + if bold { MARKS.len() } else { 0 };
        let mask = &self.masks[mask * size..(mask + 1) * size];
        for (dy, line) in (0..).zip(mask.chunks_exact(width as usize)) {
            for (dx, &covered) in (0..).zip(line) {
                canvas.set(x + dx, y + dy, color.over(self.ground, u32::from(covered) * 257 / 256));
            }
        }
    }
}

/// Every mark in pixels, so that drawing one is a matter of copying it.
fn masks(cell: (i32, i32)) -> Vec<u8> {
    let mut masks = Vec::new();
    for font in [&MONO, &MARKS_BOLD] {
        for mark in MARKS.chars() {
            let mut canvas = Canvas::new(cell.0, cell.1);
            let base = cell.1 * 39 / 50;
            font.draw(&mut canvas, mark.encode_utf8(&mut [0; 4]), cell.1, 0, base, Color(0xffffff));
            masks.extend(canvas.pixels().iter().map(|pixel| *pixel as u8));
        }
    }
    masks
}

/// The noise is a square that continues at its other end.
const SIDE: i32 = 256;

/// Smooth noise: random values on a grid, and what's between them in between.
fn noise() -> Vec<u8> {
    const GRID: i32 = 16;
    const COUNT: i32 = SIDE / GRID;
    let mut state = 0x2545_f491u32;
    let grid: Vec<i32> = (0..COUNT * COUNT)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 24) as i32
        })
        .collect();
    let value = |x: i32, y: i32| grid[((y % COUNT) * COUNT + x % COUNT) as usize];
    // 3t² - 2t³, of 256 parts.
    let ease = |t: i32| {
        let t = t * 256 / GRID;
        t * t * (768 - 2 * t) / 65536
    };
    let mix = |a: i32, b: i32, t: i32| a + (b - a) * t / 256;
    let mut noise = Vec::with_capacity((SIDE * SIDE) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (column, row, right, down) = (x / GRID, y / GRID, ease(x % GRID), ease(y % GRID));
            let upper = mix(value(column, row), value(column + 1, row), right);
            let lower = mix(value(column, row + 1), value(column + 1, row + 1), right);
            noise.push(mix(upper, lower, down) as u8);
        }
    }
    noise
}
