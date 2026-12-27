//! Draws the menu into PNG files, without a machine to boot.
//!
//!     cargo run --release -p testbed --bin preview -- <directory> [width height]

use std::{fs::File, io::BufWriter, path::Path, time::Instant};

use surtr::{
    Timeout,
    draw::{Canvas, Look, Scene},
    menu::{Key, Menu, Settings},
};
use testbed::{entries, rgb};

fn main() {
    let mut arguments = std::env::args().skip(1);
    let directory = arguments.next().expect("a directory for the pictures");
    let mut number = |default| arguments.next().map_or(default, |text| text.parse().unwrap());
    let (width, height) = (number(1920), number(1080));

    let entries = entries();
    let settings =
        Settings { timeout: Timeout::Seconds(5), editor: true, firmware: true, preferred: None };
    let pictures: [(&str, u32, &[Key], &str); 17] = [
        ("start", 0, &[], ""),
        ("wait", 3000, &[], ""),
        ("last", 4999, &[], ""),
        ("moved", 0, &[Key::Down], ""),
        ("versions", 0, &[Key::Right, Key::Down, Key::Down], ""),
        ("editor", 0, &[Key::Char('e'), Key::Left, Key::Left], ""),
        ("info", 0, &[Key::Char('i')], ""),
        ("help", 0, &[Key::Char('?')], ""),
        ("plain", 1000, &[], "sword no"),
        ("plain-epitaph", 0, &[Key::Down], "sword no"),
        ("plain-versions", 0, &[Key::Right, Key::Down, Key::Down], "sword no"),
        ("plain-editor", 0, &[Key::Char('e'), Key::Left, Key::Left], "sword no"),
        ("epitaph", 0, &[Key::Down], ""),
        ("black", 0, &[Key::Down], "background #000000"),
        ("black-plain", 0, &[Key::Down], "background #000000\nsword no"),
        ("light", 1000, &[], "background #ffffff"),
        // The sword alone, for the card that links to the repository show.
        ("card", 3600, &[], ""),
    ];
    for (name, wait, keys, look) in pictures {
        let mut menu = Menu::new(&entries, 0, settings);
        menu.pass(wait);
        for &key in keys {
            menu.press(key);
        }
        let heat = menu.progress().map_or(0, |part| part as i32);
        let before = Instant::now();
        let mut scene = Scene::new(width, height, &Look::parse(look));
        let made = before.elapsed();
        scene.burn(wait + 700, heat);
        let burnt = before.elapsed();
        if name != "card" {
            scene.write(Some(&menu.view()));
        }
        let wrote = before.elapsed();
        scene.burn(wait + 733, heat);
        println!(
            "{name}: {made:?} to set up, {:?} for the first fire, {:?} for the menu, {:?} for the next fire",
            burnt - made,
            wrote - burnt,
            before.elapsed() - wrote
        );
        write(scene.canvas(), &Path::new(&directory).join(format!("{name}.png")));
    }
}

fn write(canvas: &Canvas, path: &Path) {
    let file = BufWriter::new(File::create(path).unwrap());
    let mut encoder = png::Encoder::new(file, canvas.width() as u32, canvas.height() as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().unwrap().write_image_data(&rgb(canvas)).unwrap();
}
