//! What's behind the menu: the edge of a dark planet with a fire behind it, which rises while
//! the menu waits.

use alloc::{vec, vec::Vec};

use super::canvas::Canvas;

/// The light of a horizon that shines as bright as it can.
pub const FULL: i32 = 1024;

/// Colors are in this many parts of a step of the screen, so dithering can hide the steps.
const FINE: i32 = 256;
const SKY: [i32; 3] = [9 * FINE, 7 * FINE + 160, 7 * FINE + 32];
const PLANET: [i32; 3] = [4 * FINE, 3 * FINE + 128, 3 * FINE + 128];

/// The color of the glow on the way from nothing to its brightest.
const RAMP: [(i32, [i32; 3]); 6] = [
    (0, [0, 0, 0]),
    (150, [58, 13, 4]),
    (360, [146, 40, 9]),
    (620, [232, 104, 28]),
    (860, [251, 182, 104]),
    (1024, [246, 236, 214]),
];

/// The order in which the pixels of a square take the next step of a color.
const DITHER: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

/// Distances from the edge are in this many parts of a pixel.
const PART: i32 = 4;

/// A horizon for one size of the screen.
pub struct Horizon {
    /// For each column, where the edge is, in 1/256 of a row, and by how much a step down gets
    /// closer to it, in 1/256.
    edge: Vec<(i32, i32)>,
    /// The glow by the distance from the edge, outside and inside of it.
    outside: Vec<i32>,
    inside: Vec<i32>,
    ramp: Vec<[i32; 3]>,
    top: i32,
}

impl Horizon {
    /// The edge of the planet has its highest point at the row `y`. `unit` is what a pixel is on
    /// a screen of 1080 rows, in 1/256 of one here.
    pub fn new(width: i32, y: i32, unit: i32) -> Horizon {
        let radius = i64::from(width) * 8 / 5 * 256;
        let edge = (0..width)
            .map(|x| {
                let across = (i64::from(x) * 2 + 1 - i64::from(width)) * 128;
                let down = ((radius * radius - across * across) as u64).isqrt() as i64;
                ((i64::from(y) * 256 + radius - down) as i32, (down * 256 / radius) as i32)
            })
            .collect();
        let outside = falloff(&[(34000, 2 * unit), (19000, 24 * unit), (12500, 100 * unit)]);
        let inside = falloff(&[(30000, unit), (5200, 14 * unit)]);
        let top = y - outside.len() as i32 / PART;
        Horizon { edge, outside, inside, ramp: ramp(), top }
    }

    /// The first row that the glow gets to.
    pub fn top(&self) -> i32 {
        self.top
    }

    /// Draws the rows from `from` to `to`, with `light` of [`FULL`] parts.
    pub fn draw(&self, canvas: &mut Canvas, from: i32, to: i32, light: i32) {
        let glow = self.glow(light);
        for y in from..to {
            let dither = &DITHER[y as usize % 8];
            let columns = self.edge.iter().zip(&glow);
            for (x, (pixel, (&(edge, slope), &glow))) in
                canvas.row(y).iter_mut().zip(columns).enumerate()
            {
                let distance = (edge - y * 256 - 128) * slope / 256;
                let at = (distance.unsigned_abs() as i32 * PART / 256) as usize;
                // The pixel that the edge goes through is part planet and part sky.
                let sky = (distance + 128).clamp(0, 256);
                let light =
                    |falloff: &[i32]| falloff.get(at).map_or(0, |&part| (part * glow) >> 16);
                let outside = if sky > 0 { light(&self.outside) } else { 0 };
                let inside = if sky < 256 { light(&self.inside) } else { 0 };
                let (outside, inside) = (&self.ramp[outside as usize], &self.ramp[inside as usize]);
                let threshold = i32::from(dither[x % 8]) * 4 + 2;
                *pixel = (0..3).fold(0, |color, i| {
                    let part = (SKY[i] + outside[i]) * sky + (PLANET[i] + inside[i]) * (256 - sky);
                    color << 8 | ((part / 256 + threshold) / FINE).min(255) as u32
                });
            }
        }
    }

    /// How bright each column glows, of 1024 parts. More light is brighter and reaches further.
    fn glow(&self, light: i32) -> Vec<i32> {
        let width = self.edge.len() as i32;
        let bright = 430 + 594 * light / FULL;
        let reach = i64::from(250 + 800 * light / FULL);
        (0..width)
            .map(|x| {
                let across = i64::from((x * 2 + 1 - width).abs()) * 1024 / i64::from(width);
                let off = 1024 + across * across * 1024 / (reach * reach);
                (i64::from(bright) * 1024 / off * 1024 / off) as i32
            })
            .collect()
    }
}

/// The sum of curves that each start at a height and halve again and again with the distance,
/// until nothing is left of it.
fn falloff(curves: &[(i64, i32)]) -> Vec<i32> {
    let mut curves: Vec<(i64, i64)> = curves
        .iter()
        .map(|&(height, length)| {
            // e^(-1/n) is close to 1 - 1/n + 1/2n² for the n steps in which it falls to 1/e.
            let steps = i64::from((length * PART).max(2 * 256));
            let step = (1 << 24) - (1 << 32) / steps + (1 << 39) / (steps * steps);
            (height << 16, step)
        })
        .collect();
    let mut sums = vec![];
    loop {
        let sum = curves.iter().map(|(height, _)| height).sum::<i64>() >> 16;
        if sum < 90 {
            return sums;
        }
        sums.push(sum as i32);
        for (height, step) in &mut curves {
            *height = (*height * *step) >> 24;
        }
    }
}

fn ramp() -> Vec<[i32; 3]> {
    (0..=1024)
        .map(|at| {
            let after = RAMP.iter().position(|&(end, _)| at <= end).unwrap_or(5).max(1);
            let ((start, from), (end, to)) = (RAMP[after - 1], RAMP[after]);
            [0, 1, 2]
                .map(|i| from[i] * FINE + (to[i] - from[i]) * FINE * (at - start) / (end - start))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_brightest_at_the_middle_of_its_edge() {
        let horizon = Horizon::new(640, 200, 256);
        let mut canvas = Canvas::new(640, 360);
        horizon.draw(&mut canvas, 0, 360, FULL);
        let red = |x: i32, y: i32| canvas.pixels()[(y * 640 + x) as usize] >> 16;
        assert!(red(320, 199) > 230);
        assert!(red(320, 150) < red(320, 190));
        assert!(red(320, 215) < 60);
        assert!(red(0, 100) < 40);
        for y in 0..360 {
            assert!(red(0, y).abs_diff(red(639, y)) <= 1, "row {y} is as bright on both ends");
        }
    }

    #[test]
    fn fits_any_screen() {
        for (width, height) in [(320, 200), (800, 600), (1080, 1920), (7680, 4320)] {
            let horizon = Horizon::new(width, height * 4 / 5, height * 256 / 1080);
            let mut canvas = Canvas::new(width, height);
            for light in [0, FULL] {
                horizon.draw(&mut canvas, height * 3 / 4, height * 5 / 6, light);
            }
        }
    }
}
