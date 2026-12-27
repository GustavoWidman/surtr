//! The picture in memory, before it goes to the screen.

use alloc::{vec, vec::Vec};
use core::ops::Range;

/// A color as `0xrrggbb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    /// This color over `under`, with `strength` of 256 parts.
    pub fn over(self, under: Color, strength: u32) -> Color {
        let mix = |shift: u32| {
            let (over, under) = (self.0 >> shift & 0xff, under.0 >> shift & 0xff);
            (over * strength + under * (256 - strength)) >> 8 << shift
        };
        Color(mix(16) | mix(8) | mix(0))
    }
}

/// The picture. Its pixels are `0x00rrggbb`, which in memory is what firmware calls a
/// `BltPixel`.
pub struct Canvas {
    width: i32,
    height: i32,
    pixels: Vec<u32>,
    /// The rows that something was drawn in since this was last set.
    pub(super) drawn: Range<i32>,
}

impl Canvas {
    /// A black picture.
    pub fn new(width: i32, height: i32) -> Canvas {
        Canvas { width, height, pixels: vec![0; (width * height) as usize], drawn: 0..0 }
    }

    /// Its columns.
    pub fn width(&self) -> i32 {
        self.width
    }

    /// Its rows.
    pub fn height(&self) -> i32 {
        self.height
    }

    /// The pixels, row by row.
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// The pixels of row `y`.
    pub(super) fn row(&mut self, y: i32) -> &mut [u32] {
        let start = (y * self.width) as usize;
        &mut self.pixels[start..start + self.width as usize]
    }

    /// Puts `color` over the pixel at `x`, `y` with `strength` of 256 parts, if it's in the
    /// picture.
    pub(super) fn blend(&mut self, x: i32, y: i32, color: Color, strength: u32) {
        if strength == 0 || !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
            return;
        }
        let pixel = &mut self.pixels[(y * self.width + x) as usize];
        *pixel = color.over(Color(*pixel), strength).0;
        if self.drawn.is_empty() {
            self.drawn = y..y + 1;
        } else if !self.drawn.contains(&y) {
            self.drawn = self.drawn.start.min(y)..self.drawn.end.max(y + 1);
        }
    }

    /// Fills a rectangle, as far as it's in the picture.
    pub(super) fn fill(&mut self, columns: Range<i32>, rows: Range<i32>, color: Color) {
        for y in rows {
            for x in columns.clone() {
                self.blend(x, y, color, 256);
            }
        }
    }

    /// Copies whole rows from a picture of the same size.
    pub(super) fn copy(&mut self, from: &Canvas, rows: Range<i32>) {
        let pixels = (rows.start * self.width) as usize..(rows.end * self.width) as usize;
        self.pixels[pixels.clone()].copy_from_slice(&from.pixels[pixels]);
    }
}
