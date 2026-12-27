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
}

impl Canvas {
    /// A black picture.
    pub fn new(width: i32, height: i32) -> Canvas {
        Canvas { width, height, pixels: vec![0; (width * height) as usize] }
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

    /// Puts `color` over the pixel at `x`, `y` with `strength` of 256 parts, if it's in the
    /// picture.
    pub(super) fn blend(&mut self, x: i32, y: i32, color: Color, strength: u32) {
        if strength == 0 || !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
            return;
        }
        let pixel = &mut self.pixels[(y * self.width + x) as usize];
        *pixel = color.over(Color(*pixel), strength).0;
    }

    /// Sets the pixel at `x`, `y`, if it's in the picture.
    pub(super) fn set(&mut self, x: i32, y: i32, color: Color) {
        if (0..self.width).contains(&x) && (0..self.height).contains(&y) {
            self.pixels[(y * self.width + x) as usize] = color.0;
        }
    }

    /// Fills a rectangle, as far as it's in the picture.
    pub(super) fn fill(&mut self, columns: Range<i32>, rows: Range<i32>, color: Color) {
        let columns = columns.start.clamp(0, self.width)..columns.end.clamp(0, self.width);
        for y in rows.start.max(0)..rows.end.min(self.height) {
            let start = (y * self.width) as usize;
            self.pixels[start + columns.start as usize..start + columns.end as usize].fill(color.0);
        }
    }
}
