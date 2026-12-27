//! Engraves the sword of the menu: lights a solid, and sets it in characters.
//!
//!     cargo run --release -p testbed --bin engrave -- art/sword.txt
//!
//! The file has a line for each row of the picture. A line is its characters, a tab, and a digit
//! for each character that says how bright it is, or what it's made of.

use std::{env, fs};

type V = [f32; 3];

const COLUMNS: usize = 78;
const ROWS: usize = 80;
/// The samples that each character stands for.
const ACROSS: usize = 3;
const DOWN: usize = 5;
/// The height of the picture in the units of the solid.
const HIGH: f32 = 3.72;

fn main() {
    let mut arguments = env::args().skip(1);
    let path = arguments.next().expect("a file to write");
    let (width, height) = (COLUMNS * ACROSS, ROWS * DOWN);
    let mut field = vec![0.0f32; width * height];
    let mut made_of = vec![None; width * height];
    for y in 0..height {
        for x in 0..width {
            if let Some((ink, material)) = look(x, y) {
                field[y * width + x] = ink.clamp(0.0, 1.0);
                made_of[y * width + x] = Some(material);
            }
        }
    }

    let marks = surtr::draw::marks();
    let mut text = String::new();
    for row in 0..ROWS {
        let (mut characters, mut inks) = (String::new(), String::new());
        for column in 0..COLUMNS {
            let samples: Vec<usize> = (0..DOWN)
                .flat_map(|j| {
                    (0..ACROSS).map(move |i| (row * DOWN + j) * width + column * ACROSS + i)
                })
                .collect();
            let mut cell = [0; ACROSS * DOWN];
            for (cell, &at) in cell.iter_mut().zip(&samples) {
                *cell = (field[at] * 255.0) as i32;
            }
            let character = marks.pick(&cell);
            let mean = samples.iter().map(|&at| field[at]).sum::<f32>() / samples.len() as f32;
            let most =
                |material| samples.iter().filter(|&&at| made_of[at] == Some(material)).count();
            let material = [Material::Steel, Material::Brass, Material::Leather, Material::Ground]
                .into_iter()
                .max_by_key(|&material| most(material))
                .unwrap();
            characters.push(character);
            inks.push_str(match material {
                _ if character == ' ' => " ",
                Material::Steel if mean > 0.52 => "3",
                Material::Steel if mean > 0.26 => "2",
                Material::Steel => "1",
                Material::Brass if mean > 0.42 => "5",
                Material::Brass => "4",
                Material::Leather | Material::Ground if mean > 0.34 => "7",
                Material::Leather | Material::Ground => "6",
            });
        }
        text.push_str(&format!("{characters}\t{inks}\n"));
    }
    fs::write(&path, text).unwrap();
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Material {
    Steel,
    Brass,
    Leather,
    Ground,
}

fn length(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normal(v: V) -> V {
    let length = length(&v).max(1e-6);
    v.map(|x| x / length)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn noise(p: V) -> f32 {
    let hash = |x: i32, y: i32, z: i32| {
        let mut n = x.wrapping_mul(374_761_393)
            ^ y.wrapping_mul(668_265_263)
            ^ z.wrapping_mul(1_440_662_683);
        n = (n ^ ((n as u32) >> 13) as i32).wrapping_mul(1_274_126_177);
        ((n ^ ((n as u32) >> 16) as i32) as u32) as f32 / u32::MAX as f32
    };
    let base = p.map(|x| x.floor() as i32);
    let part = p.map(|x| smooth(0.0, 1.0, x - x.floor()));
    let mut sum = 0.0;
    for corner in 0..8 {
        let step = [corner & 1, corner >> 1 & 1, corner >> 2 & 1];
        let weight: f32 =
            (0..3).map(|i| if step[i] == 1 { part[i] } else { 1.0 - part[i] }).product();
        sum += weight * hash(base[0] + step[0], base[1] + step[1], base[2] + step[2]);
    }
    sum
}

/// From the world to the sword, which leans and is turned a little.
fn to_sword(p: V) -> V {
    let (lean, turn) = (-0.13f32, 0.34f32);
    let (s, c) = lean.sin_cos();
    let (x, y) = (p[0] * c - p[1] * s, p[0] * s + p[1] * c);
    let (s, c) = turn.sin_cos();
    [x * c - p[2] * s, y, x * s + p[2] * c]
}

fn block(p: V, half: V, round: f32) -> f32 {
    let q = [0, 1, 2].map(|i| p[i].abs() - half[i] + round);
    length(&q.map(|x| x.max(0.0))) + q[0].max(q[1]).max(q[2]).min(0.0) - round
}

const GUARD: f32 = 2.12;

fn height_of_ground(x: f32, z: f32) -> f32 {
    let away = length(&[x, z]);
    0.17 * (-away * away * 1.9).exp()
        + 0.13 * (noise([x * 2.6, 0.3, z * 2.6]) - 0.5)
        + 0.05 * (noise([x * 7.0, 5.0, z * 7.0]) - 0.5)
}

/// The distance to the closest thing, and what it's made of.
fn solid(world: V) -> (f32, Material) {
    let p = to_sword(world);
    let [x, y, z] = p;
    // The blade gets narrower towards its point, which is in the ground. A groove runs down
    // the middle of either side.
    let half = mix(0.17, 0.27, smooth(-0.2, GUARD, y));
    let groove = 0.05 * (1.0 - smooth(0.03, 0.075, x.abs())) * smooth(0.12, 0.3, y);
    let thick = 0.115 * (1.0 - (x.abs() / half).min(1.0)) + 0.006 - groove;
    let blade = ((z.abs() - thick) * 0.5).max((x.abs() - half) * 0.8).max(y - GUARD).max(-0.4 - y);
    // The guard bends down a little at both ends and gets wider there.
    let across = x.abs() / 0.62;
    let guard = block(
        [x, y - GUARD - 0.02 + 0.07 * across * across, z],
        [0.62, 0.062 + 0.03 * across, 0.095],
        0.03,
    ) * 0.8;
    let grip = (length(&[x * 0.9, z])
        - 0.082
        - 0.016 * ((y * 46.0 + z * 5.0).sin())
        - 0.02 * smooth(0.5, 0.0, y - GUARD))
    .max(GUARD - y)
    .max(y - GUARD - 0.62)
        * 0.75;
    let collar = (length(&[length(&[x, z]) - 0.09, y - GUARD - 0.115]) - 0.03)
        .min(length(&[length(&[x, z]) - 0.09, y - GUARD - 0.59]) - 0.03);
    // Three lobes on a bar.
    let top = GUARD + 0.68;
    let bar = block([x, y - top, z], [0.24, 0.05, 0.1], 0.04);
    let lobe = |at: f32, up: f32, size: f32| length(&[x - at, y - top - up, z * 1.25]) - size;
    let pommel = bar
        .min(lobe(0.0, 0.1, 0.155))
        .min(lobe(0.165, 0.055, 0.095))
        .min(lobe(-0.165, 0.055, 0.095));
    let ground = (world[1] - height_of_ground(world[0], world[2])) * 0.5;
    [
        (blade, Material::Steel),
        (guard, Material::Steel),
        (grip, Material::Leather),
        (collar, Material::Brass),
        (pommel, Material::Steel),
        (ground, Material::Ground),
    ]
    .into_iter()
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .unwrap()
}

fn march(from: V, towards: V, reach: f32) -> Option<(V, Material)> {
    let mut far = 0.0;
    for _ in 0..220 {
        let p = [0, 1, 2].map(|i| from[i] + towards[i] * far);
        let (distance, material) = solid(p);
        if distance < 0.0011 {
            return Some((p, material));
        }
        far += distance * 0.75;
        if far > reach {
            return None;
        }
    }
    None
}

/// The ink of a sample, and what it shows.
fn look(x: usize, y: usize) -> Option<(f32, Material)> {
    let size = HIGH / (ROWS * DOWN) as f32;
    let across = (x as f32 + 0.5 - (COLUMNS * ACROSS) as f32 / 2.0) * size;
    let up = ((ROWS * DOWN) as f32 / 2.0 - y as f32 - 0.5) * size;
    // From a little above, without perspective.
    let (s, c) = 0.2f32.sin_cos();
    let towards = [0.0, -s, -c];
    let above = [0.0, c, -s];
    let middle = [0.03, 1.52, 0.0];
    let from =
        [0, 1, 2].map(|i| middle[i] + [across, 0.0, 0.0][i] + above[i] * up - towards[i] * 5.0);
    let (p, material) = march(from, towards, 12.0)?;

    let e = 0.002;
    let n = normal([0, 1, 2].map(|axis| {
        let (mut a, mut b) = (p, p);
        a[axis] += e;
        b[axis] -= e;
        solid(a).0 - solid(b).0
    }));
    let key = normal([-0.8, 0.5, 0.6]);
    let off = [0, 1, 2].map(|i| p[i] + n[i] * 0.012);
    let lit = if march(off, key, 6.0).is_some() { 0.0 } else { dot(n, key).max(0.0) };
    let open = 1.0
        - (1..=5)
            .map(|i| {
                let l = i as f32 * 0.05;
                (l - solid([0, 1, 2].map(|i| p[i] + n[i] * l)).0).max(0.0) / 2f32.powi(i)
            })
            .sum::<f32>()
            * 5.0;
    let open = open.clamp(0.0, 1.0);
    let half = normal([0, 1, 2].map(|i| key[i] - towards[i]));
    let shine = dot(n, half).max(0.0).powi(36) * if lit > 0.0 { 1.0 } else { 0.0 };
    let edge = (1.0 + dot(n, towards)).max(0.0).powi(3);
    let q = to_sword(p);
    let ink = match material {
        Material::Steel => {
            let wear = 0.1 * (noise([q[0] * 30.0, q[1] * 3.0, q[2] * 8.0]) - 0.5);
            (0.13 + 0.86 * lit) * mix(0.5, 1.0, open) + shine * 0.4 + edge * 0.25 + wear
        }
        Material::Brass => 0.2 + 0.6 * lit + shine * 0.5,
        Material::Leather => (0.12 + 0.6 * lit) * open + 0.1 * (noise(q.map(|x| x * 14.0)) - 0.5),
        Material::Ground => {
            let away = length(&[p[0], p[2] * 0.7]);
            let rock = 0.25 * (noise(p.map(|x| x * 9.0)) - 0.5);
            ((0.06 + 0.5 * lit) * mix(0.4, 1.0, open) + rock) * (1.0 - smooth(0.45, 1.5, away))
        }
    };
    Some((ink, material))
}
