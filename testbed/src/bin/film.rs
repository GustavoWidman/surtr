//! Draws every picture of a menu that waits, and writes them to its output one after the other.
//!
//!     cargo run --release -p testbed --bin film -- [width height seconds frames-per-second] |
//!         ffmpeg -f rawvideo -pix_fmt rgb24 -s 1920x1080 -r 30 -i - menu.mp4

use std::io::{Write, stdout};

use surtr::{
    Timeout,
    draw::{Look, Scene},
    menu::{Menu, Settings},
};
use testbed::{entries, rgb};

fn main() {
    let mut arguments = std::env::args().skip(1);
    let mut number = |default| arguments.next().map_or(default, |text| text.parse().unwrap());
    let (width, height, seconds, rate) = (number(1920), number(1080), number(5), number(30));

    let entries = entries();
    let settings = Settings {
        timeout: Timeout::Seconds(seconds as u32),
        editor: true,
        firmware: true,
        preferred: None,
    };
    let mut menu = Menu::new(&entries, 0, settings);
    let mut scene = Scene::new(width, height, &Look::default());
    for frame in 0..seconds * rate {
        let heat = menu.progress().unwrap_or(0) as i32;
        scene.burn((frame * 1000 / rate) as u32, heat);
        scene.write(Some(&menu.view()));
        stdout().write_all(&rgb(scene.canvas())).unwrap();
        menu.pass(1000 / rate as u32);
    }
}
