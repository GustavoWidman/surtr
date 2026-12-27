//! Pictures made of characters. Each cell of one gets the character whose own ink lies most like
//! what the cell shows, so an edge becomes the stroke that runs along it, and a shade the
//! character of that weight.

use alloc::vec::Vec;

use super::{Canvas, Color, MONO};

/// The samples in a cell, from the left.
pub const ACROSS: usize = 3;
/// The samples in a cell, from the top.
pub const DOWN: usize = 5;
/// Everything in a cell.
pub type Cell = [i32; ACROSS * DOWN];

/// The characters that pictures are made of: strokes, not letters.
pub(super) const MARKS: &str = " .,:;'\"`^~-_=+*!|/\\()[]{}<>?#%xvo";
/// How much the weight of a character counts, compared to its shape.
const WEIGHT: i32 = 14;

struct Mark {
    character: char,
    ink: Cell,
    mean: i32,
}

/// The ink of each character, from 0 to 255 for a sample.
pub struct Marks(Vec<Mark>);

/// The characters of pictures, from the lightest to the heaviest.
pub fn marks() -> Marks {
    let mut marks: Vec<Mark> = MARKS
        .chars()
        .map(|character| {
            // The rasterizer finds how much of each sample is covered, if a sample is a pixel.
            let mut canvas = Canvas::new(ACROSS as i32, DOWN as i32);
            MONO.draw(
                &mut canvas,
                character.encode_utf8(&mut [0; 4]),
                DOWN as i32,
                0,
                4,
                Color(0xffffff),
            );
            let mut ink = [0; ACROSS * DOWN];
            for (ink, pixel) in ink.iter_mut().zip(canvas.pixels()) {
                *ink = ((pixel & 0xff) as i32 * 4 / 3).min(255);
            }
            Mark { character, ink, mean: ink.iter().sum::<i32>() / ink.len() as i32 }
        })
        .collect();
    marks.sort_by_key(|mark| mark.mean);
    Marks(marks)
}

impl Marks {
    /// The character that looks most like `cell`, whose samples go from 0 to 255.
    pub fn pick(&self, cell: &Cell) -> char {
        let mean = cell.iter().sum::<i32>() / cell.len() as i32;
        let heaviest = self.0.last().map_or(255, |mark| mark.mean);
        if mean < 5 {
            return ' ';
        }
        let weight = mean * heaviest / 255;
        let distance = |mark: &Mark| {
            let off = mark.mean - weight;
            let shape = mark.ink.iter().zip(cell).map(|(ink, sample)| {
                let off = ink - sample * 4 / 5;
                off * off
            });
            off * off * WEIGHT * cell.len() as i32 + shape.sum::<i32>()
        };
        self.0.iter().min_by_key(|mark| distance(mark)).map_or(' ', |mark| mark.character)
    }
}
